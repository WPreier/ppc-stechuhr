// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Target hours, overtime and time account (F-TM-07). The rules are in `worktime`.
//!
//! Days follow the time zone of the person the account belongs to, so that everyone sees
//! the same balance.

use std::collections::HashMap;

use super::entries::check_reason;
use super::*;
use crate::leave::{Holidays, Person};
use crate::worktime::{self, Account, Day, Schedule};

/// Longest period in one answer, in days.
const MAX_DAYS: Day = 366;

/// Seconds per person and day from the time entries. As in the reports an entry belongs to the
/// day on which it starts; running timers do not count.
const ENTRIES_SQL: &str = concat!(
    "SELECT e.user_id, ",
    day_no!("(e.start_at AT TIME ZONE u.time_zone)::date"),
    " AS day, sum(floor(extract(epoch FROM e.end_at - e.start_at)))::bigint
     FROM time_entry e JOIN app_user u ON u.id = e.user_id
     WHERE e.organization_id = $1 AND ($2::uuid IS NULL OR e.user_id = $2)
       AND e.voided_at IS NULL AND e.end_at IS NOT NULL
     GROUP BY 1, 2"
);

/// Seconds per person and day from the stamps: from `in` or the end of a break to the next stamp,
/// split at midnight. Work that is still going on does not count.
const CLOCK_SQL: &str = concat!(
    "SELECT s.user_id, ",
    day_no!("d.day"),
    ", floor(sum(extract(epoch FROM least(s.until, (d.day + 1)::timestamp AT TIME ZONE s.zone)
                                  - greatest(s.since, d.day::timestamp AT TIME ZONE s.zone))))::bigint
     FROM (SELECT c.user_id, c.kind, u.time_zone AS zone, c.server_time AS since,
                  lead(c.server_time) OVER (PARTITION BY c.user_id ORDER BY c.server_time, c.id) AS until
           FROM clock_event c JOIN app_user u ON u.id = c.user_id
           WHERE c.organization_id = $1 AND ($2::uuid IS NULL OR c.user_id = $2)) s
     CROSS JOIN LATERAL (
         SELECT (s.since AT TIME ZONE s.zone)::date + i AS day
         FROM generate_series(0, (s.until AT TIME ZONE s.zone)::date - (s.since AT TIME ZONE s.zone)::date) i) d
     WHERE s.kind IN ('in', 'break_end') AND s.until IS NOT NULL
     GROUP BY 1, 2"
);

/// Target hours of all members or of one, in ascending order of the day from which they apply.
pub(super) async fn schedules(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Option<Uuid>,
) -> Result<Vec<(Uuid, Schedule)>, ApiError> {
    let rows = tx
        .query(
            concat!(
                "SELECT user_id, ",
                day_no!("valid_from"),
                ", minutes FROM work_schedule
                 WHERE organization_id = $1 AND ($2::uuid IS NULL OR user_id = $2) AND removed_at IS NULL
                 ORDER BY valid_from"
            ),
            &[&org, &user],
        )
        .await?;
    rows.iter().map(|r| Ok((r.get(0), Schedule { from: r.get(1), minutes: week(r.get(2))? }))).collect()
}

