// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! `ppc-time-ctl` — administration of PPC-Time on the host.

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use ppc_time_server::admin;
use ppc_time_server::audit::Verdict;
use ppc_time_server::config::{Config, Secrets};
use ppc_time_server::i18n::{self, op};
use ppc_time_server::mcon::Mailer;
use ppc_time_server::rbac::Role;
use ppc_time_server::{db, mail, version};
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(name = "ppc-time-ctl", version = version::VERSION, about = "PPC-Time administration")]
struct Args {
    /// Configuration file (TOML)
    #[arg(long, global = true, default_value = "/etc/ppc-time/ppc-time.toml")]
    config: PathBuf,
    /// Output language: de or en (otherwise PPC_TIME_LANG, LC_ALL, LC_MESSAGES, LANG)
    #[arg(long, global = true, value_name = "de|en", value_parser = i18n::OPS_LANGUAGES)]
    lang: Option<String>,
    #[command(subcommand)]
    command: Command,
}

/// Translates description and arguments (keys `help.<program>[.<command>…][.<argument>]`).
/// The English texts are the doc comments above and below.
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
    /// Apply pending database migrations (as the owner role, run as root)
    Migrate,
    /// Show the schema state
    Status,
    /// Manage organisations
    #[command(subcommand)]
    Org(OrgCommand),
    /// Manage people. Passwords are read from standard input (never passed as an argument)
    #[command(subcommand)]
    User(UserCommand),
    /// Check the audit hash chain
    #[command(subcommand)]
    Audit(AuditCommand),
    /// Email through M-Con
    #[command(subcommand)]
    Mail(MailCommand),
}

#[derive(Debug, Subcommand)]
enum MailCommand {
    /// Hand a test message over to M-Con with the settings from the configuration
    Test {
        /// Recipient
        #[arg(long)]
        to: String,
        /// Secrets file (TOML)
        #[arg(long, default_value = "/etc/ppc-time/secrets.toml")]
        secrets: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum OrgCommand {
    /// Create an organisation; prints its ID
    Create {
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "Europe/Vienna")]
        time_zone: String,
    },
    /// List all organisations with their IDs
    List,
}

#[derive(Debug, Subcommand)]
enum UserCommand {
    /// Create a person (or use an existing one) and assign them to the organisation with a role
    Add {
        /// ID of the organisation (see `org list`); not needed if there is only one
        #[arg(long)]
        org: Option<Uuid>,
        #[arg(long)]
        email: String,
        #[arg(long)]
        name: String,
        /// owner, admin, manager, member, accountant, kiosk
        #[arg(long, default_value = "member")]
        role: String,
        /// Do not set a password (for example because the person already exists)
        #[arg(long)]
        no_password: bool,
    },
    /// List accounts with organisation, role and state
    List {
        /// Only this organisation (ID, see `org list`)
        #[arg(long)]
        org: Option<Uuid>,
    },
    /// Disable an account: no sign-in, all sessions end; recorded times are kept
    Disable {
        #[arg(long)]
        email: String,
    },
    /// Enable a disabled account again
    Enable {
        #[arg(long)]
        email: String,
    },
    /// Set a new password, remove the lock, end all sessions
    SetPassword {
        #[arg(long)]
        email: String,
    },
    /// Remove the second factor (TOTP), end all sessions
    ResetMfa {
        #[arg(long)]
        email: String,
    },
}

#[derive(Debug, Subcommand)]
enum AuditCommand {
    /// Check the chain of one organisation (--org) or the system chain (--system)
    Verify {
        #[arg(long, conflicts_with = "system", required_unless_present = "system")]
        org: Option<Uuid>,
        #[arg(long)]
        system: bool,
    },
}

/// Reads a password from stdin; in a terminal without echo and with repetition.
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

/// Sends a message directly, without outbox and database, so that every error is visible at once.
async fn test_mail(cfg: &Config, secrets: &std::path::Path, to: &str) -> Result<(), String> {
    if !mail::valid_address(to) {
        return Err(op("err.email", &[]));
    }
    let secrets = Secrets::load(secrets).map_err(|e| e.to_string())?;
    let mailer = Mailer::new(cfg.mail.as_ref(), &secrets)?.ok_or_else(|| op("cli.mail_off", &[]))?;
    let body =
        mail::request_body(&mailer.from, to, "test", "PPC-Time", &op("cli.mail_text", &[("url", &mailer.public_url)]));
    let key = format!("ppc-time:test:{}", Uuid::now_v7());
    let accepted = mailer.send(&key, body).await.map_err(|e| op("cli.mail_refused", &[("error", &e)]))?;
    println!("{}", op("cli.mail_accepted", &[("id", &accepted.id), ("state", &accepted.state)]));
    Ok(())
}

