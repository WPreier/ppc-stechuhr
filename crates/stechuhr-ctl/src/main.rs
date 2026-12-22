// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! `stechuhr-ctl` — Verwaltung der PPC-Stechuhr auf dem Host.

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use stechuhr_server::admin;
use stechuhr_server::audit::Verdict;
use stechuhr_server::config::Config;
use stechuhr_server::i18n::{self, op};
use stechuhr_server::rbac::Role;
use stechuhr_server::{db, version};
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(name = "stechuhr-ctl", version = version::VERSION, about = "PPC-Stechuhr Verwaltung")]
struct Args {
    /// Konfigurationsdatei (TOML).
    #[arg(long, global = true, default_value = "/etc/stechuhr/stechuhr.toml")]
    config: PathBuf,
    /// Sprache für Ausgaben: de oder en (sonst STECHUHR_LANG, LC_ALL, LC_MESSAGES, LANG).
    #[arg(long, global = true, value_name = "de|en", value_parser = i18n::OPS_LANGUAGES)]
    lang: Option<String>,
    #[command(subcommand)]
    command: Command,
}

/// Übersetzt Beschreibung und Argumente (Schlüssel `help.<programm>[.<befehl>…][.<argument>]`).
/// Deutsche Texte sind die Doku-Kommentare oben.
fn localize(mut cmd: clap::Command, path: &str, lang: &str) -> clap::Command {
    if let Some(t) = i18n::op_opt(lang, path) {
        cmd = cmd.about(t);
    }
    cmd = cmd.mut_args(|a| match i18n::op_opt(lang, &format!("{path}.{}", a.get_id())) {
        Some(t) => a.help(t),
        None => a,
    });
    let subs: Vec<String> = cmd.get_subcommands().map(|s| s.get_name().to_owned()).collect();
    for s in subs {
        cmd = cmd.mut_subcommand(&s, |c| localize(c, &format!("{path}.{s}"), lang));
    }
    cmd
}

fn parse_args(env: &[&str]) -> Args {
    let lang = i18n::detect_ops_language(std::env::args(), env);
    i18n::set_ops_language(lang);
    let matches = localize(Args::command(), "help.ctl", lang).get_matches();
    Args::from_arg_matches(&matches).unwrap_or_else(|e| e.exit())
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
    let pw = read(&op("cli.new_password", &[]))?;
    if tty && read(&op("cli.repeat_password", &[]))? != pw {
        return Err(op("cli.password_mismatch", &[]));
    }
    if pw.is_empty() {
        return Err(op("cli.password_empty", &[]));
    }
    Ok(pw)
}

fn main() -> ExitCode {
    let args = parse_args(&["STECHUHR_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]);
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
                    println!("{}", op("cli.schema_current", &[("version", &db::latest_version())]));
                } else {
                    println!(
                        "{}",
                        op("cli.migrated", &[("done", &format_args!("{done:?}")), ("version", &db::latest_version())])
                    );
                }
            }
            Command::Status => {
                let s = db::status(&client).await.map_err(|e| e.to_string())?;
                println!(
                    "{}",
                    op(
                        "cli.status",
                        &[
                            ("current", &s.current),
                            ("known", &db::latest_version()),
                            ("pending", &format_args!("{:?}", s.pending)),
                        ]
                    )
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
                        println!("{id} ({})", op(if created { "cli.person_new" } else { "cli.person_existing" }, &[]));
                    }
                    UserCommand::SetPassword { email } => {
                        let pw = read_password()?;
                        let id = admin::set_password(&mut client, &email, &pw).await.map_err(|e| e.to_string())?;
                        println!("{}", op("cli.password_set", &[("id", &id)]));
                    }
                    UserCommand::ResetMfa { email } => {
                        let id = admin::reset_mfa(&mut client, &email).await.map_err(|e| e.to_string())?;
                        println!("{}", op("cli.mfa_reset", &[("id", &id)]));
                    }
                }
            }
            Command::Audit(AuditCommand::Verify { org, system: _ }) => {
                match admin::verify_audit(&mut client, org).await.map_err(|e| e.to_string())? {
                    Verdict::Ok { entries } => println!("{}", op("cli.audit_ok", &[("entries", &entries)])),
                    Verdict::Broken { seq, reason } => {
                        return Err(op("cli.audit_broken", &[("seq", &seq), ("reason", &op(reason, &[]))]));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Jeder Befehl und jedes Argument mit deutschem Hilfetext hat auch einen englischen.
    #[test]
    fn help_is_translated() {
        fn check(cmd: &clap::Command, path: &str) {
            assert!(i18n::op_opt("en", path).is_some(), "{path}");
            for a in cmd.get_arguments().filter(|a| a.get_help().is_some()) {
                let key = format!("{path}.{}", a.get_id());
                assert!(i18n::op_opt("en", &key).is_some(), "{key}");
            }
            for s in cmd.get_subcommands() {
                check(s, &format!("{path}.{}", s.get_name()));
            }
        }
        check(&Args::command(), "help.ctl");
        let help = localize(Args::command(), "help.ctl", "en").render_long_help().to_string();
        assert!(help.contains("Configuration file") && !help.contains("Konfigurationsdatei"), "{help}");
    }
}
