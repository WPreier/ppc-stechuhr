// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Administration tasks for `ppc-time-ctl` (run as the owner role on the host).
//!
//! Row-level security (FORCE) applies here too: every function sets the matching
//! context and writes an audit entry with `actor_user_id = NULL` (operations).

use serde_json::json;
use tokio_postgres::{Client, Transaction};
use uuid::Uuid;

use crate::audit::{self, Event, Verdict};
use crate::db::{self, DbError};
use crate::i18n::op;
use crate::password::{self, PasswordError};
use crate::rbac::Role;

#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("{}", op("err.database", &[("error", &.0)]))]
    Postgres(String),
    #[error(transparent)]
    Password(#[from] PasswordError),
    #[error("{0}")]
    Invalid(String),
}

impl From<tokio_postgres::Error> for AdminError {
    fn from(e: tokio_postgres::Error) -> Self {
        Self::Postgres(e.as_db_error().map_or_else(|| e.to_string(), |d| d.message().to_owned()))
    }
}

async fn set(tx: &Transaction<'_>, key: &str, value: &str) -> Result<(), AdminError> {
    tx.execute("SELECT set_config($1, $2, true)", &[&key, &value]).await?;
    Ok(())
}

/// Creates a tenant.
pub async fn create_org(c: &mut Client, name: &str, time_zone: &str) -> Result<Uuid, AdminError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(AdminError::Invalid(op("err.org_name", &[])));
    }
    let id = Uuid::now_v7();
    let tx = c.transaction().await?;
    db::set_tenant(&tx, id).await?;
    tx.execute("INSERT INTO organization (id, name, time_zone) VALUES ($1, $2, $3)", &[&id, &name, &time_zone]).await?;
    audit::append(
        &tx,
        &Event {
            organization_id: Some(id),
            actor_user_id: None,
            action: "org.create",
            entity: "organization",
            entity_id: Some(id),
            payload: json!({ "name": name, "via": "ppc-time-ctl" }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(id)
}

async fn find_user(tx: &Transaction<'_>, email: &str) -> Result<Option<Uuid>, AdminError> {
    set(tx, "ppc_time.login_email", &email.trim().to_lowercase()).await?;
    let id = tx
        .query_opt("SELECT id FROM app_user WHERE lower(email) = $1", &[&email.trim().to_lowercase()])
        .await?
        .map(|r| r.get(0));
    set(tx, "ppc_time.login_email", "").await?;
    Ok(id)
}

/// Creates a person (or uses an existing one with the same email) and makes them
/// a member of `org` with `role`. A password is only set for new people.
pub async fn add_user(
    c: &mut Client,
    org: Uuid,
    email: &str,
    name: &str,
    role: Role,
    password: Option<&str>,
) -> Result<(Uuid, bool), AdminError> {
    let email = email.trim();
    if email.len() > 254 || !email.contains('@') {
        return Err(AdminError::Invalid(op("err.email", &[])));
    }
    let phc = match password {
        Some(pw) => {
            password::check_policy(pw, email)?;
            Some(password::hash(pw)?)
        }
        None => None,
    };
    let tx = c.transaction().await?;
    db::set_tenant(&tx, org).await?;
    if tx.query_opt("SELECT 1 FROM organization WHERE id = $1", &[&org]).await?.is_none() {
        return Err(AdminError::Invalid(op("err.no_org", &[("org", &org)])));
    }
    let (user, created) = match find_user(&tx, email).await? {
        Some(u) => (u, false),
        None => {
            let u = Uuid::now_v7();
            tx.execute("INSERT INTO app_user (id, email, name) VALUES ($1, $2, $3)", &[&u, &email, &name.trim()])
                .await?;
            (u, true)
        }
    };
    tx.execute(
        "INSERT INTO membership (organization_id, user_id, role) VALUES ($1, $2, $3)",
        &[&org, &user, &role.as_str()],
    )
    .await?;
    if created && let Some(phc) = &phc {
        set(&tx, "ppc_time.user_id", &user.to_string()).await?;
        tx.execute("INSERT INTO user_credential (user_id, password_hash) VALUES ($1, $2)", &[&user, phc]).await?;
    }
    audit::append(
        &tx,
        &Event {
            organization_id: Some(org),
            actor_user_id: None,
            action: "membership.create",
            entity: "user",
            entity_id: Some(user),
            payload: json!({ "role": role.as_str(), "new_user": created, "via": "ppc-time-ctl" }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok((user, created))
}

/// Sets a new password, removes a lock and ends all sessions.
pub async fn set_password(c: &mut Client, email: &str, pw: &str) -> Result<Uuid, AdminError> {
    password::check_policy(pw, email)?;
    let phc = password::hash(pw)?;
    let tx = c.transaction().await?;
    let user = find_user(&tx, email).await?.ok_or_else(|| AdminError::Invalid(op("err.no_person", &[])))?;
    set(&tx, "ppc_time.user_id", &user.to_string()).await?;
    tx.execute(
        "INSERT INTO user_credential (user_id, password_hash) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET password_hash = EXCLUDED.password_hash, password_changed_at = now(),
             failed_logins = 0, locked_until = NULL, updated_at = now()",
        &[&user, &phc],
    )
    .await?;
    revoke_sessions(&tx, user).await?;
    system_audit(&tx, user, "auth.password_reset").await?;
    tx.commit().await?;
    Ok(user)
}

/// Removes TOTP (e.g. after a lost phone) and ends all sessions.
pub async fn reset_mfa(c: &mut Client, email: &str) -> Result<Uuid, AdminError> {
    let tx = c.transaction().await?;
    let user = find_user(&tx, email).await?.ok_or_else(|| AdminError::Invalid(op("err.no_person", &[])))?;
    set(&tx, "ppc_time.user_id", &user.to_string()).await?;
    tx.execute(
        "UPDATE user_credential SET totp_secret_enc = NULL, totp_enabled_at = NULL, totp_last_step = NULL,
             updated_at = now() WHERE user_id = $1",
        &[&user],
    )
    .await?;
    revoke_sessions(&tx, user).await?;
    system_audit(&tx, user, "auth.mfa_reset").await?;
    tx.commit().await?;
    Ok(user)
}

/// Tenant in the overview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgInfo {
    pub id: Uuid,
    pub name: String,
    pub status: String,
    /// Active memberships of accounts that are not disabled.
    pub members: i64,
}

/// All tenants, by name.
pub async fn list_orgs(c: &mut Client) -> Result<Vec<OrgInfo>, AdminError> {
    let tx = c.transaction().await?;
    set(&tx, "ppc_time.operations", "on").await?;
    let rows = tx
        .query(
            "SELECT o.id, o.name, o.status,
                    (SELECT count(*) FROM membership m JOIN app_user u ON u.id = m.user_id
                     WHERE m.organization_id = o.id AND m.status = 'active' AND u.status = 'active')
             FROM organization o ORDER BY lower(o.name), o.id",
            &[],
        )
        .await?;
    tx.commit().await?;
    Ok(rows.iter().map(|r| OrgInfo { id: r.get(0), name: r.get(1), status: r.get(2), members: r.get(3) }).collect())
}

/// The only tenant, so that nobody has to look up its ID. An error if there is none or a choice.
pub async fn only_org(c: &mut Client) -> Result<Uuid, AdminError> {
    match list_orgs(c).await?.as_slice() {
        [one] => Ok(one.id),
        [] => Err(AdminError::Invalid(op("err.org_none", &[]))),
        _ => Err(AdminError::Invalid(op("err.org_choice", &[]))),
    }
}

/// Account in the overview: one entry per membership, or one without a membership.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountInfo {
    pub email: String,
    pub name: String,
    /// Account disabled (`user disable`): no sign-in at all.
    pub disabled: bool,
    pub membership: Option<MembershipInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MembershipInfo {
    pub org: String,
    pub role: String,
    /// `active`, `invited` or `disabled` (only in this tenant).
    pub status: String,
}

/// Accounts of one tenant or of all, by email.
pub async fn list_users(c: &mut Client, org: Option<Uuid>) -> Result<Vec<AccountInfo>, AdminError> {
    let tx = c.transaction().await?;
    set(&tx, "ppc_time.operations", "on").await?;
    if let Some(org) = org
        && tx.query_opt("SELECT 1 FROM organization WHERE id = $1", &[&org]).await?.is_none()
    {
        return Err(AdminError::Invalid(op("err.no_org", &[("org", &org)])));
    }
    let rows = tx
        .query(
            "SELECT u.email, u.name, u.status = 'disabled', o.name, m.role, m.status
             FROM app_user u
             LEFT JOIN membership m ON m.user_id = u.id
             LEFT JOIN organization o ON o.id = m.organization_id
             WHERE $1::uuid IS NULL OR m.organization_id = $1
             ORDER BY lower(u.email), lower(o.name), o.id",
            &[&org],
        )
        .await?;
    tx.commit().await?;
    Ok(rows
        .iter()
        .map(|r| AccountInfo {
            email: r.get(0),
            name: r.get(1),
            disabled: r.get(2),
            membership: r.get::<_, Option<String>>(3).map(|org| MembershipInfo {
                org,
                role: r.get(4),
                status: r.get(5),
            }),
        })
        .collect())
}

/// Result of `set_disabled`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisableOutcome {
    pub user: Uuid,
    /// `false` if the account already was in the wanted state.
    pub changed: bool,
    /// Names of the person's tenants in which no owner can sign in any more.
    pub ownerless: Vec<String>,
}

/// Disables an account (no sign-in, all sessions end) or enables it again. Memberships,
/// time data and password stay as they are.
pub async fn set_disabled(c: &mut Client, email: &str, disabled: bool) -> Result<DisableOutcome, AdminError> {
    let tx = c.transaction().await?;
    let user = find_user(&tx, email).await?.ok_or_else(|| AdminError::Invalid(op("err.no_person", &[])))?;
    set(&tx, "ppc_time.user_id", &user.to_string()).await?;
    let status = if disabled { "disabled" } else { "active" };
    let changed = tx
        .execute(
            "UPDATE app_user SET status = $2, updated_at = now() WHERE id = $1 AND status <> $2",
            &[&user, &status],
        )
        .await?
        > 0;
    if changed {
        if disabled {
            revoke_sessions(&tx, user).await?;
        }
        system_audit(&tx, user, if disabled { "user.disable" } else { "user.enable" }).await?;
    }
    let ownerless = if disabled {
        set(&tx, "ppc_time.operations", "on").await?;
        tx.query(
            "SELECT o.name FROM organization o
             JOIN membership mine ON mine.organization_id = o.id AND mine.user_id = $1
             WHERE mine.role = 'owner' AND NOT EXISTS (
                 SELECT 1 FROM membership m JOIN app_user u ON u.id = m.user_id
                 WHERE m.organization_id = o.id AND m.role = 'owner' AND m.status = 'active' AND u.status = 'active')
             ORDER BY lower(o.name), o.id",
            &[&user],
        )
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect()
    } else {
        Vec::new()
    };
    tx.commit().await?;
    Ok(DisableOutcome { user, changed, ownerless })
}

async fn revoke_sessions(tx: &Transaction<'_>, user: Uuid) -> Result<u64, AdminError> {
    Ok(tx
        .execute("UPDATE user_session SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL", &[&user])
        .await?)
}

async fn system_audit(tx: &Transaction<'_>, user: Uuid, action: &str) -> Result<(), AdminError> {
    audit::append(
        tx,
        &Event {
            organization_id: None,
            actor_user_id: None,
            action,
            entity: "user",
            entity_id: Some(user),
            payload: json!({ "via": "ppc-time-ctl" }),
        },
    )
    .await?;
    Ok(())
}

/// Checks the audit chain of a tenant (`Some`) or the system chain (`None`).
pub async fn verify_audit(c: &mut Client, org: Option<Uuid>) -> Result<Verdict, AdminError> {
    let tx = c.transaction().await?;
    match org {
        Some(o) => db::set_tenant(&tx, o).await?,
        None => set(&tx, "ppc_time.audit_system", "on").await?,
    }
    let v = audit::verify(&tx, org).await?;
    tx.commit().await?;
    Ok(v)
}
