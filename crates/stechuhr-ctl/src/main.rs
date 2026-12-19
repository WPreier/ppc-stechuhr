// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! `stechuhr-ctl` — Verwaltung der PPC-Stechuhr auf dem Host.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use stechuhr_server::config::Config;
use stechuhr_server::{db, version};

#[derive(Debug, Parser)]
#[command(name = "stechuhr-ctl", version = version::VERSION, about = "PPC-Stechuhr Verwaltung")]
struct Args {
    /// Konfigurationsdatei (TOML).
    #[arg(long, global = true, default_value = "/etc/stechuhr/stechuhr.toml")]
    config: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Ausstehende Datenbank-Migrationen einspielen (als Eigentümer-Rolle, Aufruf als root).
    Migrate,
    /// Schema-Stand anzeigen.
    Status,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let cfg = match Config::load(&args.config) {
        Ok(c) => c.config,
        Err(e) => {
            eprintln!("stechuhr-ctl: {e}");
            return ExitCode::FAILURE;
        }
    };
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("stechuhr-ctl: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result = rt.block_on(async {
        let mut client = db::connect(&cfg.database, &cfg.database.owner_role).await?;
        match args.command {
            Command::Migrate => {
                let done = db::migrate(&mut client).await?;
                if done.is_empty() {
                    println!("Schema ist aktuell (Version {}).", db::latest_version());
                } else {
                    println!("Eingespielt: {done:?}. Schema-Version jetzt {}.", db::latest_version());
                }
            }
            Command::Status => {
                let s = db::status(&client).await?;
                println!(
                    "Schema-Version {} · Programm kennt {} · ausstehend {:?}",
                    s.current,
                    db::latest_version(),
                    s.pending
                );
            }
        }
        Ok::<_, db::DbError>(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("stechuhr-ctl: {e}");
            ExitCode::FAILURE
        }
    }
}
