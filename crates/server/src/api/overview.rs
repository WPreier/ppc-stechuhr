// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Who is present right now and the hours of a week (F-BE-05).
//!
//! Presence follows from the stamps, the running timer or both, as the tenant chooses. Hours are those of the
//! time account, with what is still running on top. Colleagues without `ViewTeam` only learn the state, never times.

use std::collections::HashMap;

use super::settings::Settings;
use super::*;
use crate::leave::WHOLE;
use crate::worktime::{self, Account, Day};

const PRESENCE_SQL: &str = concat!(
    "SELECT u.id, u.name, m.status = 'active' AND u.status = 'active', ",
    day_no!("(now() AT TIME ZONE u.time_zone)::date"),
    ", c.kind, ppc_time_rfc3339(c.server_time),
       ppc_time_rfc3339(r.start_at), r.description, r.name, r.color,
       ppc_time_rfc3339(CASE WHEN d.clock_out >= d.midnight THEN d.clock_out END),
       ppc_time_rfc3339(CASE WHEN l.end_at >= d.midnight THEN l.end_at END),
       CASE WHEN c.kind IN ('in', 'break_end')
            THEN floor(extract(epoch FROM now() - greatest(c.server_time, d.monday)))::bigint END,
       CASE WHEN r.start_at >= d.monday THEN floor(extract(epoch FROM now() - r.start_at))::bigint END
     FROM membership m
     JOIN app_user u ON u.id = m.user_id
     LEFT JOIN LATERAL (
         SELECT kind, server_time FROM clock_event
         WHERE organization_id = m.organization_id AND user_id = m.user_id
         ORDER BY server_time DESC, id DESC LIMIT 1) c ON true
     LEFT JOIN LATERAL (
         SELECT e.start_at, e.description, p.name, p.color FROM time_entry e
         LEFT JOIN project p ON p.organization_id = e.organization_id AND p.id = e.project_id
         WHERE e.organization_id = m.organization_id AND e.user_id = m.user_id
           AND e.end_at IS NULL AND e.voided_at IS NULL) r ON true
     LEFT JOIN LATERAL (
         SELECT max(end_at) AS end_at FROM time_entry
         WHERE organization_id = m.organization_id AND user_id = m.user_id AND voided_at IS NULL
           AND start_at >= now() - interval '2 days') l ON true
     CROSS JOIN LATERAL (
         SELECT CASE WHEN c.kind = 'out' THEN c.server_time END AS clock_out,
                date_trunc('day', now() AT TIME ZONE u.time_zone) AT TIME ZONE u.time_zone AS midnight,
                $2::text::date::timestamp AT TIME ZONE u.time_zone AS monday) d
     WHERE m.organization_id = $1 AND m.role <> 'kiosk'
     ORDER BY lower(u.name), u.id LIMIT $3"
);

/// What someone is doing right now according to the last stamp and the timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Now {
    /// Known from the stamps, otherwise from the timer.
    Working {
        stamped: bool,
    },
    Break,
    Out,
}

impl Now {
    /// A stamped break counts even if the timer goes on.
    fn new(source: &str, stamp: Option<&str>, timer: bool) -> Self {
        match stamp.filter(|_| source != "timer") {
            Some("in" | "break_end") => Self::Working { stamped: true },
            Some("break_start") => Self::Break,
            _ if timer && source != "clock" => Self::Working { stamped: false },
            _ => Self::Out,
        }
    }
}

struct Line {
    id: Uuid,
    name: String,
    active: bool,
    today: Day,
    now: Now,
    /// Since when the state lasts; for those who have left, when that was today.
    since: Option<String>,
    timer: Value,
    /// Seconds of the week that are still running, by stamps and by the timer.
    running: [Option<i64>; 2],
}

fn line(r: &tokio_postgres::Row, source: &str) -> Line {
    let stamp: Option<&str> = r.get(4);
    let start: Option<String> = r.get(6);
    let now = Now::new(source, stamp, start.is_some());
    // Timestamps have a fixed format in UTC, so that the later one is also the greater text.
    let (left, ended): (Option<String>, Option<String>) = (r.get(10), r.get(11));
    let since = match now {
        Now::Working { stamped: false } => start.clone(),
        Now::Working { .. } | Now::Break => r.get(5),
        Now::Out if source == "clock" => left,
        Now::Out if source == "timer" => ended,
        Now::Out => left.max(ended),
    };
    let timer = start.map(|start| {
        json!({ "start_at": start, "description": r.get::<_, String>(7),
                "project": r.get::<_, Option<String>>(8), "color": r.get::<_, Option<String>>(9) })
    });
    Line {
        id: r.get(0),
        name: r.get(1),
        active: r.get(2),
        today: r.get(3),
        now,
        since,
        timer: json!(timer),
        running: [r.get(12), r.get(13)],
    }
}

