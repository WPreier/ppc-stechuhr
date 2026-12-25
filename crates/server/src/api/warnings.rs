// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Warnings according to AZG and ARG (F-TM-14). The rules are in `labour`.
//!
//! Like the time account, warnings are calculated from the time entries or the stamps each time,
//! in the time zone of the person they are about. Nothing is blocked.

use std::collections::{BTreeSet, HashMap};

use super::settings::Settings;
use super::*;
use crate::labour::{self, Credit, Limits, Record, Work};
use crate::leave::Holidays;
use crate::worktime::{self, Day};

/// Longest period in one answer, in days.
const MAX_DAYS: Day = 366;

/// Work per person, split at midnight, from the day `$3` on. Uses rows as in `clock_spans`.
macro_rules! pieces {
    ($spans:expr) => {
        concat!(
            "SELECT s.user_id, ",
            day_no!("d.day"),
            ", extract(epoch FROM d.day::timestamp AT TIME ZONE s.zone)::bigint,
               floor(extract(epoch FROM greatest(s.since, d.day::timestamp AT TIME ZONE s.zone)))::bigint,
               floor(extract(epoch FROM least(s.until, (d.day + 1)::timestamp AT TIME ZONE s.zone)))::bigint,
               s.until IS NULL
             FROM ",
            $spans,
            " s
             CROSS JOIN LATERAL (
                 SELECT (s.since AT TIME ZONE s.zone)::date + i AS day
                 FROM generate_series(0, (coalesce(s.until, s.since) AT TIME ZONE s.zone)::date
                                         - (s.since AT TIME ZONE s.zone)::date) i) d
             WHERE d.day >= date '2000-01-01' + $3::integer
             ORDER BY s.user_id, 4"
        )
    };
}

const CLOCK_SQL: &str = pieces!(clock_spans!());
const ENTRIES_SQL: &str = pieces!(
    "(SELECT e.user_id, u.time_zone AS zone, e.start_at AS since, e.end_at AS until
      FROM time_entry e JOIN app_user u ON u.id = e.user_id
      WHERE e.organization_id = $1 AND ($2::uuid IS NULL OR e.user_id = $2) AND e.voided_at IS NULL)"
);

/// Recorded work per person from the day `since` on, without empty pieces, in ascending order.
pub(super) async fn work(
    tx: &Transaction<'_>,
    org: Uuid,
    source: &str,
    user: Option<Uuid>,
    since: Day,
) -> Result<HashMap<Uuid, Vec<Work>>, ApiError> {
    let mut out: HashMap<Uuid, Vec<Work>> = HashMap::new();
    let rows = tx.query(if source == "clock" { CLOCK_SQL } else { ENTRIES_SQL }, &[&org, &user, &since]).await?;
    for r in &rows {
        let from: i64 = r.get(3);
        let open: bool = r.get(5);
        let to = (!open).then(|| r.get(4));
        // What ends at midnight leaves an empty piece on the next day.
        if to != Some(from) {
            out.entry(r.get(0)).or_default().push(Work { day: r.get(1), midnight: r.get(2), from, to });
        }
    }
    Ok(out)
}

struct Checked {
    id: Uuid,
    name: String,
    status: String,
    checked: bool,
    record: Record,
}

/// Everyone who records time, or one person, with their work and absences from the day `since` on.
async fn load(
    tx: &Transaction<'_>,
    org: Uuid,
    source: &str,
    user: Option<Uuid>,
    since: Day,
    to: Day,
) -> Result<Vec<Checked>, ApiError> {
    let members = tx
        .query(
            concat!(
                "SELECT u.id, u.name, m.status, m.labour_rules, extract(epoch FROM now())::bigint, ",
                day_no!("(now() AT TIME ZONE u.time_zone)::date"),
                " FROM membership m JOIN app_user u ON u.id = m.user_id
                 WHERE m.organization_id = $1 AND ($2::uuid IS NULL OR m.user_id = $2) AND m.role <> 'kiosk'
                 ORDER BY lower(u.name), u.id LIMIT $3"
            ),
            &[&org, &user, &LIST_LIMIT],
        )
        .await?;
    let mut work = work(tx, org, source, user, since).await?;
    let mut people = absences::load(tx, org, user).await?;
    let nothing = Holidays::new();
    Ok(members
        .iter()
        .map(|r| {
            let id: Uuid = r.get(0);
            let person = people.take(id);
            // Without public holidays, which do not count as worked.
            let absent = (since..=to).filter_map(|d| {
                let halves = person.off(&nothing, d);
                let agreed = i64::from(person.minutes(d)) * 60;
                (halves > 0).then_some((d, Credit { credit: agreed * i64::from(halves) / 2, agreed }))
            });
            Checked {
                id,
                name: r.get(1),
                status: r.get(2),
                checked: r.get(3),
                record: Record {
                    absent: absent.collect(),
                    work: work.remove(&id).unwrap_or_default(),
                    now: r.get(4),
                    today: r.get(5),
                },
            }
        })
        .collect())
}

