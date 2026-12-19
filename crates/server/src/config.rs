// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Konfiguration (TOML, ADR-0003). Fail-closed: unbekannte Felder, falsche Typen,
//! ungültige Werte oder unsichere Dateirechte verhindern den Start bzw. den Reload.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::net::{self, Allowlist, Cidr};
use crate::version::CONFIG_SCHEMA_VERSION;

/// Eingebettete Standardkonfiguration (`--resetconfig`).
pub const DEFAULT_CONFIG: &str = include_str!("../../../configs/stechuhr.toml.example");

/// Mindestlänge für Secrets in Bytes.
pub const MIN_SECRET_LEN: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{path}: kann nicht gelesen werden: {source}")]
    Read { path: PathBuf, source: std::io::Error },
    #[error("{path}: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("{path}: {message}")]
    Invalid { path: PathBuf, message: String },
    #[error("{path}: unsichere Dateirechte {mode:o}; erlaubt ist höchstens 0640 (keine Rechte für andere)")]
    Permissions { path: PathBuf, mode: u32 },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub schema_version: u32,
    pub server: ServerConfig,
    pub trust: TrustConfig,
    pub database: DatabaseConfig,
    #[serde(default)]
    pub auth: AuthConfig,
    #[serde(default)]
    pub log: LogConfig,
}

/// Anmeldung und Sessions. Alle Felder haben sichere Standardwerte.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AuthConfig {
    /// Browser-Session: absolute Lebensdauer und Leerlauf-Grenze.
    pub web_session_hours: u32,
    pub web_idle_minutes: u32,
    /// Mobile App: absolute Lebensdauer und Leerlauf-Grenze.
    pub app_session_days: u32,
    pub app_idle_days: u32,
    /// Fehlversuche bis zur Sperre und Dauer der ersten Sperre (verdoppelt sich je weiterem Fehlversuch, höchstens 24 h).
    pub max_failed_logins: u32,
    pub lockout_minutes: u32,
    /// Anmeldeversuche je Client-IP und Minute.
    pub login_attempts_per_minute: u32,
    /// Aussteller-Name in Authenticator-Apps.
    pub totp_issuer: String,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            web_session_hours: 12,
            web_idle_minutes: 120,
            app_session_days: 90,
            app_idle_days: 30,
            max_failed_logins: 5,
            lockout_minutes: 15,
            login_attempts_per_minute: 10,
            totp_issuer: "PPC Stechuhr".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// Öffentliche API, erreichbar nur über SeDat.
    pub listen: SocketAddr,
    /// Health, Readiness, Version, Metriken; nur Loopback/intern.
    pub admin_listen: SocketAddr,
    #[serde(default = "default_max_connections")]
    pub max_connections: usize,
    #[serde(default = "default_header_timeout")]
    pub header_timeout_secs: u64,
    #[serde(default = "default_request_timeout")]
    pub request_timeout_secs: u64,
    #[serde(default = "default_max_header_bytes")]
    pub max_header_bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    /// PROXY v1/v2 oder plain HTTP von erlaubten Peers.
    Auto,
    /// Jede Verbindung muss mit einem PROXY-Header beginnen.
    Required,
    /// Kein PROXY-Protokoll; Client-IP ist die Socket-Adresse.
    Off,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustConfig {
    pub allowed_peers: Vec<String>,
    pub proxy_protocol: ProxyMode,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseConfig {
    /// Verzeichnis des PostgreSQL-Unix-Sockets. TCP wird nicht unterstützt (ADR-0002).
    pub socket_dir: PathBuf,
    pub name: String,
    pub app_role: String,
    pub owner_role: String,
    #[serde(default = "default_pool_size")]
    pub pool_size: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    #[default]
    Json,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogConfig {
    #[serde(default)]
    pub level: LogLevel,
    #[serde(default)]
    pub format: LogFormat,
}

fn default_max_connections() -> usize {
    1024
}
fn default_header_timeout() -> u64 {
    10
}
fn default_request_timeout() -> u64 {
    30
}
fn default_max_header_bytes() -> usize {
    16 * 1024
}
fn default_pool_size() -> usize {
    16
}

/// Geheimnisse aus `secrets.toml`.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Secrets {
    /// Bearer-Token für `/metrics` und Admin-Endpunkte.
    pub admin_token: String,
    /// 32 Byte als 64 Hex-Zeichen: verschlüsselt TOTP-Secrets in der Datenbank.
    /// Verlust bedeutet: alle Personen müssen TOTP neu einrichten.
    data_key: String,
    #[serde(skip)]
    key: Option<crate::crypto::DataKey>,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets { admin_token: <redacted>, data_key: <redacted> }")
    }
}

/// Geprüfte, betriebsbereite Konfiguration.
#[derive(Debug, Clone)]
pub struct Validated {
    pub config: Config,
    pub peers: Allowlist,
}

impl Config {
    /// Liest und prüft eine Konfigurationsdatei.
    pub fn load(path: &Path) -> Result<Validated, ConfigError> {
        let text = read_file(path)?;
        Self::parse(&text, path)
    }

