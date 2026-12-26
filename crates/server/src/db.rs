// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! PostgreSQL access (ADR-0002) and migrations.
//!
//! Connections use only the Unix socket with peer authentication.
//! The service connects as `app_role`; migrations run separately through
//! `ppc-time-ctl migrate` as `owner_role`.

use std::fmt::Write as _;

use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod};
use ring::digest;
use tokio_postgres::{Client, NoTls, Transaction};
use uuid::Uuid;

use crate::config::DatabaseConfig;
use crate::i18n::op;

/// Embedded migrations, numbered in strictly ascending order without gaps.
pub const MIGRATIONS: &[Migration] = &[
    Migration { version: 1, name: "init", sql: include_str!("../migrations/0001_init.sql") },
    Migration { version: 2, name: "auth", sql: include_str!("../migrations/0002_auth.sql") },
    Migration { version: 3, name: "invitations", sql: include_str!("../migrations/0003_invitations.sql") },
    Migration { version: 4, name: "operations", sql: include_str!("../migrations/0004_operations.sql") },
    Migration { version: 5, name: "settings", sql: include_str!("../migrations/0005_settings.sql") },
    Migration { version: 6, name: "mail", sql: include_str!("../migrations/0006_mail.sql") },
    Migration { version: 7, name: "work_schedule", sql: include_str!("../migrations/0007_work_schedule.sql") },
    Migration { version: 8, name: "absences", sql: include_str!("../migrations/0008_absences.sql") },
    Migration { version: 9, name: "labour_rules", sql: include_str!("../migrations/0009_labour_rules.sql") },
    Migration { version: 10, name: "timesheets", sql: include_str!("../migrations/0010_timesheets.sql") },
    Migration { version: 11, name: "rates", sql: include_str!("../migrations/0011_rates.sql") },
    Migration { version: 12, name: "rules", sql: include_str!("../migrations/0012_rules.sql") },
    Migration { version: 13, name: "budgets", sql: include_str!("../migrations/0013_budgets.sql") },
    Migration { version: 14, name: "overview", sql: include_str!("../migrations/0014_overview.sql") },
    Migration { version: 15, name: "calendar", sql: include_str!("../migrations/0015_calendar.sql") },
];

/// Checksums of migrations 1 to 3 as delivered up to 0.2.4, when the product was called
/// "PPC-Stechuhr". Databases with these are converted once by `migrate`.
pub const LEGACY_CHECKSUMS: [&str; 3] = [
    "c908133803e649721ce5914d55e5ed7370350c50f1a6f5cd0bacd4c1f1c68baf",
    "65f9d3194e6d089c2ccc3f2e2528f3d511556605aadef2e71c97e31d24be1073",
    "1ce8639f953ab59b3eb9a7c55761ae29fb9cf422e81cf1255db3b060af8b2b23",
];
const LEGACY_RENAME: &str = include_str!("../migrations/legacy_rename.sql");

#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: i32,
    pub name: &'static str,
    pub sql: &'static str,
}

impl Migration {
    /// SHA-256 of the SQL text (hex), detects later changes.
    #[must_use]
    pub fn checksum(&self) -> String {
        let d = digest::digest(&digest::SHA256, self.sql.as_bytes());
        d.as_ref().iter().fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
    }
}

/// Latest embedded schema version.
#[must_use]
pub fn latest_version() -> i32 {
    MIGRATIONS.last().map_or(0, |m| m.version)
}

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("{}", op("err.database", &[("error", &.0)]))]
    Postgres(#[from] tokio_postgres::Error),
    #[error("{}", op("err.pool", &[("error", &.0)]))]
    Pool(String),
    #[error("{}", op("err.checksum", &[("version", version)]))]
    ChecksumMismatch { version: i32 },
    #[error("{}", op("err.too_new", &[("db", db), ("known", known)]))]
    TooNew { db: i32, known: i32 },
    #[error("{}", op("err.pending", &[("count", &.0)]))]
    Pending(usize),
}

fn pg_config(cfg: &DatabaseConfig, role: &str) -> tokio_postgres::Config {
    let mut pg = tokio_postgres::Config::new();
    pg.host_path(&cfg.socket_dir)
        .dbname(&cfg.name)
        .user(role)
        .application_name("ppc-timed")
        .connect_timeout(std::time::Duration::from_secs(5));
    pg
}

/// Pool for the service (role `app_role`).
pub fn app_pool(cfg: &DatabaseConfig) -> Result<Pool, DbError> {
    let mgr = Manager::from_config(
        pg_config(cfg, &cfg.app_role),
        NoTls,
        ManagerConfig { recycling_method: RecyclingMethod::Fast },
    );
    let t = Some(std::time::Duration::from_secs(5));
    Pool::builder(mgr)
        .max_size(cfg.pool_size)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .wait_timeout(t)
        .create_timeout(t)
        .recycle_timeout(t)
        .build()
        .map_err(|e| DbError::Pool(e.to_string()))
}

