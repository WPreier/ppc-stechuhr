// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Time off: requests, sick leave and leave accounts (F-TM-05). The rules are in `leave`.
//!
//! Who decides on whose requests follows from `DecideTeam` and `DecideOwn`.

use std::collections::HashMap;

use super::entries::check_reason;
use super::settings::Settings;
use super::*;
use crate::leave::{Absence, Holidays, Kind, LeaveAccount, LeaveYear, Person};
use crate::worktime::{self, Day};

const MAX_NOTE: usize = 500;

/// Half days as days for clients.
fn days(halves: i32) -> f64 {
    f64::from(halves) / 2.0
}

/// Days from a client as half days; the database checks the range.
fn halves(days: f64) -> Result<i32, ApiError> {
    let halves = days * 2.0;
    if halves.fract() != 0.0 || halves.abs() > 2000.0 {
        return Err(ApiError::unprocessable("invalid_value", "error.invalid_value"));
    }
    #[allow(clippy::cast_possible_truncation)] // whole and small, see above
    Ok(halves as i32)
}

// ---------------------------------------------------------------- Loading

const ABSENCE_COLUMNS: &str =
    concat!("a.kind, ", day_no!("a.from_day"), ", ", day_no!("a.to_day"), ", a.half_day, a.status");

/// Reads `ABSENCE_COLUMNS` from column `at` on.
fn absence(r: &tokio_postgres::Row, at: usize) -> Result<Absence, ApiError> {
    let kind = Kind::parse(r.get(at)).ok_or_else(|| ApiError::unprocessable("invalid_value", "error.invalid_value"))?;
    let approved = r.get::<_, String>(at + 4) == "approved";
    Ok(Absence { kind, from: r.get(at + 1), to: r.get(at + 2), half: r.get(at + 3), approved })
}

/// What is known about the members. Those of whom nothing is known follow the rules of the tenant.
pub(super) struct People {
    pub known: HashMap<Uuid, Person>,
    others: Person,
}

impl People {
    pub(super) fn get(&self, id: Uuid) -> &Person {
        self.known.get(&id).unwrap_or(&self.others)
    }

    pub(super) fn take(&mut self, id: Uuid) -> Person {
        self.known.remove(&id).unwrap_or_else(|| self.others.clone())
    }

    fn entry(&mut self, id: Uuid) -> &mut Person {
        self.known.entry(id).or_insert_with(|| self.others.clone())
    }
}

/// Target hours and all requested or approved absences of the members or of one.
pub(super) async fn load(tx: &Transaction<'_>, org: Uuid, user: Option<Uuid>) -> Result<People, ApiError> {
    let settings = Settings::load(tx, org).await?;
    let others = Person {
        week: accounts::week(settings.work_week)?,
        sick_days: settings.leave_sick_days.into(),
        ..Person::default()
    };
    let mut out = People { known: HashMap::new(), others };
    for (id, schedule) in accounts::schedules(tx, org, user).await? {
        out.entry(id).schedules.push(schedule);
    }
    let rows = tx
        .query(
            &format!(
                "SELECT a.user_id, {ABSENCE_COLUMNS} FROM absence a
                 WHERE a.organization_id = $1 AND ($2::uuid IS NULL OR a.user_id = $2)
                   AND a.status IN ('requested', 'approved') ORDER BY a.from_day, a.id"
            ),
            &[&org, &user],
        )
        .await?;
    for r in &rows {
        out.entry(r.get(0)).absences.push(absence(r, 1)?);
    }
    Ok(out)
}

// ---------------------------------------------------------------- Absences

const LIST_SQL: &str = "a.id, a.user_id, u.name, a.from_day::text, a.to_day::text, a.note, c.name,
     ppc_time_rfc3339(a.created_at), d.name, ppc_time_rfc3339(a.decided_at), a.decision_reason
     FROM absence a JOIN app_user u ON u.id = a.user_id JOIN app_user c ON c.id = a.created_by
     LEFT JOIN app_user d ON d.id = a.decided_by
     WHERE a.organization_id = $1";

