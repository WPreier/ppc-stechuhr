// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Configuration (TOML, ADR-0003). Fail-closed: unknown fields, wrong types,
//! invalid values or unsafe file permissions prevent the start or the reload.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::i18n::op;
use crate::net::{self, Allowlist, Cidr};
use crate::version::CONFIG_SCHEMA_VERSION;

/// Embedded default configuration (`--resetconfig`).
pub const DEFAULT_CONFIG: &str = include_str!("../../../configs/ppc-time.toml.example");

/// Minimum length of secrets in bytes.
pub const MIN_SECRET_LEN: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{}", op("err.unreadable", &[("path", &path.display()), ("error", source)]))]
    Read { path: PathBuf, source: std::io::Error },
    #[error("{path}: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("{path}: {message}")]
    Invalid { path: PathBuf, message: String },
    #[error("{}", op("err.permissions", &[("path", &path.display()), ("mode", &format_args!("{mode:o}"))]))]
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
    /// Without this section nothing is sent by email.
    #[serde(default)]
    pub mail: Option<MailConfig>,
}

/// Sending emails through M-Con (docs/INTEGRATIONS.md, section 3).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailConfig {
    /// Public API of M-Con: `https://`, or `http://` with a literal loopback address.
    pub base_url: String,
    /// Sender; has to be in `allowed_from` of the client in M-Con.
    pub from: String,
    /// Address of the web interface, for the links in the messages.
    pub public_url: String,
    /// Name of the client in M-Con.
    #[serde(default = "default_key_id")]
    pub key_id: String,
    /// Address for delivery reports exactly as in M-Con; default: `public_url` + `/api/v1/hooks/mcon`.
    #[serde(default)]
    pub webhook_url: Option<String>,
    /// Trusted certificate authorities (PEM) for `https://`.
    #[serde(default = "default_ca_file")]
    pub ca_file: PathBuf,
}

fn default_key_id() -> String {
    "ppc-time".to_owned()
}
fn default_ca_file() -> PathBuf {
    PathBuf::from("/etc/ssl/certs/ca-certificates.crt")
}

/// Sign-in and sessions. All fields have safe defaults.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AuthConfig {
    /// Browser session: absolute lifetime and idle limit.
    pub web_session_hours: u32,
    pub web_idle_minutes: u32,
    /// Mobile app: absolute lifetime and idle limit.
    pub app_session_days: u32,
    pub app_idle_days: u32,
    /// Failed attempts until the lock and length of the first lock (doubles with each further failure, 24 h at most).
    pub max_failed_logins: u32,
    pub lockout_minutes: u32,
    /// Sign-in attempts per client IP and minute.
    pub login_attempts_per_minute: u32,
    /// Issuer name in authenticator apps.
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
            totp_issuer: "PPC-Time".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// Public API, reachable only through SeDat.
    pub listen: SocketAddr,
    /// Health, readiness, version, metrics; loopback/internal only.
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
    /// PROXY v1/v2 or plain HTTP from allowed peers.
    Auto,
    /// Every connection must start with a PROXY header.
    Required,
    /// No PROXY protocol; the client IP is the socket address.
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
    /// Directory of the PostgreSQL Unix socket. TCP is not supported (ADR-0002).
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

/// Secrets from `secrets.toml`.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Secrets {
    /// Bearer token for `/metrics` and admin endpoints.
    pub admin_token: String,
    /// 32 bytes as 64 hex characters: encrypts TOTP secrets in the database.
    /// Losing it means everyone has to set up TOTP again.
    data_key: String,
    /// HMAC secret of the client in M-Con. Without it nothing is sent by email.
    #[serde(default)]
    mcon_secret: Option<String>,
    /// Webhook secret of the client in M-Con. Without it there are no delivery reports.
    #[serde(default)]
    mcon_webhook_secret: Option<String>,
    #[serde(skip)]
    key: Option<crate::crypto::DataKey>,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets { <redacted> }")
    }
}

/// Checked configuration, ready for use.
#[derive(Debug, Clone)]
pub struct Validated {
    pub config: Config,
    pub peers: Allowlist,
}

impl Config {
    /// Reads and checks a configuration file.
    pub fn load(path: &Path) -> Result<Validated, ConfigError> {
        let text = read_file(path)?;
        Self::parse(&text, path)
    }

    /// Parses and checks text; `path` is only used in error messages.
    pub fn parse(text: &str, path: &Path) -> Result<Validated, ConfigError> {
        let config: Config = toml::from_str(text)
            .map_err(|e| ConfigError::Parse { path: path.to_owned(), message: e.to_string().trim_end().to_owned() })?;
        config.validate(path)
    }