/// Loads the accounts of all members or of one. Days off are known up to today or `until`.
async fn load(
    tx: &Transaction<'_>,
    org: Uuid,
    source: &str,
    people: HashMap<Uuid, Person>,
    holidays: &Holidays,
    user: Option<Uuid>,
    until: Day,
) -> Result<HashMap<Uuid, Account>, ApiError> {
    let mut out: HashMap<Uuid, Account> = HashMap::new();
    let members = tx
        .query(
            concat!(
                "SELECT m.user_id, ",
                day_no!("(now() AT TIME ZONE u.time_zone)::date"),
                " FROM membership m JOIN app_user u ON u.id = m.user_id
                 WHERE m.organization_id = $1 AND ($2::uuid IS NULL OR m.user_id = $2)"
            ),
            &[&org, &user],
        )
        .await?;
    for r in &members {
        out.insert(r.get(0), Account { today: r.get(1), ..Account::default() });
    }
    for (id, person) in people {
        if let (Some(a), Some(first)) = (out.get_mut(&id), person.schedules.first()) {
            let days = first.from..=until.max(a.today);
            a.off = days.map(|d| (d, person.off(holidays, d))).filter(|(_, off)| *off > 0).collect();
            a.schedules = person.schedules;
        }
    }
    let actual = tx.query(if source == "clock" { CLOCK_SQL } else { ENTRIES_SQL }, &[&org, &user]).await?;
    for r in &actual {
        if let Some(a) = out.get_mut(&r.get(0)) {
            a.actual.insert(r.get(1), r.get(2));
        }
    }
    let booked = tx
        .query(
            concat!(
                "SELECT user_id, ",
                day_no!("day"),
                ", sum(minutes)::bigint * 60 FROM time_account_booking
                 WHERE organization_id = $1 AND ($2::uuid IS NULL OR user_id = $2) GROUP BY user_id, day"
            ),
            &[&org, &user],
        )
        .await?;
    for r in &booked {
        if let Some(a) = out.get_mut(&r.get(0)) {
            a.booked.insert(r.get(1), r.get(2));
        }
    }
    Ok(out)
}

fn week(minutes: Vec<i16>) -> Result<[i16; 7], ApiError> {
    minutes.try_into().map_err(|_| ApiError::unprocessable("invalid_value", "error.invalid_value"))
}

fn week_minutes(s: &Schedule) -> i64 {
    s.minutes.iter().map(|m| i64::from(*m)).sum()
}

async fn source(tx: &Transaction<'_>, org: Uuid) -> Result<String, ApiError> {
    Ok(tx.query_one("SELECT time_account_source FROM organization WHERE id = $1", &[&org]).await?.get(0))
}

/// Balances of everyone who records time.
pub(super) async fn list(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ViewTeam).await?;
    let source = source(tx, m.org).await?;
    let holidays = holidays::halves(&holidays::load(tx, m.org).await?);
    let people = absences::load(tx, m.org, None).await?;
    let accounts = load(tx, m.org, &source, people, &holidays, None, 0).await?;
    let rows = tx
        .query(
            "SELECT u.id, u.name, m.status FROM membership m JOIN app_user u ON u.id = m.user_id
             WHERE m.organization_id = $1 AND m.role <> 'kiosk' ORDER BY lower(u.name), u.id LIMIT $2",
            &[&m.org, &LIST_LIMIT],
        )
        .await?;
    let list: Vec<Value> = rows
        .iter()
        .filter_map(|r| {
            let id: Uuid = r.get(0);
            let a = accounts.get(&id)?;
            Some(json!({
                "user_id": id,
                "name": r.get::<_, String>(1),
                "status": r.get::<_, String>(2),
                "start": a.schedules.first().map(|s| worktime::iso(s.from)),
                "week_target_minutes": a.schedule(a.today).map(week_minutes),
                "balance_seconds": a.balance(a.today),
            }))
        })
        .collect();
    Ok(json_resp(StatusCode::OK, &json!({ "source": source, "accounts": list })))
}

