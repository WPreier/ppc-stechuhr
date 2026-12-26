// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Public REST API `/api/v1` (docs/API.md).
//!
//! Every request runs in exactly one database transaction. It checks, one after the other,
//! session (`ppc_time.user_id`), tenant (`ppc_time.org_id`) and permission;
//! row-level security is the second layer of protection behind that (ADR-0006).

use std::net::{IpAddr, SocketAddr};

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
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
use crate::i18n::{self, Lang, op};
use crate::mail::{self, valid_address};
use crate::password::{self, PasswordError};
use crate::rbac::{Permission, Rights, Role};
use crate::totp;
use crate::worktime;

/// Day number of an SQL date expression, see `worktime`.
macro_rules! day_no {
    ($date:literal) => {
        concat!("(", $date, " - date '2000-01-01')")
    };
}

/// Presence from the stamps as rows `user_id, zone, since, until`: from `in` or the end of a break to the
/// next stamp, `until` is null while it is going on. `$1` is the tenant, `$2` the person or null for everyone.
macro_rules! clock_spans {
    () => {
        "(SELECT * FROM (
              SELECT c.user_id, c.kind, u.time_zone AS zone, c.server_time AS since,
                     lead(c.server_time) OVER (PARTITION BY c.user_id ORDER BY c.server_time, c.id) AS until
              FROM clock_event c JOIN app_user u ON u.id = c.user_id
              WHERE c.organization_id = $1 AND ($2::uuid IS NULL OR c.user_id = $2)) stamps
          WHERE kind IN ('in', 'break_end'))"
    };
}

/// What the tenant `o` granted to the role of the membership `m`, see `Rights`.
macro_rules! granted {
    () => {
        "CASE WHEN m.role = 'manager' THEN o.manager_rights WHEN m.role = 'accountant' THEN o.accountant_rights
              WHEN m.role = 'member' THEN array_remove(ARRAY[
                  CASE WHEN o.budgets_public THEN 'view_budgets' END,
                  CASE WHEN o.presence_public THEN 'view_presence' END], NULL)
              ELSE '{}'::text[] END"
    };
}

mod absences;
mod accounts;
pub(crate) mod budgets;
mod catalog;
mod entries;
mod holidays;
mod members;
mod overview;
mod rates;
mod records;
mod reports;
mod reset;
mod settings;
mod timesheets;
mod warnings;

use catalog::Kind as Catalog;

type Resp = Response<Full<Bytes>>;

/// Largest allowed request body.
pub const MAX_BODY: usize = 64 * 1024;
/// How long the answer to a password reset request takes, well above the work behind it.
const RESET_ANSWER_TIME: std::time::Duration = std::time::Duration::from_millis(500);
/// Maximum number of rows in lists.
const LIST_LIMIT: i64 = 1000;

/// Error with HTTP status and stable code (RFC 9457 `code` extension).
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    /// Key in the user catalogue (`i18n/messages`) and values for its placeholders.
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

impl From<mail::MailError> for ApiError {
    fn from(e: mail::MailError) -> Self {
        match e {
            mail::MailError::Db(e) => e.into(),
            e => Self::internal("log.what.mail", &e),
        }
    }
}