    /// Parst und prüft Text; `path` dient nur den Fehlermeldungen.
    pub fn parse(text: &str, path: &Path) -> Result<Validated, ConfigError> {
        let config: Config = toml::from_str(text)
            .map_err(|e| ConfigError::Parse { path: path.to_owned(), message: e.to_string().trim_end().to_owned() })?;
        config.validate(path)
    }

    fn validate(self, path: &Path) -> Result<Validated, ConfigError> {
        let invalid = |message: String| ConfigError::Invalid { path: path.to_owned(), message };
        if self.schema_version != CONFIG_SCHEMA_VERSION {
            return Err(invalid(format!(
                "schema_version = {} wird nicht unterstützt (erwartet {CONFIG_SCHEMA_VERSION})",
                self.schema_version
            )));
        }
        for (key, addr) in [("server.listen", self.server.listen), ("server.admin_listen", self.server.admin_listen)] {
            if !net::is_allowed_bind(addr.ip()) {
                return Err(invalid(format!(
                    "{key} = {addr}: nur Loopback-, private oder Link-Local-Adressen sind erlaubt"
                )));
            }
            if addr.port() == 0 {
                return Err(invalid(format!("{key} = {addr}: Port 0 ist nicht erlaubt")));
            }
        }
        if self.server.listen == self.server.admin_listen {
            return Err(invalid("server.listen und server.admin_listen müssen verschieden sein".into()));
        }
        check_range(&invalid, "server.max_connections", self.server.max_connections, 1, 65_536)?;
        check_range(&invalid, "server.header_timeout_secs", self.server.header_timeout_secs, 1, 120)?;
        check_range(&invalid, "server.request_timeout_secs", self.server.request_timeout_secs, 1, 600)?;
        check_range(&invalid, "server.max_header_bytes", self.server.max_header_bytes, 8192, 65_536)?;
        check_range(&invalid, "database.pool_size", self.database.pool_size, 1, 256)?;
        let a = &self.auth;
        check_range(&invalid, "auth.web_session_hours", a.web_session_hours, 1, 24 * 7)?;
        check_range(&invalid, "auth.web_idle_minutes", a.web_idle_minutes, 5, 24 * 60)?;
        check_range(&invalid, "auth.app_session_days", a.app_session_days, 1, 365)?;
        check_range(&invalid, "auth.app_idle_days", a.app_idle_days, 1, 365)?;
        check_range(&invalid, "auth.max_failed_logins", a.max_failed_logins, 3, 20)?;
        check_range(&invalid, "auth.lockout_minutes", a.lockout_minutes, 1, 24 * 60)?;
        check_range(&invalid, "auth.login_attempts_per_minute", a.login_attempts_per_minute, 1, 1000)?;
        if a.totp_issuer.is_empty() || a.totp_issuer.len() > 64 || a.totp_issuer.contains(':') {
            return Err(invalid("auth.totp_issuer: 1–64 Zeichen, kein Doppelpunkt".into()));
        }

        if self.trust.allowed_peers.is_empty() {
            return Err(invalid("trust.allowed_peers darf nicht leer sein".into()));
        }
        let mut cidrs = Vec::with_capacity(self.trust.allowed_peers.len());
        for p in &self.trust.allowed_peers {
            let cidr: Cidr = p.parse().map_err(|e| invalid(format!("trust.allowed_peers: {e}")))?;
            cidrs.push(cidr);
        }

        if !self.database.socket_dir.is_absolute() {
            return Err(invalid("database.socket_dir muss ein absoluter Pfad sein".into()));
        }
        for (key, v) in [
            ("database.name", &self.database.name),
            ("database.app_role", &self.database.app_role),
            ("database.owner_role", &self.database.owner_role),
        ] {
            if !is_identifier(v) {
                return Err(invalid(format!("{key} = {v:?}: erlaubt sind a-z, 0-9 und _, 1–63 Zeichen")));
            }
        }
        if self.database.app_role == self.database.owner_role {
            return Err(invalid("database.app_role und database.owner_role müssen verschieden sein".into()));
        }
        Ok(Validated { peers: Allowlist::new(cidrs), config: self })
    }
}

fn check_range<T: PartialOrd + std::fmt::Display>(
    invalid: &impl Fn(String) -> ConfigError,
    key: &str,
    v: T,
    min: T,
    max: T,
) -> Result<(), ConfigError> {
    if v < min || v > max {
        return Err(invalid(format!("{key} = {v} liegt außerhalb von {min}..={max}")));
    }
    Ok(())
}

fn is_identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !s.as_bytes()[0].is_ascii_digit()
}