/// Day by day for a period, with schedules and bookings.
pub(super) async fn get(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, user: Uuid) -> ApiResult {
    let perm = if user == s.user_id { Permission::TrackOwn } else { Permission::ViewTeam };
    let m = enter_org(tx, s, org, perm).await?;
    let (from_text, to_text) = (ctx.query("from").unwrap_or_default(), ctx.query("to").unwrap_or_default());
    let (from, to) = (parse_day(&from_text)?, parse_day(&to_text)?);
    if from > to || from < 0 {
        return Err(ApiError::unprocessable("invalid_range", "error.end_before_start"));
    }
    if to - from >= MAX_DAYS {
        return Err(ApiError::unprocessable("report_too_large", "error.report_too_large"));
    }
    let source = source(tx, m.org).await?;
    let holidays = holidays::load(tx, m.org).await?;
    let off = holidays::halves(&holidays);
    let people = absences::load(tx, m.org, Some(user)).await?;
    let person = people.get(&user).cloned().unwrap_or_default();
    let account =
        load(tx, m.org, &source, people, &off, Some(user), to).await?.remove(&user).ok_or_else(ApiError::not_found)?;
    let who = tx.query_one("SELECT name, time_zone FROM app_user WHERE id = $1", &[&user]).await?;

    let schedules: Vec<Value> = tx
        .query(
            "SELECT id, valid_from::text, minutes FROM work_schedule
             WHERE organization_id = $1 AND user_id = $2 AND removed_at IS NULL ORDER BY valid_from DESC",
            &[&m.org, &user],
        )
        .await?
        .iter()
        .map(schedule_json)
        .collect();
    let bookings: Vec<Value> = tx
        .query(
            &format!("{BOOKING_SQL} AND b.day BETWEEN $3::text::date AND $4::text::date ORDER BY b.day, b.id LIMIT $5"),
            &[&m.org, &user, &from_text, &to_text, &LIST_LIMIT],
        )
        .await?
        .iter()
        .map(booking_json)
        .collect();
    let days: Vec<Value> = (from..=to)
        .map(|d| {
            let line = account.line(d);
            let absences: Vec<Value> =
                person.absent(d).map(|a| json!({ "kind": a.kind.as_str(), "half_day": a.half })).collect();
            json!({
                "day": worktime::iso(d), "agreed_seconds": line.agreed, "target_seconds": line.target,
                "actual_seconds": line.actual, "counted": line.counted,
                "holiday": holidays.iter().find(|h| h.day == d).map(holidays::Holiday::json), "absences": absences,
            })
        })
        .collect();
    let total = account.totals(from, to);
    Ok(json_resp(
        StatusCode::OK,
        &json!({
            "user_id": user,
            "name": who.get::<_, String>(0),
            "time_zone": who.get::<_, String>(1),
            "source": source,
            "today": worktime::iso(account.today),
            "balance_seconds": account.balance(account.today),
            "from": from_text,
            "to": to_text,
            "opening_seconds": account.balance(from - 1),
            "target_seconds": total.target,
            "actual_seconds": total.actual,
            "booked_seconds": total.booked,
            "closing_seconds": account.balance(to),
            "days": days,
            "schedules": schedules,
            "bookings": bookings,
        }),
    ))
}

fn schedule_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, Uuid>(0),
        "valid_from": r.get::<_, String>(1),
        "minutes": r.get::<_, Vec<i16>>(2),
    })
}

const BOOKING_SQL: &str = "SELECT b.id, b.day::text, b.minutes, b.reason, u.name, ppc_time_rfc3339(b.created_at)
     FROM time_account_booking b JOIN app_user u ON u.id = b.created_by
     WHERE b.organization_id = $1 AND b.user_id = $2";

fn booking_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, Uuid>(0),
        "day": r.get::<_, String>(1),
        "minutes": r.get::<_, i32>(2),
        "reason": r.get::<_, String>(3),
        "created_by": r.get::<_, String>(4),
        "created_at": r.get::<_, String>(5),
    })
}

/// Permission to change accounts, for an existing member. Changes to one account run one after the other.
pub(super) async fn enter_account(
    tx: &Transaction<'_>,
    s: &Session,
    org: Uuid,
    user: Uuid,
) -> Result<Member, ApiError> {
    let m = enter_org(tx, s, org, Permission::ManageMembers).await?;
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&format!("account:{org}:{user}")]).await?;
    tx.query_opt("SELECT 1 FROM membership WHERE organization_id = $1 AND user_id = $2", &[&m.org, &user])
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(m)
}

