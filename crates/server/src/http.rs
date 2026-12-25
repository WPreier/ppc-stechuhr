// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! HTTP server behind SeDat: peer allowlist, PROXY protocol, limits, routes.

use std::convert::Infallible;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use bytes::Bytes;
use http::{HeaderValue, Method, Request, Response, StatusCode, header};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};

use crate::auth::RateLimiter;
use crate::config::{ProxyMode, Secrets, Validated};
use crate::i18n::{self, Lang, op};
use crate::mcon::Mailer;
use crate::proxy_protocol::{self, Outcome};
use crate::version::VersionInfo;

/// Which listener accepted a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listener {
    Public,
    Admin,
}

impl Listener {
    fn label(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Admin => "admin",
        }
    }
}

/// Parts that can be replaced at runtime (reload via SIGHUP).
#[derive(Debug)]
pub struct Runtime {
    pub config: Validated,
    pub secrets: Secrets,
    /// `None` as long as M-Con is not configured.
    pub mail: Option<Mailer>,
}

impl Runtime {
    pub fn new(config: Validated, secrets: Secrets) -> Result<Self, String> {
        let mail = Mailer::new(config.config.mail.as_ref(), &secrets)?;
        Ok(Self { config, secrets, mail })
    }
}

/// State shared by all connections.
pub struct AppState {
    pub runtime: ArcSwap<Runtime>,
    pub pool: Option<deadpool_postgres::Pool>,
    pub metrics: Metrics,
    /// Limits parallel Argon2 computations (64 MiB of memory each, CPU-intensive): 4 at most.
    pub hash_slots: Semaphore,
    /// Sign-in attempts per client IP.
    pub login_limiter: RateLimiter,
}

impl AppState {
    #[must_use]
    pub fn new(runtime: Runtime, pool: Option<deadpool_postgres::Pool>) -> Self {
        let cpus = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
        Self {
            runtime: ArcSwap::from_pointee(runtime),
            pool,
            metrics: Metrics::default(),
            hash_slots: Semaphore::new(cpus.clamp(1, 4)),
            login_limiter: RateLimiter::default(),
        }
    }
}

/// Simple counters in the Prometheus text format.
#[derive(Debug, Default)]
pub struct Metrics {
    // [listener][status class 1xx..5xx]
    requests: [[AtomicU64; 5]; 2],
    rejected_peers: AtomicU64,
    proxy_errors: AtomicU64,
    // Attempts to hand a message to M-Con, see `MAIL_RESULTS`
    mails: [AtomicU64; 3],
}

const MAIL_RESULTS: [&str; 3] = ["accepted", "retry", "failed"];

