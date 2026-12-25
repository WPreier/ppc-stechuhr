// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Months that people submit and managers approve (F-TM-03), and the lock that follows (F-TM-04).
//!
//! From submission on, or if the tenant wants so only from approval on, nothing that the working-time record
//! is made of may change: time entries, absences and stamps. Whoever changes them calls `check_entry` or
//! `check_days` first. Months are those of the person's time zone and can only be submitted once they are
//! over, so a new stamp never falls into a locked one.

use std::collections::{BTreeMap, HashMap};

use super::absences::decides;
use super::entries::check_reason;
use super::settings::Settings;
use super::*;
use crate::worktime::{Day, civil, day_of, iso};

/// Longest period in one answer, in months.
const MAX_MONTHS: usize = 12;

/// A month as the number of its first day.
type Month = Day;

fn month_of(day: Day) -> Month {
    let (year, month, _) = civil(day);
    day_of(year, month, 1)
}

fn next(month: Month) -> Month {
    let (year, m, _) = civil(month);
    day_of(year, m + 1, 1)
}

/// `YYYY-MM`
fn key(month: Month) -> String {
    let mut text = iso(month);
    text.truncate(7);
    text
}

fn parse_month(text: &str) -> Result<Month, ApiError> {
    parse_day(&format!("{text}-01"))
}

// ---------------------------------------------------------------- Lock

/// Waits until nobody submits or decides on a month of this person, or, for doing just that
/// (`exclusive`), until nobody changes anything in one.
async fn hold(tx: &Transaction<'_>, org: Uuid, user: Uuid, exclusive: bool) -> Result<(), ApiError> {
    let sql = if exclusive {
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))"
    } else {
        "SELECT pg_advisory_xact_lock_shared(hashtextextended($1, 0))"
    };
    tx.execute(sql, &[&format!("timesheet:{org}:{user}")]).await?;
    Ok(())
}

fn refuse(locked: Option<String>) -> Result<(), ApiError> {
    locked.map_or(Ok(()), |m| Err(ApiError::conflict("period_locked", "error.period_locked").arg("month", m)))
}

/// Refuses changes to a time entry that lies in a locked month, also if only a part of it does.
/// Times as RFC 3339; `end = None` stands for a running timer.
pub(super) async fn check_entry(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Uuid,
    start: &str,
    end: Option<&str>,
) -> Result<(), ApiError> {
    hold(tx, org, user, false).await?;
    let row = tx
        .query_one(
            "SELECT to_char(min(t.month), 'MM/YYYY') FROM timesheet t JOIN app_user u ON u.id = t.user_id
             JOIN organization o ON o.id = t.organization_id
             WHERE t.organization_id = $1 AND t.user_id = $2
               AND (t.status = 'approved' OR t.status = 'submitted' AND o.lock_on_submit)
               AND t.month::timestamp AT TIME ZONE u.time_zone < coalesce($4::text::timestamptz, 'infinity')
               AND (t.month + interval '1 month') AT TIME ZONE u.time_zone > $3::text::timestamptz",
            &[&org, &user, &start, &end],
        )
        .await?;
    refuse(row.get(0))
}

/// Refuses changes to the days from `from` to `to`, both included, if one of them is locked.
pub(super) async fn check_days(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Uuid,
    from: Day,
    to: Day,
) -> Result<(), ApiError> {
    hold(tx, org, user, false).await?;
    let row = tx
        .query_one(
            concat!(
                "SELECT to_char(min(month), 'MM/YYYY') FROM timesheet t JOIN organization o ON o.id = t.organization_id
                 WHERE organization_id = $1 AND user_id = $2
                   AND (t.status = 'approved' OR t.status = 'submitted' AND o.lock_on_submit) AND ",
                day_no!("month"),
                " <= $4 AND ",
                day_no!("(month + interval '1 month')::date"),
                " > $3"
            ),
            &[&org, &user, &from, &to],
        )
        .await?;
    refuse(row.get(0))
}

// ---------------------------------------------------------------- Reading

/// The last submission of a month.
struct Submission {
    id: Uuid,
    status: String,
    submitted_by: String,
    submitted_at: String,
    decided_by: Option<String>,
    decided_at: Option<String>,
    reason: Option<String>,
}

