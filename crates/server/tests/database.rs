// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Integration tests against a real PostgreSQL: migrations, privileges,
//! tenant separation (RLS) and immutability.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use ppc_time_server::db;
use tokio_postgres::Client;
use uuid::Uuid;

fn dberr(e: &tokio_postgres::Error) -> String {
    e.as_db_error().map_or_else(|| e.to_string(), |d| format!("{} [{}]", d.message(), d.constraint().unwrap_or("")))
}

async fn owner(t: &common::TestDb) -> Client {
    db::connect(&t.cfg, &t.cfg.owner_role).await.unwrap()
}

async fn app(t: &common::TestDb) -> Client {
    db::connect(&t.cfg, &t.cfg.app_role).await.unwrap()
}

/// Creates an organisation with one person (as the owner, with the context set).
async fn seed_org(c: &mut Client, name: &str) -> (Uuid, Uuid) {
    let org = Uuid::now_v7();
    let user = Uuid::now_v7();
    let tx = c.transaction().await.unwrap();
    db::set_tenant(&tx, org).await.unwrap();
    tx.execute("INSERT INTO organization (id, name) VALUES ($1, $2)", &[&org, &name]).await.unwrap();
    tx.execute(
        "INSERT INTO app_user (id, email, name) VALUES ($1, $2, $3)",
        &[&user, &format!("{name}@example.at"), &name],
    )
    .await
    .unwrap();
    tx.execute("INSERT INTO membership (organization_id, user_id, role) VALUES ($1, $2, 'owner')", &[&org, &user])
        .await
        .unwrap();
    tx.execute(
        "INSERT INTO project (organization_id, id, name) VALUES ($1, $2, $3)",
        &[&org, &Uuid::now_v7(), &format!("Project {name}")],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    (org, user)
}

#[tokio::test]
async fn migrations_rls_and_immutability() {
    let t = common::TestDb::start();

    // Before the migration: the service start must fail (fail-closed).
    let a = app(&t).await;
    assert!(matches!(db::ensure_current(&a).await, Err(db::DbError::Pending(_))));

    let mut o = owner(&t).await;
    assert_eq!(db::migrate(&mut o).await.unwrap(), vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
    assert!(db::migrate(&mut o).await.unwrap().is_empty(), "a second run changes nothing");
    assert_eq!(db::ensure_current(&a).await.unwrap(), 15);

    let (org_a, user_a) = seed_org(&mut o, "alpha").await;
    let (org_b, _user_b) = seed_org(&mut o, "beta").await;

    let mut a = app(&t).await;

    // Without a tenant context the service sees nothing.
    let n: i64 = a.query_one("SELECT count(*) FROM project", &[]).await.unwrap().get(0);
    assert_eq!(n, 0);
    for table in [
        "app_user",
        "membership",
        "organization",
        "user_credential",
        "user_session",
        "audit_log",
        "invitation",
        "work_schedule",
        "time_account_booking",
        "company_holiday",
        "absence",
        "leave_entitlement",
        "leave_booking",
        "timesheet",
        "rate",
        "project_budget",
        "budget_notice",
    ] {
        let n: i64 = a.query_one(&format!("SELECT count(*) FROM {table}"), &[]).await.unwrap().get(0);
        assert_eq!(n, 0, "{table} visible without context");
    }

    // The overview for operations is closed to the service role, even with its variable set.
    for (client, visible) in [(&mut a, 0), (&mut o, 2)] {
        let tx = client.transaction().await.unwrap();
        tx.batch_execute("SELECT set_config('ppc_time.operations', 'on', true)").await.unwrap();
        for table in ["app_user", "membership", "organization"] {
            let n: i64 = tx.query_one(&format!("SELECT count(*) FROM {table}"), &[]).await.unwrap().get(0);
            assert_eq!(n, visible, "{table}");
        }
        let n: i64 = tx.query_one("SELECT count(*) FROM project", &[]).await.unwrap().get(0);
        assert_eq!(n, 0, "business data stays closed");
    }

    // With context A only data of A.
    let tx = a.transaction().await.unwrap();
    db::set_tenant(&tx, org_a).await.unwrap();
    let rows = tx.query("SELECT organization_id FROM project", &[]).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get::<_, Uuid>(0), org_a);
    let n: i64 = tx.query_one("SELECT count(*) FROM organization", &[]).await.unwrap().get(0);
    assert_eq!(n, 1);
    let n: i64 = tx.query_one("SELECT count(*) FROM app_user", &[]).await.unwrap().get(0);
    assert_eq!(n, 1);

    // Create a time entry and a stamp for A.
    tx.execute(
        "INSERT INTO time_entry (organization_id, id, user_id, start_at, time_zone, source)
         VALUES ($1, $2, $3, now(), 'Europe/Vienna', 'web')",
        &[&org_a, &Uuid::now_v7(), &user_a],
    )
    .await
    .unwrap();
    let clock_id = Uuid::now_v7();
    tx.execute(
        "INSERT INTO clock_event (organization_id, id, user_id, kind, source) VALUES ($1, $2, $3, 'in', 'web')",
        &[&org_a, &clock_id, &user_a],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO audit_log (organization_id, action, entity, prev_hash, hash) VALUES ($1, 'create', 'clock_event', $2, $3)",
        &[&org_a, &vec![0u8; 32], &vec![1u8; 32]],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Writing into another tenant is rejected by RLS.
    let tx = a.transaction().await.unwrap();
    db::set_tenant(&tx, org_a).await.unwrap();
    let err = tx
        .execute(
            "INSERT INTO project (organization_id, id, name) VALUES ($1, $2, 'foreign')",
            &[&org_b, &Uuid::now_v7()],
        )
        .await
        .unwrap_err();
    assert!(dberr(&err).contains("row-level security"), "{}", dberr(&err));
    drop(tx);

    // A second running timer of the same person is forbidden.
    let tx = a.transaction().await.unwrap();
    db::set_tenant(&tx, org_a).await.unwrap();
    let err = tx
        .execute(
            "INSERT INTO time_entry (organization_id, id, user_id, start_at, time_zone, source)
             VALUES ($1, $2, $3, now(), 'Europe/Vienna', 'web')",
            &[&org_a, &Uuid::now_v7(), &user_a],
        )
        .await
        .unwrap_err();
    assert!(dberr(&err).contains("time_entry_running_uq"), "{}", dberr(&err));
    drop(tx);

    // Stamps and audit are immutable; DELETE/TRUNCATE/DDL are not allowed.
    for sql in [
        "UPDATE clock_event SET kind = 'out'",
        "DELETE FROM clock_event",
        "UPDATE audit_log SET action = 'x'",
        "DELETE FROM audit_log",
        "DELETE FROM project",
        "TRUNCATE clock_event",
        "DROP TABLE project",
        "CREATE TABLE evil (x int)",
        "INSERT INTO organization (id, name) VALUES (gen_random_uuid(), 'new')",
    ] {
        let tx = a.transaction().await.unwrap();
        db::set_tenant(&tx, org_a).await.unwrap();
        let r = tx.batch_execute(sql).await;
        assert!(r.is_err(), "must fail: {sql}");
    }

    // Not even the owner can change stamps (trigger).
    let tx = o.transaction().await.unwrap();
    db::set_tenant(&tx, org_a).await.unwrap();
    let r = tx.execute("UPDATE clock_event SET kind = 'out' WHERE id = $1", &[&clock_id]).await;
    assert!(dberr(&r.unwrap_err()).contains("immutable"));
}

#[tokio::test]
async fn tampered_migration_is_detected() {
    let t = common::TestDb::start();
    let mut o = owner(&t).await;
    db::migrate(&mut o).await.unwrap();
    o.execute("UPDATE schema_migrations SET checksum = 'x' WHERE version = 1", &[]).await.unwrap();
    let a = app(&t).await;
    assert!(matches!(db::ensure_current(&a).await, Err(db::DbError::ChecksumMismatch { version: 1 })));
}

/// Functions, policies and privileges as text, to compare two databases.
async fn catalog(c: &Client) -> Vec<String> {
    let sql = "SELECT 'f ' || proname || ' ' || prosrc || ' ' || coalesce(proacl::text, '')
                 FROM pg_proc WHERE pronamespace = 'public'::regnamespace
               UNION ALL SELECT 'p ' || tablename || ' ' || policyname || ' ' || cmd || ' ' || coalesce(qual, '')
                 || ' ' || coalesce(with_check, '') FROM pg_policies
               UNION ALL SELECT 't ' || relname || ' ' || coalesce(relacl::text, '')
                 FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'S')
               UNION ALL SELECT 'g ' || pg_get_triggerdef(oid) FROM pg_trigger WHERE NOT tgisinternal
               UNION ALL SELECT 'm ' || version || ' ' || name || ' ' || checksum FROM schema_migrations
               ORDER BY 1";
    c.query(sql, &[]).await.unwrap().iter().map(|r| r.get(0)).collect()
}

/// A database from up to 0.2.4 (names with `stechuhr`) keeps its data and ends up like a new one.
#[tokio::test]
async fn legacy_database_is_converted() {
    let fresh = common::TestDb::start();
    let mut o = owner(&fresh).await;
    db::migrate(&mut o).await.unwrap();
    let want = catalog(&o).await;

    for applied in 1..=3 {
        let t = common::TestDb::start();
        let mut o = owner(&t).await;
        o.batch_execute(
            "CREATE TABLE schema_migrations (version integer PRIMARY KEY, name text NOT NULL, checksum text NOT NULL,
                                             applied_at timestamptz NOT NULL DEFAULT now())",
        )
        .await
        .unwrap();
        for (m, checksum) in db::MIGRATIONS.iter().zip(db::LEGACY_CHECKSUMS).take(applied) {
            // The roles have already been renamed when the conversion starts.
            let sql = m.sql.replace("ppc_time", "stechuhr").replace("stechuhr_app", "ppc_time_app");
            o.batch_execute(&sql).await.unwrap();
            o.execute(
                "INSERT INTO schema_migrations (version, name, checksum) VALUES ($1, $2, $3)",
                &[&m.version, &m.name, &checksum],
            )
            .await
            .unwrap();
        }
        let org = Uuid::now_v7();
        o.batch_execute(&format!(
            "BEGIN; SELECT set_config('stechuhr.org_id', '{org}', true);
             INSERT INTO organization (id, name) VALUES ('{org}', 'old'); COMMIT;"
        ))
        .await
        .unwrap();
        let a = app(&t).await;
        assert!(matches!(db::ensure_current(&a).await, Err(db::DbError::ChecksumMismatch { version: 1 })));

        let pending: Vec<i32> = (1..=15).skip(applied).collect();
        assert_eq!(db::migrate(&mut o).await.unwrap(), pending);
        assert!(db::migrate(&mut o).await.unwrap().is_empty());
        assert_eq!(db::ensure_current(&a).await.unwrap(), 15);
        assert_eq!(catalog(&o).await, want, "after {applied} old migrations");
        let tx = o.transaction().await.unwrap();
        db::set_tenant(&tx, org).await.unwrap();
        let name: String = tx.query_one("SELECT name FROM organization", &[]).await.unwrap().get(0);
        assert_eq!(name, "old");
    }
}