fn absence_json(r: &tokio_postgres::Row, people: &People, holidays: &Holidays) -> Result<Value, ApiError> {
    let a = absence(r, 0)?;
    let person = people.get(r.get(6));
    Ok(json!({
        "id": r.get::<_, Uuid>(5),
        "user_id": r.get::<_, Uuid>(6),
        "name": r.get::<_, String>(7),
        "kind": a.kind.as_str(),
        "status": r.get::<_, String>(4),
        "from": r.get::<_, String>(8),
        "to": r.get::<_, String>(9),
        "half_day": a.half,
        "days": days(person.length(holidays, &a, a.from, a.to)),
        "note": r.get::<_, Option<String>>(10),
        "created_by": r.get::<_, String>(11),
        "created_at": r.get::<_, String>(12),
        "decided_by": r.get::<_, Option<String>>(13),
        "decided_at": r.get::<_, Option<String>>(14),
        "decision_reason": r.get::<_, Option<String>>(15),
    }))
}

/// What colleagues learn about an approved absence: who is away and when, and the kind only if the tenant says so.
fn colleague_json(r: &tokio_postgres::Row, kinds: bool) -> Result<Value, ApiError> {
    let a = absence(r, 0)?;
    Ok(json!({
        "id": r.get::<_, Uuid>(5),
        "user_id": r.get::<_, Uuid>(6),
        "name": r.get::<_, String>(7),
        "kind": kinds.then_some(a.kind.as_str()),
        "status": r.get::<_, String>(4),
        "from": r.get::<_, String>(8),
        "to": r.get::<_, String>(9),
        "half_day": a.half,
    }))
}

/// Absences that touch a period, with those that were rejected or cancelled. Everyone sees who is away; without
/// `ViewTeam` other people's absences are limited to approved ones of active members, see `colleague_json`.
pub(super) async fn list(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let team = m.allows(Permission::ViewTeam);
    let user = reports::id(ctx, "user_id")?;
    let (from, to, status) = (ctx.query("from"), ctx.query("to"), ctx.query("status"));
    for d in [&from, &to].into_iter().flatten() {
        parse_day(d)?;
    }
    let rows = tx
        .query(
            &format!(
                "SELECT {ABSENCE_COLUMNS}, {LIST_SQL} AND ($2::uuid IS NULL OR a.user_id = $2)
                   AND ($3::text IS NULL OR a.to_day >= $3::text::date)
                   AND ($4::text IS NULL OR a.from_day <= $4::text::date)
                   AND ($5::text IS NULL OR a.status = $5)
                   AND ($7::uuid IS NULL OR a.user_id = $7 OR a.status = 'approved' AND EXISTS (
                       SELECT 1 FROM membership x WHERE x.organization_id = $1 AND x.user_id = a.user_id
                         AND x.status = 'active'))
                 ORDER BY a.from_day, a.id LIMIT $6"
            ),
            &[&m.org, &user, &from, &to, &status, &LIST_LIMIT, &(!team).then_some(s.user_id)],
        )
        .await?;
    let kinds = Settings::load(tx, m.org).await?.absence_kinds_public;
    let holidays = holidays::halves(&holidays::load(tx, m.org).await?);
    let people = load(tx, m.org, user).await?;
    let show = |r: &tokio_postgres::Row| {
        let full = team || r.get::<_, Uuid>(6) == s.user_id;
        if full { absence_json(r, &people, &holidays) } else { colleague_json(r, kinds) }
    };
    let list = rows.iter().map(show).collect::<Result<Vec<_>, _>>()?;
    Ok(json_resp(StatusCode::OK, &json!({ "absences": list })))
}

async fn one(tx: &Transaction<'_>, org: Uuid, user: Uuid, id: Uuid) -> Result<Value, ApiError> {
    let row = tx.query_one(&format!("SELECT {ABSENCE_COLUMNS}, {LIST_SQL} AND a.id = $2"), &[&org, &id]).await?;
    let holidays = holidays::halves(&holidays::load(tx, org).await?);
    absence_json(&row, &load(tx, org, Some(user)).await?, &holidays)
}