    fn validate(self, path: &Path) -> Result<Validated, ConfigError> {
        let invalid = |message: String| ConfigError::Invalid { path: path.to_owned(), message };
        if self.schema_version != CONFIG_SCHEMA_VERSION {
            return Err(invalid(op(
                "cfg.schema",
                &[("value", &self.schema_version), ("expected", &CONFIG_SCHEMA_VERSION)],
            )));
        }
        for (key, addr) in [("server.listen", self.server.listen), ("server.admin_listen", self.server.admin_listen)] {
            if !net::is_allowed_bind(addr.ip()) {
                return Err(invalid(op("cfg.bind", &[("key", &key), ("value", &addr)])));
            }
            if addr.port() == 0 {
                return Err(invalid(op("cfg.port_zero", &[("key", &key), ("value", &addr)])));
            }
        }
        if self.server.listen == self.server.admin_listen {
            return Err(invalid(op("cfg.same_listen", &[])));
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
            return Err(invalid(op("cfg.totp_issuer", &[])));
        }

        if let Some(m) = &self.mail {
            m.validate().map_err(|key| invalid(op(key, &[])))?;
        }

        if self.trust.allowed_peers.is_empty() {
            return Err(invalid(op("cfg.no_peers", &[])));
        }
        let mut cidrs = Vec::with_capacity(self.trust.allowed_peers.len());
        for p in &self.trust.allowed_peers {
            let cidr: Cidr = p.parse().map_err(|e| invalid(format!("trust.allowed_peers: {e}")))?;
            cidrs.push(cidr);
        }

        if !self.database.socket_dir.is_absolute() {
            return Err(invalid(op("cfg.socket_dir", &[])));
        }
        for (key, v) in [
            ("database.name", &self.database.name),
            ("database.app_role", &self.database.app_role),
            ("database.owner_role", &self.database.owner_role),
        ] {
            if !is_identifier(v) {
                return Err(invalid(op("cfg.identifier", &[("key", &key), ("value", &format_args!("{v:?}"))])));
            }
        }
        if self.database.app_role == self.database.owner_role {
            return Err(invalid(op("cfg.same_roles", &[])));
        }
        Ok(Validated { peers: Allowlist::new(cidrs), config: self })
    }
}