/// The last submission of every month, of the members or of one.
async fn submissions(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Option<Uuid>,
) -> Result<BTreeMap<(Uuid, Month), Submission>, ApiError> {
    let rows = tx
        .query(
            concat!(
                "SELECT DISTINCT ON (t.user_id, t.month) t.user_id, ",
                day_no!("t.month"),
                ", t.id, t.status, s.name, ppc_time_rfc3339(t.submitted_at), d.name, ppc_time_rfc3339(t.decided_at),
                 t.decision_reason
                 FROM timesheet t JOIN app_user s ON s.id = t.submitted_by LEFT JOIN app_user d ON d.id = t.decided_by
                 WHERE t.organization_id = $1 AND ($2::uuid IS NULL OR t.user_id = $2)
                 ORDER BY t.user_id, t.month, t.submitted_at DESC, t.id DESC"
            ),
            &[&org, &user],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let submission = Submission {
                id: r.get(2),
                status: r.get(3),
                submitted_by: r.get(4),
                submitted_at: r.get(5),
                decided_by: r.get(6),
                decided_at: r.get(7),
                reason: r.get(8),
            };
            ((r.get(0), r.get(1)), submission)
        })
        .collect())
}

/// Which months an answer contains.
enum Wanted {
    /// From the first to the last one, both included; those that have not begun are left out.
    Range(Month, Month),
    /// Everything that waits for approval.
    Submitted,
}

async fn read(tx: &Transaction<'_>, org: Uuid, user: Option<Uuid>, wanted: Wanted) -> Result<Vec<Value>, ApiError> {
    let mut submissions = submissions(tx, org, user).await?;
    let people = tx
        .query(
            concat!(
                "SELECT u.id, u.name, m.status, ",
                day_no!("(now() AT TIME ZONE u.time_zone)::date"),
                " FROM membership m JOIN app_user u ON u.id = m.user_id
                 WHERE m.organization_id = $1 AND ($2::uuid IS NULL OR u.id = $2) AND m.role <> 'kiosk'
                 ORDER BY lower(u.name), u.id LIMIT $3"
            ),
            &[&org, &user, &LIST_LIMIT],
        )
        .await?;
    let mut list: Vec<(&tokio_postgres::Row, Month)> = Vec::new();
    for p in &people {
        let id: Uuid = p.get(0);
        match wanted {
            Wanted::Range(from, to) => {
                let months = std::iter::successors(Some(from), |m| Some(next(*m)));
                list.extend(months.take_while(|m| *m <= to.min(p.get(3))).map(|m| (p, m)));
            }
            Wanted::Submitted => {
                let waiting = submissions.range((id, Month::MIN)..=(id, Month::MAX));
                list.extend(waiting.filter(|(_, s)| s.status == "submitted").map(|((_, m), _)| (p, *m)));
            }
        }
    }
    let Some(first) = list.iter().map(|(_, m)| *m).min() else { return Ok(Vec::new()) };
    let settings = Settings::load(tx, org).await?;
    let mut seconds: HashMap<(Uuid, Month), i64> = HashMap::new();
    for (id, work) in warnings::work(tx, org, &settings.time_account_source, user, first).await? {
        for w in work {
            *seconds.entry((id, month_of(w.day))).or_default() += w.to.map_or(0, |to| to - w.from);
        }
    }
    let absent = absences::load(tx, org, user).await?;
    Ok(list
        .into_iter()
        .map(|(p, month)| {
            let id: Uuid = p.get(0);
            let end = next(month);
            let worked = seconds.get(&(id, month)).copied();
            let away = absent.get(id).absences.iter().any(|a| a.from < end && a.to >= month);
            let s = submissions.remove(&(id, month));
            let status = s.as_ref().map(|s| s.status.as_str()).filter(|s| *s != "withdrawn").unwrap_or("open");
            json!({
                "id": s.as_ref().map(|s| s.id),
                "user_id": id,
                "name": p.get::<_, String>(1),
                "member_status": p.get::<_, String>(2),
                "month": key(month),
                "over": end <= p.get(3),
                "status": status,
                "locked": status == "approved" || (status == "submitted" && settings.lock_on_submit),
                "seconds": worked.unwrap_or(0),
                "empty": worked.is_none() && !away,
                "submitted_by": s.as_ref().map(|s| &s.submitted_by),
                "submitted_at": s.as_ref().map(|s| &s.submitted_at),
                "decided_by": s.as_ref().and_then(|s| s.decided_by.as_ref()),
                "decided_at": s.as_ref().and_then(|s| s.decided_at.as_ref()),
                "reason": s.as_ref().and_then(|s| s.reason.as_ref()),
            })
        })
        .collect())
}

