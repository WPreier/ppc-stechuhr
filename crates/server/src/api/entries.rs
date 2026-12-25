// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Timer and time entries: add later, change, void (ADR-0005).

use super::settings::Settings;
use super::*;

/// Maximum number of tags per time entry.
const MAX_TAGS: usize = 50;
const MAX_DESCRIPTION: usize = 2000;
/// Length of a reason (same as the check in the database).
const REASON_LEN: std::ops::RangeInclusive<usize> = 3..=500;

const ENTRY_COLUMNS: &str = "id, user_id, project_id, task_id, description, ppc_time_rfc3339(start_at),
     ppc_time_rfc3339(end_at), billable, source, ppc_time_rfc3339(voided_at), void_reason,
     ARRAY(SELECT x.tag_id FROM time_entry_tag x WHERE x.organization_id = time_entry.organization_id
           AND x.time_entry_id = time_entry.id ORDER BY x.tag_id)";

fn entry_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, Uuid>(0),
        "user_id": r.get::<_, Uuid>(1),
        "project_id": r.get::<_, Option<Uuid>>(2),
        "task_id": r.get::<_, Option<Uuid>>(3),
        "description": r.get::<_, String>(4),
        "start_at": r.get::<_, String>(5),
        "end_at": r.get::<_, Option<String>>(6),
        "billable": r.get::<_, bool>(7),
        "source": r.get::<_, String>(8),
        "voided_at": r.get::<_, Option<String>>(9),
        "void_reason": r.get::<_, Option<String>>(10),
        "tag_ids": r.get::<_, Vec<Uuid>>(11),
    })
}

async fn load_row(tx: &Transaction<'_>, org: Uuid, id: Uuid) -> Result<tokio_postgres::Row, ApiError> {
    Ok(tx
        .query_one(
            &format!("SELECT {ENTRY_COLUMNS} FROM time_entry WHERE organization_id = $1 AND id = $2"),
            &[&org, &id],
        )
        .await?)
}

async fn load(tx: &Transaction<'_>, org: Uuid, id: Uuid) -> Result<Value, ApiError> {
    Ok(entry_json(&load_row(tx, org, id).await?))
}

/// Serialises all changes to a person's entries so that parallel requests
/// do not create overlaps.
async fn lock_entries(tx: &Transaction<'_>, org: Uuid, user: Uuid) -> Result<(), ApiError> {
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&format!("entries:{org}:{user}")]).await?;
    Ok(())
}

/// Trims and checks the reason for a change. It is always recorded in the audit chain.
pub(super) fn check_reason(reason: Option<String>, required: bool) -> Result<Option<String>, ApiError> {
    let reason = reason.map(|r| r.trim().to_owned());
    let ok = match &reason {
        Some(r) => REASON_LEN.contains(&r.chars().count()),
        None => !required,
    };
    if !ok {
        return Err(ApiError::unprocessable("reason_required", "error.reason_required")
            .arg("min", REASON_LEN.start())
            .arg("max", REASON_LEN.end()));
    }
    Ok(reason)
}

fn check_description(d: &str) -> Result<(), ApiError> {
    if d.chars().count() > MAX_DESCRIPTION {
        return Err(ApiError::unprocessable("invalid_value", "error.description_too_long").arg("max", MAX_DESCRIPTION));
    }
    Ok(())
}

/// Checks that the project exists and is not archived; returns its `billable`.
async fn check_project(tx: &Transaction<'_>, org: Uuid, project: Uuid) -> Result<bool, ApiError> {
    let row = tx
        .query_opt(
            "SELECT billable, archived_at IS NOT NULL FROM project WHERE organization_id = $1 AND id = $2",
            &[&org, &project],
        )
        .await?
        .ok_or_else(|| ApiError::unprocessable("invalid_reference", "error.unknown_project"))?;
    if row.get::<_, bool>(1) {
        return Err(ApiError::unprocessable("archived", "error.project_archived"));
    }
    Ok(row.get(0))
}

async fn check_task(tx: &Transaction<'_>, org: Uuid, task: Uuid, project: Option<Uuid>) -> Result<(), ApiError> {
    tx.query_opt(
        "SELECT 1 FROM task WHERE organization_id = $1 AND id = $2 AND project_id IS NOT DISTINCT FROM $3
           AND archived_at IS NULL",
        &[&org, &task, &project],
    )
    .await?
    .map(|_| ())
    .ok_or_else(|| ApiError::unprocessable("invalid_reference", "error.task_not_in_project"))
}