/// Target hours of the days from `from` to `to`; `None` if none are agreed for any of them.
fn target(a: &Account, from: Day, to: Day) -> Option<i64> {
    (from..=to).filter_map(|d| a.line(d).target).reduce(|x, y| x + y)
}

pub(super) async fn get(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ViewPresence).await?;
    let team = m.allows(Permission::ViewTeam);
    let settings = Settings::load(tx, m.org).await?;
    let sql = concat!("SELECT ", day_no!("(now() AT TIME ZONE time_zone)::date"), " FROM app_user WHERE id = $1");
    let today: Day = tx.query_one(sql, &[&s.user_id]).await?.get(0);
    let day = ctx.query("week").map_or(Ok(today), |d| parse_day(&d))?;
    let from = day - Day::try_from(worktime::weekday(day)).unwrap_or(0);
    let to = from + 6;
    if from < 0 {
        return Err(ApiError::unprocessable("invalid_range", "error.end_before_start"));
    }
    let days_off = holidays::load(tx, m.org).await?;
    let halves = holidays::halves(&days_off);
    let people = absences::load(tx, m.org, None).await?;
    let rows = tx.query(PRESENCE_SQL, &[&m.org, &worktime::iso(from), &LIST_LIMIT]).await?;

    let kinds = team || settings.absence_kinds_public;
    let clock = settings.time_account_source == "clock";
    let mut list = Vec::new();
    for l in rows.iter().map(|r| line(r, &settings.presence_source)) {
        let person = people.get(l.id);
        let absence = person.absent(l.today).next().map(
            |a| json!({ "kind": kinds.then_some(a.kind.as_str()), "half_day": a.half, "to": worktime::iso(a.to) }),
        );
        let state = match l.now {
            Now::Working { .. } => "working",
            Now::Break => "break",
            // Half a day off does not explain why someone is not there now.
            Now::Out if person.absent(l.today).any(|a| !a.half) => "away",
            Now::Out => "out",
        };
        let mut v = json!({ "user_id": l.id, "name": l.name, "state": l.active.then_some(state), "absence": absence });
        if team {
            v["since"] = json!(l.since);
            v["timer"] = l.timer.clone();
            v["day_off"] = json!(person.minutes(l.today) == 0 || halves.get(&l.today) == Some(&WHOLE));
        }
        list.push((l, v));
    }
    let mut accounts: HashMap<Uuid, Account> =
        if team { accounts::load(tx, m.org, &settings, people, &halves, None, to).await? } else { HashMap::new() };
    let list: Vec<Value> = list
        .into_iter()
        .filter_map(|(l, mut v)| {
            if !team {
                return l.active.then_some(v);
            }
            let a = accounts.remove(&l.id)?;
            let actual: i64 = a.actual.range(from..=to).map(|(_, seconds)| seconds).sum();
            let running = l.running[usize::from(!clock)].filter(|_| (from..=to).contains(&l.today)).unwrap_or(0);
            v["target_seconds"] = json!(target(&a, from, to));
            v["actual_seconds"] = json!(actual);
            v["running_seconds"] = json!(running);
            // Former members only as long as the week contains hours of theirs.
            (l.active || actual + running > 0).then_some(v)
        })
        .collect();
    let mut body = json!({
        "today": worktime::iso(today),
        "holiday": days_off.iter().find(|h| h.day == today).map(holidays::Holiday::json),
        "people": list,
    });
    if team {
        body["from"] = json!(worktime::iso(from));
        body["to"] = json!(worktime::iso(to));
        body["source"] = json!(settings.time_account_source);
    }
    Ok(json_resp(StatusCode::OK, &body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_by_source() {
        const STAMPED: Now = Now::Working { stamped: true };
        const TIMER: Now = Now::Working { stamped: false };
        let states = |source| {
            [
                (None, false),
                (None, true),
                (Some("in"), false),
                (Some("break_start"), true),
                (Some("break_end"), true),
                (Some("out"), false),
                (Some("out"), true),
            ]
            .map(|(stamp, timer)| Now::new(source, stamp, timer))
        };
        assert_eq!(states("both"), [Now::Out, TIMER, STAMPED, Now::Break, STAMPED, Now::Out, TIMER]);
        assert_eq!(states("clock"), [Now::Out, Now::Out, STAMPED, Now::Break, STAMPED, Now::Out, Now::Out]);
        assert_eq!(states("timer"), [Now::Out, TIMER, Now::Out, TIMER, TIMER, Now::Out, TIMER]);
    }
}
