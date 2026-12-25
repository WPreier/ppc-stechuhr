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