/// Checks order, future, locked months and overlap with other entries of the same person.
/// `end = None` stands for a running timer. One minute of tolerance for differing clocks.
async fn check_times(
    tx: &Transaction<'_>,
    org: Uuid,
    user: Uuid,
    entry: Uuid,
    start: &str,
    end: Option<&str>,
) -> Result<(), ApiError> {
    if !is_rfc3339(start) || end.is_some_and(|e| !is_rfc3339(e)) {
        return Err(ApiError::bad_request("invalid_input", "error.invalid_time"));
    }
    timesheets::check_entry(tx, org, user, start, end).await?;
    let row = tx
        .query_one(
            "WITH v AS (SELECT $4::text::timestamptz AS s, $5::text::timestamptz AS e)
             SELECT coalesce(e <= s, false), greatest(s, e) > now() + interval '1 minute',
                    EXISTS (SELECT 1 FROM time_entry t
                            WHERE t.organization_id = $1 AND t.user_id = $2 AND t.id <> $3 AND t.voided_at IS NULL
                              AND t.start_at < coalesce(e, 'infinity') AND coalesce(t.end_at, 'infinity') > s)
             FROM v",
            &[&org, &user, &entry, &start, &end],
        )
        .await?;
    if row.get(0) {
        return Err(ApiError::unprocessable("invalid_range", "error.end_before_start"));
    }
    if row.get(1) {
        return Err(ApiError::unprocessable("in_future", "error.time_in_future"));
    }
    if row.get(2) {
        return Err(ApiError::conflict("time_entry_overlap", "error.entry_overlap"));
    }
    Ok(())
}

/// Sets the tags of an entry. Archived tags are only allowed if they were already set.
async fn set_tags(
    tx: &Transaction<'_>,
    org: Uuid,
    entry: Uuid,
    mut tags: Vec<Uuid>,
    before: &[Uuid],
) -> Result<(), ApiError> {
    tags.sort_unstable();
    tags.dedup();
    if tags.len() > MAX_TAGS {
        return Err(ApiError::unprocessable("invalid_value", "error.invalid_value"));
    }
    let known: i64 = tx
        .query_one(
            "SELECT count(*) FROM tag WHERE organization_id = $1 AND id = ANY($2)
               AND (archived_at IS NULL OR id = ANY($3))",
            &[&org, &tags, &before],
        )
        .await?
        .get(0);
    if usize::try_from(known).ok() != Some(tags.len()) {
        return Err(ApiError::unprocessable("invalid_reference", "error.invalid_reference"));
    }
    tx.execute(
        "DELETE FROM time_entry_tag WHERE organization_id = $1 AND time_entry_id = $2 AND tag_id <> ALL($3)",
        &[&org, &entry, &tags],
    )
    .await?;
    tx.execute(
        "INSERT INTO time_entry_tag (organization_id, time_entry_id, tag_id)
         SELECT $1, $2, unnest($3::uuid[]) ON CONFLICT DO NOTHING",
        &[&org, &entry, &tags],
    )
    .await?;
    Ok(())
}

/// Checks the mandatory fields of the tenant. They only apply once an entry has an end, so that a
/// timer can be started at once and completed later. A failure rolls the whole request back.
async fn check_required(tx: &Transaction<'_>, org: Uuid, entry: &tokio_postgres::Row) -> Result<(), ApiError> {
    if entry.get::<_, Option<String>>(6).is_none() {
        return Ok(());
    }
    let missing = |key| Err(ApiError::unprocessable("missing_field", key));
    let settings = Settings::load(tx, org).await?;
    let project: Option<Uuid> = entry.get(2);
    if settings.require_project && project.is_none() {
        return missing("error.project_required");
    }
    if settings.require_task && entry.get::<_, Option<Uuid>>(3).is_none() {
        let selectable = tx
            .query_opt(
                "SELECT 1 FROM task WHERE organization_id = $1 AND project_id = $2 AND archived_at IS NULL LIMIT 1",
                &[&org, &project],
            )
            .await?;
        if selectable.is_some() {
            return missing("error.task_required");
        }
    }
    if settings.require_description && entry.get::<_, String>(4).trim().is_empty() {
        return missing("error.description_required");
    }
    Ok(())
}