/// May this member decide on absences and submitted months of `user`?
pub(super) fn decides(m: &Member, s: &Session, user: Uuid) -> bool {
    m.allows(if user == s.user_id { Permission::DecideOwn } else { Permission::DecideTeam })
}

/// Changes to the absences of one person run one after the other.
async fn lock(tx: &Transaction<'_>, org: Uuid, user: Uuid) -> Result<(), ApiError> {
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&format!("absence:{org}:{user}")]).await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AbsenceReq {
    kind: String,
    from: String,
    to: String,
    #[serde(default)]
    half_day: bool,
    note: Option<String>,
    user_id: Option<Uuid>,
}

/// Whether an absence of this kind waits for approval.
fn needs_approval(settings: &Settings, kind: Kind) -> bool {
    if kind == Kind::Sick { settings.sick_approval } else { settings.absence_approval }
}

/// Requests time off. What needs no approval applies at once, by default only sick leave, as does everything
/// entered by someone who could approve it.
pub(super) async fn create(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: AbsenceReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let user = req.user_id.unwrap_or(s.user_id);
    let decides = decides(&m, s, user);
    if user != s.user_id {
        if !decides {
            return Err(ApiError::forbidden());
        }
        // Disabled members too, so that their last months can be completed.
        tx.query_opt(
            "SELECT 1 FROM membership WHERE organization_id = $1 AND user_id = $2 AND role <> 'kiosk'",
            &[&m.org, &user],
        )
        .await?
        .ok_or_else(|| ApiError::unprocessable("invalid_reference", "error.invalid_reference"))?;
    }
    let invalid = || ApiError::unprocessable("invalid_value", "error.invalid_value");
    let kind = Kind::parse(&req.kind).ok_or_else(invalid)?;
    let (from, to) = (parse_day(&req.from)?, parse_day(&req.to)?);
    if to < from {
        return Err(ApiError::unprocessable("invalid_range", "error.end_before_start"));
    }
    let note = req.note.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| kind == Kind::Sick || n.chars().count() > MAX_NOTE) {
        return Err(invalid());
    }
    let settings = Settings::load(tx, m.org).await?;
    if req.half_day && !settings.absence_half_days {
        return Err(invalid());
    }
    let approved = decides || !needs_approval(&settings, kind);
    let new = Absence { kind, from, to, half: req.half_day, approved };

    lock(tx, m.org, user).await?;
    timesheets::check_days(tx, m.org, user, from, to).await?;
    let existing = load(tx, m.org, Some(user)).await?.take(user).absences;
    let same_day = existing.iter().filter(|a| a.half && a.covers(from)).count();
    if !existing.iter().all(|a| new.fits(a)) || (new.half && same_day > 1) {
        return Err(ApiError::conflict("absence_overlap", "error.absence_overlap"));
    }
    let id = Uuid::now_v7();
    let status = if approved { "approved" } else { "requested" };
    let decided_by = decides.then_some(s.user_id);
    tx.execute(
        "INSERT INTO absence (organization_id, id, user_id, kind, status, from_day, to_day, half_day, note,
                              created_by, decided_by, decided_at)
         VALUES ($1, $2, $3, $4, $5, $6::text::date, $7::text::date, $8, $9, $10, $11,
                 CASE WHEN $11::uuid IS NOT NULL THEN now() END)",
        &[
            &m.org,
            &id,
            &user,
            &kind.as_str(),
            &status,
            &req.from,
            &req.to,
            &req.half_day,
            &note,
            &s.user_id,
            &decided_by,
        ],
    )
    .await?;
    if kind == Kind::Vacation && !settings.leave_overdraw {
        check_left(tx, m.org, user, &settings, from, to).await?;
    }
    let payload = json!({
        "user_id": user, "kind": kind.as_str(), "status": status, "from": req.from, "to": req.to,
        "half_day": req.half_day, "note": note,
    });
    org_audit(tx, &m, s, "absence.create", "absence", id, payload).await?;
    Ok(json_resp(StatusCode::CREATED, &one(tx, m.org, user, id).await?))
}

