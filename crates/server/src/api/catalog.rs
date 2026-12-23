// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Stammdaten: Kunden, Projekte, Tätigkeiten und Tags.
//!
//! Gelöscht wird nichts: `archived` blendet aus und sperrt für neue Verweise.

use super::*;

const MAX_NAME: usize = 200;
const MAX_TAG_NAME: usize = 100;

fn check_name(name: &str, max: usize) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > max {
        return Err(ApiError::unprocessable("invalid_value", "error.invalid_name").arg("max", max));
    }
    Ok(name.to_owned())
}

fn check_color(color: &str) -> Result<String, ApiError> {
    let hex = color.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    hex.map(|_| color.to_lowercase()).ok_or_else(|| ApiError::unprocessable("invalid_value", "error.invalid_color"))
}

/// Verweist auf einen vorhandenen, nicht archivierten Kunden.
async fn check_client(tx: &Transaction<'_>, org: Uuid, client: Uuid) -> Result<(), ApiError> {
    tx.query_opt(
        "SELECT 1 FROM client WHERE organization_id = $1 AND id = $2 AND archived_at IS NULL",
        &[&org, &client],
    )
    .await?
    .map(|_| ())
    .ok_or_else(|| ApiError::unprocessable("invalid_reference", "error.invalid_reference"))
}

// ---------------------------------------------------------------- Kunden, Tätigkeiten, Tags

/// Stammdaten, die nur aus einem Namen bestehen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Client,
    Task,
    Tag,
}

impl Kind {
    /// Tabelle, zugleich `entity` im Audit.
    fn table(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Task => "task",
            Self::Tag => "tag",
        }
    }
    fn list_key(self) -> &'static str {
        match self {
            Self::Client => "clients",
            Self::Task => "tasks",
            Self::Tag => "tags",
        }
    }
    fn columns(self) -> &'static str {
        match self {
            Self::Task => "id, name, archived_at IS NOT NULL, project_id",
            Self::Client | Self::Tag => "id, name, archived_at IS NOT NULL",
        }
    }
    fn max_name(self) -> usize {
        if self == Self::Tag { MAX_TAG_NAME } else { MAX_NAME }
    }
    fn json(self, r: &tokio_postgres::Row) -> Value {
        let mut v = json!({
            "id": r.get::<_, Uuid>(0),
            "name": r.get::<_, String>(1),
            "archived": r.get::<_, bool>(2),
        });
        if self == Self::Task {
            v["project_id"] = json!(r.get::<_, Uuid>(3));
        }
        v
    }
}

async fn project_archived(tx: &Transaction<'_>, org: Uuid, project: Uuid) -> Result<bool, ApiError> {
    Ok(tx
        .query_opt(
            "SELECT archived_at IS NOT NULL FROM project WHERE organization_id = $1 AND id = $2",
            &[&org, &project],
        )
        .await?
        .ok_or_else(ApiError::not_found)?
        .get(0))
}

/// `project` ist nur bei Tätigkeiten gesetzt.
pub(super) async fn list(
    ctx: &Ctx<'_>,
    tx: &Transaction<'_>,
    s: &Session,
    org: Uuid,
    kind: Kind,
    project: Option<Uuid>,
) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let archived = ctx.flag("include_archived")?;
    let filter = match project {
        Some(p) => {
            project_archived(tx, m.org, p).await?;
            "project_id = $4"
        }
        None => "$4::uuid IS NULL",
    };
    let sql = format!(
        "SELECT {} FROM {} WHERE organization_id = $1 AND (archived_at IS NULL OR $2) AND {filter}
         ORDER BY lower(name), id LIMIT $3",
        kind.columns(),
        kind.table()
    );
    let rows = tx.query(&sql, &[&m.org, &archived, &LIST_LIMIT, &project]).await?;
    let items: Vec<Value> = rows.iter().map(|r| kind.json(r)).collect();
    Ok(json_resp(StatusCode::OK, &json!({ kind.list_key(): items })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameReq {
    name: String,
}

pub(super) async fn create(
    ctx: &Ctx<'_>,
    tx: &Transaction<'_>,
    s: &Session,
    org: Uuid,
    kind: Kind,
    project: Option<Uuid>,
) -> ApiResult {
    let req: NameReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageProjects).await?;
    let name = check_name(&req.name, kind.max_name())?;
    let id = Uuid::now_v7();
    let row = match project {
        Some(p) => {
            if project_archived(tx, m.org, p).await? {
                return Err(ApiError::unprocessable("archived", "error.project_archived"));
            }
            tx.query_one(
                &format!(
                    "INSERT INTO task (organization_id, id, name, project_id) VALUES ($1, $2, $3, $4) RETURNING {}",
                    kind.columns()
                ),
                &[&m.org, &id, &name, &p],
            )
            .await?
        }
        None => {
            let sql = format!(
                "INSERT INTO {} (organization_id, id, name) VALUES ($1, $2, $3) RETURNING {}",
                kind.table(),
                kind.columns()
            );
            tx.query_one(&sql, &[&m.org, &id, &name]).await?
        }
    };
    let action = format!("{}.create", kind.table());
    org_audit(tx, &m, s, &action, kind.table(), id, json!({ "name": name, "project_id": project })).await?;
    Ok(json_resp(StatusCode::CREATED, &kind.json(&row)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NamePatch {
    #[serde(default, deserialize_with = "present")]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    archived: Option<bool>,
}

pub(super) async fn update(
    ctx: &Ctx<'_>,
    tx: &Transaction<'_>,
    s: &Session,
    org: Uuid,
    kind: Kind,
    id: Uuid,
) -> ApiResult {
    let req: NamePatch = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageProjects).await?;
    let name = req.name.map(|n| check_name(&n, kind.max_name())).transpose()?;
    let sql =
        format!("SELECT {} FROM {} WHERE organization_id = $1 AND id = $2 FOR UPDATE", kind.columns(), kind.table());
    let before = kind.json(&tx.query_opt(&sql, &[&m.org, &id]).await?.ok_or_else(ApiError::not_found)?);
    let sql = format!(
        "UPDATE {} SET name = coalesce($3, name), archived_at = {ARCHIVE_SQL}{}
         WHERE organization_id = $1 AND id = $2 RETURNING {}",
        kind.table(),
        if kind == Kind::Tag { "" } else { ", updated_at = now()" },
        kind.columns()
    );
    let after = kind.json(&tx.query_one(&sql, &[&m.org, &id, &name, &req.archived]).await?);
    audit_changes(tx, &m, s, kind.table(), id, &before, &after, json!({})).await?;
    Ok(json_resp(StatusCode::OK, &after))
}

/// Neuer Wert für `archived_at`; `$4` ist `archived` oder NULL (unverändert).
const ARCHIVE_SQL: &str = "CASE WHEN $4::boolean IS NULL THEN archived_at
                                WHEN $4 THEN coalesce(archived_at, now()) END";

// ---------------------------------------------------------------- Projekte

const PROJECT_COLUMNS: &str = "id, name, color, billable, client_id, archived_at IS NOT NULL";

fn project_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, Uuid>(0),
        "name": r.get::<_, String>(1),
        "color": r.get::<_, String>(2),
        "billable": r.get::<_, bool>(3),
        "client_id": r.get::<_, Option<Uuid>>(4),
        "archived": r.get::<_, bool>(5),
    })
}

