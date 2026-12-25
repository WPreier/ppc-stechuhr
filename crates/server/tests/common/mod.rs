// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Test helper: starts a private PostgreSQL cluster in a temporary directory
//! (Unix socket only, no TCP ports) and creates roles and database as in the
//! runbook. Needs `initdb`/`pg_ctl` (package `postgresql`).
//! `PPC_TIME_PG_BINDIR` overrides the search for the bin directory.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use ppc_time_server::config::DatabaseConfig;

pub struct TestDb {
    pub dir: PathBuf,
    pub cfg: DatabaseConfig,
    bindir: PathBuf,
    as_postgres: bool,
}

fn bindir() -> PathBuf {
    if let Some(d) = std::env::var_os("PPC_TIME_PG_BINDIR") {
        return PathBuf::from(d);
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir("/usr/lib/postgresql")
        .expect("PostgreSQL server not installed (/usr/lib/postgresql is missing); set PPC_TIME_PG_BINDIR")
        .filter_map(Result::ok)
        .map(|e| e.path().join("bin"))
        .filter(|p| p.join("initdb").exists())
        .collect();
    found.sort();
    found.pop().expect("no initdb found")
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
        let dir = PathBuf::from(format!("/tmp/ppct-pg-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let as_postgres = is_root();
        if as_postgres {
            Command::new("chmod").arg("0777").arg(&dir).status().unwrap();
        }
        let db = Self {
            cfg: DatabaseConfig {
                socket_dir: dir.clone(),
                name: "ppc_time".into(),
                app_role: "ppc_time_app".into(),
                owner_role: "ppc_time_owner".into(),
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
        db.psql("postgres", "CREATE ROLE ppc_time_owner LOGIN; CREATE ROLE ppc_time_app LOGIN;");
        db.psql("postgres", "CREATE DATABASE ppc_time OWNER ppc_time_owner TEMPLATE template0;");
        db.psql(
            "ppc_time",
            "REVOKE ALL ON DATABASE ppc_time FROM PUBLIC; GRANT CONNECT ON DATABASE ppc_time TO ppc_time_app;
             ALTER SCHEMA public OWNER TO ppc_time_owner; REVOKE ALL ON SCHEMA public FROM PUBLIC;
             GRANT USAGE ON SCHEMA public TO ppc_time_app;",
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