/// Refuses leave, already stored, that exceeds what is left in one of the leave years it touches. Open requests
/// count. Without an entitlement there is nothing to compare with.
async fn check_left(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Uuid,
    settings: &Settings,
    from: Day,
    to: Day,
) -> Result<(), ApiError> {
    let holidays = holidays::halves(&holidays::load(tx, org).await?);
    let people = load(tx, org, Some(user)).await?;
    let Some(account) = leave_accounts(tx, org, Some(user), settings).await?.remove(&user) else { return Ok(()) };
    let year = |day| account.year(people.get(user), &holidays, day);
    if [from, to].into_iter().filter_map(year).any(|y| y.from <= to && y.left() < y.requested) {
        return Err(ApiError::unprocessable("leave_exceeded", "error.leave_exceeded"));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    Approve,
    Reject,
    Cancel,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecisionReq {
    reason: Option<String>,
}

/// Approves or rejects a request, or cancels an absence. People withdraw their own requests
/// themselves, as well as absences other than sick leave that need no approval; everything else that is
/// approved is cancelled by whoever could approve it.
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
    let find = concat!(
        "SELECT user_id, status, ",
        day_no!("from_day"),
        ", ",
        day_no!("to_day"),
        ", kind FROM absence WHERE organization_id = $1 AND id = $2 FOR UPDATE"
    );
    let row = tx.query_opt(find, &[&m.org, &id]).await?.ok_or_else(ApiError::not_found)?;
    let (user, before): (Uuid, String) = (row.get(0), row.get(1));
    let own = user == s.user_id;
    if !own && !m.allows(Permission::ViewTeam) {
        return Err(ApiError::not_found());
    }
    let free = row.get::<_, String>(4) != "sick" && !Settings::load(tx, m.org).await?.absence_approval;
    let withdraw = own && decision == Decision::Cancel && (before == "requested" || (before == "approved" && free));
    if !withdraw && !decides(&m, s, user) {
        return Err(ApiError::forbidden());
    }
    let open = before == "requested" || (decision == Decision::Cancel && before == "approved");
    if !open {
        return Err(ApiError::conflict("absence_closed", "error.absence_closed"));
    }
    timesheets::check_days(tx, m.org, user, row.get(2), row.get(3)).await?;
    let reason = check_reason(req.reason, !own && decision != Decision::Approve)?;
    let (status, action) = match decision {
        Decision::Approve => ("approved", "absence.approve"),
        Decision::Reject => ("rejected", "absence.reject"),
        Decision::Cancel => ("cancelled", "absence.cancel"),
    };
    tx.execute(
        "UPDATE absence SET status = $3, decided_by = $4, decided_at = now(), decision_reason = $5
         WHERE organization_id = $1 AND id = $2",
        &[&m.org, &id, &status, &s.user_id, &reason],
    )
    .await?;
    let payload = json!({ "user_id": user, "from_status": before, "status": status, "reason": reason });
    org_audit(tx, &m, s, action, "absence", id, payload).await?;
    Ok(json_resp(StatusCode::OK, &one(tx, m.org, user, id).await?))
}

// ---------------------------------------------------------------- Leave accounts

fn year_json(y: &LeaveYear) -> Value {
    json!({
        "from": worktime::iso(y.from),
        "to": worktime::iso(y.to),
        "carried_days": days(y.carried),
        "lapsed_days": days(y.lapsed),
        "granted_days": days(y.granted),
        "booked_days": days(y.booked),
        "taken_days": days(y.taken),
        "planned_days": days(y.planned),
        "requested_days": days(y.requested),
        "left_days": days(y.left()),
    })
}

async fn leave_accounts(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Option<Uuid>,
    settings: &Settings,
) -> Result<HashMap<Uuid, LeaveAccount>, ApiError> {
    let mut out: HashMap<Uuid, LeaveAccount> = HashMap::new();
    let entitlements = tx
        .query(
            concat!(
                "SELECT user_id, ",
                day_no!("valid_from"),
                ", half_days FROM leave_entitlement
                 WHERE organization_id = $1 AND ($2::uuid IS NULL OR user_id = $2) AND removed_at IS NULL
                 ORDER BY valid_from"
            ),
            &[&org, &user],
        )
        .await?;
    for r in &entitlements {
        out.entry(r.get(0)).or_default().entitlements.push((r.get(1), r.get(2)));
    }
    let bookings = tx
        .query(
            concat!(
                "SELECT user_id, ",
                day_no!("day"),
                ", half_days FROM leave_booking WHERE organization_id = $1 AND ($2::uuid IS NULL OR user_id = $2)"
            ),
            &[&org, &user],
        )
        .await?;
    for r in &bookings {
        out.entry(r.get(0)).or_default().bookings.push((r.get(1), r.get(2)));
    }
    for account in out.values_mut() {
        account.carry_years = settings.leave_carry_years;
    }
    Ok(out)
}

/// Current leave year of the members or of one: `(id, name, status, today, year)`.
async fn years(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Option<Uuid>,
) -> Result<Vec<(Uuid, String, String, Day, Option<LeaveYear>)>, ApiError> {
    let holidays = holidays::halves(&holidays::load(tx, org).await?);
    let people = load(tx, org, user).await?;
    let accounts = leave_accounts(tx, org, user, &Settings::load(tx, org).await?).await?;
    let rows = tx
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
    Ok(rows
        .iter()
        .map(|r| {
            let (id, today) = (r.get(0), r.get(3));
            let year = accounts.get(&id).and_then(|a| a.year(people.get(id), &holidays, today));
            (id, r.get(1), r.get(2), today, year)
        })
        .collect())
}

/// What is left of the leave of everyone.
pub(super) async fn leave_list(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ViewTeam).await?;
    let list: Vec<Value> = years(tx, m.org, None)
        .await?
        .iter()
        .map(|(id, name, status, _, year)| {
            json!({ "user_id": id, "name": name, "status": status, "year": year.as_ref().map(year_json) })
        })
        .collect();
    Ok(json_resp(StatusCode::OK, &json!({ "accounts": list })))
}

