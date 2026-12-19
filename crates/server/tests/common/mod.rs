// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Testhilfe: startet einen privaten PostgreSQL-Cluster in einem Temp-Verzeichnis
//! (nur Unix-Socket, keine TCP-Ports) und legt Rollen und Datenbank wie im
//! Runbook an. Benötigt `initdb`/`pg_ctl` (Paket `postgresql`).
//! `STECHUHR_PG_BINDIR` überschreibt die Suche nach dem bin-Verzeichnis.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use stechuhr_server::config::DatabaseConfig;

pub struct TestDb {
    pub dir: PathBuf,
    pub cfg: DatabaseConfig,
    bindir: PathBuf,
    as_postgres: bool,
}

fn bindir() -> PathBuf {
    if let Some(d) = std::env::var_os("STECHUHR_PG_BINDIR") {
        return PathBuf::from(d);
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir("/usr/lib/postgresql")
        .expect("PostgreSQL-Server nicht installiert (/usr/lib/postgresql fehlt); STECHUHR_PG_BINDIR setzen")
        .filter_map(Result::ok)
        .map(|e| e.path().join("bin"))
        .filter(|p| p.join("initdb").exists())
        .collect();
    found.sort();
    found.pop().expect("kein initdb gefunden")
}

fn is_root() -> bool {
    Command::new("id").arg("-u").output().map(|o| o.stdout.starts_with(b"0\n")).unwrap_or(false)
}

impl TestDb {
    fn cmd(&self, prog: &str) -> Command {
        let exe = self.bindir.join(prog);
        if self.as_postgres {
            let mut c = Command::new("runuser");
            c.args(["-u", "postgres", "--"]).arg(exe);
            c
        } else {
            Command::new(exe)
        }
    }

    pub fn start() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = PathBuf::from(format!("/tmp/stu-pg-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let as_postgres = is_root();
        if as_postgres {
            Command::new("chmod").arg("0777").arg(&dir).status().unwrap();
        }
        let db = Self {
            cfg: DatabaseConfig {
                socket_dir: dir.clone(),
                name: "stechuhr".into(),
                app_role: "stechuhr_app".into(),
                owner_role: "stechuhr_owner".into(),
                pool_size: 4,
            },
            dir: dir.clone(),
            bindir: bindir(),
            as_postgres,
        };
        let data = dir.join("data");
        let ok = db
            .cmd("initdb")
            .args(["-A", "trust", "-U", "postgres", "--no-sync", "-E", "UTF8", "--locale=C.UTF-8", "-D"])
            .arg(&data)
            .output()
            .unwrap();
        assert!(ok.status.success(), "initdb: {}", String::from_utf8_lossy(&ok.stderr));
        let opts = format!("-c listen_addresses='' -k {} -c fsync=off", dir.display());
        let ok = db
            .cmd("pg_ctl")
            .args(["-w", "-s", "-D"])
            .arg(&data)
            .args(["-o", &opts, "-l"])
            .arg(dir.join("log"))
            .arg("start")
            .output()
            .unwrap();
        assert!(ok.status.success(), "pg_ctl: {}", String::from_utf8_lossy(&ok.stderr));
        db.psql("postgres", "CREATE ROLE stechuhr_owner LOGIN; CREATE ROLE stechuhr_app LOGIN;");
        db.psql("postgres", "CREATE DATABASE stechuhr OWNER stechuhr_owner TEMPLATE template0;");
        db.psql(
            "stechuhr",
            "REVOKE ALL ON DATABASE stechuhr FROM PUBLIC; GRANT CONNECT ON DATABASE stechuhr TO stechuhr_app;
             ALTER SCHEMA public OWNER TO stechuhr_owner; REVOKE ALL ON SCHEMA public FROM PUBLIC;
             GRANT USAGE ON SCHEMA public TO stechuhr_app;",
        );
        db
    }

    pub fn psql(&self, dbname: &str, sql: &str) {
        let out = Command::new(self.bindir.join("psql"))
            .args(["-X", "-q", "-v", "ON_ERROR_STOP=1", "-h"])
            .arg(&self.dir)
            .args(["-U", "postgres", "-d", dbname, "-c", sql])
            .output()
            .unwrap();
        assert!(out.status.success(), "psql: {}", String::from_utf8_lossy(&out.stderr));
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ =
            self.cmd("pg_ctl").args(["-s", "-m", "immediate", "-D"]).arg(self.dir.join("data")).arg("stop").output();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
