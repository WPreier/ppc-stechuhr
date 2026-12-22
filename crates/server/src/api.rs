// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Öffentliche REST-API `/api/v1` (docs/API.md).
//!
//! Jede Anfrage läuft in genau einer Datenbank-Transaktion. Darin werden nacheinander
//! Session (`stechuhr.user_id`), Mandant (`stechuhr.org_id`) und Berechtigung geprüft;
//! Row-Level-Security ist die zweite Schutzschicht dahinter (ADR-0006).

use std::net::{IpAddr, SocketAddr};

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio_postgres::Transaction;
use tokio_postgres::error::SqlState;
use uuid::Uuid;

use crate::audit::{self, Event};
use crate::auth::{self, Kind};
use crate::config::AuthConfig;
use crate::crypto;
use crate::db;
use crate::http::{AppState, json_resp, problem, problem_with};
use crate::i18n::{self, op};
use crate::password::{self, PasswordError};
use crate::rbac::{Permission, Role};
use crate::totp;

type Resp = Response<Full<Bytes>>;

/// Größte erlaubte Request-Body-Größe.
pub const MAX_BODY: usize = 64 * 1024;
/// Höchstzahl Zeilen in Listen.
const LIST_LIMIT: i64 = 1000;

/// Fehler mit HTTP-Status und stabilem Code (RFC 9457 `code`-Erweiterung).
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    /// Schlüssel im Benutzerkatalog (`i18n/messages`) und Werte für dessen Platzhalter.
    key: &'static str,
    args: Vec<(&'static str, String)>,
    retry_after: Option<u32>,
}

impl ApiError {
    fn new(status: StatusCode, code: &'static str, key: &'static str) -> Self {
        Self { status, code, key, args: Vec::new(), retry_after: None }
    }
    fn arg(mut self, name: &'static str, value: impl std::fmt::Display) -> Self {
        self.args.push((name, value.to_string()));
        self
    }
    fn bad_request(code: &'static str, key: &'static str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, key)
    }
    fn unauthorized(code: &'static str, key: &'static str) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, code, key)
    }
    fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "error.forbidden")
    }
    fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "error.not_found")
    }
    fn conflict(code: &'static str, key: &'static str) -> Self {
        Self::new(StatusCode::CONFLICT, code, key)
    }
    fn unprocessable(code: &'static str, key: &'static str) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, key)
    }
    fn internal(what: &'static str, e: &dyn std::fmt::Display) -> Self {
        tracing::error!(error = %e, "{}", op(what, &[]));
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "error.internal")
    }
    fn invalid_login() -> Self {
        Self::unauthorized("invalid_credentials", "error.invalid_credentials")
    }

    fn weak_password(e: PasswordError) -> Self {
        let weak = |key| Self::unprocessable("weak_password", key);
        match e {
            PasswordError::TooShort => weak("error.password_too_short").arg("min", password::MIN_LEN),
            PasswordError::TooLong => weak("error.password_too_long").arg("max", password::MAX_BYTES),
            PasswordError::ContainsEmail => weak("error.password_contains_email"),
            PasswordError::Format | PasswordError::Argon2(_) | PasswordError::Crypto(_) => {
                Self::internal("log.what.password_hash", &e)
            }
        }
    }

    fn into_response(self) -> Resp {
        let mut r = problem_with(self.status, self.code, self.key, self.args);
        if let Some(s) = self.retry_after
            && let Ok(v) = HeaderValue::from_str(&s.to_string())
        {
            r.headers_mut().insert(header::RETRY_AFTER, v);
        }
        if self.status == StatusCode::UNAUTHORIZED {
            r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        r
    }
}

impl From<tokio_postgres::Error> for ApiError {
    fn from(e: tokio_postgres::Error) -> Self {
        let Some(code) = e.code() else { return Self::internal("log.what.database", &e) };
        match *code {
            SqlState::UNIQUE_VIOLATION => Self::conflict("conflict", "error.conflict"),
            SqlState::FOREIGN_KEY_VIOLATION => Self::unprocessable("invalid_reference", "error.invalid_reference"),
            SqlState::CHECK_VIOLATION | SqlState::NOT_NULL_VIOLATION | SqlState::STRING_DATA_RIGHT_TRUNCATION => {
                Self::unprocessable("invalid_value", "error.invalid_value")
            }
            SqlState::INVALID_DATETIME_FORMAT
            | SqlState::DATETIME_FIELD_OVERFLOW
            | SqlState::INVALID_TEXT_REPRESENTATION => Self::bad_request("invalid_input", "error.invalid_input"),
            SqlState::INSUFFICIENT_PRIVILEGE => {
                tracing::warn!(error = %e, "{}", op("log.db_denied", &[]));
                Self::forbidden()
            }
            _ => Self::internal("log.what.database", &e),
        }
    }
}

impl From<deadpool_postgres::PoolError> for ApiError {
    fn from(e: deadpool_postgres::PoolError) -> Self {
        tracing::warn!(error = %e, "{}", op("log.db_pool", &[]));
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "error.unavailable")
    }
}

impl From<crypto::CryptoError> for ApiError {
    fn from(e: crypto::CryptoError) -> Self {
        Self::internal("log.what.crypto", &e)
    }
}

type ApiResult = Result<Resp, ApiError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Login,
    Logout,
    Me,
    Password,
    TotpSetup,
    TotpConfirm,
    Clock(Uuid),
    ClockEvents(Uuid),
    Timer(Uuid),
    TimerStart(Uuid),
    TimerStop(Uuid),
    TimeEntries(Uuid),
    Projects(Uuid),
    Members(Uuid),
}

