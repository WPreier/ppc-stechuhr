// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! `stechuhrd` — Daemon der PPC-Stechuhr.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use stechuhr_server::config::{self, Config, LogFormat, LogLevel, Secrets};
use stechuhr_server::http::{self, AppState, Listener, Runtime};
use stechuhr_server::{db, sdnotify, version};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;

#[derive(Debug, Parser)]
#[command(name = "stechuhrd", version = version::VERSION, about = "PPC-Stechuhr Daemon")]
struct Args {
    /// Konfigurationsdatei (TOML).
    #[arg(long, default_value = "/etc/stechuhr/stechuhr.toml")]
    config: PathBuf,
    /// Secrets-Datei (TOML, höchstens 0640).
    #[arg(long, default_value = "/etc/stechuhr/secrets.toml")]
    secrets: PathBuf,
    /// Konfiguration und Secrets prüfen und beenden.
    #[arg(long)]
    validate: bool,
    /// Eingebettete Standardkonfiguration nach --config schreiben (nur wenn die Datei fehlt).
    #[arg(long)]
    resetconfig: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    if args.resetconfig {
        return reset_config(&args.config);
    }
    let (cfg, secrets) = match load(&args.config, &args.secrets) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("stechuhrd: {e}");
            return ExitCode::FAILURE;
        }
    };
    if args.validate {
        println!("ok: {} ist gültig (Schema {})", args.config.display(), version::CONFIG_SCHEMA_VERSION);
        return ExitCode::SUCCESS;
    }
    init_logging(cfg.config.log.level, cfg.config.log.format);
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("stechuhrd: Laufzeit kann nicht gestartet werden: {e}");
            return ExitCode::FAILURE;
        }
    };
    match rt.block_on(run(args, cfg, secrets)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "Abbruch");
            eprintln!("stechuhrd: {e}");
            ExitCode::FAILURE
        }
    }
}

fn load(config: &Path, secrets: &Path) -> Result<(config::Validated, Secrets), config::ConfigError> {
    Ok((Config::load(config)?, Secrets::load(secrets)?))
}

fn reset_config(path: &Path) -> ExitCode {
    use std::io::Write;
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(path);
    match file.and_then(|mut f| f.write_all(config::DEFAULT_CONFIG.as_bytes())) {
        Ok(()) => {
            println!("Standardkonfiguration geschrieben: {}", path.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("stechuhrd: {} nicht geschrieben (existiert sie schon?): {e}", path.display());
            ExitCode::FAILURE
        }
    }
}

fn init_logging(level: LogLevel, format: LogFormat) {
    let level = match level {
        LogLevel::Error => tracing::Level::ERROR,
        LogLevel::Warn => tracing::Level::WARN,
        LogLevel::Info => tracing::Level::INFO,
        LogLevel::Debug => tracing::Level::DEBUG,
    };
    let builder = tracing_subscriber::fmt().with_max_level(level).with_target(false).with_ansi(false);
    match format {
        LogFormat::Json => builder.json().flatten_event(true).init(),
        LogFormat::Text => builder.init(),
    }
}

async fn run(args: Args, cfg: config::Validated, secrets: Secrets) -> Result<(), String> {
    let server = cfg.config.server.clone();
    let pool = db::app_pool(&cfg.config.database).map_err(|e| e.to_string())?;
    // Fail-closed: ohne erreichbare DB oder mit ausstehenden Migrationen kein Start.
    {
        let client = pool.get().await.map_err(|e| format!("Datenbank nicht erreichbar: {e}"))?;
        let v = db::ensure_current(&client).await.map_err(|e| e.to_string())?;
        tracing::info!(db_schema = v, "Datenbankschema aktuell");
    }
    let public = TcpListener::bind(server.listen).await.map_err(|e| format!("{}: {e}", server.listen))?;
    let admin = TcpListener::bind(server.admin_listen).await.map_err(|e| format!("{}: {e}", server.admin_listen))?;
    let state = Arc::new(AppState::new(Runtime { config: cfg, secrets }, Some(pool)));
    let (stop_tx, stop_rx) = watch::channel(false);
    let drain = Duration::from_secs(10);
    let tasks = [
        tokio::spawn(http::serve(public, Listener::Public, Arc::clone(&state), stop_rx.clone(), drain)),
        tokio::spawn(http::serve(admin, Listener::Admin, Arc::clone(&state), stop_rx.clone(), drain)),
    ];
    tracing::info!(version = version::VERSION, listen = %server.listen, admin = %server.admin_listen, "gestartet");
    sdnotify::notify("READY=1\nSTATUS=bereit");
    if let Some(every) = sdnotify::watchdog_interval() {
        tokio::spawn(async move {
            let mut t = tokio::time::interval(every);
            loop {
                t.tick().await;
                sdnotify::notify("WATCHDOG=1");
            }
        });
    }

    let mut term = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    let mut int = signal(SignalKind::interrupt()).map_err(|e| e.to_string())?;
    let mut hup = signal(SignalKind::hangup()).map_err(|e| e.to_string())?;
    loop {
        tokio::select! {
            _ = term.recv() => break,
            _ = int.recv() => break,
            _ = hup.recv() => reload(&args, &state),
        }
    }
    tracing::info!("beende");
    sdnotify::notify("STOPPING=1");
    let _ = stop_tx.send(true);
    for t in tasks {
        let _ = t.await;
    }
    Ok(())
}

/// Lädt Konfiguration und Secrets neu. Bei Fehlern bleibt die alte Konfiguration aktiv.
fn reload(args: &Args, state: &AppState) {
    sdnotify::notify("RELOADING=1");
    match load(&args.config, &args.secrets) {
        Ok((cfg, secrets)) => {
            let old = state.runtime.load();
            let o = &old.config.config;
            let n = &cfg.config;
            if o.server.listen != n.server.listen
                || o.server.admin_listen != n.server.admin_listen
                || o.server.max_connections != n.server.max_connections
                || o.database.socket_dir != n.database.socket_dir
                || o.database.name != n.database.name
                || o.database.app_role != n.database.app_role
            {
                tracing::warn!("Listen-Adressen, Verbindungslimit und Datenbank ändern sich erst nach Neustart");
            }
            state.runtime.store(Arc::new(Runtime { config: cfg, secrets }));
            tracing::info!("Konfiguration neu geladen");
        }
        Err(e) => tracing::error!(error = %e, "Reload verworfen, alte Konfiguration bleibt aktiv"),
    }
    sdnotify::notify("READY=1");
}