impl Secrets {
    /// Liest `secrets.toml`; die Datei darf für „andere“ keine Rechte haben.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        check_private(path)?;
        let text = read_file(path)?;
        Self::parse(&text, path)
    }

    pub fn parse(text: &str, path: &Path) -> Result<Self, ConfigError> {
        // Keine Zitate aus der Datei in Fehlermeldungen: sie könnten Secrets enthalten.
        let s: Secrets = toml::from_str(text).map_err(|e| {
            // Nur der Name eines fehlenden Feldes wird genannt, nie Inhalte der Datei.
            let msg = e.message();
            let missing = msg
                .strip_prefix("missing field `")
                .and_then(|r| r.split('`').next())
                .filter(|f| matches!(*f, "admin_token" | "data_key"));
            ConfigError::Parse {
                path: path.to_owned(),
                message: missing.map_or_else(
                    || "ungültig (Feldnamen und Typen prüfen)".to_owned(),
                    |f| format!("Pflichtfeld {f} fehlt"),
                ),
            }
        })?;
        let invalid = |message: String| ConfigError::Invalid { path: path.to_owned(), message };
        let mut s = s;
        if s.admin_token.len() < MIN_SECRET_LEN {
            return Err(invalid(format!("admin_token muss mindestens {MIN_SECRET_LEN} Zeichen lang sein")));
        }
        let key: [u8; 32] = crate::crypto::hex_decode(&s.data_key)
            .ok()
            .and_then(|k| k.try_into().ok())
            .ok_or_else(|| invalid("data_key muss genau 64 Hex-Zeichen (32 Byte) haben".into()))?;
        if key.iter().all(|&b| b == key[0]) {
            return Err(invalid("data_key ist kein Zufallswert".into()));
        }
        s.data_key.clear();
        s.key = Some(crate::crypto::DataKey::new(key));
        Ok(s)
    }

    /// Schlüssel für verschlüsselte Spalten (nach erfolgreichem `parse` immer vorhanden).
    #[must_use]
    pub fn data_key(&self) -> Option<&crate::crypto::DataKey> {
        self.key.as_ref()
    }
}

fn read_file(path: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(path).map_err(|source| ConfigError::Read { path: path.to_owned(), source })
}

#[cfg(unix)]
fn check_private(path: &Path) -> Result<(), ConfigError> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).map_err(|source| ConfigError::Read { path: path.to_owned(), source })?;
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o037 != 0 {
        return Err(ConfigError::Permissions { path: path.to_owned(), mode });
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private(_path: &Path) -> Result<(), ConfigError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Validated, ConfigError> {
        Config::parse(text, Path::new("test.toml"))
    }

    #[test]
    fn default_config_is_valid() {
        let v = parse(DEFAULT_CONFIG).unwrap();
        assert_eq!(v.config.server.listen.port(), 8720);
        assert!(v.peers.allows("127.0.0.1".parse().unwrap()));
        assert!(!v.peers.allows("10.0.0.1".parse().unwrap()));
    }

    #[test]
    fn unknown_field_reports_line() {
        let text = DEFAULT_CONFIG.replace("[server]", "[server]\nlisten_tls = \"x\"");
        let err = parse(&text).unwrap_err().to_string();
        assert!(err.contains("listen_tls"), "{err}");
        assert!(err.contains("line"), "{err}");
    }

    #[test]
    fn public_bind_is_rejected() {
        let text = DEFAULT_CONFIG.replace("listen = \"127.0.0.1:8720\"", "listen = \"0.0.0.0:8720\"");
        assert!(parse(&text).unwrap_err().to_string().contains("server.listen"));
    }

    #[test]
    fn wrong_schema_is_rejected() {
        let text = DEFAULT_CONFIG.replace("schema_version = 1", "schema_version = 2");
        assert!(parse(&text).unwrap_err().to_string().contains("schema_version"));
    }

    #[test]
    fn bad_identifiers_are_rejected() {
        let text = DEFAULT_CONFIG.replace("name = \"stechuhr\"", "name = \"stechuhr; drop\"");
        assert!(parse(&text).unwrap_err().to_string().contains("database.name"));
        let text = DEFAULT_CONFIG.replace("owner_role = \"stechuhr_owner\"", "owner_role = \"stechuhr_app\"");
        assert!(parse(&text).is_err());
    }

    #[test]
    fn secrets_need_length_and_do_not_leak() {
        let p = Path::new("secrets.toml");
        let key = "0123456789abcdef".repeat(4);
        assert!(Secrets::parse(&format!("admin_token = \"short\"\ndata_key = \"{key}\""), p).is_err());
        let err = Secrets::parse("admin_token = 42 # geheim", p).unwrap_err().to_string();
        assert!(!err.contains("geheim"));
        let tok = "a".repeat(32);
        let err = Secrets::parse(&format!("admin_token = \"{tok}\""), p).unwrap_err().to_string();
        assert!(err.contains("Pflichtfeld data_key fehlt"), "{err}");
        assert!(Secrets::parse(&format!("admin_token = \"{tok}\"\ndata_key = \"abcd\""), p).is_err());
        let zeros = "0".repeat(64);
        assert!(Secrets::parse(&format!("admin_token = \"{tok}\"\ndata_key = \"{zeros}\""), p).is_err());
        let ok = Secrets::parse(&format!("admin_token = \"{tok}\"\ndata_key = \"{key}\""), p).unwrap();
        assert!(!format!("{ok:?}").contains("aaaa"));
        assert!(ok.data_key().is_some());
    }
}
