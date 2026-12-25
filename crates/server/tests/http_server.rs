// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! End-to-end tests of the HTTP server over real TCP connections.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ppc_time_server::config::{Config, DEFAULT_CONFIG, Secrets};
use ppc_time_server::db;
use ppc_time_server::http::{self, AppState, Listener, Runtime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

const TOKEN: &str = "test-token-0123456789-0123456789-abc";

struct Server {
    public: SocketAddr,
    admin: SocketAddr,
    _stop: watch::Sender<bool>,
}

async fn start(config_text: &str, pool: Option<deadpool_postgres::Pool>) -> Server {
    let config = Config::parse(config_text, Path::new("test.toml")).unwrap();
    let secrets = Secrets::parse(
        &format!("admin_token = \"{TOKEN}\"\ndata_key = \"{}\"", "0123456789abcdef".repeat(4)),
        Path::new("s.toml"),
    )
    .unwrap();
    let state = Arc::new(AppState::new(Runtime::new(config, secrets).unwrap(), pool));
    let (tx, rx) = watch::channel(false);
    let p = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (public, admin) = (p.local_addr().unwrap(), a.local_addr().unwrap());
    let d = Duration::from_secs(1);
    tokio::spawn(http::serve(p, Listener::Public, Arc::clone(&state), rx.clone(), d));
    tokio::spawn(http::serve(a, Listener::Admin, state, rx, d));
    Server { public, admin, _stop: tx }
}

/// Sends raw bytes and returns the whole response (empty if the connection was dropped).
async fn raw(addr: SocketAddr, bytes: &[u8]) -> String {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(bytes).await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

fn get(path: &str, extra: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: time.ppc.at\r\nConnection: close\r\n{extra}\r\n").into_bytes()
}

#[tokio::test]
async fn routes_headers_proxy_and_auth() {
    let t = common::TestDb::start();
    let mut o = db::connect(&t.cfg, &t.cfg.owner_role).await.unwrap();
    db::migrate(&mut o).await.unwrap();
    let pool = db::app_pool(&t.cfg).unwrap();
    let srv = start(DEFAULT_CONFIG, Some(pool)).await;

    let r = raw(srv.admin, &get("/healthz", "")).await;
    assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    assert!(r.contains("x-content-type-options: nosniff"));
    assert!(r.contains("cache-control: no-store"));

    let r = raw(srv.admin, &get("/readyz", "")).await;
    assert!(r.starts_with("HTTP/1.1 200") && r.contains("\"db_schema\":11"), "{r}");

    // Plain HTTP (auto) with a valid request ID from SeDat.
    let r = raw(srv.public, &get("/api/v1/version", "x-request-id: abc-123\r\n")).await;
    assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    assert!(r.contains("x-request-id: abc-123"));
    assert!(r.contains(&format!("\"version\":\"{}\"", env!("CARGO_PKG_VERSION"))));

    // An invalid request ID is replaced.
    let r = raw(srv.public, &get("/api/v1/version", "x-request-id: <script>\r\n")).await;
    assert!(!r.contains("<script>"), "{r}");

    // PROXY v1 before the request.
    let mut req = b"PROXY TCP4 203.0.113.7 127.0.0.1 51234 8720\r\n".to_vec();
    req.extend(get("/api/v1/version", ""));
    assert!(raw(srv.public, &req).await.starts_with("HTTP/1.1 200"));

    // Broken PROXY header: the connection is closed without a response.
    let mut req = b"PROXY TCP4 999.0.0.1 127.0.0.1 1 2\r\n".to_vec();
    req.extend(get("/api/v1/version", ""));
    assert_eq!(raw(srv.public, &req).await, "");

    // Unknown path, wrong method, admin path on the public port.
    let r = raw(srv.public, &get("/admin", "")).await;
    assert!(r.starts_with("HTTP/1.1 404") && r.contains("application/problem+json"), "{r}");
    let r = raw(srv.public, &get("/metrics", "")).await;
    assert!(r.starts_with("HTTP/1.1 404"), "{r}");
    let r =
        raw(srv.public, b"POST /api/v1/version HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
    assert!(r.starts_with("HTTP/1.1 405") && r.contains("allow: GET, HEAD"), "{r}");

    // Metrics only with a token.
    assert!(raw(srv.admin, &get("/metrics", "")).await.starts_with("HTTP/1.1 401"));
    assert!(raw(srv.admin, &get("/metrics", "Authorization: Bearer wrong\r\n")).await.starts_with("HTTP/1.1 401"));
    let r = raw(srv.admin, &get("/metrics", &format!("Authorization: Bearer {TOKEN}\r\n"))).await;
    assert!(r.starts_with("HTTP/1.1 200") && r.contains("ppc_time_http_requests_total"), "{r}");

    // Headers that are too large are rejected.
    let big = format!("X-Big: {}\r\n", "a".repeat(40_000));
    let r = raw(srv.public, &get("/api/v1/version", &big)).await;
    assert!(!r.starts_with("HTTP/1.1 200"), "{}", &r[..r.len().min(80)]);
}

#[tokio::test]
async fn proxy_required_and_peer_allowlist() {
    let required = DEFAULT_CONFIG.replace("proxy_protocol = \"auto\"", "proxy_protocol = \"required\"");
    let srv = start(&required, None).await;
    assert_eq!(raw(srv.admin, &get("/healthz", "")).await, "", "dropped without a PROXY header");
    let mut req = b"PROXY TCP4 203.0.113.7 127.0.0.1 51234 8721\r\n".to_vec();
    req.extend(get("/healthz", ""));
    assert!(raw(srv.admin, &req).await.starts_with("HTTP/1.1 200"));
    // Without a database the service is not ready.
    let mut req = b"PROXY UNKNOWN\r\n".to_vec();
    req.extend(get("/readyz", ""));
    assert!(raw(srv.admin, &req).await.starts_with("HTTP/1.1 503"));

    let foreign =
        DEFAULT_CONFIG.replace("allowed_peers = [\"127.0.0.1/32\", \"::1/128\"]", "allowed_peers = [\"10.0.0.0/8\"]");
    let srv = start(&foreign, None).await;
    assert_eq!(raw(srv.admin, &get("/healthz", "")).await, "", "foreign peer dropped");
}