impl Route {
    fn parse(path: &str) -> Option<Self> {
        let rest = path.strip_prefix("/api/v1/")?;
        let segs: Vec<&str> = rest.split('/').collect();
        Some(match segs.as_slice() {
            ["auth", "login"] => Self::Login,
            ["auth", "logout"] => Self::Logout,
            ["me"] => Self::Me,
            ["me", "password"] => Self::Password,
            ["me", "totp", "setup"] => Self::TotpSetup,
            ["me", "totp", "confirm"] => Self::TotpConfirm,
            ["orgs", org, tail @ ..] => {
                let org = Uuid::try_parse(org).ok()?;
                match tail {
                    ["clock"] => Self::Clock(org),
                    ["clock", "events"] => Self::ClockEvents(org),
                    ["timer"] => Self::Timer(org),
                    ["timer", "start"] => Self::TimerStart(org),
                    ["timer", "stop"] => Self::TimerStop(org),
                    ["time-entries"] => Self::TimeEntries(org),
                    ["projects"] => Self::Projects(org),
                    ["members"] => Self::Members(org),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    fn methods(self) -> &'static [Method] {
        const GET: &[Method] = &[Method::GET];
        const POST: &[Method] = &[Method::POST];
        const ME: &[Method] = &[Method::GET, Method::PATCH];
        const BOTH: &[Method] = &[Method::GET, Method::POST];
        match self {
            Self::Me => ME,
            Self::ClockEvents(_) | Self::Timer(_) | Self::TimeEntries(_) | Self::Members(_) => GET,
            Self::Clock(_) | Self::Projects(_) => BOTH,
            _ => POST,
        }
    }
}

/// Bearbeitet eine Anfrage unter `/api/v1/` (außer `/api/v1/version`).
pub async fn handle(req: Request<Incoming>, client: SocketAddr, state: &AppState) -> Resp {
    let Some(route) = Route::parse(req.uri().path()) else {
        return ApiError::not_found().into_response();
    };
    let allowed = route.methods();
    if !allowed.contains(req.method()) {
        let mut r = problem(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed", "error.method_not_allowed");
        let list = allowed.iter().map(Method::as_str).collect::<Vec<_>>().join(", ");
        if let Ok(v) = HeaderValue::from_str(&list) {
            r.headers_mut().insert(header::ALLOW, v);
        }
        return r;
    }
    let (parts, body) = req.into_parts();
    let body = match read_body(&parts.headers, body).await {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let ctx = Ctx {
        state,
        method: parts.method,
        headers: parts.headers,
        query: parts.uri.query().unwrap_or_default().to_owned(),
        body,
        ip: client.ip(),
    };
    match dispatch(route, &ctx).await {
        Ok(r) => r,
        Err(e) => e.into_response(),
    }
}

async fn read_body(headers: &HeaderMap, body: Incoming) -> Result<Bytes, ApiError> {
    let too_large = || ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "error.too_large");
    if let Some(len) =
        headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<usize>().ok())
        && len > MAX_BODY
    {
        return Err(too_large());
    }
    let bytes = Limited::new(body, MAX_BODY).collect().await.map_err(|_| too_large())?.to_bytes();
    if !bytes.is_empty() {
        let ct = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
        let mime = ct.split(';').next().unwrap_or_default().trim();
        if !mime.eq_ignore_ascii_case("application/json") {
            return Err(ApiError::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                "error.unsupported_media_type",
            ));
        }
    }
    Ok(bytes)
}

struct Ctx<'a> {
    state: &'a AppState,
    method: Method,
    headers: HeaderMap,
    query: String,
    body: Bytes,
    ip: IpAddr,
}

impl Ctx<'_> {
    /// Body als JSON; leerer Body gilt als `{}`.
    fn json<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        let body: &[u8] = if self.body.is_empty() { b"{}" } else { &self.body };
        // Keine Details aus serde: Fehlermeldungen könnten Teile der Eingabe (Passwörter) enthalten.
        serde_json::from_slice(body).map_err(|_| ApiError::bad_request("invalid_json", "error.invalid_json"))
    }

    fn query(&self, key: &str) -> Option<String> {
        self.query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| pct_decode(v))
    }

    fn user_agent(&self) -> Option<String> {
        self.headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(|s| s.chars().take(300).collect())
    }

    fn auth_cfg(&self) -> AuthConfig {
        self.state.runtime.load().config.config.auth.clone()
    }
}

/// Prozent-Dekodierung für Query-Werte (`+` bleibt `+`, damit Zeitzonen-Offsets funktionieren).
fn pct_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

async fn dispatch(route: Route, ctx: &Ctx<'_>) -> ApiResult {
    let pool = ctx
        .state
        .pool
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "error.unavailable"))?;
    let mut conn = pool.get().await?;
    let client: &mut tokio_postgres::Client = &mut conn;
    let tx = client.transaction().await?;
    if route == Route::Login {
        // Fehlversuche müssen gespeichert werden, auch wenn die Antwort ein Fehler ist.
        let (result, commit) = login(ctx, &tx).await;
        if commit {
            tx.commit().await?;
        }
        return result;
    }
    let session = authenticate(ctx, &tx).await?;
    let resp = match route {
        Route::Login => unreachable_route(),
        Route::Logout => logout(ctx, &tx, &session).await,
        Route::Me if ctx.method == Method::PATCH => me_update(ctx, &tx, &session).await,
        Route::Me => me(&tx, &session).await,
        Route::Password => change_password(ctx, &tx, &session).await,
        Route::TotpSetup => totp_setup(ctx, &tx, &session).await,
        Route::TotpConfirm => totp_confirm(ctx, &tx, &session).await,
        Route::Clock(org) if ctx.method == Method::GET => clock_state(&tx, &session, org).await,
        Route::Clock(org) => clock(ctx, &tx, &session, org).await,
        Route::ClockEvents(org) => clock_events(ctx, &tx, &session, org).await,
        Route::Timer(org) => timer_current(&tx, &session, org).await,
        Route::TimerStart(org) => timer_start(ctx, &tx, &session, org).await,
        Route::TimerStop(org) => timer_stop(&tx, &session, org).await,
        Route::TimeEntries(org) => time_entries(ctx, &tx, &session, org).await,
        Route::Projects(org) if ctx.method == Method::GET => projects(&tx, &session, org).await,
        Route::Projects(org) => project_create(ctx, &tx, &session, org).await,
        Route::Members(org) => members(&tx, &session, org).await,
    }?;
    tx.commit().await?;
    Ok(resp)
}

fn unreachable_route() -> ApiResult {
    Err(ApiError::not_found())
}

async fn set_ctx(tx: &Transaction<'_>, key: &str, value: &str) -> Result<(), ApiError> {
    tx.execute("SELECT set_config($1, $2, true)", &[&key, &value]).await?;
    Ok(())
}