pub(super) async fn projects(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let archived = ctx.flag("include_archived")?;
    let rows = tx
        .query(
            &format!(
                "SELECT {PROJECT_COLUMNS} FROM project
                 WHERE organization_id = $1 AND (archived_at IS NULL OR $2) ORDER BY lower(name), id LIMIT $3"
            ),
            &[&m.org, &archived, &LIST_LIMIT],
        )
        .await?;
    let list: Vec<Value> = rows.iter().map(project_json).collect();
    Ok(json_resp(StatusCode::OK, &json!({ "projects": list })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectReq {
    name: String,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    billable: Option<bool>,
    #[serde(default)]
    client_id: Option<Uuid>,
}

pub(super) async fn project_create(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: ProjectReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageProjects).await?;
    let name = check_name(&req.name, MAX_NAME)?;
    let color = check_color(req.color.as_deref().unwrap_or("#3366cc"))?;
    if let Some(c) = req.client_id {
        check_client(tx, m.org, c).await?;
    }
    let id = Uuid::now_v7();
    let row = tx
        .query_one(
            &format!(
                "INSERT INTO project (organization_id, id, name, color, billable, client_id)
                 VALUES ($1, $2, $3, $4, $5, $6) RETURNING {PROJECT_COLUMNS}"
            ),
            &[&m.org, &id, &name, &color, &req.billable.unwrap_or(true), &req.client_id],
        )
        .await?;
    org_audit(tx, &m, s, "project.create", "project", id, json!({ "name": name })).await?;
    Ok(json_resp(StatusCode::CREATED, &project_json(&row)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectPatch {
    #[serde(default, deserialize_with = "present")]
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    color: Option<String>,
    #[serde(default, deserialize_with = "present")]
    billable: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    client_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "present")]
    archived: Option<bool>,
}

pub(super) async fn project_update(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, id: Uuid) -> ApiResult {
    let req: ProjectPatch = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageProjects).await?;
    let name = req.name.map(|n| check_name(&n, MAX_NAME)).transpose()?;
    let color = req.color.map(|c| check_color(&c)).transpose()?;
    let row = tx
        .query_opt(
            &format!("SELECT {PROJECT_COLUMNS} FROM project WHERE organization_id = $1 AND id = $2 FOR UPDATE"),
            &[&m.org, &id],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let old_client: Option<Uuid> = row.get(4);
    let client = req.client_id.unwrap_or(old_client);
    if client != old_client
        && let Some(c) = client
    {
        check_client(tx, m.org, c).await?;
    }
    let after = tx
        .query_one(
            &format!(
                "UPDATE project SET name = coalesce($3, name), archived_at = {ARCHIVE_SQL},
                        color = coalesce($5, color), billable = coalesce($6, billable), client_id = $7,
                        updated_at = now()
                 WHERE organization_id = $1 AND id = $2 RETURNING {PROJECT_COLUMNS}"
            ),
            &[&m.org, &id, &name, &req.archived, &color, &req.billable, &client],
        )
        .await?;
    let after = project_json(&after);
    audit_changes(tx, &m, s, "project", id, &project_json(&row), &after, json!({})).await?;
    Ok(json_resp(StatusCode::OK, &after))
}