impl MailConfig {
    /// Returns the key of the message if something is wrong.
    fn validate(&self) -> Result<(), &'static str> {
        if crate::mcon::Endpoint::parse(&self.base_url).is_none() {
            return Err("cfg.mail_base_url");
        }
        if !crate::mail::valid_address(&self.from) {
            return Err("cfg.mail_from");
        }
        // The links carry tokens: only TLS, except on the computer itself.
        if crate::mcon::Endpoint::parse(&self.public_url).is_none() {
            return Err("cfg.mail_public_url");
        }
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
        if self.key_id.is_empty() || self.key_id.len() > 100 || !self.key_id.bytes().all(allowed) {
            return Err("cfg.mail_key_id");
        }
        Ok(())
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
        return Err(invalid(op("cfg.range", &[("key", &key), ("value", &v), ("min", &min), ("max", &max)])));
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
    /// Reads `secrets.toml`; the file must not grant any permissions to "others".
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        check_private(path)?;
        let text = read_file(path)?;
        Self::parse(&text, path)
    }

    pub fn parse(text: &str, path: &Path) -> Result<Self, ConfigError> {
        // Never quote the file in error messages: they could contain secrets.
        let s: Secrets = toml::from_str(text).map_err(|e| {
            // Only the name of a missing field is given, never contents of the file.
            let msg = e.message();
            let missing = msg
                .strip_prefix("missing field `")
                .and_then(|r| r.split('`').next())
                .filter(|f| matches!(*f, "admin_token" | "data_key"));
            ConfigError::Parse {
                path: path.to_owned(),
                message: missing
                    .map_or_else(|| op("cfg.secrets_invalid", &[]), |f| op("cfg.missing_field", &[("field", &f)])),
            }
        })?;
        let invalid = |message: String| ConfigError::Invalid { path: path.to_owned(), message };
        let mut s = s;
        if s.admin_token.len() < MIN_SECRET_LEN {
            return Err(invalid(op("cfg.token_length", &[("min", &MIN_SECRET_LEN)])));
        }
        let key: [u8; 32] = crate::crypto::hex_decode(&s.data_key)
            .ok()
            .and_then(|k| k.try_into().ok())
            .ok_or_else(|| invalid(op("cfg.data_key_length", &[])))?;
        if key.iter().all(|&b| b == key[0]) {
            return Err(invalid(op("cfg.data_key_random", &[])));
        }
        // One secret per purpose: whoever knows one of them must not gain anything else with it.
        let mut known = vec![s.admin_token.as_str(), s.data_key.as_str()];
        for (field, secret) in [("mcon_secret", &s.mcon_secret), ("mcon_webhook_secret", &s.mcon_webhook_secret)] {
            let Some(secret) = secret else { continue };
            if secret.len() < MIN_SECRET_LEN || secret.trim() != secret {
                return Err(invalid(op("cfg.secret_length", &[("field", &field), ("min", &MIN_SECRET_LEN)])));
            }
            if known.contains(&secret.as_str()) {
                return Err(invalid(op("cfg.secret_reused", &[("field", &field)])));
            }
            known.push(secret);
        }
        s.data_key.clear();
        s.key = Some(crate::crypto::DataKey::new(key));
        Ok(s)
    }

    /// Key for encrypted columns (always present after a successful `parse`).
    #[must_use]
    pub fn data_key(&self) -> Option<&crate::crypto::DataKey> {
        self.key.as_ref()
    }

    #[must_use]
    pub fn mcon_secret(&self) -> Option<&str> {
        self.mcon_secret.as_deref()
    }

    #[must_use]
    pub fn mcon_webhook_secret(&self) -> Option<&str> {
        self.mcon_webhook_secret.as_deref()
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
        let text = DEFAULT_CONFIG.replace("name = \"ppc_time\"", "name = \"ppc_time; drop\"");
        assert!(parse(&text).unwrap_err().to_string().contains("database.name"));
        let text = DEFAULT_CONFIG.replace("owner_role = \"ppc_time_owner\"", "owner_role = \"ppc_time_app\"");
        assert!(parse(&text).is_err());
    }

    #[test]
    fn secrets_need_length_and_do_not_leak() {
        let p = Path::new("secrets.toml");
        let key = "0123456789abcdef".repeat(4);
        assert!(Secrets::parse(&format!("admin_token = \"short\"\ndata_key = \"{key}\""), p).is_err());
        let err = Secrets::parse("admin_token = 42 # hidden", p).unwrap_err().to_string();
        assert!(!err.contains("hidden"));
        let tok = "a".repeat(32);
        let err = Secrets::parse(&format!("admin_token = \"{tok}\""), p).unwrap_err().to_string();
        assert!(err.contains("Pflichtfeld data_key fehlt"), "{err}");
        assert!(Secrets::parse(&format!("admin_token = \"{tok}\"\ndata_key = \"abcd\""), p).is_err());
        let zeros = "0".repeat(64);
        assert!(Secrets::parse(&format!("admin_token = \"{tok}\"\ndata_key = \"{zeros}\""), p).is_err());
        let ok = Secrets::parse(&format!("admin_token = \"{tok}\"\ndata_key = \"{key}\""), p).unwrap();
        assert!(!format!("{ok:?}").contains("aaaa"));
        assert!(ok.data_key().is_some());
        assert!(ok.mcon_secret().is_none());

        let with = |extra: &str| Secrets::parse(&format!("admin_token = \"{tok}\"\ndata_key = \"{key}\"\n{extra}"), p);
        let secret = "m".repeat(32);
        assert_eq!(with(&format!("mcon_secret = \"{secret}\"")).unwrap().mcon_secret(), Some(secret.as_str()));
        assert!(with("mcon_secret = \"short\"").is_err());
        assert!(with(&format!("mcon_secret = \"{tok}\"")).is_err(), "same as admin_token");
        let twice = with(&format!("mcon_secret = \"{secret}\"\nmcon_webhook_secret = \"{secret}\""));
        assert!(!twice.unwrap_err().to_string().contains(&secret));
    }

    #[test]
    fn mail_section_is_checked() {
        let with = |base: &str, from: &str, public: &str, extra: &str| {
            parse(&format!(
                "{DEFAULT_CONFIG}\n[mail]\nbase_url = \"{base}\"\nfrom = \"{from}\"\npublic_url = \"{public}\"\n{extra}"
            ))
        };
        let (base, from, public) = ("https://mcon.ppc.at:8687", "time@ppc.at", "https://time.ppc.at");
        assert!(parse(DEFAULT_CONFIG).unwrap().config.mail.is_none());
        assert_eq!(with(base, from, public, "").unwrap().config.mail.unwrap().key_id, "ppc-time");
        assert!(with("http://mcon.ppc.at", from, public, "").unwrap_err().to_string().contains("mail.base_url"));
        assert!(with(base, "PPC <time@ppc.at>", public, "").unwrap_err().to_string().contains("mail.from"));
        assert!(with(base, from, "http://time.ppc.at", "").unwrap_err().to_string().contains("mail.public_url"));
        assert!(with(base, from, public, "key_id = \"a b\"").unwrap_err().to_string().contains("mail.key_id"));
        assert!(with(base, from, public, "secret = \"x\"").is_err(), "secrets do not belong here");
    }
}