// ---------------------------------------------------------------- Timer

pub(super) async fn timer_current(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let row = tx
        .query_opt(
            &format!(
                "SELECT {ENTRY_COLUMNS} FROM time_entry
                 WHERE organization_id = $1 AND user_id = $2 AND end_at IS NULL AND voided_at IS NULL"
            ),
            &[&m.org, &s.user_id],
        )
        .await?;
    Ok(json_resp(StatusCode::OK, &json!({ "running": row.as_ref().map(entry_json) })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimerStartReq {
    #[serde(default)]
    project_id: Option<Uuid>,
    #[serde(default)]
    task_id: Option<Uuid>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    billable: Option<bool>,
    #[serde(default)]
    tag_ids: Vec<Uuid>,
}

impl TimerStartReq {
    /// Checks description and references; returns whether the entry is billable.
    async fn check(&self, tx: &Transaction<'_>, org: Uuid) -> Result<bool, ApiError> {
        check_description(&self.description)?;
        let project_billable = match self.project_id {
            Some(p) => check_project(tx, org, p).await?,
            None => false,
        };
        if let Some(t) = self.task_id {
            check_task(tx, org, t, self.project_id).await?;
        }
        Ok(self.billable.unwrap_or(project_billable))
    }
}

pub(super) async fn timer_start(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: TimerStartReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let billable = req.check(tx, m.org).await?;
    lock_entries(tx, m.org, s.user_id).await?;
    let running = tx
        .query_opt(
            "SELECT 1 FROM time_entry WHERE organization_id = $1 AND user_id = $2 AND end_at IS NULL AND voided_at IS NULL",
            &[&m.org, &s.user_id],
        )
        .await?;
    if running.is_some() {
        return Err(ApiError::conflict("timer_running", "error.timer_running"));
    }
    let id = Uuid::now_v7();
    // If the last entry ends slightly in the future due to the clock tolerance, the timer continues from there.
    tx.execute(
        "INSERT INTO time_entry (organization_id, id, user_id, project_id, task_id, description, start_at,
                                 time_zone, billable, source)
         VALUES ($1, $2, $3, $4, $5, $6,
                 greatest(now(), (SELECT max(end_at) FROM time_entry
                                  WHERE organization_id = $1 AND user_id = $3 AND voided_at IS NULL)),
                 (SELECT time_zone FROM app_user WHERE id = $3), $7, $8)",
        &[&m.org, &id, &s.user_id, &req.project_id, &req.task_id, &req.description, &billable, &s.source()],
    )
    .await?;
    set_tags(tx, m.org, id, req.tag_ids, &[]).await?;
    org_audit(
        tx,
        &m,
        s,
        "time_entry.start",
        "time_entry",
        id,
        json!({ "project_id": req.project_id.map(|p| p.to_string()) }),
    )
    .await?;
    Ok(json_resp(StatusCode::CREATED, &load(tx, m.org, id).await?))
}

pub(super) async fn timer_stop(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let row = tx
        .query_opt(
            &format!(
                "UPDATE time_entry SET end_at = greatest(now(), start_at + interval '1 microsecond'), updated_at = now()
                 WHERE organization_id = $1 AND user_id = $2 AND end_at IS NULL AND voided_at IS NULL
                 RETURNING {ENTRY_COLUMNS}"
            ),
            &[&m.org, &s.user_id],
        )
        .await?
        .ok_or_else(|| ApiError::conflict("no_timer", "error.no_timer"))?;
    check_required(tx, m.org, &row).await?;
    let id: Uuid = row.get(0);
    org_audit(tx, &m, s, "time_entry.stop", "time_entry", id, json!({})).await?;
    Ok(json_resp(StatusCode::OK, &entry_json(&row)))
}

// ---------------------------------------------------------------- Time entries

pub(super) async fn list(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let user = target_user(ctx, s, &m)?;
    let (from, to) = range(ctx)?;
    let voided = ctx.flag("include_voided")?;
    let rows = tx
        .query(
            &format!(
                "SELECT {ENTRY_COLUMNS} FROM time_entry
                 WHERE organization_id = $1 AND user_id = $2 AND (voided_at IS NULL OR $6)
                   AND start_at >= coalesce($3::text::timestamptz, now() - interval '7 days')
                   AND start_at < coalesce($4::text::timestamptz, now() + interval '1 minute')
                 ORDER BY start_at, id LIMIT $5"
            ),
            &[&m.org, &user, &from, &to, &LIST_LIMIT, &voided],
        )
        .await?;
    let entries: Vec<Value> = rows.iter().map(entry_json).collect();
    Ok(json_resp(StatusCode::OK, &json!({ "user_id": user, "entries": entries })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryReq {
    /// Whose time it is; the person asking if not named.
    #[serde(default)]
    user_id: Option<Uuid>,
    #[serde(default)]
    reason: Option<String>,
    start_at: String,
    end_at: String,
    #[serde(default)]
    project_id: Option<Uuid>,
    #[serde(default)]
    task_id: Option<Uuid>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    billable: Option<bool>,
    #[serde(default)]
    tag_ids: Vec<Uuid>,
}

/// Adds time later. For another member this needs `CorrectTeam` and a reason; disabled members are
/// allowed so that the last hours of someone who has left can still be entered.
pub(super) async fn create(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let EntryReq { user_id, reason, start_at, end_at, project_id, task_id, description, billable, tag_ids } =
        ctx.json()?;
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let owner = user_id.unwrap_or(s.user_id);
    let foreign = owner != s.user_id;
    if foreign && !m.role.allows(Permission::CorrectTeam) {
        return Err(ApiError::forbidden());
    }
    let reason = check_reason(reason, foreign)?;
    if foreign {
        tx.query_opt("SELECT 1 FROM membership WHERE organization_id = $1 AND user_id = $2", &[&m.org, &owner])
            .await?
            .ok_or_else(|| ApiError::unprocessable("invalid_reference", "error.invalid_reference"))?;
    }
    let req = TimerStartReq { project_id, task_id, description, billable, tag_ids };
    let billable = req.check(tx, m.org).await?;
    let id = Uuid::now_v7();
    lock_entries(tx, m.org, owner).await?;
    check_times(tx, m.org, owner, id, &start_at, Some(&end_at)).await?;
    tx.execute(
        "INSERT INTO time_entry (organization_id, id, user_id, project_id, task_id, description, start_at, end_at,
                                 time_zone, billable, source)
         VALUES ($1, $2, $3, $4, $5, $6, $7::text::timestamptz, $8::text::timestamptz,
                 (SELECT time_zone FROM app_user WHERE id = $3), $9, $10)",
        &[
            &m.org,
            &id,
            &owner,
            &req.project_id,
            &req.task_id,
            &req.description,
            &start_at,
            &end_at,
            &billable,
            &s.source(),
        ],
    )
    .await?;
    set_tags(tx, m.org, id, req.tag_ids, &[]).await?;
    let row = load_row(tx, m.org, id).await?;
    check_required(tx, m.org, &row).await?;
    let entry = entry_json(&row);
    org_audit(
        tx,
        &m,
        s,
        "time_entry.create",
        "time_entry",
        id,
        json!({
            "start_at": entry["start_at"], "end_at": entry["end_at"], "project_id": entry["project_id"],
            "user_id": owner, "reason": reason,
        }),
    )
    .await?;
    Ok(json_resp(StatusCode::CREATED, &entry))
}

/// An entry locked for changing, with its checked reason.
struct Editable {
    member: Member,
    owner: Uuid,
    row: tokio_postgres::Row,
    reason: Option<String>,
}

/// Loads an entry for changing; not possible in a locked month. Other people's entries need `CorrectTeam`; whoever may not even
/// read them gets 404. A reason is mandatory for other people's entries and for voiding.
async fn editable(
    tx: &Transaction<'_>,
    s: &Session,
    org: Uuid,
    id: Uuid,
    reason: Option<String>,
    reason_required: bool,
) -> Result<Editable, ApiError> {
    let member = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let owner: Uuid = tx
        .query_opt("SELECT user_id FROM time_entry WHERE organization_id = $1 AND id = $2", &[&org, &id])
        .await?
        .ok_or_else(ApiError::not_found)?
        .get(0);
    let foreign = owner != s.user_id;
    if foreign && !member.role.allows(Permission::ViewTeam) {
        return Err(ApiError::not_found());
    }
    if foreign && !member.role.allows(Permission::CorrectTeam) {
        return Err(ApiError::forbidden());
    }
    let reason = check_reason(reason, foreign || reason_required)?;
    lock_entries(tx, org, owner).await?;
    let row = tx
        .query_one(
            &format!("SELECT {ENTRY_COLUMNS} FROM time_entry WHERE organization_id = $1 AND id = $2 FOR UPDATE"),
            &[&org, &id],
        )
        .await?;
    if row.get::<_, Option<String>>(9).is_some() {
        return Err(ApiError::conflict("voided", "error.entry_voided"));
    }
    timesheets::check_entry(tx, org, owner, row.get(5), row.get(6)).await?;
    Ok(Editable { member, owner, row, reason })
}

/// Fields that are not named stay unchanged. `null` removes project or task.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryPatch {
    #[serde(default, deserialize_with = "present")]
    project_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "present")]
    task_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "present")]
    description: Option<String>,
    #[serde(default, deserialize_with = "present")]
    start_at: Option<String>,
    #[serde(default, deserialize_with = "present")]
    end_at: Option<String>,
    #[serde(default, deserialize_with = "present")]
    billable: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    tag_ids: Option<Vec<Uuid>>,
    #[serde(default)]
    reason: Option<String>,
}