/// Argon2-Prüfung außerhalb der async-Threads, begrenzt parallel (Schutz vor Überlast).
async fn verify_password(state: &AppState, password: &str, phc: &str) -> Result<bool, ApiError> {
    let _permit = state.hash_slots.acquire().await.map_err(|e| ApiError::internal("log.what.hash_slots", &e))?;
    let (pw, phc) = (password.to_owned(), phc.to_owned());
    match tokio::task::spawn_blocking(move || password::verify(&pw, &phc)).await {
        Ok(Ok(ok)) => Ok(ok),
        Ok(Err(e)) => Err(ApiError::internal("log.what.password_hash", &e)),
        Err(e) => Err(ApiError::internal("log.what.password_hash", &e)),
    }
}

async fn hash_password(state: &AppState, password: &str) -> Result<String, ApiError> {
    let _permit = state.hash_slots.acquire().await.map_err(|e| ApiError::internal("log.what.hash_slots", &e))?;
    let pw = password.to_owned();
    match tokio::task::spawn_blocking(move || password::hash(&pw)).await {
        Ok(Ok(h)) => Ok(h),
        Ok(Err(e)) => Err(ApiError::internal("log.what.password_hash", &e)),
        Err(e) => Err(ApiError::internal("log.what.password_hash", &e)),
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

// ---------------------------------------------------------------- Anmeldung

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginReq {
    email: String,
    password: String,
    #[serde(default)]
    totp: Option<String>,
    #[serde(default = "default_client")]
    client: String,
}

fn default_client() -> String {
    "web".to_owned()
}

async fn system_audit(tx: &Transaction<'_>, actor: Option<Uuid>, action: &str, payload: Value) -> Result<(), ApiError> {
    audit::append(
        tx,
        &Event { organization_id: None, actor_user_id: actor, action, entity: "user", entity_id: actor, payload },
    )
    .await?;
    Ok(())
}

/// Liefert die Antwort und ob die Transaktion festgeschrieben werden soll.
async fn login(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> (ApiResult, bool) {
    match login_inner(ctx, tx).await {
        Ok(LoginOutcome::Done(r)) => (Ok(r), true),
        Ok(LoginOutcome::Rejected(e)) => (Err(e), true),
        Err(e) => (Err(e), false),
    }
}

enum LoginOutcome {
    Done(Resp),
    /// Abgelehnt, aber Zähler/Audit sollen gespeichert werden.
    Rejected(ApiError),
}

async fn login_inner(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> Result<LoginOutcome, ApiError> {
    let cfg = ctx.auth_cfg();
    if !ctx.state.login_limiter.check(ctx.ip, cfg.login_attempts_per_minute) {
        let mut e = ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "error.rate_limited");
        e.retry_after = Some(60);
        return Err(e);
    }
    let req: LoginReq = ctx.json()?;
    let kind =
        Kind::parse(&req.client).ok_or_else(|| ApiError::bad_request("invalid_client", "error.invalid_client"))?;
    let email = req.email.trim().to_lowercase();
    if email.len() > 254 || req.password.len() > password::MAX_BYTES {
        return Err(ApiError::invalid_login());
    }
    let ip = ctx.ip.to_string();

    set_ctx(tx, "stechuhr.login_email", &email).await?;
    let user = tx.query_opt("SELECT id, status FROM app_user WHERE lower(email) = $1", &[&email]).await?;
    set_ctx(tx, "stechuhr.login_email", "").await?;

    let Some(user) = user else {
        let _ = verify_password(ctx.state, &req.password, password::DUMMY_HASH).await;
        system_audit(tx, None, "auth.login_failed", json!({ "reason": "unknown_account", "ip": ip })).await?;
        return Ok(LoginOutcome::Rejected(ApiError::invalid_login()));
    };
    let user_id: Uuid = user.get(0);
    let status: String = user.get(1);
    set_ctx(tx, "stechuhr.user_id", &user_id.to_string()).await?;
    let cred = tx
        .query_opt(
            "SELECT password_hash, failed_logins, coalesce(locked_until > now(), false),
                    totp_secret_enc, totp_enabled_at IS NOT NULL, totp_last_step
             FROM user_credential WHERE user_id = $1",
            &[&user_id],
        )
        .await?;
    let reject = |reason: &'static str| async move {
        system_audit(tx, Some(user_id), "auth.login_failed", json!({ "reason": reason, "ip": ip })).await?;
        Ok::<_, ApiError>(LoginOutcome::Rejected(ApiError::invalid_login()))
    };
    let Some(cred) = cred else {
        let _ = verify_password(ctx.state, &req.password, password::DUMMY_HASH).await;
        return reject("no_password").await;
    };
    let phc: String = cred.get(0);
    let failed: i32 = cred.get(1);
    let locked: bool = cred.get(2);
    if status != "active" || locked {
        let _ = verify_password(ctx.state, &req.password, password::DUMMY_HASH).await;
        return reject(if locked { "locked" } else { "disabled" }).await;
    }

    let mut ok = verify_password(ctx.state, &req.password, &phc).await?;
    let mut totp_step = None;
    let totp_enabled: bool = cred.get(4);
    if ok && totp_enabled {
        let Some(code) = req.totp.as_deref() else {
            // Passwort stimmt, zweiter Faktor fehlt: kein Fehlversuch, Client fragt nach dem Code.
            return Ok(LoginOutcome::Rejected(ApiError::unauthorized("mfa_required", "error.mfa_required")));
        };
        let sealed: Option<Vec<u8>> = cred.get(3);
        let last: Option<i64> = cred.get(5);
        let key = ctx.state.runtime.load().secrets.data_key().cloned();
        let secret = match (sealed, key) {
            (Some(s), Some(k)) => k.open(&s, user_id.as_bytes())?,
            _ => return Err(ApiError::internal("log.what.totp", &op("err.totp_material", &[]))),
        };
        totp_step = totp::verify(&secret, code, unix_now(), last.and_then(|l| u64::try_from(l).ok()));
        ok = totp_step.is_some();
    }

    if !ok {
        let failures = u32::try_from(failed).unwrap_or(0).saturating_add(1);
        let lock = auth::lockout_secs(failures, cfg.max_failed_logins, cfg.lockout_minutes);
        tx.execute(
            "UPDATE user_credential SET failed_logins = $2,
                    locked_until = CASE WHEN $3::bigint IS NULL THEN locked_until
                                        ELSE now() + $3::bigint * interval '1 second' END,
                    updated_at = now()
             WHERE user_id = $1",
            &[&user_id, &i32::try_from(failures).unwrap_or(i32::MAX), &lock],
        )
        .await?;
        let reason = if totp_enabled && req.totp.is_some() { "bad_totp" } else { "bad_password" };
        if lock.is_some() {
            tracing::warn!(user_id = %user_id, failures, "{}", op("log.account_locked", &[]));
        }
        return reject(reason).await;
    }

    let step = totp_step.and_then(|s| i64::try_from(s).ok());
    tx.execute(
        "UPDATE user_credential SET failed_logins = 0, locked_until = NULL,
                totp_last_step = coalesce($2, totp_last_step), updated_at = now()
         WHERE user_id = $1",
        &[&user_id, &step],
    )
    .await?;
    if password::needs_rehash(&phc) {
        let new = hash_password(ctx.state, &req.password).await?;
        tx.execute("UPDATE user_credential SET password_hash = $2 WHERE user_id = $1", &[&user_id, &new]).await?;
    }

    let (secs, idle) = match kind {
        Kind::Web => (i64::from(cfg.web_session_hours) * 3600, i64::from(cfg.web_idle_minutes) * 60),
        Kind::App => (i64::from(cfg.app_session_days) * 86_400, i64::from(cfg.app_idle_days) * 86_400),
    };
    let token = auth::new_token()?;
    let csrf = match kind {
        Kind::Web => Some(auth::new_token()?),
        Kind::App => None,
    };
    let session_id = Uuid::now_v7();
    let row = tx
        .query_one(
            "INSERT INTO user_session (id, token_sha256, csrf_sha256, user_id, kind, expires_at, idle_secs, client_ip, user_agent)
             VALUES ($1, $2, $3, $4, $5, now() + $6::bigint * interval '1 second', $7, $8, $9)
             RETURNING stechuhr_rfc3339(expires_at)",
            &[
                &session_id,
                &crypto::sha256_hex(token.as_bytes()),
                &csrf.as_deref().map(|c| crypto::sha256_hex(c.as_bytes())),
                &user_id,
                &kind.as_str(),
                &secs,
                &i32::try_from(idle).unwrap_or(i32::MAX),
                &ctx.ip,
                &ctx.user_agent(),
            ],
        )
        .await?;
    let expires: String = row.get(0);
    system_audit(
        tx,
        Some(user_id),
        "auth.login",
        json!({ "session_id": session_id.to_string(), "kind": kind.as_str(), "mfa": totp_enabled, "ip": ctx.ip.to_string() }),
    )
    .await?;

    let mut resp = match kind {
        Kind::Web => {
            json_resp(StatusCode::OK, &json!({ "user_id": user_id, "csrf_token": csrf, "expires_at": expires }))
        }
        Kind::App => json_resp(StatusCode::OK, &json!({ "user_id": user_id, "token": token, "expires_at": expires })),
    };
    if kind == Kind::Web
        && let Some(c) = auth::set_cookie(&token, secs)
    {
        resp.headers_mut().insert(header::SET_COOKIE, c);
    }
    Ok(LoginOutcome::Done(resp))
}

/// Angemeldete Session innerhalb der laufenden Transaktion.
#[derive(Debug, Clone)]
struct Session {
    id: Uuid,
    user_id: Uuid,
    kind: Kind,
}

impl Session {
    fn source(&self) -> &'static str {
        self.kind.as_str()
    }
}

async fn authenticate(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> Result<Session, ApiError> {
    let missing = || ApiError::unauthorized("unauthenticated", "error.unauthenticated");
    let (token, source) = auth::presented_token(&ctx.headers).ok_or_else(missing)?;
    if !auth::is_token(&token) {
        return Err(missing());
    }
    let hash = crypto::sha256_hex(token.as_bytes());
    set_ctx(tx, "stechuhr.session_token", &hash).await?;
    let row = tx
        .query_opt(
            "SELECT id, user_id, kind, csrf_sha256,
                    revoked_at IS NULL AND expires_at > now() AND last_seen_at + idle_secs * interval '1 second' > now(),
                    last_seen_at < now() - interval '60 seconds'
             FROM user_session WHERE token_sha256 = $1",
            &[&hash],
        )
        .await?
        .ok_or_else(missing)?;
    let kind: String = row.get(2);
    if Kind::parse(&kind) != Some(source) {
        return Err(missing());
    }
    let valid: bool = row.get(4);
    if !valid {
        return Err(ApiError::unauthorized("session_expired", "error.session_expired"));
    }
    let session = Session { id: row.get(0), user_id: row.get(1), kind: source };
    set_ctx(tx, "stechuhr.user_id", &session.user_id.to_string()).await?;
    let status: Option<String> =
        tx.query_opt("SELECT status FROM app_user WHERE id = $1", &[&session.user_id]).await?.map(|r| r.get(0));
    if status.as_deref() != Some("active") {
        return Err(ApiError::unauthorized("account_disabled", "error.account_disabled"));
    }
    if source == Kind::Web && ctx.method != Method::GET && ctx.method != Method::HEAD {
        let expected: Option<String> = row.get(3);
        let given = ctx.headers.get(auth::CSRF_HEADER).and_then(|v| v.to_str().ok()).unwrap_or_default();
        let given_hash = crypto::sha256_hex(given.as_bytes());
        if !expected.is_some_and(|e| !given.is_empty() && crypto::constant_time_eq(e.as_bytes(), given_hash.as_bytes()))
        {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "csrf", "error.csrf"));
        }
    }
    let stale: bool = row.get(5);
    if stale {
        tx.execute("UPDATE user_session SET last_seen_at = now() WHERE id = $1", &[&session.id]).await?;
    }
    Ok(session)
}