const BOOKING_SQL: &str = "SELECT b.id, b.day::text, b.half_days, b.reason, u.name, ppc_time_rfc3339(b.created_at)
     FROM leave_booking b JOIN app_user u ON u.id = b.created_by
     WHERE b.organization_id = $1 AND b.user_id = $2";

fn booking_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, Uuid>(0),
        "day": r.get::<_, String>(1),
        "days": days(r.get(2)),
        "reason": r.get::<_, String>(3),
        "created_by": r.get::<_, String>(4),
        "created_at": r.get::<_, String>(5),
    })
}

fn entitlement_json(r: &tokio_postgres::Row) -> Value {
    json!({ "id": r.get::<_, Uuid>(0), "valid_from": r.get::<_, String>(1), "days": days(r.get(2)) })
}

/// The leave of one person with entitlements and bookings.
pub(super) async fn leave_get(tx: &Transaction<'_>, s: &Session, org: Uuid, user: Uuid) -> ApiResult {
    let perm = if user == s.user_id { Permission::TrackOwn } else { Permission::ViewTeam };
    let m = enter_org(tx, s, org, perm).await?;
    let (_, name, _, today, year) = years(tx, m.org, Some(user)).await?.pop().ok_or_else(ApiError::not_found)?;
    let entitlements = tx
        .query(
            "SELECT id, valid_from::text, half_days FROM leave_entitlement
             WHERE organization_id = $1 AND user_id = $2 AND removed_at IS NULL ORDER BY valid_from DESC",
            &[&m.org, &user],
        )
        .await?;
    let bookings = tx
        .query(&format!("{BOOKING_SQL} ORDER BY b.day DESC, b.id DESC LIMIT $3"), &[&m.org, &user, &LIST_LIMIT])
        .await?;
    Ok(json_resp(
        StatusCode::OK,
        &json!({
            "user_id": user,
            "name": name,
            "today": worktime::iso(today),
            "year": year.as_ref().map(year_json),
            "entitlements": entitlements.iter().map(entitlement_json).collect::<Vec<_>>(),
            "bookings": bookings.iter().map(booking_json).collect::<Vec<_>>(),
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntitlementReq {
    valid_from: String,
    days: f64,
}

/// Leave per year from a day on; replaces an entitlement that starts on the same day.
pub(super) async fn entitlement_create(
    ctx: &Ctx<'_>,
    tx: &Transaction<'_>,
    s: &Session,
    org: Uuid,
    user: Uuid,
) -> ApiResult {
    let req: EntitlementReq = ctx.json()?;
    let m = accounts::enter_account(tx, s, org, user).await?;
    parse_day(&req.valid_from)?;
    let new = halves(req.days)?;
    let replaced: Option<i32> = tx
        .query_opt(
            "UPDATE leave_entitlement SET removed_at = now()
             WHERE organization_id = $1 AND user_id = $2 AND valid_from = $3::text::date AND removed_at IS NULL
             RETURNING half_days",
            &[&m.org, &user, &req.valid_from],
        )
        .await?
        .map(|r| r.get(0));
    let id = Uuid::now_v7();
    let row = tx
        .query_one(
            "INSERT INTO leave_entitlement (organization_id, id, user_id, valid_from, half_days)
             VALUES ($1, $2, $3, $4::text::date, $5) RETURNING id, valid_from::text, half_days",
            &[&m.org, &id, &user, &req.valid_from, &new],
        )
        .await?;
    let payload = json!({
        "user_id": user, "valid_from": req.valid_from, "days": req.days, "replaced_days": replaced.map(days),
    });
    org_audit(tx, &m, s, "leave_entitlement.create", "leave_entitlement", id, payload).await?;
    Ok(json_resp(StatusCode::CREATED, &entitlement_json(&row)))
}

/// Takes an entitlement back; the one before it applies again.
pub(super) async fn entitlement_remove(
    tx: &Transaction<'_>,
    s: &Session,
    org: Uuid,
    user: Uuid,
    id: Uuid,
) -> ApiResult {
    let m = accounts::enter_account(tx, s, org, user).await?;
    let row = tx
        .query_opt(
            "UPDATE leave_entitlement SET removed_at = now()
             WHERE organization_id = $1 AND user_id = $2 AND id = $3 AND removed_at IS NULL
             RETURNING id, valid_from::text, half_days",
            &[&m.org, &user, &id],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut payload = entitlement_json(&row);
    payload["user_id"] = json!(user);
    org_audit(tx, &m, s, "leave_entitlement.remove", "leave_entitlement", id, payload).await?;
    Ok(no_content())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BookingReq {
    day: String,
    /// Positive adds leave, negative takes it away.
    days: f64,
    reason: Option<String>,
}

/// Books days of leave by hand, e.g. those brought along from another system or paid out.
pub(super) async fn book(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, user: Uuid) -> ApiResult {
    let req: BookingReq = ctx.json()?;
    let m = accounts::enter_account(tx, s, org, user).await?;
    parse_day(&req.day)?;
    accounts::check_past(tx, user, &req.day).await?;
    let amount = halves(req.days)?;
    let reason = check_reason(req.reason, true)?;
    let id = Uuid::now_v7();
    tx.execute(
        "INSERT INTO leave_booking (organization_id, id, user_id, day, half_days, reason, created_by)
         VALUES ($1, $2, $3, $4::text::date, $5, $6, $7)",
        &[&m.org, &id, &user, &req.day, &amount, &reason, &s.user_id],
    )
    .await?;
    let payload = json!({ "user_id": user, "day": req.day, "days": req.days, "reason": reason });
    org_audit(tx, &m, s, "leave_account.book", "leave_booking", id, payload).await?;
    let row = tx.query_one(&format!("{BOOKING_SQL} AND b.id = $3"), &[&m.org, &user, &id]).await?;
    Ok(json_resp(StatusCode::CREATED, &booking_json(&row)))
}