/// Aligned columns with a heading. Control characters in stored texts must not reach the terminal.
fn table(head: &[&str], rows: &[Vec<String>]) -> String {
    let clean = |s: &str| s.chars().map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect::<String>();
    let mut lines = vec![head.iter().map(|k| op(k, &[])).collect::<Vec<_>>()];
    lines.extend(rows.iter().map(|r| r.iter().map(|s| clean(s)).collect()));
    let width = |i: usize| lines.iter().filter_map(|l| l.get(i)).map(|s| s.chars().count()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..head.len()).map(width).collect();
    let line = |l: &Vec<String>| {
        let cells: Vec<String> = l.iter().zip(&widths).map(|(s, w)| format!("{s:<w$}")).collect();
        cells.join("  ").trim_end().to_owned()
    };
    lines.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn account_row(a: admin::AccountInfo) -> Vec<String> {
    let member_state = a.membership.as_ref().map_or("active", |m| m.status.as_str());
    let state = match (a.disabled, member_state) {
        (true, _) => "cli.state.disabled",
        (false, "disabled") => "cli.state.member_disabled",
        (false, "invited") => "cli.state.invited",
        (false, _) => "cli.state.active",
    };
    let (org, role) = a.membership.map_or(("-".into(), "-".into()), |m| (m.org, m.role));
    vec![a.email, a.name, org, role, op(state, &[])]
}

fn main() -> ExitCode {
    let args = parse_args(&["PPC_TIME_LANG", "LC_ALL", "LC_MESSAGES", "LANG"]);
    let cfg = match Config::load(&args.config) {
        Ok(c) => c.config,
        Err(e) => {
            eprintln!("ppc-time-ctl: {e}");
            return ExitCode::FAILURE;
        }
    };
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("ppc-time-ctl: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result = rt.block_on(async {
        if let Command::Mail(MailCommand::Test { to, secrets }) = &args.command {
            return test_mail(&cfg, secrets, to).await;
        }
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
            Command::Org(OrgCommand::List) => {
                db::ensure_current(&client).await.map_err(|e| e.to_string())?;
                let orgs = admin::list_orgs(&mut client).await.map_err(|e| e.to_string())?;
                let state = |s: &str| if s == "active" { "cli.state.active" } else { "cli.state.suspended" };
                let rows: Vec<_> = orgs
                    .into_iter()
                    .map(|o| vec![o.id.to_string(), o.name, o.members.to_string(), op(state(&o.status), &[])])
                    .collect();
                println!("{}", table(&["cli.col.id", "cli.col.name", "cli.col.members", "cli.col.state"], &rows));
            }
            Command::User(cmd) => {
                db::ensure_current(&client).await.map_err(|e| e.to_string())?;
                match cmd {
                    UserCommand::Add { org, email, name, role, no_password } => {
                        let role: Role = role.parse()?;
                        let org = match org {
                            Some(id) => id,
                            None => admin::only_org(&mut client).await.map_err(|e| e.to_string())?,
                        };
                        let pw = if no_password { None } else { Some(read_password()?) };
                        let (id, created) = admin::add_user(&mut client, org, &email, &name, role, pw.as_deref())
                            .await
                            .map_err(|e| e.to_string())?;
                        println!("{id} ({})", op(if created { "cli.person_new" } else { "cli.person_existing" }, &[]));
                    }
                    UserCommand::List { org } => {
                        let users = admin::list_users(&mut client, org).await.map_err(|e| e.to_string())?;
                        let rows: Vec<_> = users.into_iter().map(account_row).collect();
                        let head = ["cli.col.email", "cli.col.name", "cli.col.org", "cli.col.role", "cli.col.state"];
                        println!("{}", table(&head, &rows));
                    }
                    UserCommand::Disable { email } => {
                        let r = admin::set_disabled(&mut client, &email, true).await.map_err(|e| e.to_string())?;
                        let key = if r.changed { "cli.account_disabled" } else { "cli.account_already_disabled" };
                        println!("{}", op(key, &[("id", &r.user)]));
                        for org in &r.ownerless {
                            eprintln!("{}", op("cli.no_owner_left", &[("org", &format_args!("{org:?}"))]));
                        }
                    }
                    UserCommand::Enable { email } => {
                        let r = admin::set_disabled(&mut client, &email, false).await.map_err(|e| e.to_string())?;
                        let key = if r.changed { "cli.account_enabled" } else { "cli.account_already_enabled" };
                        println!("{}", op(key, &[("id", &r.user)]));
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
            Command::Mail(_) => {} // handled above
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
            eprintln!("ppc-time-ctl: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_as_table() {
        let row = |name: &str, disabled, membership: Option<(&str, &str)>| {
            account_row(admin::AccountInfo {
                email: "a@b.at".into(),
                name: name.into(),
                disabled,
                membership: membership.map(|(role, status)| admin::MembershipInfo {
                    org: "PPC".into(),
                    role: role.into(),
                    status: status.into(),
                }),
            })
        };
        let rows = [
            row("Jürgen", false, Some(("owner", "active"))),
            row("Eve\u{1b}[2J", true, Some(("member", "active"))),
            row("Bo", false, Some(("member", "disabled"))),
            row("Cy", false, None),
        ];
        let text = table(&["cli.col.email", "cli.col.name", "cli.col.org", "cli.col.role", "cli.col.state"], &rows);
        assert!(!text.contains('\u{1b}'), "{text:?}");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 5);
        assert!(lines[2].ends_with(&op("cli.state.disabled", &[])), "{text}");
        assert!(lines[3].ends_with(&op("cli.state.member_disabled", &[])), "{text}");
        let column = |l: &str, s: &str| l.split(s).next().unwrap().chars().count();
        assert_eq!(column(lines[1], "PPC"), column(lines[2], "PPC"), "{text}");
    }

    /// Every command and every argument with an English help text also has a German one.
    #[test]
    fn help_is_translated() {
        fn check(cmd: &clap::Command, path: &str) {
            assert!(i18n::op_opt("de", path).is_some(), "{path}");
            for a in cmd.get_arguments().filter(|a| a.get_help().is_some()) {
                let key = format!("{path}.{}", a.get_id());
                assert!(i18n::op_opt("de", &key).is_some(), "{key}");
            }
            for s in cmd.get_subcommands() {
                check(s, &format!("{path}.{}", s.get_name()));
            }
        }
        check(&Args::command(), "help.ctl");
        let help = localize(Args::command(), "help.ctl", "de").render_long_help().to_string();
        assert!(help.contains("Konfigurationsdatei") && !help.contains("Configuration file"), "{help}");
    }
}