impl Metrics {
    fn record(&self, l: Listener, status: StatusCode) {
        let li = usize::from(l == Listener::Admin);
        let ci = usize::from(status.as_u16() / 100).saturating_sub(1).min(4);
        self.requests[li][ci].fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn record_mail(&self, result: &str) {
        if let Some(i) = MAIL_RESULTS.iter().position(|r| *r == result) {
            self.mails[i].fetch_add(1, Ordering::Relaxed);
        }
    }

    fn render(&self) -> String {
        let mut out = String::new();
        out.push_str("# TYPE ppc_time_build_info gauge\n");
        out.push_str(&format!("ppc_time_build_info{{version=\"{}\"}} 1\n", crate::version::VERSION));
        out.push_str("# TYPE ppc_time_http_requests_total counter\n");
        for (li, l) in [Listener::Public, Listener::Admin].into_iter().enumerate() {
            for ci in 0..5 {
                out.push_str(&format!(
                    "ppc_time_http_requests_total{{listener=\"{}\",code=\"{}xx\"}} {}\n",
                    l.label(),
                    ci + 1,
                    self.requests[li][ci].load(Ordering::Relaxed)
                ));
            }
        }
        out.push_str("# TYPE ppc_time_rejected_peers_total counter\n");
        out.push_str(&format!("ppc_time_rejected_peers_total {}\n", self.rejected_peers.load(Ordering::Relaxed)));
        out.push_str("# TYPE ppc_time_proxy_protocol_errors_total counter\n");
        out.push_str(&format!("ppc_time_proxy_protocol_errors_total {}\n", self.proxy_errors.load(Ordering::Relaxed)));
        out.push_str("# TYPE ppc_time_mails_total counter\n");
        for (result, n) in MAIL_RESULTS.iter().zip(&self.mails) {
            out.push_str(&format!("ppc_time_mails_total{{result=\"{result}\"}} {}\n", n.load(Ordering::Relaxed)));
        }
        out
    }
}

/// Accepts connections until `shutdown` changes to `true`. Then waits up to
/// `drain` for running connections.
pub async fn serve(
    listener: TcpListener,
    kind: Listener,
    state: Arc<AppState>,
    mut shutdown: watch::Receiver<bool>,
    drain: Duration,
) {
    let max = state.runtime.load().config.config.server.max_connections;
    let slots = Arc::new(Semaphore::new(max));
    loop {
        let accepted = tokio::select! {
            r = listener.accept() => r,
            _ = shutdown.changed() => break,
        };
        let (stream, peer) = match accepted {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, listener = kind.label(), "{}", op("log.accept_failed", &[]));
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else {
            tracing::warn!(listener = kind.label(), "{}", op("log.connection_limit", &[]));
            continue;
        };
        let state = Arc::clone(&state);
        let shutdown = shutdown.clone();
        tokio::spawn(async move {
            handle_connection(stream, peer, kind, state, shutdown).await;
            drop(permit);
        });
    }
    let deadline = Instant::now() + drain;
    while slots.available_permits() < max && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn handle_connection(
    stream: TcpStream,
    peer: SocketAddr,
    kind: Listener,
    state: Arc<AppState>,
    mut shutdown: watch::Receiver<bool>,
) {
    let rt = state.runtime.load_full();
    let server = &rt.config.config.server;
    if !rt.config.peers.allows(peer.ip()) {
        state.metrics.rejected_peers.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(peer = %peer, listener = kind.label(), "{}", op("log.peer_rejected", &[]));
        return;
    }
    let _ = stream.set_nodelay(true);
    let header_timeout = Duration::from_secs(server.header_timeout_secs);
    let (client, io) = match accept_proxy(stream, peer, rt.config.config.trust.proxy_protocol, header_timeout).await {
        Ok(v) => v,
        Err(e) => {
            state.metrics.proxy_errors.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(peer = %peer, error = %e, "{}", op("log.proxy_rejected", &[]));
            return;
        }
    };
    let request_timeout = Duration::from_secs(server.request_timeout_secs);
    let svc_state = Arc::clone(&state);
    let service = service_fn(move |req: Request<Incoming>| {
        let state = Arc::clone(&svc_state);
        async move { Ok::<_, Infallible>(respond(req, kind, client, &state, request_timeout).await) }
    });
    let conn = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(header_timeout)
        .max_buf_size(server.max_header_bytes)
        .keep_alive(true)
        .serve_connection(TokioIo::new(io), service);
    tokio::pin!(conn);
    tokio::select! {
        r = conn.as_mut() => {
            if let Err(e) = r {
                tracing::debug!(error = %e, "{}", op("log.http_closed", &[]));
            }
        }
        _ = shutdown.changed() => {
            conn.as_mut().graceful_shutdown();
            let _ = conn.await;
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum AcceptError {
    #[error("{}", op("err.accept_timeout", &[]))]
    Timeout,
    #[error("{}", op("err.accept_closed", &[]))]
    Closed,
    #[error("{}", op("err.proxy_missing", &[]))]
    Missing,
    #[error(transparent)]
    Proxy(#[from] proxy_protocol::ProxyError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Reads the optional PROXY header and returns the client address and the stream,
/// preceded by the payload that has already been read.
async fn accept_proxy(
    mut stream: TcpStream,
    peer: SocketAddr,
    mode: ProxyMode,
    timeout: Duration,
) -> Result<(SocketAddr, Prefixed), AcceptError> {
    if mode == ProxyMode::Off {
        return Ok((peer, Prefixed::new(Vec::new(), stream)));
    }
    let mut buf = Vec::with_capacity(256);
    let read = async {
        loop {
            match proxy_protocol::parse(&buf)? {
                Outcome::Incomplete => {
                    let mut chunk = [0u8; 512];
                    let want = (proxy_protocol::MAX_HEADER_LEN - buf.len()).min(chunk.len());
                    let n = stream.read(&mut chunk[..want.max(1)]).await?;
                    if n == 0 {
                        return Err(AcceptError::Closed);
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                Outcome::NotProxy => {
                    return if mode == ProxyMode::Required { Err(AcceptError::Missing) } else { Ok((peer, 0)) };
                }
                Outcome::Header { len, source } => return Ok((source.unwrap_or(peer), len)),
            }
        }
    };
    let (client, consumed) = tokio::time::timeout(timeout, read).await.map_err(|_| AcceptError::Timeout)??;
    let rest = buf.split_off(consumed);
    Ok((client, Prefixed::new(rest, stream)))
}

/// TCP stream preceded by bytes that have already been read.
pub struct Prefixed {
    prefix: Vec<u8>,
    pos: usize,
    inner: TcpStream,
}

impl Prefixed {
    fn new(prefix: Vec<u8>, inner: TcpStream) -> Self {
        Self { prefix, pos: 0, inner }
    }
}

impl AsyncRead for Prefixed {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if self.pos < self.prefix.len() {
            let n = (self.prefix.len() - self.pos).min(buf.remaining());
            let start = self.pos;
            buf.put_slice(&self.prefix[start..start + n]);
            self.pos += n;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for Prefixed {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

type Resp = Response<Full<Bytes>>;

async fn respond(
    req: Request<Incoming>,
    kind: Listener,
    client: SocketAddr,
    state: &AppState,
    timeout: Duration,
) -> Resp {
    let started = Instant::now();
    let request_id = request_id(&req);
    let lang = Lang::negotiate(req.headers().get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()));
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let mut resp = match tokio::time::timeout(timeout, route(req, kind, client, state)).await {
        Ok(r) => r,
        Err(_) => problem(StatusCode::SERVICE_UNAVAILABLE, "timeout", "error.timeout"),
    };
    localize(&mut resp, lang);
    if method == Method::HEAD {
        *resp.body_mut() = Full::new(Bytes::new());
    }
    secure_headers(&mut resp, &request_id);
    state.metrics.record(kind, resp.status());
    tracing::info!(
        request_id = %request_id,
        listener = kind.label(),
        client = %client.ip(),
        method = %method,
        path = %path,
        status = resp.status().as_u16(),
        ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "request"
    );
    resp
}

/// Takes over a valid `x-request-id` from SeDat or creates a new one.
fn request_id(req: &Request<Incoming>) -> String {
    req.headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| {
            !v.is_empty()
                && v.len() <= 128
                && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
        .map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned)
}

/// Public endpoints without sign-in and without tenant data.
fn is_static_api(path: &str) -> bool {
    matches!(path, "/api/v1/version" | "/api/v1/languages" | "/api/v1/auth/options")
        || path.starts_with("/api/v1/i18n/")
}

async fn route(req: Request<Incoming>, kind: Listener, client: SocketAddr, state: &AppState) -> Resp {
    let path = req.uri().path();
    if kind == Listener::Public && path.starts_with("/api/v1/") && !is_static_api(path) {
        return crate::api::handle(req, client, state).await;
    }
    let known = match kind {
        Listener::Public => is_static_api(path),
        Listener::Admin => matches!(path, "/healthz" | "/readyz" | "/version" | "/metrics"),
    };
    if !known {
        return problem(StatusCode::NOT_FOUND, "not_found", "error.unknown_path");
    }
    if req.method() != Method::GET && req.method() != Method::HEAD {
        let mut r = problem(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed", "error.method_not_allowed");
        r.headers_mut().insert(header::ALLOW, HeaderValue::from_static("GET, HEAD"));
        return r;
    }
    match path {
        "/healthz" => text(StatusCode::OK, "ok\n"),
        "/readyz" => readiness(state).await,
        "/version" | "/api/v1/version" => {
            let db = schema_version(state).await.ok();
            json_resp(StatusCode::OK, &json!(VersionInfo::new(db)))
        }
        "/api/v1/languages" => json_resp(StatusCode::OK, &i18n::languages_json()),
        // What the sign-in page may offer.
        "/api/v1/auth/options" => {
            json_resp(StatusCode::OK, &json!({ "password_reset": state.runtime.load().mail.is_some() }))
        }
        "/metrics" => {
            if !authorized(&req, &state.runtime.load().secrets.admin_token) {
                let mut r = problem(StatusCode::UNAUTHORIZED, "unauthorized", "error.bearer_required");
                r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
                return r;
            }
            let mut r = text(StatusCode::OK, &state.metrics.render());
            r.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"));
            r
        }
        _ => path.strip_prefix("/api/v1/i18n/").and_then(i18n::catalog_json).map_or_else(
            || problem(StatusCode::NOT_FOUND, "not_found", "error.unknown_path"),
            |c| json_resp(StatusCode::OK, &c),
        ),
    }
}

async fn schema_version(state: &AppState) -> Result<i32, String> {
    let pool = state.pool.as_ref().ok_or_else(|| op("err.no_database", &[]))?;
    let client = pool.get().await.map_err(|e| e.to_string())?;
    crate::db::ensure_current(&client).await.map_err(|e| e.to_string())
}

async fn readiness(state: &AppState) -> Resp {
    match schema_version(state).await {
        Ok(v) => json_resp(StatusCode::OK, &json!({ "status": "ready", "db_schema": v })),
        Err(e) => {
            tracing::warn!(error = %e, "{}", op("log.not_ready", &[]));
            json_resp(StatusCode::SERVICE_UNAVAILABLE, &json!({ "status": "not_ready", "reason": "database" }))
        }
    }
}

/// Compares the bearer token in constant time (through SHA-256 of both values).
fn authorized(req: &Request<Incoming>, expected: &str) -> bool {
    let Some(given) =
        req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "))
    else {
        return false;
    };
    constant_time_eq(given.as_bytes(), expected.as_bytes())
}

pub use crate::crypto::constant_time_eq;

fn text(status: StatusCode, body: &str) -> Resp {
    build(status, "text/plain; charset=utf-8", Bytes::from(body.to_owned()))
}

pub(crate) fn json_resp(status: StatusCode, v: &serde_json::Value) -> Resp {
    build(status, "application/json", Bytes::from(v.to_string()))
}

/// Error response not translated yet; `localize` writes the body in the language of the request.
#[derive(Debug, Clone)]
struct Problem {
    code: &'static str,
    key: &'static str,
    args: Vec<(&'static str, String)>,
}

/// Error response according to RFC 9457; `key` is a key in the user catalogue.
pub(crate) fn problem(status: StatusCode, code: &'static str, key: &'static str) -> Resp {
    problem_with(status, code, key, Vec::new())
}

pub(crate) fn problem_with(
    status: StatusCode,
    code: &'static str,
    key: &'static str,
    args: Vec<(&'static str, String)>,
) -> Resp {
    let mut r = build(status, "application/problem+json", Bytes::new());
    r.extensions_mut().insert(Problem { code, key, args });
    r
}

/// Inserts the text of an error response in the negotiated language.
fn localize(r: &mut Resp, lang: Lang) {
    let Some(p) = r.extensions_mut().remove::<Problem>() else { return };
    let title = i18n::message(lang, p.key, &p.args);
    let body = json!({ "type": "about:blank", "title": title, "status": r.status().as_u16(), "code": p.code });
    *r.body_mut() = Full::new(Bytes::from(body.to_string()));
    r.headers_mut().insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(lang.code()));
    r.headers_mut().insert(header::VARY, HeaderValue::from_static("accept-language"));
}

pub(crate) fn build(status: StatusCode, content_type: &'static str, body: Bytes) -> Resp {
    let mut r = Response::new(Full::new(body));
    *r.status_mut() = status;
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    r
}

fn secure_headers(r: &mut Resp, request_id: &str) {
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'; base-uri 'none'"),
    );
    h.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    if let Ok(v) = HeaderValue::from_str(request_id) {
        h.insert("x-request-id", v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_render() {
        let m = Metrics::default();
        m.record(Listener::Public, StatusCode::NOT_FOUND);
        let out = m.render();
        assert!(out.contains("ppc_time_http_requests_total{listener=\"public\",code=\"4xx\"} 1"));
    }
}