async fn one(tx: &Transaction<'_>, org: Uuid, user: Uuid, month: Month) -> Result<Value, ApiError> {
    read(tx, org, Some(user), Wanted::Range(month, month)).await?.pop().ok_or_else(ApiError::not_found)
}

/// Who approved a month and on which day by the clock of the person, if the days are exactly one approved month.
pub(super) async fn approval(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Uuid,
    from: Day,
    to: Day,
) -> Result<Option<(String, String)>, ApiError> {
    if from != month_of(from) || to + 1 != next(from) {
        return Ok(None);
    }
    Ok(tx
        .query_opt(
            concat!(
                "SELECT d.name, (t.decided_at AT TIME ZONE u.time_zone)::date::text
                 FROM timesheet t JOIN app_user u ON u.id = t.user_id JOIN app_user d ON d.id = t.decided_by
                 WHERE t.organization_id = $1 AND t.user_id = $2 AND t.status = 'approved' AND ",
                day_no!("t.month"),
                " = $3"
            ),
            &[&org, &user, &from],
        )
        .await?
        .map(|r| (r.get(0), r.get(1))))
}

/// The months of a period or everything that waits for approval, for everyone if the role may see
/// other people's times.
pub(super) async fn list(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let user = match ctx.query("user_id") {
        Some(_) => Some(target_user(ctx, s, &m)?),
        None if m.allows(Permission::ViewTeam) => None,
        None => Some(s.user_id),
    };
    let wanted = match ctx.query("status").as_deref() {
        Some("submitted") => Wanted::Submitted,
        Some(_) => return Err(ApiError::bad_request("invalid_input", "error.invalid_input")),
        None => {
            let month = |name| parse_month(&ctx.query(name).unwrap_or_default());
            let (from, to) = (month("from")?, month("to")?);
            if from > to || from < 0 {
                return Err(ApiError::unprocessable("invalid_range", "error.end_before_start"));
            }
            if std::iter::successors(Some(from), |m| Some(next(*m))).nth(MAX_MONTHS).is_some_and(|m| m <= to) {
                return Err(ApiError::unprocessable("report_too_large", "error.report_too_large"));
            }
            Wanted::Range(from, to)
        }
    };
    Ok(json_resp(StatusCode::OK, &json!({ "timesheets": read(tx, m.org, user, wanted).await? })))
}

// ---------------------------------------------------------------- Submitting and deciding

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitReq {
    month: String,
    #[serde(default)]
    user_id: Option<Uuid>,
}