/// Single connection with any role (e.g. `owner_role` for migrations).
pub async fn connect(cfg: &DatabaseConfig, role: &str) -> Result<Client, DbError> {
    let (client, conn) = pg_config(cfg, role).connect(NoTls).await?;
    tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::warn!(error = %e, "{}", op("log.db_closed", &[]));
        }
    });
    Ok(client)
}

/// State of the schema from the point of view of this program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaStatus {
    pub current: i32,
    pub pending: Vec<i32>,
}

async fn applied(client: &Client) -> Result<Vec<(i32, String)>, DbError> {
    let exists: bool =
        client.query_one("SELECT to_regclass('public.schema_migrations') IS NOT NULL", &[]).await?.get(0);
    if !exists {
        return Ok(Vec::new());
    }
    let rows = client.query("SELECT version, checksum FROM schema_migrations ORDER BY version", &[]).await?;
    Ok(rows.iter().map(|r| (r.get(0), r.get(1))).collect())
}

/// Checks applied migrations against the embedded ones (checksums, versions).
pub async fn status(client: &Client) -> Result<SchemaStatus, DbError> {
    let done = applied(client).await?;
    let known = latest_version();
    for (version, checksum) in &done {
        match MIGRATIONS.iter().find(|m| m.version == *version) {
            Some(m) if m.checksum() == *checksum => {}
            Some(_) => return Err(DbError::ChecksumMismatch { version: *version }),
            None => return Err(DbError::TooNew { db: *version, known }),
        }
    }
    let current = done.last().map_or(0, |(v, _)| *v);
    let pending = MIGRATIONS.iter().filter(|m| m.version > current).map(|m| m.version).collect();
    Ok(SchemaStatus { current, pending })
}

/// Fail-closed check at the start of the service.
pub async fn ensure_current(client: &Client) -> Result<i32, DbError> {
    let s = status(client).await?;
    if s.pending.is_empty() { Ok(s.current) } else { Err(DbError::Pending(s.pending.len())) }
}

/// Applies pending migrations (as the owner role). Every migration runs in
/// its own transaction; an advisory lock prevents parallel runs.
pub async fn migrate(client: &mut Client) -> Result<Vec<i32>, DbError> {
    const LOCK_KEY: i64 = 0x5050_432D_5449_4D45; // "PPC-TIME"
    client.execute("SELECT pg_advisory_lock($1)", &[&LOCK_KEY]).await?;
    let result = migrate_locked(client).await;
    let _ = client.execute("SELECT pg_advisory_unlock($1)", &[&LOCK_KEY]).await;
    result
}

async fn migrate_locked(client: &mut Client) -> Result<Vec<i32>, DbError> {
    client
        .batch_execute(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version    integer PRIMARY KEY,
                name       text NOT NULL,
                checksum   text NOT NULL,
                applied_at timestamptz NOT NULL DEFAULT now()
            )",
        )
        .await?;
    convert_legacy(client).await?;
    let s = status(client).await?;
    let mut done = Vec::new();
    for m in MIGRATIONS.iter().filter(|m| s.pending.contains(&m.version)) {
        let tx = client.transaction().await?;
        tx.batch_execute(m.sql).await?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, checksum) VALUES ($1, $2, $3)",
            &[&m.version, &m.name, &m.checksum()],
        )
        .await?;
        tx.commit().await?;
        tracing::info!(version = m.version, name = m.name, "{}", op("log.migration_applied", &[]));
        done.push(m.version);
    }
    Ok(done)
}

/// Converts a database from up to 0.2.4: renames the functions and context variables and records
/// the current checksums. Only if every applied migration has exactly its former checksum.
async fn convert_legacy(client: &mut Client) -> Result<(), DbError> {
    let done = applied(client).await?;
    let is_legacy = |(version, checksum): &(i32, String)| {
        MIGRATIONS.iter().zip(LEGACY_CHECKSUMS).any(|(m, old)| m.version == *version && old == checksum)
    };
    if done.is_empty() || !done.iter().all(is_legacy) {
        return Ok(());
    }
    let tx = client.transaction().await?;
    tx.batch_execute(LEGACY_RENAME).await?;
    for m in MIGRATIONS.iter().filter(|m| done.iter().any(|(v, _)| *v == m.version)) {
        tx.execute("UPDATE schema_migrations SET checksum = $2 WHERE version = $1", &[&m.version, &m.checksum()])
            .await?;
    }
    tx.commit().await?;
    tracing::info!("{}", op("log.legacy_converted", &[]));
    Ok(())
}

/// Sets the tenant context for the running transaction (row-level security, ADR-0006).
/// Only applies until the end of the transaction (`set_config(..., true)`).
pub async fn set_tenant(tx: &Transaction<'_>, organization_id: Uuid) -> Result<(), DbError> {
    tx.execute("SELECT set_config('ppc_time.org_id', $1, true)", &[&organization_id.to_string()]).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_ordered_and_gapless() {
        for (i, m) in MIGRATIONS.iter().enumerate() {
            assert_eq!(m.version, i32::try_from(i + 1).unwrap());
            assert_eq!(m.checksum().len(), 64);
        }
    }
}