async fn logout(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session) -> ApiResult {
    tx.execute("UPDATE user_session SET revoked_at = now() WHERE id = $1", &[&s.id]).await?;
    system_audit(tx, Some(s.user_id), "auth.logout", json!({ "session_id": s.id.to_string() })).await?;
    let mut r = Response::new(Full::new(Bytes::new()));
    *r.status_mut() = StatusCode::NO_CONTENT;
    if s.kind == Kind::Web || auth::presented_token(&ctx.headers).is_some_and(|(_, k)| k == Kind::Web) {
        r.headers_mut().insert(header::SET_COOKIE, auth::clear_cookie());
    }
    Ok(r)
}

async fn me(tx: &Transaction<'_>, s: &Session) -> ApiResult {
    let u =
        tx.query_one("SELECT id, email, name, locale, time_zone FROM app_user WHERE id = $1", &[&s.user_id]).await?;
    let mfa: bool = tx
        .query_opt("SELECT totp_enabled_at IS NOT NULL FROM user_credential WHERE user_id = $1", &[&s.user_id])
        .await?
        .is_some_and(|r| r.get(0));
    let orgs = tx
        .query(
            "SELECT m.organization_id, o.name, m.role FROM membership m
             JOIN organization o ON o.id = m.organization_id
             WHERE m.user_id = $1 AND m.status = 'active' AND o.status = 'active' ORDER BY o.name",
            &[&s.user_id],
        )
        .await?;
    let orgs: Vec<Value> = orgs
        .iter()
        .map(|r| json!({ "id": r.get::<_, Uuid>(0), "name": r.get::<_, String>(1), "role": r.get::<_, String>(2) }))
        .collect();
    Ok(json_resp(
        StatusCode::OK,
        &json!({
            "id": u.get::<_, Uuid>(0),
            "email": u.get::<_, String>(1),
            "name": u.get::<_, String>(2),
            "locale": u.get::<_, String>(3),
            "time_zone": u.get::<_, String>(4),
            "mfa_enabled": mfa,
            "organizations": orgs,
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MeReq {
    locale: String,
}

/// Ändert die eigene Spracheinstellung, z. B. `sl` oder `de-AT`.
async fn me_update(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session) -> ApiResult {
    let req: MeReq = ctx.json()?;
    if !i18n::valid_locale(&req.locale) {
        return Err(ApiError::unprocessable("invalid_locale", "error.invalid_locale"));
    }
    tx.execute("UPDATE app_user SET locale = $2, updated_at = now() WHERE id = $1", &[&s.user_id, &req.locale]).await?;
    system_audit(tx, Some(s.user_id), "user.locale_changed", json!({ "locale": req.locale })).await?;
    me(tx, s).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasswordReq {
    current_password: String,
    new_password: String,
}

/// Prüft das aktuelle Passwort erneut (für sicherheitskritische Änderungen).
async fn reauthenticate(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, password: &str) -> Result<(), ApiError> {
    if !ctx.state.login_limiter.check(ctx.ip, ctx.auth_cfg().login_attempts_per_minute) {
        let mut e = ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "error.rate_limited");
        e.retry_after = Some(60);
        return Err(e);
    }
    let phc: String =
        tx.query_one("SELECT password_hash FROM user_credential WHERE user_id = $1", &[&s.user_id]).await?.get(0);
    if verify_password(ctx.state, password, &phc).await? {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::FORBIDDEN, "invalid_password", "error.invalid_password"))
    }
}

async fn change_password(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session) -> ApiResult {
    let req: PasswordReq = ctx.json()?;
    reauthenticate(ctx, tx, s, &req.current_password).await?;
    let email: String = tx.query_one("SELECT email FROM app_user WHERE id = $1", &[&s.user_id]).await?.get(0);
    password::check_policy(&req.new_password, &email).map_err(ApiError::weak_password)?;
    let phc = hash_password(ctx.state, &req.new_password).await?;
    tx.execute(
        "UPDATE user_credential SET password_hash = $2, password_changed_at = now(), updated_at = now() WHERE user_id = $1",
        &[&s.user_id, &phc],
    )
    .await?;
    let revoked = tx
        .execute(
            "UPDATE user_session SET revoked_at = now() WHERE user_id = $1 AND id <> $2 AND revoked_at IS NULL",
            &[&s.user_id, &s.id],
        )
        .await?;
    system_audit(tx, Some(s.user_id), "auth.password_changed", json!({ "revoked_sessions": revoked })).await?;
    Ok(json_resp(StatusCode::OK, &json!({ "revoked_sessions": revoked })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TotpSetupReq {
    current_password: String,
}

async fn totp_setup(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session) -> ApiResult {
    let req: TotpSetupReq = ctx.json()?;
    reauthenticate(ctx, tx, s, &req.current_password).await?;
    let enabled: bool = tx
        .query_one("SELECT totp_enabled_at IS NOT NULL FROM user_credential WHERE user_id = $1", &[&s.user_id])
        .await?
        .get(0);
    if enabled {
        return Err(ApiError::conflict("totp_enabled", "error.totp_enabled"));
    }
    let rt = ctx.state.runtime.load();
    let key =
        rt.secrets.data_key().ok_or_else(|| ApiError::internal("log.what.totp", &op("err.data_key_missing", &[])))?;
    let secret = totp::new_secret()?;
    let sealed = key.seal(&secret, s.user_id.as_bytes())?;
    tx.execute(
        "UPDATE user_credential SET totp_secret_enc = $2, totp_enabled_at = NULL, totp_last_step = NULL, updated_at = now()
         WHERE user_id = $1",
        &[&s.user_id, &sealed],
    )
    .await?;
    let email: String = tx.query_one("SELECT email FROM app_user WHERE id = $1", &[&s.user_id]).await?.get(0);
    system_audit(tx, Some(s.user_id), "auth.totp_setup_started", json!({})).await?;
    Ok(json_resp(
        StatusCode::OK,
        &json!({
            "secret": crypto::b32_encode(&secret),
            "otpauth_uri": totp::otpauth_uri(&rt.config.config.auth.totp_issuer, &email, &secret),
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TotpConfirmReq {
    code: String,
}

async fn totp_confirm(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session) -> ApiResult {
    let req: TotpConfirmReq = ctx.json()?;
    let row = tx
        .query_one(
            "SELECT totp_secret_enc, totp_enabled_at IS NOT NULL FROM user_credential WHERE user_id = $1",
            &[&s.user_id],
        )
        .await?;
    let sealed: Option<Vec<u8>> = row.get(0);
    if row.get::<_, bool>(1) {
        return Err(ApiError::conflict("totp_enabled", "error.totp_enabled"));
    }
    let sealed = sealed.ok_or_else(|| ApiError::conflict("totp_not_started", "error.totp_not_started"))?;
    let key = ctx
        .state
        .runtime
        .load()
        .secrets
        .data_key()
        .cloned()
        .ok_or_else(|| ApiError::internal("log.what.totp", &op("err.data_key_missing", &[])))?;
    let secret = key.open(&sealed, s.user_id.as_bytes())?;
    let step = totp::verify(&secret, &req.code, unix_now(), None)
        .ok_or_else(|| ApiError::unprocessable("invalid_code", "error.invalid_code"))?;
    tx.execute(
        "UPDATE user_credential SET totp_enabled_at = now(), totp_last_step = $2, updated_at = now() WHERE user_id = $1",
        &[&s.user_id, &i64::try_from(step).unwrap_or(i64::MAX)],
    )
    .await?;
    system_audit(tx, Some(s.user_id), "auth.totp_enabled", json!({})).await?;
    Ok(json_resp(StatusCode::OK, &json!({ "mfa_enabled": true })))
}

// ---------------------------------------------------------------- Mandant

#[derive(Debug, Clone)]
struct Member {
    org: Uuid,
    role: Role,
    location_stamping: bool,
}

/// Setzt den Mandanten-Kontext und prüft Mitgliedschaft und Berechtigung.
/// Ohne Mitgliedschaft: 404, damit fremde Mandanten-IDs nicht bestätigt werden.
async fn enter_org(tx: &Transaction<'_>, s: &Session, org: Uuid, perm: Permission) -> Result<Member, ApiError> {
    db::set_tenant(tx, org).await.map_err(|e| ApiError::internal("log.what.tenant", &e))?;
    let row = tx
        .query_opt(
            "SELECT m.role, m.status, o.status, o.location_stamping
             FROM membership m JOIN organization o ON o.id = m.organization_id
             WHERE m.organization_id = $1 AND m.user_id = $2",
            &[&org, &s.user_id],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (role, m_status, o_status): (String, String, String) = (row.get(0), row.get(1), row.get(2));
    if m_status != "active" || o_status != "active" {
        return Err(ApiError::forbidden());
    }
    let role: Role = role.parse().map_err(|e: String| ApiError::internal("log.what.role", &e))?;
    if !role.allows(perm) {
        return Err(ApiError::forbidden());
    }
    Ok(Member { org, role, location_stamping: row.get(3) })
}

async fn org_audit(
    tx: &Transaction<'_>,
    m: &Member,
    s: &Session,
    action: &str,
    entity: &str,
    entity_id: Uuid,
    payload: Value,
) -> Result<(), ApiError> {
    audit::append(
        tx,
        &Event {
            organization_id: Some(m.org),
            actor_user_id: Some(s.user_id),
            action,
            entity,
            entity_id: Some(entity_id),
            payload,
        },
    )
    .await?;
    Ok(())
}

/// Liest `user_id` aus der Query. Fremde Personen erfordern `ViewTeam`.
fn target_user(ctx: &Ctx<'_>, s: &Session, m: &Member) -> Result<Uuid, ApiError> {
    match ctx.query("user_id") {
        None => Ok(s.user_id),
        Some(v) => {
            let u = Uuid::try_parse(&v).map_err(|_| ApiError::bad_request("invalid_input", "error.invalid_user_id"))?;
            if u != s.user_id && !m.role.allows(Permission::ViewTeam) {
                return Err(ApiError::forbidden());
            }
            Ok(u)
        }
    }
}

/// Zeitraum aus `from`/`to` (RFC 3339); Standard: die letzten 7 Tage.
fn range(ctx: &Ctx<'_>) -> Result<(Option<String>, Option<String>), ApiError> {
    let check = |v: Option<String>| -> Result<Option<String>, ApiError> {
        match v {
            Some(s) if s.len() > 40 || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-:.+ ".contains(&b)) => {
                Err(ApiError::bad_request("invalid_input", "error.invalid_time"))
            }
            other => Ok(other),
        }
    };
    Ok((check(ctx.query("from"))?, check(ctx.query("to"))?))
}

// ---------------------------------------------------------------- Stempeln

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClockState {
    Out,
    In,
    Break,
}

impl ClockState {
    fn from_last(kind: Option<&str>) -> Self {
        match kind {
            Some("in" | "break_end") => Self::In,
            Some("break_start") => Self::Break,
            _ => Self::Out,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::Out => "out",
            Self::In => "in",
            Self::Break => "break",
        }
    }
    /// Erlaubte Übergänge: Kommen nur abwesend, Gehen aus Arbeit oder Pause, Pause nur bei Arbeit.
    fn next(self, kind: &str) -> Option<Self> {
        match (self, kind) {
            (Self::Out, "in") => Some(Self::In),
            (Self::In | Self::Break, "out") => Some(Self::Out),
            (Self::In, "break_start") => Some(Self::Break),
            (Self::Break, "break_end") => Some(Self::In),
            _ => None,
        }
    }
}

async fn last_clock(tx: &Transaction<'_>, org: Uuid, user: Uuid) -> Result<Option<(String, String)>, ApiError> {
    Ok(tx
        .query_opt(
            "SELECT kind, stechuhr_rfc3339(server_time) FROM clock_event
             WHERE organization_id = $1 AND user_id = $2 ORDER BY server_time DESC, id DESC LIMIT 1",
            &[&org, &user],
        )
        .await?
        .map(|r| (r.get(0), r.get(1))))
}

async fn clock_state(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ClockOwn).await?;
    let last = last_clock(tx, m.org, s.user_id).await?;
    let state = ClockState::from_last(last.as_ref().map(|(k, _)| k.as_str()));
    Ok(json_resp(
        StatusCode::OK,
        &json!({
            "state": state.as_str(),
            "since": last.as_ref().map(|(_, t)| t),
            "location_stamping": m.location_stamping,
        }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Location {
    lat: f64,
    lon: f64,
    #[serde(default)]
    accuracy_m: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClockReq {
    kind: String,
    #[serde(default)]
    client_time: Option<String>,
    #[serde(default)]
    location: Option<Location>,
}

async fn clock(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: ClockReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ClockOwn).await?;
    if !matches!(req.kind.as_str(), "in" | "out" | "break_start" | "break_end") {
        return Err(ApiError::bad_request("invalid_kind", "error.invalid_kind"));
    }
    if let Some(loc) = &req.location {
        if !m.location_stamping {
            return Err(ApiError::unprocessable("location_disabled", "error.location_disabled"));
        }
        if !matches!(req.kind.as_str(), "in" | "out") {
            return Err(ApiError::unprocessable("location_not_allowed", "error.location_not_allowed"));
        }
        let acc_ok = loc.accuracy_m.is_none_or(|a| a.is_finite() && (0.0..=100_000.0).contains(&a));
        if !(-90.0..=90.0).contains(&loc.lat) || !(-180.0..=180.0).contains(&loc.lon) || !acc_ok {
            return Err(ApiError::unprocessable("invalid_location", "error.invalid_location"));
        }
    }
    if req.client_time.as_ref().is_some_and(|t| t.len() > 40) {
        return Err(ApiError::bad_request("invalid_input", "error.invalid_client_time"));
    }
    // Serialisiert Stempel derselben Person (keine doppelten Übergänge bei parallelen Anfragen).
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&format!("clock:{}:{}", m.org, s.user_id)])
        .await?;
    let last = last_clock(tx, m.org, s.user_id).await?;
    let current = ClockState::from_last(last.as_ref().map(|(k, _)| k.as_str()));
    let next =
        current.next(&req.kind).ok_or_else(|| ApiError::conflict("invalid_transition", "error.invalid_transition"))?;
    let id = Uuid::now_v7();
    let (lat, lon, acc) =
        req.location.as_ref().map_or((None, None, None), |l| (Some(l.lat), Some(l.lon), l.accuracy_m));
    let row = tx
        .query_one(
            "INSERT INTO clock_event (organization_id, id, user_id, kind, client_time, source,
                                      location_lat, location_lon, location_accuracy_m)
             VALUES ($1, $2, $3, $4, $5::text::timestamptz, $6, $7, $8, $9)
             RETURNING stechuhr_rfc3339(server_time), stechuhr_rfc3339(client_time)",
            &[&m.org, &id, &s.user_id, &req.kind, &req.client_time, &s.source(), &lat, &lon, &acc],
        )
        .await?;
    org_audit(
        tx,
        &m,
        s,
        "clock.event",
        "clock_event",
        id,
        json!({ "kind": req.kind, "source": s.source(), "location": lat.is_some() }),
    )
    .await?;
    let server_time: String = row.get(0);
    let client_time: Option<String> = row.get(1);
    Ok(json_resp(
        StatusCode::CREATED,
        &json!({
            "id": id,
            "kind": req.kind,
            "server_time": server_time,
            "client_time": client_time,
            "state": next.as_str(),
            "location": lat.is_some(),
        }),
    ))
}

async fn clock_events(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ClockOwn).await?;
    let user = target_user(ctx, s, &m)?;
    let (from, to) = range(ctx)?;
    let rows = tx
        .query(
            "SELECT id, kind, stechuhr_rfc3339(server_time), stechuhr_rfc3339(client_time), source,
                    location_lat, location_lon, location_accuracy_m
             FROM clock_event
             WHERE organization_id = $1 AND user_id = $2
               AND server_time >= coalesce($3::text::timestamptz, now() - interval '7 days')
               AND server_time < coalesce($4::text::timestamptz, now() + interval '1 minute')
             ORDER BY server_time, id LIMIT $5",
            &[&m.org, &user, &from, &to, &LIST_LIMIT],
        )
        .await?;
    let events: Vec<Value> = rows
        .iter()
        .map(|r| {
            let lat: Option<f64> = r.get(5);
            json!({
                "id": r.get::<_, Uuid>(0),
                "kind": r.get::<_, String>(1),
                "server_time": r.get::<_, String>(2),
                "client_time": r.get::<_, Option<String>>(3),
                "source": r.get::<_, String>(4),
                "location": lat.map(|lat| json!({
                    "lat": lat,
                    "lon": r.get::<_, Option<f64>>(6),
                    "accuracy_m": r.get::<_, Option<f32>>(7),
                })),
            })
        })
        .collect();
    Ok(json_resp(StatusCode::OK, &json!({ "user_id": user, "events": events })))
}

// ---------------------------------------------------------------- Timer und Zeiteinträge

const ENTRY_COLUMNS: &str = "id, user_id, project_id, task_id, description, stechuhr_rfc3339(start_at),
     stechuhr_rfc3339(end_at), billable, source";

fn entry_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, Uuid>(0),
        "user_id": r.get::<_, Uuid>(1),
        "project_id": r.get::<_, Option<Uuid>>(2),
        "task_id": r.get::<_, Option<Uuid>>(3),
        "description": r.get::<_, String>(4),
        "start_at": r.get::<_, String>(5),
        "end_at": r.get::<_, Option<String>>(6),
        "billable": r.get::<_, bool>(7),
        "source": r.get::<_, String>(8),
    })
}

async fn timer_current(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let row = tx
        .query_opt(
            &format!(
                "SELECT {ENTRY_COLUMNS} FROM time_entry
                 WHERE organization_id = $1 AND user_id = $2 AND end_at IS NULL AND voided_at IS NULL"
            ),
            &[&m.org, &s.user_id],
        )
        .await?;
    Ok(json_resp(StatusCode::OK, &json!({ "running": row.as_ref().map(entry_json) })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimerStartReq {
    #[serde(default)]
    project_id: Option<Uuid>,
    #[serde(default)]
    task_id: Option<Uuid>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    billable: Option<bool>,
}

async fn timer_start(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: TimerStartReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    if req.description.chars().count() > 2000 {
        return Err(ApiError::unprocessable("invalid_value", "error.description_too_long").arg("max", 2000));
    }
    let mut billable = req.billable.unwrap_or(false);
    if let Some(p) = req.project_id {
        let row = tx
            .query_opt(
                "SELECT billable, archived_at IS NOT NULL FROM project WHERE organization_id = $1 AND id = $2",
                &[&m.org, &p],
            )
            .await?
            .ok_or_else(|| ApiError::unprocessable("invalid_reference", "error.unknown_project"))?;
        if row.get::<_, bool>(1) {
            return Err(ApiError::unprocessable("archived", "error.project_archived"));
        }
        billable = req.billable.unwrap_or(row.get(0));
    }
    if let Some(t) = req.task_id {
        let ok = tx
            .query_opt(
                "SELECT 1 FROM task WHERE organization_id = $1 AND id = $2 AND project_id IS NOT DISTINCT FROM $3
                   AND archived_at IS NULL",
                &[&m.org, &t, &req.project_id],
            )
            .await?
            .is_some();
        if !ok {
            return Err(ApiError::unprocessable("invalid_reference", "error.task_not_in_project"));
        }
    }
    let running = tx
        .query_opt(
            "SELECT 1 FROM time_entry WHERE organization_id = $1 AND user_id = $2 AND end_at IS NULL AND voided_at IS NULL",
            &[&m.org, &s.user_id],
        )
        .await?;
    if running.is_some() {
        return Err(ApiError::conflict("timer_running", "error.timer_running"));
    }
    let id = Uuid::now_v7();
    let row = tx
        .query_one(
            &format!(
                "INSERT INTO time_entry (organization_id, id, user_id, project_id, task_id, description, start_at,
                                         time_zone, billable, source)
                 VALUES ($1, $2, $3, $4, $5, $6, now(), (SELECT time_zone FROM app_user WHERE id = $3), $7, $8)
                 RETURNING {ENTRY_COLUMNS}"
            ),
            &[&m.org, &id, &s.user_id, &req.project_id, &req.task_id, &req.description, &billable, &s.source()],
        )
        .await?;
    org_audit(
        tx,
        &m,
        s,
        "time_entry.start",
        "time_entry",
        id,
        json!({ "project_id": req.project_id.map(|p| p.to_string()) }),
    )
    .await?;
    Ok(json_resp(StatusCode::CREATED, &entry_json(&row)))
}

async fn timer_stop(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let row = tx
        .query_opt(
            &format!(
                "UPDATE time_entry SET end_at = greatest(now(), start_at + interval '1 microsecond'), updated_at = now()
                 WHERE organization_id = $1 AND user_id = $2 AND end_at IS NULL AND voided_at IS NULL
                 RETURNING {ENTRY_COLUMNS}"
            ),
            &[&m.org, &s.user_id],
        )
        .await?
        .ok_or_else(|| ApiError::conflict("no_timer", "error.no_timer"))?;
    let id: Uuid = row.get(0);
    org_audit(tx, &m, s, "time_entry.stop", "time_entry", id, json!({})).await?;
    Ok(json_resp(StatusCode::OK, &entry_json(&row)))
}

async fn time_entries(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let user = target_user(ctx, s, &m)?;
    let (from, to) = range(ctx)?;
    let rows = tx
        .query(
            &format!(
                "SELECT {ENTRY_COLUMNS} FROM time_entry
                 WHERE organization_id = $1 AND user_id = $2 AND voided_at IS NULL
                   AND start_at >= coalesce($3::text::timestamptz, now() - interval '7 days')
                   AND start_at < coalesce($4::text::timestamptz, now() + interval '1 minute')
                 ORDER BY start_at, id LIMIT $5"
            ),
            &[&m.org, &user, &from, &to, &LIST_LIMIT],
        )
        .await?;
    let entries: Vec<Value> = rows.iter().map(entry_json).collect();
    Ok(json_resp(StatusCode::OK, &json!({ "user_id": user, "entries": entries })))
}

// ---------------------------------------------------------------- Projekte und Mitglieder

async fn projects(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let rows = tx
        .query(
            "SELECT id, name, color, billable, client_id FROM project
             WHERE organization_id = $1 AND archived_at IS NULL ORDER BY lower(name) LIMIT $2",
            &[&m.org, &LIST_LIMIT],
        )
        .await?;
    let list: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<_, Uuid>(0),
                "name": r.get::<_, String>(1),
                "color": r.get::<_, String>(2),
                "billable": r.get::<_, bool>(3),
                "client_id": r.get::<_, Option<Uuid>>(4),
            })
        })
        .collect();
    Ok(json_resp(StatusCode::OK, &json!({ "projects": list })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectReq {
    name: String,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    billable: Option<bool>,
}

async fn project_create(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: ProjectReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageProjects).await?;
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(ApiError::unprocessable("invalid_value", "error.invalid_name").arg("max", 200));
    }
    let color = req.color.unwrap_or_else(|| "#3366cc".to_owned()).to_lowercase();
    if color.len() != 7 || !color.starts_with('#') || !color[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::unprocessable("invalid_value", "error.invalid_color"));
    }
    let id = Uuid::now_v7();
    let billable = req.billable.unwrap_or(true);
    tx.execute(
        "INSERT INTO project (organization_id, id, name, color, billable) VALUES ($1, $2, $3, $4, $5)",
        &[&m.org, &id, &name, &color, &billable],
    )
    .await?;
    org_audit(tx, &m, s, "project.create", "project", id, json!({ "name": name })).await?;
    Ok(json_resp(StatusCode::CREATED, &json!({ "id": id, "name": name, "color": color, "billable": billable })))
}

async fn members(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ViewTeam).await?;
    let rows = tx
        .query(
            "SELECT u.id, u.name, u.email, m.role, m.status FROM membership m
             JOIN app_user u ON u.id = m.user_id
             WHERE m.organization_id = $1 ORDER BY lower(u.name) LIMIT $2",
            &[&m.org, &LIST_LIMIT],
        )
        .await?;
    let list: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "user_id": r.get::<_, Uuid>(0),
                "name": r.get::<_, String>(1),
                "email": r.get::<_, String>(2),
                "role": r.get::<_, String>(3),
                "status": r.get::<_, String>(4),
            })
        })
        .collect();
    Ok(json_resp(StatusCode::OK, &json!({ "members": list })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes() {
        let o = "0190f0e0-0000-7000-8000-000000000001";
        assert_eq!(Route::parse("/api/v1/auth/login"), Some(Route::Login));
        assert_eq!(Route::parse(&format!("/api/v1/orgs/{o}/clock")), Some(Route::Clock(Uuid::try_parse(o).unwrap())));
        assert_eq!(Route::parse("/api/v1/orgs/kein-uuid/clock"), None);
        assert_eq!(Route::parse(&format!("/api/v1/orgs/{o}/clock/")), None);
        assert_eq!(Route::parse("/api/v1/me/"), None);
        assert_eq!(Route::Clock(Uuid::nil()).methods(), &[Method::GET, Method::POST]);
    }

    #[test]
    fn clock_transitions() {
        use ClockState as S;
        assert_eq!(S::Out.next("in"), Some(S::In));
        assert_eq!(S::Out.next("out"), None);
        assert_eq!(S::In.next("in"), None);
        assert_eq!(S::In.next("break_start"), Some(S::Break));
        assert_eq!(S::Break.next("break_end"), Some(S::In));
        assert_eq!(S::Break.next("out"), Some(S::Out));
        assert_eq!(S::Out.next("break_start"), None);
        assert_eq!(S::from_last(None), S::Out);
        assert_eq!(S::from_last(Some("break_end")), S::In);
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(pct_decode("2026-12-19T10%3A00%3A00%2B01%3A00").unwrap(), "2026-12-19T10:00:00+01:00");
        assert_eq!(pct_decode("a+b").unwrap(), "a+b");
        assert!(pct_decode("%zz").is_none());
        assert!(pct_decode("%4").is_none());
    }
}