/// Submits a month. If whoever does it could also approve it, it is approved at once; that is the only
/// way for other people's months.
pub(super) async fn submit(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: SubmitReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let user = req.user_id.unwrap_or(s.user_id);
    let approved = decides(&m, s, user);
    if user != s.user_id && !approved {
        return Err(ApiError::forbidden());
    }
    let month = parse_month(&req.month)?;
    hold(tx, m.org, user, true).await?;
    let row = tx
        .query_opt(
            concat!(
                "SELECT ",
                day_no!("(now() AT TIME ZONE u.time_zone)::date"),
                ",
                 EXISTS (SELECT 1 FROM timesheet t WHERE t.organization_id = $1 AND t.user_id = $2
                         AND t.month = e.month AND t.status IN ('submitted', 'approved')),
                 EXISTS (SELECT 1 FROM time_entry t WHERE t.organization_id = $1 AND t.user_id = $2
                         AND t.end_at IS NULL AND t.voided_at IS NULL AND t.start_at < e.until),
                 -- Whoever is disabled cannot clock out any more.
                 m.status = 'active' AND coalesce(
                     (SELECT c.kind IN ('in', 'break_end') AND c.server_time < e.until FROM clock_event c
                      WHERE c.organization_id = $1 AND c.user_id = $2 ORDER BY c.server_time DESC, c.id DESC LIMIT 1),
                     false),
                 EXISTS (SELECT 1 FROM absence a WHERE a.organization_id = $1 AND a.user_id = $2
                         AND a.status = 'requested' AND a.from_day < e.next AND a.to_day >= e.month)
                 FROM membership m JOIN app_user u ON u.id = m.user_id
                 CROSS JOIN LATERAL (SELECT d.month, d.next, d.next::timestamp AT TIME ZONE u.time_zone AS until
                     FROM (SELECT date '2000-01-01' + $3::integer AS month,
                                  date '2000-01-01' + $4::integer AS next) d) e
                 WHERE m.organization_id = $1 AND m.user_id = $2 AND m.role <> 'kiosk'"
            ),
            &[&m.org, &user, &month, &next(month)],
        )
        .await?
        .ok_or_else(|| ApiError::unprocessable("invalid_reference", "error.invalid_reference"))?;
    if next(month) > row.get(0) {
        return Err(ApiError::unprocessable("month_not_over", "error.month_not_over"));
    }
    if row.get(1) {
        return Err(ApiError::conflict("timesheet_state", "error.timesheet_state"));
    }
    if row.get::<_, bool>(2) || row.get::<_, bool>(3) {
        return Err(ApiError::conflict("still_running", "error.still_running"));
    }
    if row.get(4) {
        return Err(ApiError::conflict("absence_undecided", "error.absence_undecided"));
    }
    let id = Uuid::now_v7();
    let (status, action) = if approved { ("approved", "timesheet.approve") } else { ("submitted", "timesheet.submit") };
    let decided_by = approved.then_some(s.user_id);
    tx.execute(
        "INSERT INTO timesheet (organization_id, id, user_id, month, status, submitted_by, decided_by, decided_at)
         VALUES ($1, $2, $3, $4::text::date, $5, $6, $7, CASE WHEN $7::uuid IS NOT NULL THEN now() END)",
        &[&m.org, &id, &user, &iso(month), &status, &s.user_id, &decided_by],
    )
    .await?;
    let after = one(tx, m.org, user, month).await?;
    let payload = json!({ "user_id": user, "month": key(month), "seconds": after["seconds"] });
    org_audit(tx, &m, s, action, "timesheet", id, payload).await?;
    Ok(json_resp(StatusCode::CREATED, &after))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    Approve,
    Reject,
    Withdraw,
    Reopen,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecisionReq {
    #[serde(default)]
    reason: Option<String>,
}

/// Approves or rejects what was submitted, withdraws one's own submission or opens an approved month again.
pub(super) async fn decide(
    ctx: &Ctx<'_>,
    tx: &Transaction<'_>,
    s: &Session,
    org: Uuid,
    id: Uuid,
    decision: Decision,
) -> ApiResult {
    let req: DecisionReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let user: Uuid = tx
        .query_opt("SELECT user_id FROM timesheet WHERE organization_id = $1 AND id = $2", &[&m.org, &id])
        .await?
        .ok_or_else(ApiError::not_found)?
        .get(0);
    let own = user == s.user_id;
    if !own && !m.allows(Permission::ViewTeam) {
        return Err(ApiError::not_found());
    }
    let allowed = if decision == Decision::Withdraw { own } else { decides(&m, s, user) };
    if !allowed {
        return Err(ApiError::forbidden());
    }
    let reason = check_reason(req.reason, matches!(decision, Decision::Reject | Decision::Reopen))?;
    let (from, to, action) = match decision {
        Decision::Approve => ("submitted", "approved", "timesheet.approve"),
        Decision::Reject => ("submitted", "rejected", "timesheet.reject"),
        Decision::Withdraw => ("submitted", "withdrawn", "timesheet.withdraw"),
        Decision::Reopen => ("approved", "reopened", "timesheet.reopen"),
    };
    hold(tx, m.org, user, true).await?;
    let month: Month = tx
        .query_opt(
            concat!(
                "UPDATE timesheet SET status = $4, decided_by = $5, decided_at = now(), decision_reason = $6
                 WHERE organization_id = $1 AND id = $2 AND status = $3 RETURNING ",
                day_no!("month")
            ),
            &[&m.org, &id, &from, &to, &s.user_id, &reason],
        )
        .await?
        .ok_or_else(|| ApiError::conflict("timesheet_state", "error.timesheet_state"))?
        .get(0);
    let after = one(tx, m.org, user, month).await?;
    let payload = json!({
        "user_id": user, "month": key(month), "from_status": from, "seconds": after["seconds"], "reason": reason,
    });
    org_audit(tx, &m, s, action, "timesheet", id, payload).await?;
    Ok(json_resp(StatusCode::OK, &after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months() {
        let month = |text| parse_month(text).unwrap();
        assert_eq!(key(next(month("2026-12"))), "2027-01");
        assert_eq!(key(next(month("2028-02"))), "2028-03");
        assert_eq!(next(month("2028-02")) - month("2028-02"), 29);
        assert_eq!(month_of(parse_day("2026-12-31").unwrap()), month("2026-12"));
        for bad in ["", "2026", "2026-13", "2026-1", "2026-01-01"] {
            assert!(parse_month(bad).is_err(), "{bad}");
        }
    }
}