/// Warnings of a period, for everyone if the role may see other people's times.
pub(super) async fn list(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let user = match ctx.query("user_id") {
        Some(_) => Some(target_user(ctx, s, &m)?),
        None if m.allows(Permission::ViewTeam) => None,
        None => Some(s.user_id),
    };
    let (from_text, to_text) = (ctx.query("from").unwrap_or_default(), ctx.query("to").unwrap_or_default());
    let (from, to) = (parse_day(&from_text)?, parse_day(&to_text)?);
    if from > to || from < 0 {
        return Err(ApiError::unprocessable("invalid_range", "error.end_before_start"));
    }
    if to - from >= MAX_DAYS {
        return Err(ApiError::unprocessable("report_too_large", "error.report_too_large"));
    }
    let settings = Settings::load(tx, m.org).await?;
    let limits = Limits {
        daily_hours: settings.max_daily_hours,
        weekly_hours: settings.max_weekly_hours,
        average_hours: settings.max_average_hours,
        average_weeks: settings.average_weeks,
        break_after_hours: settings.break_after_hours,
        break_part_minutes: settings.min_break_part_minutes,
        break_minutes: settings.min_break_minutes,
        daily_rest_hours: settings.min_daily_rest_hours,
        weekly_rest_hours: settings.min_weekly_rest_hours,
        days_off: settings.warn_days_off,
        rest_days: settings.rest_week(),
    };
    let enabled = settings.labour_rules != "none";
    let days_off = holidays::load(tx, m.org).await?;
    let codes: HashMap<Day, &str> = days_off.iter().filter_map(|h| Some((h.day, h.statutory()?))).collect();
    let holidays: BTreeSet<Day> = codes.keys().copied().collect();
    // The average looks back; two more weeks for the rest periods at the edge.
    let since = from - 7 * (Day::from(limits.average_weeks) + 2);
    let people = load(tx, m.org, &settings.time_account_source, user, since, to).await?;
    let mut warnings: Vec<(Day, Value)> = Vec::new();
    for p in people.iter().filter(|p| enabled && p.checked) {
        for w in labour::check(&p.record, &limits, &holidays) {
            if (from..=to).contains(&w.day) {
                let holiday = codes.get(&w.day).filter(|_| w.rule == labour::Rule::Holiday);
                let line = json!({
                    "user_id": p.id, "name": p.name, "day": worktime::iso(w.day), "rule": w.rule.as_str(),
                    "minutes": w.minutes, "limit_minutes": w.limit, "holiday": holiday,
                    // Working time from which a break is due.
                    "after_hours": (w.rule == labour::Rule::Break).then_some(limits.break_after_hours),
                });
                warnings.push((w.day, line));
            }
        }
    }
    warnings.sort_by_key(|w| w.0); // stable: people stay in order of their names
    let warnings: Vec<Value> = warnings.into_iter().map(|w| w.1).collect();
    let people: Vec<Value> = people
        .iter()
        .map(|p| json!({ "user_id": p.id, "name": p.name, "status": p.status, "checked": p.checked }))
        .collect();
    Ok(json_resp(
        StatusCode::OK,
        &json!({
            "from": from_text,
            "to": to_text,
            "labour_rules": settings.labour_rules,
            "source": settings.time_account_source,
            "people": people,
            "warnings": warnings,
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PersonPatch {
    checked: bool,
}

/// Switches the check on or off for a person, also for oneself: the acts do not apply to everyone.
pub(super) async fn person(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, user: Uuid) -> ApiResult {
    let req: PersonPatch = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageMembers).await?;
    let before: bool = tx
        .query_opt(
            "SELECT labour_rules FROM membership
             WHERE organization_id = $1 AND user_id = $2 AND role <> 'kiosk' FOR UPDATE",
            &[&m.org, &user],
        )
        .await?
        .ok_or_else(ApiError::not_found)?
        .get(0);
    tx.execute(
        "UPDATE membership SET labour_rules = $3, updated_at = now() WHERE organization_id = $1 AND user_id = $2",
        &[&m.org, &user, &req.checked],
    )
    .await?;
    let (before, after) = (json!({ "labour_rules": before }), json!({ "labour_rules": req.checked }));
    audit_changes(tx, &m, s, "membership", user, &before, &after, json!({})).await?;
    Ok(json_resp(StatusCode::OK, &json!({ "user_id": user, "checked": req.checked })))
}