/// Bookings must not be dated in the future.
pub(super) async fn check_past(tx: &Transaction<'_>, user: Uuid, day: &str) -> Result<(), ApiError> {
    let future: bool = tx
        .query_one(
            "SELECT $2::text::date > (now() AT TIME ZONE time_zone)::date FROM app_user WHERE id = $1",
            &[&user, &day],
        )
        .await?
        .get(0);
    if future { Err(ApiError::unprocessable("in_future", "error.time_in_future")) } else { Ok(()) }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleReq {
    valid_from: String,
    /// Monday to Sunday.
    minutes: Vec<i16>,
}

/// Agrees hours from a day on; replaces a schedule that starts on the same day.
pub(super) async fn schedule_create(
    ctx: &Ctx<'_>,
    tx: &Transaction<'_>,
    s: &Session,
    org: Uuid,
    user: Uuid,
) -> ApiResult {
    let req: ScheduleReq = ctx.json()?;
    let m = enter_account(tx, s, org, user).await?;
    parse_day(&req.valid_from)?;
    let minutes = week(req.minutes)?;
    let replaced: Option<Vec<i16>> = tx
        .query_opt(
            "UPDATE work_schedule SET removed_at = now()
             WHERE organization_id = $1 AND user_id = $2 AND valid_from = $3::text::date AND removed_at IS NULL
             RETURNING minutes",
            &[&m.org, &user, &req.valid_from],
        )
        .await?
        .map(|r| r.get(0));
    let id = Uuid::now_v7();
    let row = tx
        .query_one(
            "INSERT INTO work_schedule (organization_id, id, user_id, valid_from, minutes)
             VALUES ($1, $2, $3, $4::text::date, $5) RETURNING id, valid_from::text, minutes",
            &[&m.org, &id, &user, &req.valid_from, &minutes.to_vec()],
        )
        .await?;
    let payload =
        json!({ "user_id": user, "valid_from": req.valid_from, "minutes": minutes, "replaced_minutes": replaced });
    org_audit(tx, &m, s, "work_schedule.create", "work_schedule", id, payload).await?;
    Ok(json_resp(StatusCode::CREATED, &schedule_json(&row)))
}

/// Takes a schedule back; the one before it applies again.
pub(super) async fn schedule_remove(tx: &Transaction<'_>, s: &Session, org: Uuid, user: Uuid, id: Uuid) -> ApiResult {
    let m = enter_account(tx, s, org, user).await?;
    let row = tx
        .query_opt(
            "UPDATE work_schedule SET removed_at = now()
             WHERE organization_id = $1 AND user_id = $2 AND id = $3 AND removed_at IS NULL
             RETURNING id, valid_from::text, minutes",
            &[&m.org, &user, &id],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut payload = schedule_json(&row);
    payload["user_id"] = json!(user);
    org_audit(tx, &m, s, "work_schedule.remove", "work_schedule", id, payload).await?;
    Ok(no_content())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BookingReq {
    day: String,
    /// Positive adds to the account, negative takes away.
    minutes: i32,
    reason: Option<String>,
}

/// Books hours by hand, e.g. the opening balance or overtime paid out.
pub(super) async fn book(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, user: Uuid) -> ApiResult {
    let req: BookingReq = ctx.json()?;
    let m = enter_account(tx, s, org, user).await?;
    parse_day(&req.day)?;
    let reason = check_reason(req.reason, true)?;
    check_past(tx, user, &req.day).await?;
    let id = Uuid::now_v7();
    tx.execute(
        "INSERT INTO time_account_booking (organization_id, id, user_id, day, minutes, reason, created_by)
         VALUES ($1, $2, $3, $4::text::date, $5, $6, $7)",
        &[&m.org, &id, &user, &req.day, &req.minutes, &reason, &s.user_id],
    )
    .await?;
    let payload = json!({ "user_id": user, "day": req.day, "minutes": req.minutes, "reason": reason });
    org_audit(tx, &m, s, "time_account.book", "time_account_booking", id, payload).await?;
    let row = tx.query_one(&format!("{BOOKING_SQL} AND b.id = $3"), &[&m.org, &user, &id]).await?;
    Ok(json_resp(StatusCode::CREATED, &booking_json(&row)))
}
