// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Integrationstests gegen echtes PostgreSQL: Migrationen, Rechte,
//! Mandantentrennung (RLS) und Unveränderlichkeit.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use stechuhr_server::db;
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

/// Legt eine Organisation mit einer Person an (als Eigentümer, mit gesetztem Kontext).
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
        &[&org, &Uuid::now_v7(), &format!("Projekt {name}")],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    (org, user)
}

#[tokio::test]
async fn migrations_rls_and_immutability() {
    let t = common::TestDb::start();

    // Vor der Migration: Dienst-Start muss scheitern (fail-closed).
    let a = app(&t).await;
    assert!(matches!(db::ensure_current(&a).await, Err(db::DbError::Pending(_))));

    let mut o = owner(&t).await;
    assert_eq!(db::migrate(&mut o).await.unwrap(), vec![1, 2, 3]);
    assert!(db::migrate(&mut o).await.unwrap().is_empty(), "zweiter Lauf ändert nichts");
    assert_eq!(db::ensure_current(&a).await.unwrap(), 3);

    let (org_a, user_a) = seed_org(&mut o, "alpha").await;
    let (org_b, _user_b) = seed_org(&mut o, "beta").await;

    let mut a = app(&t).await;

    // Ohne Mandanten-Kontext sieht der Dienst nichts.
    let n: i64 = a.query_one("SELECT count(*) FROM project", &[]).await.unwrap().get(0);
    assert_eq!(n, 0);
    for table in
        ["app_user", "membership", "organization", "user_credential", "user_session", "audit_log", "invitation"]
    {
        let n: i64 = a.query_one(&format!("SELECT count(*) FROM {table}"), &[]).await.unwrap().get(0);
        assert_eq!(n, 0, "{table} ohne Kontext sichtbar");
    }

    // Mit Kontext A nur Daten von A.
    let tx = a.transaction().await.unwrap();
    db::set_tenant(&tx, org_a).await.unwrap();
    let rows = tx.query("SELECT organization_id FROM project", &[]).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get::<_, Uuid>(0), org_a);
    let n: i64 = tx.query_one("SELECT count(*) FROM organization", &[]).await.unwrap().get(0);
    assert_eq!(n, 1);
    let n: i64 = tx.query_one("SELECT count(*) FROM app_user", &[]).await.unwrap().get(0);
    assert_eq!(n, 1);

    // Zeiteintrag und Stempel für A anlegen.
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

    // Schreiben in fremden Mandanten wird von RLS abgewiesen.
    let tx = a.transaction().await.unwrap();
    db::set_tenant(&tx, org_a).await.unwrap();
    let err = tx
        .execute("INSERT INTO project (organization_id, id, name) VALUES ($1, $2, 'fremd')", &[&org_b, &Uuid::now_v7()])
        .await
        .unwrap_err();
    assert!(dberr(&err).contains("row-level security"), "{}", dberr(&err));
    drop(tx);

    // Ein zweiter laufender Timer derselben Person ist verboten.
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

    // Stempel und Audit sind unveränderlich; DELETE/TRUNCATE/DDL sind nicht erlaubt.
    for sql in [
        "UPDATE clock_event SET kind = 'out'",
        "DELETE FROM clock_event",
        "UPDATE audit_log SET action = 'x'",
        "DELETE FROM audit_log",
        "DELETE FROM project",
        "TRUNCATE clock_event",
        "DROP TABLE project",
        "CREATE TABLE boese (x int)",
        "INSERT INTO organization (id, name) VALUES (gen_random_uuid(), 'neu')",
    ] {
        let tx = a.transaction().await.unwrap();
        db::set_tenant(&tx, org_a).await.unwrap();
        let r = tx.batch_execute(sql).await;
        assert!(r.is_err(), "muss scheitern: {sql}");
    }

    // Auch der Eigentümer kann Stempel nicht ändern (Trigger).
    let tx = o.transaction().await.unwrap();
    db::set_tenant(&tx, org_a).await.unwrap();
    let r = tx.execute("UPDATE clock_event SET kind = 'out' WHERE id = $1", &[&clock_id]).await;
    assert!(dberr(&r.unwrap_err()).contains("unveränderlich"));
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