type ApiResult = Result<Resp, ApiError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Login,
    ResetRequest,
    ResetConfirm,
    MconHook,
    Logout,
    Me,
    Password,
    TotpSetup,
    TotpConfirm,
    AcceptNew,
    Accept,
    Clock(Uuid),
    ClockEvents(Uuid),
    Timer(Uuid),
    TimerStart(Uuid),
    TimerStop(Uuid),
    TimeEntries(Uuid),
    TimeEntry(Uuid, Uuid),
    TimeEntryVoid(Uuid, Uuid),
    Projects(Uuid),
    Project(Uuid, Uuid),
    Tasks(Uuid, Uuid),
    Task(Uuid, Uuid),
    Clients(Uuid),
    Client(Uuid, Uuid),
    Tags(Uuid),
    Tag(Uuid, Uuid),
    Members(Uuid),
    Member(Uuid, Uuid),
    Invitations(Uuid),
    InvitationRevoke(Uuid, Uuid),
    Report(Uuid, reports::View),
    Settings(Uuid),
    Accounts(Uuid),
    Account(Uuid, Uuid),
    Schedules(Uuid, Uuid),
    ScheduleRemove(Uuid, Uuid, Uuid),
    Bookings(Uuid, Uuid),
    Holidays(Uuid),
    HolidayRemove(Uuid, Uuid),
    Absences(Uuid),
    AbsenceDecide(Uuid, Uuid, absences::Decision),
    LeaveAccounts(Uuid),
    LeaveAccount(Uuid, Uuid),
    Entitlements(Uuid, Uuid),
    EntitlementRemove(Uuid, Uuid, Uuid),
    LeaveBookings(Uuid, Uuid),
    Warnings(Uuid),
    WarningsPerson(Uuid, Uuid),
    Record(Uuid, Uuid),
    Timesheets(Uuid),
    TimesheetDecide(Uuid, Uuid, timesheets::Decision),
    Rates(Uuid),
    RateRemove(Uuid, Uuid),
    Budgets(Uuid),
    Budget(Uuid, Uuid),
    Overview(Uuid),
}

