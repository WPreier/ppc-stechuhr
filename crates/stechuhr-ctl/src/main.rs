// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! `stechuhr-ctl` — Verwaltung der PPC-Stechuhr auf dem Host.

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use stechuhr_server::admin;
use stechuhr_server::audit::Verdict;
use stechuhr_server::config::Config;
use stechuhr_server::rbac::Role;
use stechuhr_server::{db, version};
use uuid::Uuid;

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
    /// Mandanten verwalten.
    #[command(subcommand)]
    Org(OrgCommand),
    /// Personen verwalten. Passwörter werden von der Standardeingabe gelesen (nie als Argument).
    #[command(subcommand)]
    User(UserCommand),
    /// Audit-Hash-Kette prüfen.
    #[command(subcommand)]
    Audit(AuditCommand),
}

#[derive(Debug, Subcommand)]
enum OrgCommand {
    /// Mandanten anlegen; gibt die ID aus.
    Create {
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "Europe/Vienna")]
        time_zone: String,
    },
}

#[derive(Debug, Subcommand)]
enum UserCommand {
    /// Person anlegen (oder bestehende) und dem Mandanten mit einer Rolle zuordnen.
    Add {
        #[arg(long)]
        org: Uuid,
        #[arg(long)]
        email: String,
        #[arg(long)]
        name: String,
        /// owner, admin, manager, member, accountant, kiosk
        #[arg(long, default_value = "member")]
        role: String,
        /// Kein Passwort setzen (z. B. weil die Person schon existiert).
        #[arg(long)]
        no_password: bool,
    },
    /// Passwort neu setzen, Sperre aufheben, alle Sessions beenden.
    SetPassword {
        #[arg(long)]
        email: String,
    },
    /// Zweiten Faktor (TOTP) entfernen, alle Sessions beenden.
    ResetMfa {
        #[arg(long)]
        email: String,
    },
}

#[derive(Debug, Subcommand)]
enum AuditCommand {
    /// Kette eines Mandanten (--org) oder die System-Kette (--system) prüfen.
    Verify {
        #[arg(long, conflicts_with = "system", required_unless_present = "system")]
        org: Option<Uuid>,
        #[arg(long)]
        system: bool,
    },
}

/// Liest ein Passwort von stdin; im Terminal ohne Echo und mit Wiederholung.
fn read_password() -> Result<String, String> {
    let stdin = std::io::stdin();
    let tty = stdin.is_terminal();
    let read = |prompt: &str| -> Result<String, String> {
        if tty {
            eprint!("{prompt}");
            let _ = std::io::stderr().flush();
            let _ = std::process::Command::new("stty").arg("-echo").status();
        }
        let mut line = String::new();
        let r = stdin.lock().read_line(&mut line);
        if tty {
            let _ = std::process::Command::new("stty").arg("echo").status();
            eprintln!();
        }
        r.map_err(|e| e.to_string())?;
        Ok(line.trim_end_matches(['\r', '\n']).to_owned())
    };
    let pw = read("Neues Passwort: ")?;
    if tty && read("Wiederholen: ")? != pw {
        return Err("Passwörter stimmen nicht überein".into());
    }
    if pw.is_empty() {
        return Err("leeres Passwort".into());
    }
    Ok(pw)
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
        let mut client = db::connect(&cfg.database, &cfg.database.owner_role).await.map_err(|e| e.to_string())?;
        match args.command {
            Command::Migrate => {
                let done = db::migrate(&mut client).await.map_err(|e| e.to_string())?;
                if done.is_empty() {
                    println!("Schema ist aktuell (Version {}).", db::latest_version());
                } else {
                    println!("Eingespielt: {done:?}. Schema-Version jetzt {}.", db::latest_version());
                }
            }
            Command::Status => {
                let s = db::status(&client).await.map_err(|e| e.to_string())?;
                println!(
                    "Schema-Version {} · Programm kennt {} · ausstehend {:?}",
                    s.current,
                    db::latest_version(),
                    s.pending
                );
            }
            Command::Org(OrgCommand::Create { name, time_zone }) => {
                db::ensure_current(&client).await.map_err(|e| e.to_string())?;
                let id = admin::create_org(&mut client, &name, &time_zone).await.map_err(|e| e.to_string())?;
                println!("{id}");
            }
            Command::User(cmd) => {
                db::ensure_current(&client).await.map_err(|e| e.to_string())?;
                match cmd {
                    UserCommand::Add { org, email, name, role, no_password } => {
                        let role: Role = role.parse()?;
                        let pw = if no_password { None } else { Some(read_password()?) };
                        let (id, created) = admin::add_user(&mut client, org, &email, &name, role, pw.as_deref())
                            .await
                            .map_err(|e| e.to_string())?;
                        println!("{id} ({})", if created { "neu angelegt" } else { "bestehende Person" });
                    }
                    UserCommand::SetPassword { email } => {
                        let pw = read_password()?;
                        let id = admin::set_password(&mut client, &email, &pw).await.map_err(|e| e.to_string())?;
                        println!("{id}: Passwort gesetzt, Sperre aufgehoben, Sessions beendet");
                    }
                    UserCommand::ResetMfa { email } => {
                        let id = admin::reset_mfa(&mut client, &email).await.map_err(|e| e.to_string())?;
                        println!("{id}: TOTP entfernt, Sessions beendet");
                    }
                }
            }
            Command::Audit(AuditCommand::Verify { org, system: _ }) => {
                match admin::verify_audit(&mut client, org).await.map_err(|e| e.to_string())? {
                    Verdict::Ok { entries } => println!("ok: {entries} Einträge, Kette lückenlos"),
                    Verdict::Broken { seq, reason } => {
                        return Err(format!("Audit-Kette gebrochen bei seq {seq}: {reason}"));
                    }
                }
            }
        }
        Ok::<_, String>(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("stechuhr-ctl: {e}");
            ExitCode::FAILURE
        }
    }
}