pub(super) async fn update(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, id: Uuid) -> ApiResult {
    let req: EntryPatch = ctx.json()?;
    let e = editable(tx, s, org, id, req.reason, false).await?;
    let before = entry_json(&e.row);

    let old_project: Option<Uuid> = e.row.get(2);
    let old_task: Option<Uuid> = e.row.get(3);
    let project = req.project_id.unwrap_or(old_project);
    // Removing the project also removes its task unless a new one is named.
    let task = req.task_id.unwrap_or(if project == old_project { old_task } else { None });
    if project != old_project
        && let Some(p) = project
    {
        check_project(tx, org, p).await?;
    }
    if (project, task) != (old_project, old_task)
        && let Some(t) = task
    {
        check_task(tx, org, t, project).await?;
    }
    if let Some(d) = &req.description {
        check_description(d)?;
    }
    if req.start_at.is_some() || req.end_at.is_some() {
        let start = req.start_at.clone().unwrap_or_else(|| e.row.get(5));
        let end: Option<String> = req.end_at.clone().or_else(|| e.row.get(6));
        check_times(tx, org, e.owner, id, &start, end.as_deref()).await?;
    }
    tx.execute(
        "UPDATE time_entry SET project_id = $3, task_id = $4, description = coalesce($5, description),
                start_at = coalesce($6::text::timestamptz, start_at), end_at = coalesce($7::text::timestamptz, end_at),
                billable = coalesce($8, billable), updated_at = now()
         WHERE organization_id = $1 AND id = $2",
        &[&org, &id, &project, &task, &req.description, &req.start_at, &req.end_at, &req.billable],
    )
    .await?;
    if let Some(tags) = req.tag_ids {
        set_tags(tx, org, id, tags, &e.row.get::<_, Vec<Uuid>>(11)).await?;
    }
    let row = load_row(tx, org, id).await?;
    check_required(tx, org, &row).await?;
    let after = entry_json(&row);
    let extra = json!({ "user_id": e.owner, "reason": e.reason });
    audit_changes(tx, &e.member, s, "time_entry", id, &before, &after, extra).await?;
    Ok(json_resp(StatusCode::OK, &after))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VoidReq {
    #[serde(default)]
    reason: Option<String>,
}

/// Voids an entry. It stays stored and no longer counts (ADR-0005).
pub(super) async fn void(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, id: Uuid) -> ApiResult {
    let req: VoidReq = ctx.json()?;
    let e = editable(tx, s, org, id, req.reason, true).await?;
    tx.execute(
        "UPDATE time_entry SET voided_at = now(), void_reason = $3, updated_at = now()
         WHERE organization_id = $1 AND id = $2",
        &[&org, &id, &e.reason],
    )
    .await?;
    org_audit(tx, &e.member, s, "time_entry.void", "time_entry", id, json!({ "user_id": e.owner, "reason": e.reason }))
        .await?;
    Ok(json_resp(StatusCode::OK, &load(tx, org, id).await?))
}