impl Route {
    fn parse(path: &str) -> Option<Self> {
        let rest = path.strip_prefix("/api/v1/")?;
        let segs: Vec<&str> = rest.split('/').collect();
        Some(match segs.as_slice() {
            ["auth", "login"] => Self::Login,
            ["auth", "logout"] => Self::Logout,
            ["auth", "password-reset"] => Self::ResetRequest,
            ["auth", "password-reset", "confirm"] => Self::ResetConfirm,
            ["hooks", "mcon"] => Self::MconHook,
            ["me"] => Self::Me,
            ["me", "password"] => Self::Password,
            ["me", "totp", "setup"] => Self::TotpSetup,
            ["me", "totp", "confirm"] => Self::TotpConfirm,
            ["me", "invitations", "accept"] => Self::Accept,
            ["invitations", "accept"] => Self::AcceptNew,
            ["orgs", org, tail @ ..] => {
                let id = |s: &str| Uuid::try_parse(s).ok();
                let org = Uuid::try_parse(org).ok()?;
                match tail {
                    ["clock"] => Self::Clock(org),
                    ["clock", "events"] => Self::ClockEvents(org),
                    ["timer"] => Self::Timer(org),
                    ["timer", "start"] => Self::TimerStart(org),
                    ["timer", "stop"] => Self::TimerStop(org),
                    ["time-entries"] => Self::TimeEntries(org),
                    ["time-entries", e] => Self::TimeEntry(org, id(e)?),
                    ["time-entries", e, "void"] => Self::TimeEntryVoid(org, id(e)?),
                    ["projects"] => Self::Projects(org),
                    ["projects", p] => Self::Project(org, id(p)?),
                    ["projects", p, "tasks"] => Self::Tasks(org, id(p)?),
                    ["tasks", t] => Self::Task(org, id(t)?),
                    ["clients"] => Self::Clients(org),
                    ["clients", c] => Self::Client(org, id(c)?),
                    ["tags"] => Self::Tags(org),
                    ["tags", t] => Self::Tag(org, id(t)?),
                    ["members"] => Self::Members(org),
                    ["members", u] => Self::Member(org, id(u)?),
                    ["invitations"] => Self::Invitations(org),
                    ["invitations", i, "revoke"] => Self::InvitationRevoke(org, id(i)?),
                    ["reports", v] => Self::Report(org, reports::View::parse(v)?),
                    ["settings"] => Self::Settings(org),
                    ["time-accounts"] => Self::Accounts(org),
                    ["time-accounts", u] => Self::Account(org, id(u)?),
                    ["time-accounts", u, "schedules"] => Self::Schedules(org, id(u)?),
                    ["time-accounts", u, "schedules", i, "remove"] => Self::ScheduleRemove(org, id(u)?, id(i)?),
                    ["time-accounts", u, "bookings"] => Self::Bookings(org, id(u)?),
                    ["holidays"] => Self::Holidays(org),
                    ["holidays", h, "remove"] => Self::HolidayRemove(org, id(h)?),
                    ["absences"] => Self::Absences(org),
                    ["absences", a, "approve"] => Self::AbsenceDecide(org, id(a)?, absences::Decision::Approve),
                    ["absences", a, "reject"] => Self::AbsenceDecide(org, id(a)?, absences::Decision::Reject),
                    ["absences", a, "cancel"] => Self::AbsenceDecide(org, id(a)?, absences::Decision::Cancel),
                    ["leave-accounts"] => Self::LeaveAccounts(org),
                    ["leave-accounts", u] => Self::LeaveAccount(org, id(u)?),
                    ["leave-accounts", u, "entitlements"] => Self::Entitlements(org, id(u)?),
                    ["leave-accounts", u, "entitlements", i, "remove"] => Self::EntitlementRemove(org, id(u)?, id(i)?),
                    ["leave-accounts", u, "bookings"] => Self::LeaveBookings(org, id(u)?),
                    ["warnings"] => Self::Warnings(org),
                    ["warnings", u] => Self::WarningsPerson(org, id(u)?),
                    ["work-records", u] => Self::Record(org, id(u)?),
                    ["timesheets"] => Self::Timesheets(org),
                    ["timesheets", i, "approve"] => Self::TimesheetDecide(org, id(i)?, timesheets::Decision::Approve),
                    ["timesheets", i, "reject"] => Self::TimesheetDecide(org, id(i)?, timesheets::Decision::Reject),
                    ["timesheets", i, "withdraw"] => Self::TimesheetDecide(org, id(i)?, timesheets::Decision::Withdraw),
                    ["timesheets", i, "reopen"] => Self::TimesheetDecide(org, id(i)?, timesheets::Decision::Reopen),
                    ["rates"] => Self::Rates(org),
                    ["rates", r, "remove"] => Self::RateRemove(org, id(r)?),
                    ["budgets"] => Self::Budgets(org),
                    ["budgets", p] => Self::Budget(org, id(p)?),
                    ["overview"] => Self::Overview(org),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    fn methods(self) -> &'static [Method] {
        const GET: &[Method] = &[Method::GET];
        const POST: &[Method] = &[Method::POST];
        const PATCH: &[Method] = &[Method::PATCH];
        const GET_PATCH: &[Method] = &[Method::GET, Method::PATCH];
        const BOTH: &[Method] = &[Method::GET, Method::POST];
        match self {
            Self::Me | Self::Settings(_) => GET_PATCH,
            Self::ClockEvents(_)
            | Self::Timer(_)
            | Self::Members(_)
            | Self::Report(..)
            | Self::Accounts(_)
            | Self::Account(..)
            | Self::LeaveAccounts(_)
            | Self::LeaveAccount(..)
            | Self::Warnings(_)
            | Self::Record(..)
            | Self::Budgets(_)
            | Self::Overview(_) => GET,
            Self::Clock(_)
            | Self::TimeEntries(_)
            | Self::Projects(_)
            | Self::Tasks(..)
            | Self::Clients(_)
            | Self::Tags(_)
            | Self::Invitations(_)
            | Self::Holidays(_)
            | Self::Absences(_)
            | Self::Timesheets(_)
            | Self::Rates(_) => BOTH,
            Self::TimeEntry(..)
            | Self::Project(..)
            | Self::Task(..)
            | Self::Client(..)
            | Self::Tag(..)
            | Self::Member(..)
            | Self::WarningsPerson(..)
            | Self::Budget(..) => PATCH,
            _ => POST,
        }
    }
}

/// Handles a request below `/api/v1/` (except `/api/v1/version`).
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
    let started = tokio::time::Instant::now();
    let result = dispatch(route, &ctx).await;
    if route == Route::ResetRequest {
        // Existing accounts need more work; the time taken must not give them away.
        tokio::time::sleep_until(started + RESET_ANSWER_TIME).await;
    }
    match result {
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
    /// Body as JSON; an empty body counts as `{}`.
    fn json<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        let body: &[u8] = if self.body.is_empty() { b"{}" } else { &self.body };
        // No details from serde: error messages could contain parts of the input (passwords).
        serde_json::from_slice(body).map_err(|_| ApiError::bad_request("invalid_json", "error.invalid_json"))
    }

    fn query(&self, key: &str) -> Option<String> {
        self.query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(k, _)| *k == key)
            .and_then(|(_, v)| pct_decode(v))
    }

    /// Switch in the query: `true`, `false` or not given (`false`).
    fn flag(&self, key: &str) -> Result<bool, ApiError> {
        match self.query(key).as_deref() {
            None | Some("false") => Ok(false),
            Some("true") => Ok(true),
            Some(_) => Err(ApiError::bad_request("invalid_input", "error.invalid_input")),
        }
    }

    /// Counts an attempt with credentials (password, invitation) against the limit of the client IP.
    fn rate_limit(&self) -> Result<(), ApiError> {
        if self.state.login_limiter.check(self.ip, self.auth_cfg().login_attempts_per_minute) {
            return Ok(());
        }
        let mut e = ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "error.rate_limited");
        e.retry_after = Some(60);
        Err(e)
    }

    fn user_agent(&self) -> Option<String> {
        self.headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(|s| s.chars().take(300).collect())
    }

    fn auth_cfg(&self) -> AuthConfig {
        self.state.runtime.load().config.config.auth.clone()
    }
}

/// For PATCH: distinguishes "not named" (`None`) from a named value. `null` is only
/// allowed if the inner type itself is an `Option`.
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// Checks the form according to RFC 3339 with seconds and offset. PostgreSQL would otherwise also
/// accept `now`, `infinity` or times without a zone; PostgreSQL checks the value ranges.
fn is_rfc3339(s: &str) -> bool {
    let shape = |s: &str, pattern: &str| {
        s.len() == pattern.len()
            && s.bytes().zip(pattern.bytes()).all(|(b, p)| if p == b'0' { b.is_ascii_digit() } else { b == p })
    };
    let Some((time, rest)) = s.split_at_checked(19) else { return false };
    let digits = rest.strip_prefix('.').map_or(0, |f| f.bytes().take_while(u8::is_ascii_digit).count());
    let zone = match (rest.starts_with('.'), digits) {
        (false, _) => rest,
        (true, 1..=9) => &rest[1 + digits..],
        (true, _) => return false,
    };
    shape(time, "0000-00-00T00:00:00") && (zone == "Z" || shape(zone, "+00:00") || shape(zone, "-00:00"))
}

/// Checks the form `YYYY-MM-DD`; PostgreSQL checks whether the day exists.
fn is_day(s: &str) -> bool {
    is_rfc3339(&format!("{s}T00:00:00Z")) && !s.starts_with("0000")
}

/// Number of a day given as `YYYY-MM-DD`.
fn parse_day(s: &str) -> Result<worktime::Day, ApiError> {
    worktime::parse(s).ok_or_else(|| ApiError::bad_request("invalid_input", "error.invalid_input"))
}

/// Percent-decoding for query values (`+` stays `+` so that time zone offsets work).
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
        // Failed attempts must be stored even if the response is an error.
        let (result, commit) = login(ctx, &tx).await;
        if commit {
            tx.commit().await?;
        }
        return result;
    }
    let without_session = match route {
        Route::AcceptNew => Some(members::accept_new(ctx, &tx).await?),
        Route::ResetRequest => Some(reset::request(ctx, &tx).await?),
        Route::ResetConfirm => Some(reset::confirm(ctx, &tx).await?),
        Route::MconHook => Some(reset::hook(ctx, &tx).await?),
        _ => None,
    };
    if let Some(resp) = without_session {
        tx.commit().await?;
        return Ok(resp);
    }
    let session = authenticate(ctx, &tx).await?;
    let get = ctx.method == Method::GET;
    let resp = match route {
        Route::Login | Route::AcceptNew | Route::ResetRequest | Route::ResetConfirm | Route::MconHook => {
            unreachable_route()
        }
        Route::Logout => logout(ctx, &tx, &session).await,
        Route::Me if ctx.method == Method::PATCH => me_update(ctx, &tx, &session).await,
        Route::Me => me(&tx, &session).await,
        Route::Password => change_password(ctx, &tx, &session).await,
        Route::TotpSetup => totp_setup(ctx, &tx, &session).await,
        Route::TotpConfirm => totp_confirm(ctx, &tx, &session).await,
        Route::Clock(org) if get => clock_state(&tx, &session, org).await,
        Route::Clock(org) => clock(ctx, &tx, &session, org).await,
        Route::ClockEvents(org) => clock_events(ctx, &tx, &session, org).await,
        Route::Timer(org) => entries::timer_current(&tx, &session, org).await,
        Route::TimerStart(org) => entries::timer_start(ctx, &tx, &session, org).await,
        Route::TimerStop(org) => entries::timer_stop(&tx, &session, org).await,
        Route::TimeEntries(org) if get => entries::list(ctx, &tx, &session, org).await,
        Route::TimeEntries(org) => entries::create(ctx, &tx, &session, org).await,
        Route::TimeEntry(org, id) => entries::update(ctx, &tx, &session, org, id).await,
        Route::TimeEntryVoid(org, id) => entries::void(ctx, &tx, &session, org, id).await,
        Route::Projects(org) if get => catalog::projects(ctx, &tx, &session, org).await,
        Route::Projects(org) => catalog::project_create(ctx, &tx, &session, org).await,
        Route::Project(org, id) => catalog::project_update(ctx, &tx, &session, org, id).await,
        Route::Tasks(org, p) if get => catalog::list(ctx, &tx, &session, org, Catalog::Task, Some(p)).await,
        Route::Tasks(org, p) => catalog::create(ctx, &tx, &session, org, Catalog::Task, Some(p)).await,
        Route::Task(org, id) => catalog::update(ctx, &tx, &session, org, Catalog::Task, id).await,
        Route::Clients(org) if get => catalog::list(ctx, &tx, &session, org, Catalog::Client, None).await,
        Route::Clients(org) => catalog::create(ctx, &tx, &session, org, Catalog::Client, None).await,
        Route::Client(org, id) => catalog::update(ctx, &tx, &session, org, Catalog::Client, id).await,
        Route::Tags(org) if get => catalog::list(ctx, &tx, &session, org, Catalog::Tag, None).await,
        Route::Tags(org) => catalog::create(ctx, &tx, &session, org, Catalog::Tag, None).await,
        Route::Tag(org, id) => catalog::update(ctx, &tx, &session, org, Catalog::Tag, id).await,
        Route::Members(org) => members::list(&tx, &session, org).await,
        Route::Member(org, user) => members::update(ctx, &tx, &session, org, user).await,
        Route::Invitations(org) if get => members::invitations(ctx, &tx, &session, org).await,
        Route::Invitations(org) => members::invite(ctx, &tx, &session, org).await,
        Route::InvitationRevoke(org, id) => members::invitation_revoke(&tx, &session, org, id).await,
        Route::Report(org, view) => reports::get(ctx, &tx, &session, org, view).await,
        Route::Settings(org) if get => settings::get(ctx, &tx, &session, org).await,
        Route::Settings(org) => settings::update(ctx, &tx, &session, org).await,
        Route::Accounts(org) => accounts::list(&tx, &session, org).await,
        Route::Account(org, user) => accounts::get(ctx, &tx, &session, org, user).await,
        Route::Schedules(org, user) => accounts::schedule_create(ctx, &tx, &session, org, user).await,
        Route::ScheduleRemove(org, user, id) => accounts::schedule_remove(&tx, &session, org, user, id).await,
        Route::Bookings(org, user) => accounts::book(ctx, &tx, &session, org, user).await,
        Route::Holidays(org) if get => holidays::list(ctx, &tx, &session, org).await,
        Route::Holidays(org) => holidays::create(ctx, &tx, &session, org).await,
        Route::HolidayRemove(org, id) => holidays::remove(ctx, &tx, &session, org, id).await,
        Route::Absences(org) if get => absences::list(ctx, &tx, &session, org).await,
        Route::Absences(org) => absences::create(ctx, &tx, &session, org).await,
        Route::AbsenceDecide(org, id, decision) => absences::decide(ctx, &tx, &session, org, id, decision).await,
        Route::LeaveAccounts(org) => absences::leave_list(&tx, &session, org).await,
        Route::LeaveAccount(org, user) => absences::leave_get(&tx, &session, org, user).await,
        Route::Entitlements(org, user) => absences::entitlement_create(ctx, &tx, &session, org, user).await,
        Route::EntitlementRemove(org, user, id) => absences::entitlement_remove(&tx, &session, org, user, id).await,
        Route::LeaveBookings(org, user) => absences::book(ctx, &tx, &session, org, user).await,
        Route::Warnings(org) => warnings::list(ctx, &tx, &session, org).await,
        Route::WarningsPerson(org, user) => warnings::person(ctx, &tx, &session, org, user).await,
        Route::Record(org, user) => records::get(ctx, &tx, &session, org, user).await,
        Route::Timesheets(org) if get => timesheets::list(ctx, &tx, &session, org).await,
        Route::Timesheets(org) => timesheets::submit(ctx, &tx, &session, org).await,
        Route::TimesheetDecide(org, id, decision) => timesheets::decide(ctx, &tx, &session, org, id, decision).await,
        Route::Rates(org) if get => rates::list(&tx, &session, org).await,
        Route::Rates(org) => rates::create(ctx, &tx, &session, org).await,
        Route::RateRemove(org, id) => rates::remove(&tx, &session, org, id).await,
        Route::Budgets(org) => budgets::list(&tx, &session, org).await,
        Route::Budget(org, project) => budgets::update(ctx, &tx, &session, org, project).await,
        Route::Overview(org) => overview::get(ctx, &tx, &session, org).await,
        Route::Accept => members::accept(ctx, &tx, &session).await,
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

/// Argon2 check outside the async threads, limited parallelism (protection against overload).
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

// ---------------------------------------------------------------- Sign-in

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

/// Returns the response and whether the transaction should be committed.
async fn login(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> (ApiResult, bool) {
    match login_inner(ctx, tx).await {
        Ok(LoginOutcome::Done(r)) => (Ok(r), true),
        Ok(LoginOutcome::Rejected(e)) => (Err(e), true),
        Err(e) => (Err(e), false),
    }
}

enum LoginOutcome {
    Done(Resp),
    /// Rejected, but counters/audit should be stored.
    Rejected(ApiError),
}

async fn login_inner(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> Result<LoginOutcome, ApiError> {
    let cfg = ctx.auth_cfg();
    ctx.rate_limit()?;
    let req: LoginReq = ctx.json()?;
    let kind =
        Kind::parse(&req.client).ok_or_else(|| ApiError::bad_request("invalid_client", "error.invalid_client"))?;
    let email = req.email.trim().to_lowercase();
    if email.len() > 254 || req.password.len() > password::MAX_BYTES {
        return Err(ApiError::invalid_login());
    }
    let ip = ctx.ip.to_string();

    set_ctx(tx, "ppc_time.login_email", &email).await?;
    let user = tx.query_opt("SELECT id, status FROM app_user WHERE lower(email) = $1", &[&email]).await?;
    set_ctx(tx, "ppc_time.login_email", "").await?;

    let Some(user) = user else {
        let _ = verify_password(ctx.state, &req.password, password::DUMMY_HASH).await;
        system_audit(tx, None, "auth.login_failed", json!({ "reason": "unknown_account", "ip": ip })).await?;
        return Ok(LoginOutcome::Rejected(ApiError::invalid_login()));
    };
    let user_id: Uuid = user.get(0);
    let status: String = user.get(1);
    set_ctx(tx, "ppc_time.user_id", &user_id.to_string()).await?;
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
            // Password correct, second factor missing: not a failed attempt, the client asks for the code.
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
             RETURNING ppc_time_rfc3339(expires_at)",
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

/// Signed-in session within the running transaction.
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
    set_ctx(tx, "ppc_time.session_token", &hash).await?;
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
    set_ctx(tx, "ppc_time.user_id", &session.user_id.to_string()).await?;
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

fn no_content() -> Resp {
    let mut r = Response::new(Full::new(Bytes::new()));
    *r.status_mut() = StatusCode::NO_CONTENT;
    r
}

async fn logout(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session) -> ApiResult {
    tx.execute("UPDATE user_session SET revoked_at = now() WHERE id = $1", &[&s.id]).await?;
    system_audit(tx, Some(s.user_id), "auth.logout", json!({ "session_id": s.id.to_string() })).await?;
    let mut r = no_content();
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
            concat!(
                "SELECT m.organization_id, o.name, m.role, ",
                granted!(),
                " FROM membership m JOIN organization o ON o.id = m.organization_id
                 WHERE m.user_id = $1 AND m.status = 'active' AND o.status = 'active' ORDER BY o.name"
            ),
            &[&s.user_id],
        )
        .await?;
    let orgs: Vec<Value> = orgs
        .iter()
        .map(|r| {
            let role: Role = stored_role(r.get(2))?;
            let rights = Rights::new(role, &r.get::<_, Vec<String>>(3)).names();
            Ok(json!({
                "id": r.get::<_, Uuid>(0), "name": r.get::<_, String>(1), "role": role.as_str(), "rights": rights,
            }))
        })
        .collect::<Result<_, ApiError>>()?;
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

/// Changes the person's own language setting, e.g. `sl` or `de-AT`.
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

/// Checks the current password again (for security-critical changes).
async fn reauthenticate(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, password: &str) -> Result<(), ApiError> {
    ctx.rate_limit()?;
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

// ---------------------------------------------------------------- Tenant

#[derive(Debug, Clone)]
struct Member {
    org: Uuid,
    role: Role,
    rights: Rights,
    location_stamping: bool,
}

impl Member {
    fn allows(&self, p: Permission) -> bool {
        self.rights.allows(p)
    }
}

/// Role from the database (valid because of CHECK).
fn stored_role(role: &str) -> Result<Role, ApiError> {
    role.parse().map_err(|e: String| ApiError::internal("log.what.role", &e))
}

/// Sets the tenant context and checks membership and permission.
/// Without membership: 404, so that IDs of other tenants are not confirmed.
async fn enter_org(tx: &Transaction<'_>, s: &Session, org: Uuid, perm: Permission) -> Result<Member, ApiError> {
    db::set_tenant(tx, org).await.map_err(|e| ApiError::internal("log.what.tenant", &e))?;
    let row = tx
        .query_opt(
            concat!(
                "SELECT m.role, m.status, o.status, o.location_stamping, ",
                granted!(),
                " FROM membership m JOIN organization o ON o.id = m.organization_id
                 WHERE m.organization_id = $1 AND m.user_id = $2"
            ),
            &[&org, &s.user_id],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (role, m_status, o_status): (String, String, String) = (row.get(0), row.get(1), row.get(2));
    if m_status != "active" || o_status != "active" {
        return Err(ApiError::forbidden());
    }
    let role = stored_role(&role)?;
    let member =
        Member { org, role, rights: Rights::new(role, &row.get::<_, Vec<String>>(4)), location_stamping: row.get(3) };
    if member.allows(perm) { Ok(member) } else { Err(ApiError::forbidden()) }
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

/// Writes `<entity>.update` with the old and new value per changed field; nothing if unchanged.
#[allow(clippy::too_many_arguments)]
async fn audit_changes(
    tx: &Transaction<'_>,
    m: &Member,
    s: &Session,
    entity: &str,
    id: Uuid,
    before: &Value,
    after: &Value,
    mut payload: Value,
) -> Result<(), ApiError> {
    let changes: serde_json::Map<String, Value> = after
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| before.get(k.as_str()) != Some(v))
        .map(|(k, v)| (k.clone(), json!({ "from": before.get(k.as_str()), "to": v })))
        .collect();
    if changes.is_empty() {
        return Ok(());
    }
    payload["changes"] = Value::Object(changes);
    org_audit(tx, m, s, &format!("{entity}.update"), entity, id, payload).await
}

/// Reads `user_id` from the query. Other people require `ViewTeam`.
fn target_user(ctx: &Ctx<'_>, s: &Session, m: &Member) -> Result<Uuid, ApiError> {
    match ctx.query("user_id") {
        None => Ok(s.user_id),
        Some(v) => {
            let u = Uuid::try_parse(&v).map_err(|_| ApiError::bad_request("invalid_input", "error.invalid_user_id"))?;
            if u != s.user_id && !m.allows(Permission::ViewTeam) {
                return Err(ApiError::forbidden());
            }
            Ok(u)
        }
    }
}

/// Period from `from`/`to` (RFC 3339); default: the last 7 days.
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

// ---------------------------------------------------------------- Clocking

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
    /// Allowed transitions: in only when absent, out from work or break, break only while working.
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
            "SELECT kind, ppc_time_rfc3339(server_time) FROM clock_event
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
    if req.client_time.as_ref().is_some_and(|t| !is_rfc3339(t)) {
        return Err(ApiError::bad_request("invalid_input", "error.invalid_client_time"));
    }
    // Serialises stamps of the same person (no double transitions with parallel requests).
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
             RETURNING ppc_time_rfc3339(server_time), ppc_time_rfc3339(client_time)",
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
            "SELECT id, kind, ppc_time_rfc3339(server_time), ppc_time_rfc3339(client_time), source,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes() {
        let o = "0190f0e0-0000-7000-8000-000000000001";
        assert_eq!(Route::parse("/api/v1/auth/login"), Some(Route::Login));
        assert_eq!(Route::parse(&format!("/api/v1/orgs/{o}/clock")), Some(Route::Clock(Uuid::try_parse(o).unwrap())));
        assert_eq!(Route::parse("/api/v1/orgs/not-a-uuid/clock"), None);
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
    fn rfc3339_shape() {
        for ok in ["2026-12-19T08:00:00Z", "2026-12-19T08:00:00+01:00", "2026-12-19T08:00:00.123456-05:30"] {
            assert!(is_rfc3339(ok), "{ok}");
        }
        for bad in [
            "",
            "now",
            "infinity",
            "2026-12-19",
            "2026-12-19T08:00:00",
            "2026-12-19 08:00:00Z",
            "2026-12-19T08:00:00.Z",
            "2026-12-19T08:00:00.1234567890Z",
            "2026-12-19T08:00:00+0100",
            "2026-12-19T08:00:0\u{e4}Z",
            "2026-12-19T08:00:00ZZ",
        ] {
            assert!(!is_rfc3339(bad), "{bad}");
        }
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(pct_decode("2026-12-19T10%3A00%3A00%2B01%3A00").unwrap(), "2026-12-19T10:00:00+01:00");
        assert_eq!(pct_decode("a+b").unwrap(), "a+b");
        assert!(pct_decode("%zz").is_none());
        assert!(pct_decode("%4").is_none());
    }
}
