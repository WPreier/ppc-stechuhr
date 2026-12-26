// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! End-to-end tests of the REST API: sign-in, sessions, CSRF, TOTP, lock,
//! roles, tenant separation, clocking, timer and audit chain.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![recursion_limit = "256"]

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ppc_time_server::audit::Verdict;
use ppc_time_server::config::{Config, DEFAULT_CONFIG, Secrets};
use ppc_time_server::http::{self, AppState, Listener, Runtime};
use ppc_time_server::rbac::Role;
use ppc_time_server::{admin, crypto, db, totp};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use uuid::Uuid;

const PW: &str = "a very good password";

struct Resp {
    status: u16,
    headers: String,
    body: Value,
}

impl Resp {
    fn code(&self) -> &str {
        self.body["code"].as_str().unwrap_or_default()
    }
}

#[derive(Clone, Default)]
struct Auth {
    bearer: Option<String>,
    cookie: Option<String>,
    csrf: Option<String>,
    lang: Option<&'static str>,
}

/// Status, headers and unchanged body of a response.
async fn raw(addr: SocketAddr, method: &str, path: &str, auth: &Auth, body: Option<Value>) -> (u16, String, Vec<u8>) {
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: time.ppc.at\r\nConnection: close\r\n");
    if let Some(t) = &auth.bearer {
        head.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    if let Some(c) = &auth.cookie {
        head.push_str(&format!("Cookie: __Host-ppc_time_session={c}\r\n"));
    }
    if let Some(c) = &auth.csrf {
        head.push_str(&format!("X-CSRF-Token: {c}\r\n"));
    }
    if let Some(l) = auth.lang {
        head.push_str(&format!("Accept-Language: {l}\r\n"));
    }
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    if !body.is_empty() {
        head.push_str("Content-Type: application/json\r\n");
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(head.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut out)).await.unwrap().unwrap();
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let headers = String::from_utf8(out[..split].to_vec()).unwrap();
    (headers[9..12].parse().unwrap(), headers, out.split_off(split + 4))
}

async fn call(addr: SocketAddr, method: &str, path: &str, auth: &Auth, body: Option<Value>) -> Resp {
    let (status, headers, body) = raw(addr, method, path, auth, body).await;
    let body = if body.is_empty() { Value::Null } else { serde_json::from_slice(&body).unwrap() };
    Resp { status, headers: headers.to_lowercase(), body }
}

async fn login(addr: SocketAddr, email: &str, password: &str, client: &str, totp: Option<String>) -> Resp {
    let mut b = json!({ "email": email, "password": password, "client": client });
    if let Some(t) = totp {
        b["totp"] = json!(t);
    }
    call(addr, "POST", "/api/v1/auth/login", &Auth::default(), Some(b)).await
}

async fn app_login(addr: SocketAddr, email: &str) -> Auth {
    let r = login(addr, email, PW, "app", None).await;
    assert_eq!(r.status, 200, "{}", r.body);
    Auth { bearer: Some(r.body["token"].as_str().unwrap().to_owned()), ..Auth::default() }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

/// Starts the public listener; it runs as long as the sender lives.
async fn serve(t: &common::TestDb) -> (SocketAddr, watch::Sender<bool>) {
    let config = DEFAULT_CONFIG.replace("login_attempts_per_minute = 10", "login_attempts_per_minute = 1000");
    let config = Config::parse(&config, Path::new("t.toml")).unwrap();
    let key = crypto::hex_encode(&crypto::random::<32>().unwrap());
    let secrets =
        Secrets::parse(&format!("admin_token = \"{}\"\ndata_key = \"{key}\"", "x".repeat(40)), Path::new("s")).unwrap();
    let state = Arc::new(AppState::new(Runtime::new(config, secrets).unwrap(), Some(db::app_pool(&t.cfg).unwrap())));
    let (stop, rx) = watch::channel(false);
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(http::serve(l, Listener::Public, state, rx, Duration::from_secs(1)));
    (addr, stop)
}

#[tokio::test]
async fn full_flow() {
    let t = common::TestDb::start();
    let mut o = db::connect(&t.cfg, &t.cfg.owner_role).await.unwrap();
    db::migrate(&mut o).await.unwrap();

    let org = admin::create_org(&mut o, "PPC", "Europe/Vienna").await.unwrap();
    let other = admin::create_org(&mut o, "Fremd GmbH", "Europe/Vienna").await.unwrap();
    let (boss, _) = admin::add_user(&mut o, org, "lead@ppc.at", "Boss", Role::Owner, Some(PW)).await.unwrap();
    let (worker, _) = admin::add_user(&mut o, org, "anna@ppc.at", "Anna", Role::Member, Some(PW)).await.unwrap();
    admin::add_user(&mut o, org, "bert@ppc.at", "Bert", Role::Member, Some(PW)).await.unwrap();
    admin::add_user(&mut o, other, "stranger@example.at", "Other", Role::Owner, Some(PW)).await.unwrap();
    // Existing person in a second tenant: no second account.
    let (again, created) = admin::add_user(&mut o, other, "ANNA@ppc.at", "Anna", Role::Member, None).await.unwrap();
    assert_eq!((again, created), (worker, false));

    let (addr, _stop) = serve(&t).await;
    let none = Auth::default();

    // --- Sign-in
    let r = login(addr, "anna@ppc.at", "falsches passwort", "app", None).await;
    assert_eq!((r.status, r.code()), (401, "invalid_credentials"));
    let r = login(addr, "niemand@ppc.at", PW, "app", None).await;
    assert_eq!((r.status, r.code()), (401, "invalid_credentials"), "same response for unknown accounts");
    let r = call(addr, "POST", "/api/v1/auth/login", &none, Some(json!({ "email": "a", "pw": "b" }))).await;
    assert_eq!((r.status, r.code()), (400, "invalid_json"));
    let r = call(addr, "GET", "/api/v1/me", &none, None).await;
    assert_eq!((r.status, r.code()), (401, "unauthenticated"));
    let r = call(addr, "GET", "/api/v1/auth/login", &none, None).await;
    assert_eq!(r.status, 405);
    assert!(r.headers.contains("allow: post"));

    let anna = app_login(addr, "Anna@PPC.at").await;
    let r = call(addr, "GET", "/api/v1/me", &anna, None).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["email"], "anna@ppc.at");
    assert_eq!(r.body["organizations"].as_array().unwrap().len(), 2, "{}", r.body);
    assert_eq!(r.body["mfa_enabled"], false);

    // --- Languages: error texts by Accept-Language, catalogue, own setting
    let title = async |lang| {
        let a = Auth { lang, ..Auth::default() };
        let r = call(addr, "GET", "/api/v1/me", &a, None).await;
        assert_eq!((r.status, r.code()), (401, "unauthenticated"));
        assert!(r.headers.contains("vary: accept-language"));
        (r.body["title"].as_str().unwrap().to_owned(), r.headers)
    };
    assert_eq!(title(None).await.0, "Anmeldung erforderlich");
    assert_eq!(title(Some("el;q=1, en;q=0.5")).await.0, "Sign-in required");
    let (t_sl, h) = title(Some("sl-SI,sl;q=0.9,en;q=0.1")).await;
    assert_eq!(t_sl, "Potrebna je prijava");
    assert!(h.contains("content-language: sl"), "{h}");
    let r = call(addr, "GET", "/api/v1/languages", &none, None).await;
    let langs = r.body["languages"].as_array().unwrap().clone();
    assert_eq!((r.status, langs.len()), (200, 22));
    for l in &langs {
        let r = call(addr, "GET", l["catalog"].as_str().unwrap(), &none, None).await;
        assert_eq!((r.status, &r.body["language"]), (200, &l["code"]));
        assert!(r.body["messages"]["ui.clock.in"].is_string());
    }
    for bad in ["el", "bg", "de/", "..%2f", ""] {
        assert_eq!(call(addr, "GET", &format!("/api/v1/i18n/{bad}"), &none, None).await.status, 404, "{bad}");
    }
    assert_eq!(call(addr, "POST", "/api/v1/languages", &none, None).await.status, 405);
    assert_eq!(call(addr, "PATCH", "/api/v1/me", &none, Some(json!({ "locale": "fr" }))).await.status, 401);
    let r = call(addr, "PATCH", "/api/v1/me", &anna, Some(json!({ "locale": "el" }))).await;
    assert_eq!((r.status, r.code()), (422, "invalid_locale"));
    let r = call(addr, "PATCH", "/api/v1/me", &anna, Some(json!({ "locale": "fr" }))).await;
    assert_eq!((r.status, r.body["locale"].as_str()), (200, Some("fr")), "{}", r.body);
    assert_eq!(call(addr, "GET", "/api/v1/me", &anna, None).await.body["locale"], "fr");

    // --- Browser session: cookie + CSRF
    let r = login(addr, "anna@ppc.at", PW, "web", None).await;
    assert_eq!(r.status, 200);
    assert!(r.body.get("token").is_none(), "the browser gets the token only as a cookie");
    let cookie_line = r.headers.lines().find(|l| l.starts_with("set-cookie:")).unwrap().to_owned();
    for attr in ["httponly", "secure", "samesite=strict", "path=/"] {
        assert!(cookie_line.contains(attr), "{cookie_line}");
    }
    let cookie = cookie_line.split_once('=').unwrap().1.split(';').next().unwrap().to_owned();
    let web = Auth { cookie: Some(cookie.clone()), csrf: None, ..Auth::default() };
    let clock = format!("/api/v1/orgs/{org}/clock");
    let r = call(addr, "GET", &clock, &web, None).await;
    assert_eq!((r.status, r.body["state"].as_str()), (200, Some("out")));
    let r = call(addr, "POST", &clock, &web, Some(json!({ "kind": "in" }))).await;
    assert_eq!((r.status, r.code()), (403, "csrf"));
    let r = call(addr, "PATCH", "/api/v1/me", &web, Some(json!({ "locale": "en" }))).await;
    assert_eq!((r.status, r.code()), (403, "csrf"));
    let bad = Auth { csrf: Some("0".repeat(64)), ..web.clone() };
    assert_eq!(call(addr, "POST", &clock, &bad, Some(json!({ "kind": "in" }))).await.status, 403);
    // A browser token in the bearer header is not accepted (and vice versa).
    let swapped = Auth { bearer: Some(cookie.clone()), ..Auth::default() };
    assert_eq!(call(addr, "GET", "/api/v1/me", &swapped, None).await.status, 401);
    // Correct CSRF token from the same sign-in (Bert).
    let r = login(addr, "bert@ppc.at", PW, "web", None).await;
    let bert_web = Auth { cookie: Some(cookie_of(&r)), csrf: Some(r_csrf(&r)), ..Auth::default() };
    let r = call(addr, "POST", &clock, &bert_web, Some(json!({ "kind": "in" }))).await;
    assert_eq!(r.status, 201, "{}", r.body);
    let r = call(addr, "POST", "/api/v1/auth/logout", &bert_web, None).await;
    assert_eq!(r.status, 204);
    assert!(r.headers.contains("max-age=0"), "cookie is deleted");
    assert_eq!(call(addr, "GET", &clock, &bert_web, None).await.status, 401);

    // --- Clocking (app session)
    let r = call(addr, "POST", &clock, &anna, Some(json!({ "kind": "out" }))).await;
    assert_eq!((r.status, r.code()), (409, "invalid_transition"));
    let r =
        call(addr, "POST", &clock, &anna, Some(json!({ "kind": "in", "client_time": "2026-12-19T08:00:00+01:00" })))
            .await;
    assert_eq!(r.status, 201, "{}", r.body);
    assert_eq!(r.body["client_time"], "2026-12-19T07:00:00.000000Z");
    assert_eq!(call(addr, "POST", &clock, &anna, Some(json!({ "kind": "in" }))).await.status, 409);
    let r = call(
        addr,
        "POST",
        &clock,
        &anna,
        Some(json!({ "kind": "break_start", "location": { "lat": 48.2, "lon": 16.37 } })),
    )
    .await;
    assert_eq!((r.status, r.code()), (422, "location_disabled"));
    assert_eq!(call(addr, "POST", &clock, &anna, Some(json!({ "kind": "break_start" }))).await.status, 201);
    assert_eq!(call(addr, "POST", &clock, &anna, Some(json!({ "kind": "out" }))).await.status, 201);
    let r = call(addr, "POST", &clock, &anna, Some(json!({ "kind": "in", "client_time": "gestern" }))).await;
    assert_eq!((r.status, r.code()), (400, "invalid_input"));
    let r = call(addr, "GET", &format!("{clock}/events"), &anna, None).await;
    assert_eq!(r.body["events"].as_array().unwrap().len(), 3, "{}", r.body);
    // Anna may not read other people's stamps, the boss may.
    let r = call(addr, "GET", &format!("{clock}/events?user_id={boss}"), &anna, None).await;
    assert_eq!(r.status, 403);
    let lead = app_login(addr, "lead@ppc.at").await;
    let r = call(addr, "GET", &format!("{clock}/events?user_id={worker}"), &lead, None).await;
    assert_eq!((r.status, r.body["events"].as_array().unwrap().len()), (200, 3));

    // --- Timer and projects
    let projects = format!("/api/v1/orgs/{org}/projects");
    let r = call(addr, "POST", &projects, &anna, Some(json!({ "name": "Client project" }))).await;
    assert_eq!(r.status, 403, "members do not create projects");
    let r = call(addr, "POST", &projects, &lead, Some(json!({ "name": "Client project", "color": "#AA0000" }))).await;
    assert_eq!(r.status, 201, "{}", r.body);
    let project = r.body["id"].as_str().unwrap().to_owned();
    let r = call(addr, "GET", &projects, &anna, None).await;
    assert_eq!(r.body["projects"][0]["color"], "#aa0000");

    let start = format!("/api/v1/orgs/{org}/timer/start");
    let r = call(addr, "POST", &start, &anna, Some(json!({ "project_id": project, "description": "Analysis" }))).await;
    assert_eq!(r.status, 201, "{}", r.body);
    assert_eq!(r.body["billable"], true, "taken over from the project");
    assert_eq!(call(addr, "POST", &start, &anna, Some(json!({}))).await.code(), "timer_running");
    let r = call(addr, "GET", &format!("/api/v1/orgs/{org}/timer"), &anna, None).await;
    assert_eq!(r.body["running"]["description"], "Analysis");
    let stop = format!("/api/v1/orgs/{org}/timer/stop");
    assert_eq!(call(addr, "POST", &stop, &anna, None).await.status, 200);
    assert_eq!(call(addr, "POST", &stop, &anna, None).await.code(), "no_timer");
    let r = call(addr, "GET", &format!("/api/v1/orgs/{org}/time-entries"), &anna, None).await;
    let entries = r.body["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0]["end_at"].is_string());

    // --- Roles and tenant separation
    let members = format!("/api/v1/orgs/{org}/members");
    assert_eq!(call(addr, "GET", &members, &anna, None).await.status, 403);
    let r = call(addr, "GET", &members, &lead, None).await;
    assert_eq!(r.body["members"].as_array().unwrap().len(), 3);
    let stranger = app_login(addr, "stranger@example.at").await;
    let r = call(addr, "GET", &clock, &stranger, None).await;
    assert_eq!(r.status, 404, "another tenant is not confirmed");
    let r = call(addr, "GET", &format!("/api/v1/orgs/{}/clock", Uuid::now_v7()), &lead, None).await;
    assert_eq!(r.status, 404);

    // --- Lock after failed attempts
    for _ in 0..5 {
        assert_eq!(login(addr, "bert@ppc.at", "wrong wrong wrong", "app", None).await.status, 401);
    }
    let r = login(addr, "bert@ppc.at", PW, "app", None).await;
    assert_eq!((r.status, r.code()), (401, "invalid_credentials"), "locked despite the correct password");
    admin::set_password(&mut o, "bert@ppc.at", "a new good password").await.unwrap();
    assert_eq!(login(addr, "bert@ppc.at", "a new good password", "app", None).await.status, 200);

    // --- TOTP
    let setup = "/api/v1/me/totp/setup";
    let r = call(addr, "POST", setup, &anna, Some(json!({ "current_password": "falsch" }))).await;
    assert_eq!((r.status, r.code()), (403, "invalid_password"));
    let r = call(addr, "POST", setup, &anna, Some(json!({ "current_password": PW }))).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(r.body["otpauth_uri"].as_str().unwrap().starts_with("otpauth://totp/PPC-Time:anna@ppc.at?"));
    let secret = crypto::b32_decode(r.body["secret"].as_str().unwrap()).unwrap();
    let step = totp::step(now_secs());
    let r = call(addr, "POST", "/api/v1/me/totp/confirm", &anna, Some(json!({ "code": "000000" }))).await;
    assert!(r.status == 422 || totp::code(&secret, step) == 0);
    let code = |s: u64| format!("{:06}", totp::code(&secret, s));
    let r = call(addr, "POST", "/api/v1/me/totp/confirm", &anna, Some(json!({ "code": code(step) }))).await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = login(addr, "anna@ppc.at", PW, "app", None).await;
    assert_eq!((r.status, r.code()), (401, "mfa_required"));
    let r = login(addr, "anna@ppc.at", PW, "app", Some(code(step))).await;
    assert_eq!(r.status, 401, "the same code twice (replay)");
    let r = login(addr, "anna@ppc.at", PW, "app", Some(code(step + 1))).await;
    assert_eq!(r.status, 200, "{}", r.body);

    // --- Changing the password ends other sessions
    let r = call(
        addr,
        "POST",
        "/api/v1/me/password",
        &lead,
        Some(json!({ "current_password": PW, "new_password": "short" })),
    )
    .await;
    assert_eq!((r.status, r.code()), (422, "weak_password"));
    assert_eq!(r.body["title"], "Passwort muss mindestens 12 Zeichen haben");
    let lead2 = app_login(addr, "lead@ppc.at").await;
    let r = call(
        addr,
        "POST",
        "/api/v1/me/password",
        &lead,
        Some(json!({ "current_password": PW, "new_password": "brand new password 2027" })),
    )
    .await;
    assert_eq!((r.status, r.body["revoked_sessions"].as_u64()), (200, Some(1)), "{}", r.body);
    assert_eq!(call(addr, "GET", "/api/v1/me", &lead2, None).await.code(), "session_expired");
    assert_eq!(call(addr, "GET", "/api/v1/me", &lead, None).await.status, 200);

    // --- Sign-out
    assert_eq!(call(addr, "POST", "/api/v1/auth/logout", &lead, None).await.status, 204);
    assert_eq!(call(addr, "GET", "/api/v1/me", &lead, None).await.status, 401);

    // --- Audit chains are complete; manipulation is detected
    match admin::verify_audit(&mut o, Some(org)).await.unwrap() {
        Verdict::Ok { entries } => assert!(entries >= 10, "{entries}"),
        v => panic!("{v:?}"),
    }
    match admin::verify_audit(&mut o, None).await.unwrap() {
        Verdict::Ok { entries } => assert!(entries >= 15, "{entries}"),
        v => panic!("{v:?}"),
    }
    // Simulated manipulation by a superuser (switch off trigger, change content).
    t.psql(
        "ppc_time",
        &format!(
            "ALTER TABLE audit_log DISABLE TRIGGER audit_log_immutable;
             UPDATE audit_log SET payload = '{{\"kind\":\"out\"}}' WHERE seq = (SELECT min(seq) FROM audit_log
               WHERE organization_id = '{org}' AND action = 'clock.event');
             ALTER TABLE audit_log ENABLE TRIGGER audit_log_immutable;"
        ),
    );
    assert!(matches!(admin::verify_audit(&mut o, Some(org)).await.unwrap(), Verdict::Broken { .. }));

    // The database role of the service sees no credentials without a context.
    let a = db::connect(&t.cfg, &t.cfg.app_role).await.unwrap();
    let n: i64 = a.query_one("SELECT count(*) FROM user_credential", &[]).await.unwrap().get(0);
    assert_eq!(n, 0);
}

fn r_csrf(r: &Resp) -> String {
    r.body["csrf_token"].as_str().unwrap().to_owned()
}

fn cookie_of(r: &Resp) -> String {
    let line = r.headers.lines().find(|l| l.starts_with("set-cookie:")).unwrap();
    line.split_once('=').unwrap().1.split(';').next().unwrap().to_owned()
}

/// Test environment with one tenant and one person per role.
struct Team {
    t: common::TestDb,
    o: tokio_postgres::Client,
    org: Uuid,
    addr: SocketAddr,
    _stop: watch::Sender<bool>,
}

impl Team {
    async fn start(people: &[(&str, Role)]) -> Self {
        let t = common::TestDb::start();
        let mut o = db::connect(&t.cfg, &t.cfg.owner_role).await.unwrap();
        db::migrate(&mut o).await.unwrap();
        let org = admin::create_org(&mut o, "PPC", "Europe/Vienna").await.unwrap();
        for (name, role) in people {
            admin::add_user(&mut o, org, &format!("{name}@ppc.at"), name, *role, Some(PW)).await.unwrap();
        }
        let (addr, stop) = serve(&t).await;
        Self { t, o, org, addr, _stop: stop }
    }

    async fn login(&self, name: &str) -> Auth {
        app_login(self.addr, &format!("{name}@ppc.at")).await
    }

    /// Request below `/orgs/{org}/…`.
    async fn org(&self, auth: &Auth, method: &str, path: &str, body: Value) -> Resp {
        let body = if body.is_null() { None } else { Some(body) };
        call(self.addr, method, &format!("/api/v1/orgs/{}/{path}", self.org), auth, body).await
    }

    async fn create(&self, auth: &Auth, path: &str, body: Value) -> String {
        let r = self.org(auth, "POST", path, body).await;
        assert_eq!(r.status, 201, "{path}: {}", r.body);
        r.body["id"].as_str().unwrap().to_owned()
    }

    async fn audit_ok(&mut self) {
        let v = admin::verify_audit(&mut self.o, Some(self.org)).await.unwrap();
        assert!(matches!(v, Verdict::Ok { .. }), "{v:?}");
    }

    /// Payload of the last audit entry with this action.
    async fn audit(&mut self, action: &str) -> Value {
        let tx = self.o.transaction().await.unwrap();
        db::set_tenant(&tx, self.org).await.unwrap();
        let sql = "SELECT payload::text FROM audit_log WHERE action = $1 ORDER BY seq DESC LIMIT 1";
        serde_json::from_str(tx.query_one(sql, &[&action]).await.unwrap().get(0)).unwrap()
    }
}

/// The statutory holidays that apply unless an organisation chooses others.
const AUSTRIA: [&str; 13] = [
    "new_year",
    "epiphany",
    "easter_monday",
    "labour_day",
    "ascension",
    "whit_monday",
    "corpus_christi",
    "assumption",
    "national_day",
    "all_saints",
    "immaculate_conception",
    "christmas",
    "st_stephen",
];

macro_rules! check {
    ($r:expr, $status:expr, $code:expr) => {{
        let r = $r;
        assert_eq!((r.status, r.code()), ($status, $code), "{}", r.body);
    }};
}

#[tokio::test]
async fn catalog() {
    let mut e = Team::start(&[("lead", Role::Manager), ("anna", Role::Member)]).await;
    let (lead, anna) = (e.login("lead").await, e.login("anna").await);

    for path in ["clients", "tags"] {
        check!(e.org(&anna, "POST", path, json!({ "name": "x" })).await, 403, "forbidden");
        check!(e.org(&lead, "POST", path, json!({ "name": "  " })).await, 422, "invalid_value");
        let id = e.create(&lead, path, json!({ "name": " Old " })).await;
        let one = format!("{path}/{id}");
        check!(e.org(&anna, "PATCH", &one, json!({ "name": "x" })).await, 403, "forbidden");
        check!(e.org(&lead, "PATCH", &one, json!({ "name": null })).await, 400, "invalid_json");
        check!(e.org(&lead, "PATCH", &format!("{path}/{}", Uuid::now_v7()), json!({})).await, 404, "not_found");
        let r = e.org(&lead, "PATCH", &one, json!({ "name": "New", "archived": true })).await;
        assert_eq!((r.status, &r.body["name"], &r.body["archived"]), (200, &json!("New"), &json!(true)));
        let a = e.audit(&format!("{}.update", path.trim_end_matches('s'))).await;
        assert_eq!(a["changes"]["name"], json!({ "from": "Old", "to": "New" }));
        assert_eq!(e.org(&anna, "GET", path, Value::Null).await.body[path], json!([]));
        let r = e.org(&anna, "GET", &format!("{path}?include_archived=true"), Value::Null).await;
        assert_eq!(r.body[path].as_array().unwrap().len(), 1);
        // Renaming leaves the archive state unchanged, `false` brings the item back.
        let r = e.org(&lead, "PATCH", &one, json!({ "name": "New 2" })).await;
        assert_eq!(r.body["archived"], true);
        assert_eq!(e.org(&lead, "PATCH", &one, json!({ "archived": false })).await.body["archived"], false);
    }
    check!(e.org(&anna, "GET", "tags?include_archived=yes", Value::Null).await, 400, "invalid_input");
    check!(e.org(&lead, "POST", "tags", json!({ "name": "NEW 2" })).await, 409, "conflict");

    // Projects with clients
    let client = e.create(&lead, "clients", json!({ "name": "Client" })).await;
    let bad = json!({ "name": "P", "client_id": Uuid::now_v7() });
    check!(e.org(&lead, "POST", "projects", bad).await, 422, "invalid_reference");
    let p = e.create(&lead, "projects", json!({ "name": "P", "client_id": client })).await;
    let one = format!("projects/{p}");
    e.org(&lead, "PATCH", &format!("clients/{client}"), json!({ "archived": true })).await;
    let r = e.org(&lead, "PATCH", &one, json!({ "color": "#ABCDEF", "billable": false })).await;
    assert_eq!((r.status, &r.body["client_id"], &r.body["color"]), (200, &json!(client), &json!("#abcdef")));
    check!(e.org(&lead, "PATCH", &one, json!({ "color": "#äää" })).await, 422, "invalid_value");
    let r = e.org(&lead, "PATCH", &one, json!({ "client_id": null })).await;
    assert_eq!(r.body["client_id"], Value::Null);
    check!(e.org(&lead, "PATCH", &one, json!({ "client_id": client })).await, 422, "invalid_reference");
    check!(e.org(&anna, "PATCH", &one, json!({ "name": "x" })).await, 403, "forbidden");

    // Tasks
    let tasks = format!("{one}/tasks");
    let task = e.create(&lead, &tasks, json!({ "name": "Analysis" })).await;
    let r = e.org(&anna, "GET", &tasks, Value::Null).await;
    assert_eq!((&r.body["tasks"][0]["id"], &r.body["tasks"][0]["project_id"]), (&json!(task), &json!(p)));
    let none = format!("projects/{}/tasks", Uuid::now_v7());
    check!(e.org(&anna, "GET", &none, Value::Null).await, 404, "not_found");
    check!(e.org(&lead, "POST", &none, json!({ "name": "x" })).await, 404, "not_found");
    assert_eq!(e.org(&lead, "PATCH", &format!("tasks/{task}"), json!({ "name": "Test" })).await.body["name"], "Test");
    e.org(&lead, "PATCH", &one, json!({ "archived": true })).await;
    check!(e.org(&lead, "POST", &tasks, json!({ "name": "x" })).await, 422, "archived");

    // Master data of another tenant is neither visible nor changeable.
    let other = admin::create_org(&mut e.o, "Other", "Europe/Vienna").await.unwrap();
    admin::add_user(&mut e.o, other, "other@ppc.at", "Other", Role::Owner, Some(PW)).await.unwrap();
    let stranger = e.login("other").await;
    let path = |p: &str| format!("/api/v1/orgs/{other}/{p}");
    let change = Some(json!({ "name": "x" }));
    for p in [&one, &format!("tasks/{task}"), &format!("clients/{client}")] {
        check!(call(e.addr, "PATCH", &path(p), &stranger, change.clone()).await, 404, "not_found");
    }
    check!(e.org(&stranger, "GET", "clients", Value::Null).await, 404, "not_found");
    e.audit_ok().await;
}

#[tokio::test]
async fn entries() {
    let people = [("lead", Role::Manager), ("anna", Role::Member), ("bert", Role::Member), ("rita", Role::Accountant)];
    let mut e = Team::start(&people).await;
    let (lead, anna, bert, rita) =
        (e.login("lead").await, e.login("anna").await, e.login("bert").await, e.login("rita").await);
    let p1 = e.create(&lead, "projects", json!({ "name": "One" })).await;
    let p2 = e.create(&lead, "projects", json!({ "name": "Two" })).await;
    let t1 = e.create(&lead, &format!("projects/{p1}/tasks"), json!({ "name": "T" })).await;
    let g1 = e.create(&lead, "tags", json!({ "name": "on site" })).await;
    let g2 = e.create(&lead, "tags", json!({ "name": "Travel" })).await;
    let range = "from=2026-01-01T00:00:00Z&include_voided";

    // --- Adding time later
    let at = |a: &str, b: &str| json!({ "start_at": format!("2026-02-03T{a}:00+01:00"), "end_at": format!("2026-02-03T{b}:00+01:00") });
    let mut body = at("08:00", "10:00");
    body["project_id"] = json!(p1);
    body["task_id"] = json!(t1);
    body["tag_ids"] = json!([g1, g2, g1]);
    let r = e.org(&anna, "POST", "time-entries", body).await;
    assert_eq!(r.status, 201, "{}", r.body);
    assert_eq!(r.body["start_at"], "2026-02-03T07:00:00.000000Z");
    assert_eq!((&r.body["billable"], r.body["tag_ids"].as_array().unwrap().len()), (&json!(true), 2));
    let id = r.body["id"].as_str().unwrap().to_owned();
    let one = format!("time-entries/{id}");
    check!(e.org(&anna, "POST", "time-entries", at("10:00", "10:00")).await, 422, "invalid_range");
    check!(e.org(&anna, "POST", "time-entries", at("09:00", "11:00")).await, 409, "time_entry_overlap");
    check!(e.org(&anna, "POST", "time-entries", at("07:00", "11:00")).await, 409, "time_entry_overlap");
    let future = json!({ "start_at": "2026-02-03T12:00:00Z", "end_at": "2999-01-01T00:00:00Z" });
    check!(e.org(&anna, "POST", "time-entries", future).await, 422, "in_future");
    for bad in ["now", "infinity", "2026-02-03T12:00:00", "2026-13-03T12:00:00Z"] {
        let b = json!({ "start_at": bad, "end_at": "2026-02-03T12:00:00Z" });
        check!(e.org(&anna, "POST", "time-entries", b).await, 400, "invalid_input");
    }
    let mut bad = at("20:00", "21:00");
    bad["tag_ids"] = json!([Uuid::now_v7()]);
    check!(e.org(&anna, "POST", "time-entries", bad).await, 422, "invalid_reference");
    // Following on directly is allowed, as is the same time for another person.
    let second = e.create(&anna, "time-entries", at("10:00", "11:00")).await;
    e.create(&bert, "time-entries", at("08:00", "10:00")).await;
    // Two requests at the same time: exactly one wins.
    let (a, b) = tokio::join!(
        e.org(&anna, "POST", "time-entries", at("14:00", "15:00")),
        e.org(&anna, "POST", "time-entries", at("14:30", "15:30"))
    );
    let mut st = [a.status, b.status];
    st.sort_unstable();
    assert_eq!(st, [201, 409]);

    // --- Changing
    let r = e.org(&anna, "PATCH", &one, json!({ "description": "New", "tag_ids": [g2] })).await;
    assert_eq!((r.status, &r.body["task_id"], &r.body["tag_ids"]), (200, &json!(t1), &json!([g2])), "{}", r.body);
    let a = e.audit("time_entry.update").await;
    assert_eq!(a["changes"]["description"], json!({ "from": "", "to": "New" }));
    assert!(a["changes"].get("start_at").is_none());
    let r = e.org(&anna, "PATCH", &one, json!({ "project_id": p2 })).await;
    assert_eq!(
        (&r.body["project_id"], &r.body["task_id"]),
        (&json!(p2), &Value::Null),
        "the task belongs to the old project"
    );
    check!(e.org(&anna, "PATCH", &one, json!({ "task_id": t1 })).await, 422, "invalid_reference");
    check!(e.org(&anna, "PATCH", &one, json!({ "end_at": null })).await, 400, "invalid_json");
    check!(
        e.org(&anna, "PATCH", &one, json!({ "end_at": "2026-02-03T10:30:00+01:00" })).await,
        409,
        "time_entry_overlap"
    );
    check!(e.org(&anna, "PATCH", &one, json!({ "start_at": "2026-02-03T11:00:00+01:00" })).await, 422, "invalid_range");
    assert_eq!(e.org(&anna, "PATCH", &one, json!({ "end_at": "2026-02-03T09:30:00+01:00" })).await.status, 200);
    // Archived items stay on the entry but cannot be chosen again.
    e.org(&lead, "PATCH", &format!("projects/{p2}"), json!({ "archived": true })).await;
    e.org(&lead, "PATCH", &format!("tags/{g2}"), json!({ "archived": true })).await;
    let same = json!({ "project_id": p2, "tag_ids": [g2], "description": "x" });
    assert_eq!(e.org(&anna, "PATCH", &one, same).await.status, 200);
    let other = format!("time-entries/{second}");
    check!(e.org(&anna, "PATCH", &other, json!({ "project_id": p2 })).await, 422, "archived");
    check!(e.org(&anna, "PATCH", &other, json!({ "tag_ids": [g2] })).await, 422, "invalid_reference");

    // --- Other people's entries
    let change = json!({ "description": "foreign", "reason": "Correction according to receipt" });
    check!(e.org(&bert, "PATCH", &one, change.clone()).await, 404, "not_found");
    check!(e.org(&bert, "POST", &format!("{one}/void"), json!({ "reason": "remove it" })).await, 404, "not_found");
    check!(e.org(&rita, "PATCH", &one, change.clone()).await, 403, "forbidden");
    check!(e.org(&lead, "PATCH", &one, json!({ "description": "foreign" })).await, 422, "reason_required");
    assert_eq!(e.org(&lead, "PATCH", &one, change).await.status, 200);
    assert_eq!(e.audit("time_entry.update").await["reason"], "Correction according to receipt");

    // --- Adding time for other people
    let r = e.org(&lead, "GET", "members", Value::Null).await;
    let id_of = |name: &str| {
        r.body["members"].as_array().unwrap().iter().find(|m| m["name"] == name).unwrap()["user_id"].clone()
    };
    let (anna_id, bert_id) = (id_of("anna"), id_of("bert"));
    let for_bert = |a: &str, b: &str, reason: Value| {
        let mut body = at(a, b);
        body["user_id"] = bert_id.clone();
        body["reason"] = reason;
        body
    };
    let why = json!(" Forgot to stamp ");
    for who in [&anna, &rita] {
        check!(e.org(who, "POST", "time-entries", for_bert("16:00", "17:00", why.clone())).await, 403, "forbidden");
    }
    for reason in [Value::Null, json!(" x "), json!("x".repeat(501))] {
        let b = for_bert("16:00", "17:00", reason);
        check!(e.org(&lead, "POST", "time-entries", b).await, 422, "reason_required");
    }
    let r = e.org(&lead, "POST", "time-entries", for_bert("16:00", "17:00", why.clone())).await;
    assert_eq!((r.status, &r.body["user_id"]), (201, &bert_id), "{}", r.body);
    let a = e.audit("time_entry.create").await;
    assert_eq!((&a["user_id"], &a["reason"]), (&bert_id, &json!("Forgot to stamp")));
    let r = e.org(&bert, "GET", &format!("time-entries?{range}=false"), Value::Null).await;
    assert_eq!(r.body["entries"].as_array().unwrap().len(), 2, "Bert sees it among his own times");
    // Overlaps count for the person the time belongs to, not for the one who enters it.
    let r = e.org(&lead, "POST", "time-entries", for_bert("16:30", "17:30", why.clone())).await;
    check!(r, 409, "time_entry_overlap");
    e.create(&lead, "time-entries", at("16:30", "17:30")).await;
    // Naming oneself is the same as naming nobody.
    let mut own = at("18:00", "19:00");
    own["user_id"] = anna_id;
    let gone = format!("time-entries/{}/void", e.create(&anna, "time-entries", own).await);
    assert_eq!(e.org(&anna, "POST", &gone, json!({ "reason": "only a test" })).await.status, 200);
    // Only members of the tenant, also if the account exists elsewhere.
    let other_org = admin::create_org(&mut e.o, "Other", "Europe/Vienna").await.unwrap();
    let (outsider, _) =
        admin::add_user(&mut e.o, other_org, "other@ppc.at", "Other", Role::Member, Some(PW)).await.unwrap();
    for user in [outsider, Uuid::now_v7()] {
        let mut b = for_bert("20:00", "21:00", why.clone());
        b["user_id"] = json!(user);
        check!(e.org(&lead, "POST", "time-entries", b).await, 422, "invalid_reference");
    }
    // The last hours of someone who has left can still be entered.
    e.t.psql(
        "ppc_time",
        &format!("UPDATE membership SET status = 'disabled' WHERE user_id = {bert_id}").replace('"', "'"),
    );
    assert_eq!(e.org(&lead, "POST", "time-entries", for_bert("20:00", "21:00", why)).await.status, 201);

    // --- Voiding
    let void = format!("{one}/void");
    check!(e.org(&anna, "POST", &void, Value::Null).await, 422, "reason_required");
    check!(e.org(&anna, "POST", &void, json!({ "reason": " x " })).await, 422, "reason_required");
    let r = e.org(&anna, "POST", &void, json!({ "reason": "recorded twice" })).await;
    assert_eq!((r.status, &r.body["void_reason"]), (200, &json!("recorded twice")), "{}", r.body);
    check!(e.org(&anna, "POST", &void, json!({ "reason": "once more" })).await, 409, "voided");
    check!(e.org(&anna, "PATCH", &one, json!({ "description": "y" })).await, 409, "voided");
    let count = async |v: &str| {
        let r = e.org(&anna, "GET", &format!("time-entries?{range}={v}"), Value::Null).await;
        r.body["entries"].as_array().unwrap().len()
    };
    assert_eq!((count("false").await, count("true").await), (2, 4));
    // The time is free again.
    e.create(&anna, "time-entries", at("08:00", "10:00")).await;

    // --- Running timer
    let r = e.org(&anna, "POST", "timer/start", json!({ "tag_ids": [g1] })).await;
    assert_eq!((r.status, &r.body["tag_ids"]), (201, &json!([g1])), "{}", r.body);
    let run = format!("time-entries/{}", r.body["id"].as_str().unwrap());
    let r = e.org(&anna, "PATCH", &run, json!({ "start_at": "2026-02-04T08:00:00Z" })).await;
    assert_eq!((r.status, &r.body["end_at"]), (200, &Value::Null), "{}", r.body);
    check!(e.org(&anna, "PATCH", &run, json!({ "start_at": "2026-02-03T08:00:00Z" })).await, 409, "time_entry_overlap");
    let during = json!({ "start_at": "2026-02-05T08:00:00Z", "end_at": "2026-02-05T09:00:00Z" });
    check!(e.org(&anna, "POST", "time-entries", during).await, 409, "time_entry_overlap");
    let r = e.org(&anna, "PATCH", &run, json!({ "end_at": "2026-02-04T09:00:00Z" })).await;
    assert_eq!(r.body["end_at"], "2026-02-04T09:00:00.000000Z");
    check!(e.org(&anna, "POST", "timer/stop", Value::Null).await, 409, "no_timer");

    let stranger = Uuid::now_v7();
    check!(e.org(&lead, "PATCH", &format!("time-entries/{stranger}"), json!({})).await, 404, "not_found");
    e.audit_ok().await;
}

#[tokio::test]
async fn members_and_invitations() {
    let people = [("boss", Role::Owner), ("adam", Role::Admin), ("mia", Role::Manager), ("anna", Role::Member)];
    let mut e = Team::start(&people).await;
    let (boss, adam, mia, anna) =
        (e.login("boss").await, e.login("adam").await, e.login("mia").await, e.login("anna").await);
    let r = e.org(&boss, "GET", "members", Value::Null).await;
    let member = |name: &str| {
        let list = r.body["members"].as_array().unwrap();
        let m = list.iter().find(|m| m["name"] == name).unwrap();
        format!("members/{}", m["user_id"].as_str().unwrap())
    };
    let (m_boss, m_adam, m_anna) = (member("boss"), member("adam"), member("anna"));

    // --- Roles
    check!(e.org(&mia, "PATCH", &m_anna, json!({ "role": "manager" })).await, 403, "forbidden");
    check!(e.org(&adam, "PATCH", &m_anna, json!({ "role": "owner" })).await, 403, "forbidden");
    check!(e.org(&adam, "PATCH", &m_boss, json!({ "status": "disabled" })).await, 403, "forbidden");
    check!(e.org(&boss, "PATCH", &m_boss, json!({ "role": "member" })).await, 409, "own_membership");
    check!(e.org(&adam, "PATCH", &m_anna, json!({ "role": "root" })).await, 422, "invalid_role");
    check!(e.org(&adam, "PATCH", &m_anna, json!({ "status": "invited" })).await, 422, "invalid_value");
    check!(e.org(&adam, "PATCH", &format!("members/{}", Uuid::now_v7()), json!({})).await, 404, "not_found");
    let r = e.org(&adam, "PATCH", &m_anna, json!({ "role": "accountant" })).await;
    assert_eq!((r.status, &r.body["role"], &r.body["status"]), (200, &json!("accountant"), &json!("active")));
    assert_eq!(
        e.audit("membership.update").await["changes"],
        json!({ "role": { "from": "member", "to": "accountant" } })
    );
    assert_eq!(e.org(&anna, "GET", "members", Value::Null).await.status, 200, "the new role applies immediately");
    assert_eq!(e.org(&adam, "PATCH", &m_anna, json!({ "status": "disabled" })).await.status, 200);
    check!(e.org(&anna, "GET", "clock", Value::Null).await, 403, "forbidden");
    assert_eq!(e.org(&adam, "PATCH", &m_anna, json!({ "status": "active" })).await.status, 200);

    // --- Inviting
    let invite = |email: &str, role: &str| json!({ "email": email, "role": role });
    check!(e.org(&mia, "POST", "invitations", invite("new@ppc.at", "member")).await, 403, "forbidden");
    check!(e.org(&mia, "GET", "invitations", Value::Null).await, 403, "forbidden");
    check!(e.org(&adam, "POST", "invitations", invite("new@ppc.at", "owner")).await, 403, "forbidden");
    check!(e.org(&adam, "POST", "invitations", invite("new", "member")).await, 422, "invalid_email");
    check!(e.org(&adam, "POST", "invitations", invite("ANNA@ppc.at", "member")).await, 409, "already_member");
    let first = e.org(&adam, "POST", "invitations", invite(" New@PPC.at ", "member")).await;
    assert_eq!((first.status, &first.body["email"]), (201, &json!("new@ppc.at")), "{}", first.body);
    let token = |r: &Resp| r.body["token"].as_str().unwrap().to_owned();
    let second = e.org(&adam, "POST", "invitations", invite("new@ppc.at", "manager")).await;
    let r = e.org(&adam, "GET", "invitations", Value::Null).await;
    let list = r.body["invitations"].as_array().unwrap();
    assert_eq!(list.len(), 1, "the older invitation has lapsed");
    assert!(list[0].get("token").is_none(), "token only in the response to the creation");

    let none = Auth::default();
    let accept = async |token: &str, name: &str, pw: &str| {
        let b = json!({ "token": token, "name": name, "password": pw });
        call(e.addr, "POST", "/api/v1/invitations/accept", &none, Some(b)).await
    };
    check!(accept(&token(&first), "New", PW).await, 422, "invitation_invalid");
    check!(accept(&"0".repeat(64), "New", PW).await, 422, "invitation_invalid");
    check!(accept("short", "New", PW).await, 422, "invitation_invalid");
    check!(accept(&token(&second), "New", "short").await, 422, "weak_password");
    check!(accept(&token(&second), " ", PW).await, 422, "invalid_value");
    let r = accept(&token(&second), "New", PW).await;
    assert_eq!((r.status, &r.body["role"]), (201, &json!("manager")), "{}", r.body);
    check!(accept(&token(&second), "New", PW).await, 422, "invitation_invalid");
    let newcomer = e.login("new").await;
    assert_eq!(e.org(&newcomer, "GET", "members", Value::Null).await.body["members"].as_array().unwrap().len(), 5);

    // --- Existing account from another tenant
    let other = admin::create_org(&mut e.o, "Other", "Europe/Vienna").await.unwrap();
    admin::add_user(&mut e.o, other, "other@ppc.at", "Other", Role::Owner, Some(PW)).await.unwrap();
    let stranger = e.login("other").await;
    let r = e.org(&adam, "POST", "invitations", invite("other@ppc.at", "member")).await;
    assert_eq!(r.status, 201, "no hint about the account in the other tenant");
    let t = token(&r);
    let b = json!({ "token": t, "name": "X", "password": PW });
    check!(call(e.addr, "POST", "/api/v1/invitations/accept", &none, Some(b)).await, 409, "account_exists");
    let me = async |a: &Auth, t: &str| {
        call(e.addr, "POST", "/api/v1/me/invitations/accept", a, Some(json!({ "token": t }))).await
    };
    check!(me(&none, &t).await, 401, "unauthenticated");
    check!(me(&anna, &t).await, 403, "invitation_email");
    assert_eq!(me(&stranger, &t).await.status, 201);
    assert_eq!(e.org(&stranger, "GET", "clock", Value::Null).await.status, 200);

    // --- Revocation, expiry and loss of rights of the inviting person
    let r = e.org(&adam, "POST", "invitations", invite("a@ppc.at", "member")).await;
    let id = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(e.org(&adam, "POST", &format!("invitations/{id}/revoke"), Value::Null).await.status, 204);
    check!(e.org(&adam, "POST", &format!("invitations/{id}/revoke"), Value::Null).await, 404, "not_found");
    let accept = async |token: &str| {
        let b = json!({ "token": token, "name": "New", "password": PW });
        call(e.addr, "POST", "/api/v1/invitations/accept", &none, Some(b)).await
    };
    check!(accept(&token(&r)).await, 422, "invitation_invalid");
    let r = e.org(&adam, "POST", "invitations", invite("b@ppc.at", "member")).await;
    e.t.psql("ppc_time", "UPDATE invitation SET expires_at = now() WHERE email = 'b@ppc.at'");
    check!(accept(&token(&r)).await, 422, "invitation_invalid");
    let r = e.org(&adam, "POST", "invitations", invite("c@ppc.at", "admin")).await;
    assert_eq!(e.org(&boss, "PATCH", &m_adam, json!({ "role": "manager" })).await.status, 200);
    check!(accept(&token(&r)).await, 422, "invitation_invalid");

    // --- Two owners demote each other at the same time: one remains.
    assert_eq!(e.org(&boss, "PATCH", &m_adam, json!({ "role": "owner" })).await.status, 200);
    let (a, b) = tokio::join!(
        e.org(&boss, "PATCH", &m_adam, json!({ "role": "member" })),
        e.org(&adam, "PATCH", &m_boss, json!({ "role": "member" }))
    );
    let mut st = [a.status, b.status];
    st.sort_unstable();
    assert_eq!(st, [200, 403]);
    e.audit_ok().await;
}

/// `ppc-time-ctl`: overview across tenants, disable and enable accounts.
#[tokio::test]
async fn accounts_from_the_console() {
    let mut e = Team::start(&[("lead", Role::Owner), ("anna", Role::Member)]).await;
    assert_eq!(admin::only_org(&mut e.o).await.unwrap(), e.org);
    let other = admin::create_org(&mut e.o, "Other", "Europe/Vienna").await.unwrap();
    assert!(admin::only_org(&mut e.o).await.is_err(), "with two tenants the choice is up to the caller");
    admin::add_user(&mut e.o, other, "anna@ppc.at", "Anna", Role::Accountant, None).await.unwrap();

    let orgs = admin::list_orgs(&mut e.o).await.unwrap();
    let orgs: Vec<_> = orgs.iter().map(|o| (o.id, o.name.as_str(), o.members)).collect();
    assert_eq!(orgs, [(other, "Other", 1), (e.org, "PPC", 2)]);
    let brief = |list: Vec<admin::AccountInfo>| -> Vec<String> {
        let line = |a: admin::AccountInfo| {
            let m = a.membership.unwrap();
            format!("{} {} {} {} {}", a.email, m.org, m.role, m.status, a.disabled)
        };
        list.into_iter().map(line).collect()
    };
    assert_eq!(
        brief(admin::list_users(&mut e.o, None).await.unwrap()),
        [
            "anna@ppc.at Other accountant active false",
            "anna@ppc.at PPC member active false",
            "lead@ppc.at PPC owner active false"
        ]
    );
    assert_eq!(admin::list_users(&mut e.o, Some(other)).await.unwrap().len(), 1);
    assert!(admin::list_users(&mut e.o, Some(Uuid::now_v7())).await.is_err());

    // Disable: sessions end, no sign-in, visible to the tenant.
    let (lead, anna) = (e.login("lead").await, e.login("anna").await);
    let r = admin::set_disabled(&mut e.o, "Anna@PPC.at", true).await.unwrap();
    assert!(r.changed && r.ownerless.is_empty(), "{r:?}");
    assert!(!admin::set_disabled(&mut e.o, "anna@ppc.at", true).await.unwrap().changed);
    assert_eq!(call(e.addr, "GET", "/api/v1/me", &anna, None).await.status, 401);
    assert_eq!(login(e.addr, "anna@ppc.at", PW, "app", None).await.code(), "invalid_credentials");
    let r = e.org(&lead, "GET", "members", Value::Null).await;
    let state = |i: usize| (r.body["members"][i]["email"].clone(), r.body["members"][i]["account_disabled"].clone());
    assert_eq!([state(0), state(1)], [(json!("anna@ppc.at"), json!(true)), (json!("lead@ppc.at"), json!(false))]);

    // Enable: signing in works again, the old session stays ended.
    assert!(admin::set_disabled(&mut e.o, "anna@ppc.at", false).await.unwrap().changed);
    assert_eq!(call(e.addr, "GET", "/api/v1/me", &anna, None).await.status, 401);
    e.login("anna").await;

    // The last owner may be disabled in an emergency, but this is reported.
    let r = admin::set_disabled(&mut e.o, "lead@ppc.at", true).await.unwrap();
    assert_eq!(r.ownerless, ["PPC"]);
    assert!(admin::set_disabled(&mut e.o, "nobody@ppc.at", true).await.is_err());
    assert!(matches!(admin::verify_audit(&mut e.o, None).await.unwrap(), Verdict::Ok { .. }));
}

#[tokio::test]
async fn reports() {
    let t = common::TestDb::start();
    let mut o = db::connect(&t.cfg, &t.cfg.owner_role).await.unwrap();
    db::migrate(&mut o).await.unwrap();
    let org = admin::create_org(&mut o, "PPC", "Europe/Vienna").await.unwrap();
    let other = admin::create_org(&mut o, "Fremd GmbH", "Europe/Vienna").await.unwrap();
    admin::add_user(&mut o, org, "lead@ppc.at", "Boss", Role::Owner, Some(PW)).await.unwrap();
    let (anna, _) = admin::add_user(&mut o, org, "anna@ppc.at", "Anna", Role::Member, Some(PW)).await.unwrap();
    admin::add_user(&mut o, org, "konto@ppc.at", "Konto", Role::Accountant, Some(PW)).await.unwrap();
    admin::add_user(&mut o, other, "stranger@example.at", "Other", Role::Owner, Some(PW)).await.unwrap();
    let (addr, _stop) = serve(&t).await;
    let boss = app_login(addr, "lead@ppc.at").await;
    let worker = app_login(addr, "anna@ppc.at").await;
    let accountant = app_login(addr, "konto@ppc.at").await;
    let stranger = app_login(addr, "stranger@example.at").await;
    let base = format!("/api/v1/orgs/{org}");
    let post = async |auth: &Auth, path: &str, body: Value| {
        let r = call(addr, "POST", &format!("{base}{path}"), auth, Some(body)).await;
        assert_eq!(r.status, 201, "{path} {}", r.body);
        r.body["id"].as_str().unwrap_or_default().to_owned()
    };
    let client = post(&boss, "/clients", json!({ "name": "Müller; Söhne" })).await;
    let web = post(&boss, "/projects", json!({ "name": "Web", "client_id": client, "billable": true })).await;
    let admin = post(&boss, "/projects", json!({ "name": "admin", "billable": false })).await;
    let task = post(&boss, &format!("/projects/{web}/tasks"), json!({ "name": "Design" })).await;
    let tag = post(&boss, "/tags", json!({ "name": "eilig" })).await;
    let entry = async |auth: &Auth, start: &str, end: &str, mut more: Value| {
        more["start_at"] = json!(start);
        more["end_at"] = json!(end);
        post(auth, "/time-entries", more).await
    };
    // 23:30 UTC on 1 March is already Monday, 2 March, in Vienna. The parts of a second do not count.
    entry(
        &worker,
        "2026-03-01T23:30:00Z",
        "2026-03-02T01:00:00.9Z",
        json!({ "project_id": web, "task_id": task, "description": "=HYPERLINK(1)", "tag_ids": [tag] }),
    )
    .await;
    entry(&worker, "2026-03-09T08:00:00Z", "2026-03-09T08:00:30.5Z", json!({ "project_id": admin })).await;
    entry(&boss, "2026-03-09T09:00:00Z", "2026-03-09T10:00:00Z", json!({ "project_id": web })).await;
    entry(&boss, "2026-03-31T21:59:00Z", "2026-03-31T22:30:00Z", json!({})).await;
    entry(&boss, "2026-03-31T22:30:00Z", "2026-03-31T23:30:00Z", json!({})).await; // already April
    let wrong = entry(&worker, "2026-03-10T08:00:00Z", "2026-03-10T09:00:00Z", json!({})).await;
    let r =
        call(addr, "POST", &format!("{base}/time-entries/{wrong}/void"), &worker, Some(json!({ "reason": "falsch" })))
            .await;
    assert_eq!(r.status, 200);

    let march = format!("{base}/reports/summary?from=2026-03-01&to=2026-03-31");
    let get = async |auth: &Auth, path: String| call(addr, "GET", &path, auth, None).await;
    let names = |v: &Value| {
        let list = v.as_array().unwrap();
        list.iter()
            .map(|g| (g["name"].as_str().unwrap_or("-").to_owned(), g["seconds"].as_i64().unwrap()))
            .collect::<Vec<_>>()
    };
    let named = |list: &[(&str, i64)]| list.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect::<Vec<_>>();

    // --- Grouped totals
    let r = get(&boss, format!("{march}&group=project&then=person")).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["total"], json!({ "seconds": 10_890, "billable_seconds": 9_000, "entries": 4 }));
    assert_eq!(names(&r.body["groups"]), named(&[("admin", 30), ("Web", 9_000), ("-", 1_860)]));
    assert_eq!(names(&r.body["groups"][1]["groups"]), named(&[("Anna", 5_400), ("Boss", 3_600)]));
    assert_eq!(r.body["groups"][1]["parent"], "Müller; Söhne");
    assert_eq!(r.body["time_zone"], "Europe/Vienna");
    let r = get(&accountant, format!("{march}&group=week")).await;
    assert_eq!(names(&r.body["groups"]), named(&[("2026-03-02", 5_400), ("2026-03-09", 3_630), ("2026-03-30", 1_860)]));
    assert_eq!(r.body["groups"][0]["groups"], json!([]));
    let r = get(&boss, format!("{march}&group=client&client_id={client}")).await;
    assert_eq!(names(&r.body["groups"]), named(&[("Müller; Söhne", 9_000)]));
    let r = get(&boss, format!("{march}&group=task&project_id={web}&user_id={anna}")).await;
    assert_eq!(names(&r.body["groups"]), named(&[("Design", 5_400)]));

    // --- Members only see themselves, other tenants nothing
    let r = get(&worker, format!("{march}&group=person")).await;
    assert_eq!(names(&r.body["groups"]), named(&[("Anna", 5_430)]));
    let someone = Uuid::now_v7();
    for format in ["json", "csv", "pdf"] {
        let r = get(&worker, format!("{march}&format={format}&user_id={someone}")).await;
        assert_eq!((r.status, r.code()), (403, "forbidden"));
        let r = get(&stranger, format!("{march}&format={format}")).await;
        assert_eq!((r.status, r.code()), (404, "not_found"));
    }
    let r =
        get(&stranger, format!("/api/v1/orgs/{other}/reports/detailed?from=2026-03-01&to=2026-03-31&project_id={web}"))
            .await;
    assert_eq!((r.status, &r.body["entries"]), (200, &json!([])));

    // --- Invalid requests
    for query in [
        "",
        "?from=2026-03-01",
        "?from=2026-02-30&to=2026-03-31",
        "?from=now&to=2026-03-31",
        "?from=2026-03-01&to=2026-03-31&group=salary",
        "?from=2026-03-01&to=2026-03-31&format=xlsx",
        "?from=2026-03-01&to=2026-03-31&client_id=x",
    ] {
        let r = get(&boss, format!("{base}/reports/summary{query}")).await;
        assert_eq!((r.status, r.code()), (400, "invalid_input"), "{query}");
    }
    let r = get(&boss, format!("{base}/reports/summary?from=2026-03-02&to=2026-03-01")).await;
    assert_eq!((r.status, r.code()), (422, "invalid_range"));
    assert_eq!(get(&boss, format!("{base}/reports/other?from=2026-03-01&to=2026-03-31")).await.status, 404);
    assert_eq!(call(addr, "POST", &march, &boss, None).await.status, 405);

    // --- Single entries; running timers are mentioned but not counted
    let detailed = format!("{base}/reports/detailed?from=2026-03-01&to=2026-03-31");
    let r = get(&boss, detailed.clone()).await;
    let first = &r.body["entries"][0];
    assert_eq!((&first["day"], &first["seconds"]), (&json!("2026-03-02"), &json!(5_400)));
    assert_eq!(
        (&first["person"], &first["task"], &first["tags"]),
        (&json!("Anna"), &json!("Design"), &json!(["eilig"]))
    );
    assert_eq!(r.body["running"], 0);
    post(&worker, "/timer/start", json!({})).await;
    let r = get(&boss, format!("{base}/reports/detailed?from=2026-03-01&to=2099-12-31")).await;
    assert_eq!((&r.body["running"], &r.body["total"]["entries"]), (&json!(1), &json!(5)));

    // --- CSV in the notation of the language
    let german = Auth { lang: Some("de-AT"), ..boss.clone() };
    let (status, headers, body) =
        raw(addr, "GET", &format!("{march}&group=project&then=person&format=csv"), &german, None).await;
    assert_eq!(status, 200);
    let headers = headers.to_lowercase();
    assert!(headers.contains("content-type: text/csv; charset=utf-8"));
    assert!(
        headers.contains("content-disposition: attachment; filename=\"ppc-time-summary_2026-03-01_2026-03-31.csv\"")
    );
    assert_eq!(
        String::from_utf8(body).unwrap(),
        "\u{feff}Kunde;Projekt;Person;Dauer;Stunden (dezimal);Abrechenbar\r\n\
         ;admin;Anna;0:00:30;\"0,0083\";\"0,0000\"\r\n\
         \"Müller; Söhne\";Web;Anna;1:30:00;\"1,5000\";\"1,5000\"\r\n\
         \"Müller; Söhne\";Web;Boss;1:00:00;\"1,0000\";\"1,0000\"\r\n\
         ;Kein Projekt;Boss;0:31:00;\"0,5167\";\"0,0000\"\r\n"
    );
    let english = Auth { lang: Some("en"), ..worker.clone() };
    let (_, _, body) = raw(addr, "GET", &format!("{detailed}&format=csv"), &english, None).await;
    let text = String::from_utf8(body).unwrap();
    assert_eq!(text.lines().count(), 3, "only the person's own entries");
    assert_eq!(
        text.lines().nth(1).unwrap(),
        "2026-03-02,00:30:00,02:00:00,Anna,\"Müller; Söhne\",Web,Design,\"'=HYPERLINK(1)\",eilig,1:30:00,1.5000,1.5000"
    );

    // --- PDF
    for path in [format!("{march}&group=week&then=project&format=pdf"), format!("{detailed}&format=pdf&user_id={anna}")]
    {
        let (status, headers, body) = raw(addr, "GET", &path, &german, None).await;
        assert_eq!(status, 200);
        assert!(headers.to_lowercase().contains("content-type: application/pdf"));
        assert!(body.starts_with(b"%PDF-1.7") && body.ends_with(b"%%EOF\n"));
    }

    // --- Exports are on record, looking at a report is not
    let app = db::connect(&t.cfg, &t.cfg.owner_role).await.unwrap();
    app.batch_execute(&format!("SELECT set_config('ppc_time.org_id', '{org}', false)")).await.unwrap();
    let n: i64 =
        app.query_one("SELECT count(*) FROM audit_log WHERE action = 'report.export'", &[]).await.unwrap().get(0);
    assert_eq!(n, 4);
}

#[tokio::test]
async fn settings() {
    let people = [
        ("boss", Role::Owner),
        ("adam", Role::Admin),
        ("lead", Role::Manager),
        ("anna", Role::Member),
        ("bert", Role::Member),
    ];
    let mut e = Team::start(&people).await;
    let (boss, adam, lead, anna, bert) = (
        e.login("boss").await,
        e.login("adam").await,
        e.login("lead").await,
        e.login("anna").await,
        e.login("bert").await,
    );
    let with_tasks = e.create(&lead, "projects", json!({ "name": "With tasks" })).await;
    let without = e.create(&lead, "projects", json!({ "name": "Without" })).await;
    let task = e.create(&lead, &format!("projects/{with_tasks}/tasks"), json!({ "name": "T" })).await;
    let at = |day: u8, fields: Value| {
        let mut b = json!({ "start_at": format!("2026-02-{day:02}T08:00:00Z"), "end_at": format!("2026-02-{day:02}T09:00:00Z") });
        b.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        b
    };

    // --- Reading and changing
    let r = e.org(&anna, "GET", "settings", Value::Null).await;
    let off = json!({ "location_stamping": false, "require_project": false, "require_task": false, "require_description": false,
                      "timer_reminder_hours": 10, "time_account_source": "entries", "account_counts_today": false,
                      "work_week": [480, 480, 480, 480, 480, 0, 0], "day_start": 480,
                      "rest_days": [7], "rest_start_hour": 13,
                      "holidays": AUSTRIA, "absence_kinds_public": false, "absence_approval": true, "sick_approval": false,
                      "absence_half_days": true, "leave_overdraw": true, "leave_carry_years": null, "leave_sick_days": 3,
                      "lock_on_submit": true, "record_signatures": true, "record_absence_kinds": true,
                      "manager_rights": ["correct_team", "decide_team", "manage_projects"],
                      "accountant_rights": ["view_amounts"],
                      "budget_warn_percent": 80, "budget_billable_only": false, "budgets_public": false, "presence_source": "both", "presence_public": false,
                      "budget_mail": true, "calendar_step": 15,
                      "labour_rules": "AT", "max_daily_hours": 12, "max_weekly_hours": 60, "average_weeks": 17,
                      "max_average_hours": 48, "break_after_hours": 6, "min_break_part_minutes": 10,
                      "min_break_minutes": 30, "min_daily_rest_hours": 11, "min_weekly_rest_hours": 36,
                      "warn_days_off": true, "currency": "EUR", "mail_enabled": false });
    assert_eq!((r.status, &r.body), (200, &off));
    for who in [&anna, &lead] {
        check!(e.org(who, "PATCH", "settings", json!({ "require_project": true })).await, 403, "forbidden");
    }
    for bad in [json!({ "require_project": null }), json!({ "require_project": "yes" }), json!({ "name": "x" })] {
        check!(e.org(&boss, "PATCH", "settings", bad).await, 400, "invalid_json");
    }
    for bad in [0, 7, 1440] {
        check!(e.org(&boss, "PATCH", "settings", json!({ "calendar_step": bad })).await, 422, "invalid_value");
    }
    let old = e.create(&anna, "time-entries", at(1, json!({}))).await;
    let here = json!({ "kind": "in", "location": { "lat": 48.2, "lon": 16.4 } });
    check!(e.org(&anna, "POST", "clock", here.clone()).await, 422, "location_disabled");
    assert_eq!(e.org(&adam, "PATCH", "settings", json!({ "location_stamping": true })).await.status, 200);
    let a = e.audit("organization.update").await;
    assert_eq!(a["changes"], json!({ "location_stamping": { "from": false, "to": true } }));
    assert_eq!(e.org(&anna, "GET", "clock", Value::Null).await.body["location_stamping"], true);
    assert_eq!(e.org(&anna, "POST", "clock", here).await.status, 201);

    // --- A timer that runs while the fields become mandatory
    assert_eq!(e.org(&anna, "POST", "timer/start", json!({})).await.status, 201);
    let all = json!({ "require_project": true, "require_task": true, "require_description": true });
    let r = e.org(&boss, "PATCH", "settings", all).await;
    assert_eq!((r.status, &r.body["location_stamping"], &r.body["require_task"]), (200, &json!(true), &json!(true)));
    check!(e.org(&anna, "POST", "timer/stop", Value::Null).await, 422, "missing_field");
    let running = e.org(&anna, "GET", "timer", Value::Null).await.body["running"].clone();
    assert_eq!(running["end_at"], Value::Null, "a refused stop leaves the timer running");
    let run = format!("time-entries/{}", running["id"].as_str().unwrap());
    for step in [json!({ "project_id": with_tasks }), json!({ "description": "Work" })] {
        assert_eq!(e.org(&anna, "PATCH", &run, step).await.status, 200, "fields can be filled in one by one");
        check!(e.org(&anna, "POST", "timer/stop", Value::Null).await, 422, "missing_field");
    }
    assert_eq!(e.org(&anna, "PATCH", &run, json!({ "task_id": task })).await.status, 200);
    assert_eq!(e.org(&anna, "POST", "timer/stop", Value::Null).await.status, 200);

    // --- Adding later
    for fields in [
        json!({ "description": "x" }),
        json!({ "project_id": with_tasks, "description": "x" }),
        json!({ "project_id": without }),
        json!({ "project_id": without, "description": "  " }),
    ] {
        check!(e.org(&bert, "POST", "time-entries", at(2, fields)).await, 422, "missing_field");
    }
    e.create(&bert, "time-entries", at(2, json!({ "project_id": without, "description": "x" }))).await;
    e.org(&lead, "PATCH", &format!("tasks/{task}"), json!({ "archived": true })).await;
    e.create(&bert, "time-entries", at(3, json!({ "project_id": with_tasks, "description": "x" }))).await;

    // --- Existing entries stay valid, but a change has to complete them; voiding always works
    let old = format!("time-entries/{old}");
    check!(e.org(&anna, "PATCH", &old, json!({ "billable": true })).await, 422, "missing_field");
    let r = e.org(&anna, "PATCH", &old, json!({ "project_id": without, "description": "y" })).await;
    assert_eq!(r.status, 200, "{}", r.body);
    check!(e.org(&anna, "PATCH", &old, json!({ "project_id": null })).await, 422, "missing_field");
    let off = json!({ "require_project": false, "require_description": false });
    assert_eq!(e.org(&boss, "PATCH", "settings", off).await.status, 200);
    let bare = e.create(&anna, "time-entries", at(4, json!({}))).await;
    assert_eq!(e.org(&boss, "PATCH", "settings", json!({ "require_project": true })).await.status, 200);
    let r = e.org(&anna, "POST", &format!("time-entries/{bare}/void"), json!({ "reason": "only a test" })).await;
    assert_eq!(r.status, 200, "{}", r.body);
    e.audit_ok().await;
}

#[tokio::test]
async fn time_accounts() {
    let people = [
        ("boss", Role::Owner),
        ("lead", Role::Manager),
        ("anna", Role::Member),
        ("bert", Role::Member),
        ("rita", Role::Accountant),
        ("wall", Role::Kiosk),
    ];
    let mut e = Team::start(&people).await;
    let (boss, lead, anna, rita, wall) = (
        e.login("boss").await,
        e.login("lead").await,
        e.login("anna").await,
        e.login("rita").await,
        e.login("wall").await,
    );
    let r = e.org(&boss, "GET", "members", Value::Null).await;
    let id = |name: &str| {
        let list = r.body["members"].as_array().unwrap();
        list.iter().find(|m| m["name"] == name).unwrap()["user_id"].as_str().unwrap().to_owned()
    };
    let (anna_id, bert_id) = (id("anna"), id("bert"));
    let account = format!("time-accounts/{anna_id}");
    let (schedules, bookings) = (format!("{account}/schedules"), format!("{account}/bookings"));
    // Monday to Sunday, 2 to 8 March 2026
    let week = format!("{account}?from=2026-03-02&to=2026-03-08");
    let hours = |half: i64| json!(half * 1800);

    // --- Times are recorded long before anyone agrees on target hours: nothing changes for them
    let entry = |a: &str, b: &str| json!({ "start_at": a, "end_at": b });
    // 23:30 UTC on Sunday is already Monday in Vienna
    e.create(&anna, "time-entries", entry("2026-03-01T23:30:00Z", "2026-03-02T08:30:00Z")).await;
    e.create(&anna, "time-entries", entry("2026-03-03T08:00:00Z", "2026-03-03T14:00:00.7Z")).await;
    e.create(&anna, "time-entries", entry("2026-03-07T08:00:00Z", "2026-03-07T10:00:00Z")).await;
    let wrong = e.create(&anna, "time-entries", entry("2026-03-04T08:00:00Z", "2026-03-04T10:00:00Z")).await;
    e.org(&anna, "POST", &format!("time-entries/{wrong}/void"), json!({ "reason": "wrong day" })).await;
    let r = e.org(&anna, "GET", &week, Value::Null).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!((&r.body["balance_seconds"], &r.body["closing_seconds"]), (&Value::Null, &Value::Null));
    assert_eq!(
        r.body["days"][0],
        json!({ "day": "2026-03-02", "agreed_seconds": null, "target_seconds": null, "actual_seconds": 32_400,
                "counted": false, "holiday": null, "absences": [] })
    );

    // --- Who may agree on hours
    let full = json!({ "valid_from": "2026-03-02", "minutes": [480, 480, 480, 480, 390, 0, 0] });
    for who in [&anna, &lead, &rita] {
        check!(e.org(who, "POST", &schedules, full.clone()).await, 403, "forbidden");
        let b = json!({ "day": "2026-03-02", "minutes": 60, "reason": "bonus" });
        check!(e.org(who, "POST", &bookings, b).await, 403, "forbidden");
    }
    let zero = |from: &str| json!({ "valid_from": from, "minutes": [0, 0, 0, 0, 0, 0, 0] });
    let nobody = Uuid::now_v7();
    check!(e.org(&boss, "POST", &format!("time-accounts/{nobody}/schedules"), full.clone()).await, 404, "not_found");
    for bad in ["2026-02-30", "now", "2026-3-2", ""] {
        check!(e.org(&boss, "POST", &schedules, zero(bad)).await, 400, "invalid_input");
    }
    for bad in [json!([480]), json!([1441, 0, 0, 0, 0, 0, 0]), json!([-1, 0, 0, 0, 0, 0, 0])] {
        let b = json!({ "valid_from": "2026-03-02", "minutes": bad });
        check!(e.org(&boss, "POST", &schedules, b).await, 422, "invalid_value");
    }
    check!(e.org(&boss, "POST", &schedules, zero("1999-12-31")).await, 422, "invalid_value");

    // --- A week with a contract, free days from the next Monday on
    let part = json!({ "valid_from": "2026-03-02", "minutes": [60, 0, 0, 0, 0, 0, 0] });
    assert_eq!(e.org(&boss, "POST", &schedules, part).await.status, 201);
    let r = e.org(&boss, "POST", &schedules, full).await;
    assert_eq!((r.status, &r.body["valid_from"]), (201, &json!("2026-03-02")), "{}", r.body);
    let a = e.audit("work_schedule.create").await;
    assert_eq!((&a["user_id"], &a["replaced_minutes"][0]), (&json!(anna_id), &json!(60)));
    e.create(&boss, &schedules, zero("2026-03-09")).await;
    let r = e.org(&anna, "GET", &week, Value::Null).await;
    assert_eq!(
        (&r.body["target_seconds"], &r.body["actual_seconds"], &r.body["opening_seconds"], &r.body["closing_seconds"]),
        (&hours(77), &hours(34), &json!(0), &hours(-43))
    );
    assert_eq!((&r.body["days"][5]["target_seconds"], &r.body["days"][5]["actual_seconds"]), (&json!(0), &hours(4)));
    assert_eq!((&r.body["balance_seconds"], &r.body["source"]), (&hours(-43), &json!("entries")));
    assert_eq!(r.body["schedules"].as_array().unwrap().len(), 2, "the replaced one is gone");

    // --- Bookings
    let book = |day: &str, minutes: i32, reason: &str| json!({ "day": day, "minutes": minutes, "reason": reason });
    check!(e.org(&boss, "POST", &bookings, book("2026-03-04", 60, " x ")).await, 422, "reason_required");
    check!(e.org(&boss, "POST", &bookings, book("2026-03-04", 0, "nothing")).await, 422, "invalid_value");
    check!(e.org(&boss, "POST", &bookings, book("2099-01-01", 60, "too early")).await, 422, "in_future");
    check!(e.org(&boss, "POST", &bookings, book("2026-02-29", 60, "no such day")).await, 400, "invalid_input");
    e.create(&boss, &bookings, book("2026-02-28", 1500, "opening balance")).await;
    e.create(&boss, &bookings, book("2026-03-04", -30, "paid out")).await;
    let r = e.org(&anna, "GET", &week, Value::Null).await;
    assert_eq!(
        (&r.body["opening_seconds"], &r.body["booked_seconds"], &r.body["closing_seconds"]),
        (&hours(50), &hours(-1), &hours(6))
    );
    let list = r.body["bookings"].as_array().unwrap();
    assert_eq!(list.len(), 1, "only those of the period");
    assert_eq!((&list[0]["reason"], &list[0]["created_by"]), (&json!("paid out"), &json!("boss")));
    assert_eq!(e.audit("time_account.book").await["minutes"], -30);

    // --- Overview
    let r = e.org(&rita, "GET", "time-accounts", Value::Null).await;
    let list = r.body["accounts"].as_array().unwrap();
    let names: Vec<_> = list.iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["anna", "bert", "boss", "lead", "rita"], "no kiosk");
    assert_eq!(
        (&list[0]["balance_seconds"], &list[0]["week_target_minutes"], &list[0]["start"]),
        (&hours(6), &json!(0), &json!("2026-03-02"))
    );
    assert_eq!((&list[1]["balance_seconds"], &list[1]["start"]), (&Value::Null, &Value::Null));

    // --- Who may look
    check!(e.org(&anna, "GET", "time-accounts", Value::Null).await, 403, "forbidden");
    let other = |q: &str| format!("time-accounts/{bert_id}{q}");
    check!(e.org(&anna, "GET", &other("?from=2026-03-02&to=2026-03-08"), Value::Null).await, 403, "forbidden");
    check!(e.org(&wall, "GET", "time-accounts", Value::Null).await, 403, "forbidden");
    assert_eq!(e.org(&lead, "GET", &week, Value::Null).await.status, 200);
    for (query, status, code) in [
        ("", 400, "invalid_input"),
        ("?from=2026-03-02&to=2026-02-30", 400, "invalid_input"),
        ("?from=2026-03-02&to=2026-03-01", 422, "invalid_range"),
        ("?from=2026-01-01&to=2027-01-02", 422, "report_too_large"),
    ] {
        check!(e.org(&lead, "GET", &other(query), Value::Null).await, status, code);
    }
    let r = e.org(&lead, "GET", &other("?from=2028-01-01&to=2028-12-31"), Value::Null).await;
    assert_eq!((r.status, r.body["days"].as_array().unwrap().len()), (200, 366), "a leap year fits");

    // --- Stamps instead of entries: a night shift with a break across the change to summer time
    let stamp = |kind: &str, at: &str| {
        format!(
            "INSERT INTO clock_event (organization_id, id, user_id, kind, source, server_time)
             VALUES ('{}', '{}', '{anna_id}', '{kind}', 'web', '{at}');",
            e.org,
            Uuid::now_v7()
        )
    };
    let night = [
        stamp("in", "2026-03-28T21:00:00Z"),
        stamp("break_start", "2026-03-29T02:00:00Z"),
        stamp("break_end", "2026-03-29T02:30:00Z"),
        stamp("out", "2026-03-29T04:00:00Z"),
        stamp("in", "2026-03-30T06:00:00Z"),
    ];
    e.t.psql("ppc_time", &night.concat());
    check!(e.org(&boss, "PATCH", "settings", json!({ "time_account_source": "guess" })).await, 422, "invalid_value");
    let r = e.org(&boss, "PATCH", "settings", json!({ "time_account_source": "clock" })).await;
    assert_eq!((r.status, &r.body["time_account_source"]), (200, &json!("clock")));
    let r = e.org(&anna, "GET", &format!("{account}?from=2026-03-28&to=2026-03-30"), Value::Null).await;
    let days: Vec<_> = r.body["days"].as_array().unwrap().iter().map(|d| d["actual_seconds"].clone()).collect();
    assert_eq!(days, [hours(4), hours(9), json!(0)], "split at midnight, open work does not count");
    // 25 h booked, 38.5 h agreed, 0.5 h paid out, 6.5 h worked
    assert_eq!(r.body["balance_seconds"], hours(-15));
    let r = e.org(&anna, "GET", &week, Value::Null).await;
    assert_eq!(r.body["actual_seconds"], 0, "entries no longer count");

    // --- Removing a schedule
    let first = r.body["schedules"][1]["id"].as_str().unwrap().to_owned();
    let remove = format!("{schedules}/{first}/remove");
    check!(e.org(&lead, "POST", &remove, Value::Null).await, 403, "forbidden");
    check!(e.org(&boss, "POST", &other(&format!("/schedules/{first}/remove")), Value::Null).await, 404, "not_found");
    assert_eq!(e.org(&boss, "POST", &remove, Value::Null).await.status, 204);
    check!(e.org(&boss, "POST", &remove, Value::Null).await, 404, "not_found");
    let r = e.org(&anna, "GET", &week, Value::Null).await;
    assert_eq!((&r.body["target_seconds"], &r.body["days"][0]["target_seconds"]), (&json!(0), &Value::Null));
    e.audit_ok().await;
}

#[tokio::test]
async fn absences_and_holidays() {
    let people = [
        ("boss", Role::Owner),
        ("lead", Role::Manager),
        ("anna", Role::Member),
        ("bert", Role::Member),
        ("rita", Role::Accountant),
        ("wall", Role::Kiosk),
    ];
    let mut e = Team::start(&people).await;
    let (boss, lead, anna, bert, rita, wall) = (
        e.login("boss").await,
        e.login("lead").await,
        e.login("anna").await,
        e.login("bert").await,
        e.login("rita").await,
        e.login("wall").await,
    );
    let r = e.org(&boss, "GET", "members", Value::Null).await;
    let id = |name: &str| {
        let list = r.body["members"].as_array().unwrap();
        list.iter().find(|m| m["name"] == name).unwrap()["user_id"].as_str().unwrap().to_owned()
    };
    let (anna_id, bert_id, lead_id, wall_id) = (id("anna"), id("bert"), id("lead"), id("wall"));
    let off = |kind: &str, from: &str, to: &str| json!({ "kind": kind, "from": from, "to": to });
    let with = |mut a: Value, more: Value| {
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        a
    };

    // --- Public holidays: statutory by default, further days off by the administration
    let year = |r: &Resp| {
        let list = r.body["holidays"].as_array().unwrap().iter();
        list.map(|h| h["day"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let r = e.org(&anna, "GET", "holidays?year=2026", Value::Null).await;
    assert_eq!((r.status, year(&r).len()), (200, 13), "{}", r.body);
    assert_eq!(
        r.body["holidays"][2],
        json!({ "day": "2026-04-06", "code": "easter_monday", "id": null, "name": null, "half_day": false, "yearly": true })
    );
    for bad in ["", "?year=x", "?year=1999", "?year=2100"] {
        check!(e.org(&anna, "GET", &format!("holidays{bad}"), Value::Null).await, 400, "invalid_input");
    }
    check!(e.org(&wall, "GET", "holidays?year=2026", Value::Null).await, 403, "forbidden");
    let eve = |day: &str| json!({ "day": day, "name": " Christmas Eve ", "half_day": true });
    check!(e.org(&lead, "POST", "holidays", eve("2025-12-24")).await, 403, "forbidden");
    check!(e.org(&boss, "POST", "holidays", eve("2025-02-29")).await, 400, "invalid_input");
    check!(e.org(&boss, "POST", "holidays", json!({ "day": "2025-12-24", "name": " " })).await, 422, "invalid_value");
    let own = e.create(&boss, "holidays", eve("2025-12-24")).await;
    check!(e.org(&boss, "POST", "holidays", eve("2025-12-24")).await, 409, "conflict");
    let r = e.org(&anna, "GET", "holidays?year=2025", Value::Null).await;
    assert_eq!(
        r.body["holidays"][11],
        json!({ "day": "2025-12-24", "code": null, "id": own, "name": "Christmas Eve", "half_day": true, "yearly": false })
    );

    // --- Requests: the member asks, the manager decides
    let r = e
        .org(&anna, "POST", "absences", with(off("vacation", "2025-12-22", "2026-01-02"), json!({ "note": " Ski " })))
        .await;
    assert_eq!(r.status, 201, "{}", r.body);
    // 22, 23, half of the 24th, 29 to 31 December, 2 January
    assert_eq!(
        (&r.body["status"], &r.body["days"], &r.body["note"], &r.body["decided_by"]),
        (&json!("requested"), &json!(6.5), &json!("Ski"), &Value::Null)
    );
    let leave = r.body["id"].as_str().unwrap().to_owned();
    let path = |id: &str, what: &str| format!("absences/{id}/{what}");
    check!(e.org(&anna, "POST", &path(&leave, "approve"), Value::Null).await, 403, "forbidden");
    check!(e.org(&rita, "POST", &path(&leave, "approve"), Value::Null).await, 403, "forbidden");
    check!(e.org(&bert, "POST", &path(&leave, "cancel"), Value::Null).await, 404, "not_found");
    check!(e.org(&lead, "POST", &path(&Uuid::now_v7().to_string(), "approve"), Value::Null).await, 404, "not_found");
    let r = e.org(&rita, "GET", "absences?status=requested", Value::Null).await;
    assert_eq!((r.body["absences"].as_array().unwrap().len(), &r.body["absences"][0]["name"]), (1, &json!("anna")));
    let r = e.org(&lead, "POST", &path(&leave, "approve"), Value::Null).await;
    assert_eq!((r.status, &r.body["status"], &r.body["decided_by"]), (200, &json!("approved"), &json!("lead")));
    check!(e.org(&lead, "POST", &path(&leave, "approve"), Value::Null).await, 409, "absence_closed");
    check!(e.org(&lead, "POST", &path(&leave, "reject"), json!({ "reason": "too late" })).await, 409, "absence_closed");
    check!(e.org(&anna, "POST", &path(&leave, "cancel"), Value::Null).await, 403, "forbidden");

    let other = e.create(&anna, "absences", off("special", "2026-03-02", "2026-03-02")).await;
    check!(e.org(&lead, "POST", &path(&other, "reject"), Value::Null).await, 422, "reason_required");
    let r = e.org(&lead, "POST", &path(&other, "reject"), json!({ "reason": "fair that day" })).await;
    assert_eq!((&r.body["status"], &r.body["decision_reason"]), (&json!("rejected"), &json!("fair that day")));
    let other = e.create(&anna, "absences", off("time_in_lieu", "2026-03-02", "2026-03-02")).await;
    let r = e.org(&anna, "POST", &path(&other, "cancel"), Value::Null).await;
    assert_eq!((r.status, &r.body["status"]), (200, &json!("cancelled")), "own requests can be withdrawn");
    assert_eq!(e.audit("absence.cancel").await["from_status"], "requested");

    // --- Managers do not decide on their own time off, owners do
    let mine = e.create(&lead, "absences", off("vacation", "2026-03-02", "2026-03-03")).await;
    check!(e.org(&lead, "POST", &path(&mine, "approve"), Value::Null).await, 403, "forbidden");
    let r = e.org(&boss, "POST", "absences", off("vacation", "2026-03-02", "2026-03-03")).await;
    assert_eq!((&r.body["status"], &r.body["decided_by"]), (&json!("approved"), &json!("boss")));

    // --- Input
    let request = |b: Value| e.org(&anna, "POST", "absences", b);
    check!(request(off("holiday", "2026-05-04", "2026-05-04")).await, 422, "invalid_value");
    check!(request(off("vacation", "2026-05-04", "2026-05-03")).await, 422, "invalid_range");
    check!(request(off("vacation", "2026-05-04", "2027-05-05")).await, 422, "invalid_value");
    check!(request(off("vacation", "2026-05-04", "soon")).await, 400, "invalid_input");
    check!(
        request(with(off("vacation", "2026-05-04", "2026-05-05"), json!({ "half_day": true }))).await,
        422,
        "invalid_value"
    );
    check!(
        request(with(off("sick", "2026-05-04", "2026-05-04"), json!({ "note": "flu" }))).await,
        422,
        "invalid_value"
    );
    check!(
        request(with(off("sick", "2026-05-04", "2026-05-04"), json!({ "user_id": bert_id }))).await,
        403,
        "forbidden"
    );
    check!(request(off("vacation", "2026-01-02", "2026-01-09")).await, 409, "absence_overlap");
    let kiosk = with(off("sick", "2026-05-04", "2026-05-04"), json!({ "user_id": wall_id }));
    check!(e.org(&lead, "POST", "absences", kiosk).await, 422, "invalid_reference");

    // --- Two half days fit on one day, a third does not
    let half = |kind: &str| with(off(kind, "2026-05-04", "2026-05-04"), json!({ "half_day": true }));
    e.create(&anna, "absences", half("vacation")).await;
    e.create(&anna, "absences", half("special")).await;
    check!(request(half("time_in_lieu")).await, 409, "absence_overlap");

    // --- Time account: from Monday, 22 December 2025, 8 hours a day
    let schedule = json!({ "valid_from": "2025-12-22", "minutes": [480, 480, 480, 480, 480, 0, 0] });
    e.create(&boss, &format!("time-accounts/{anna_id}/schedules"), schedule).await;
    let account = format!("time-accounts/{anna_id}?from=2025-12-22&to=2026-01-11");
    let hours = |n: i64| json!(n * 3600);
    let r = e.org(&anna, "GET", &account, Value::Null).await;
    // Only 5, 7, 8 and 9 January are left: Epiphany is a holiday.
    assert_eq!((&r.body["target_seconds"], &r.body["closing_seconds"]), (&hours(32), &hours(-32)), "{}", r.body);
    let day = |r: &Resp, i: usize| r.body["days"][i].clone();
    assert_eq!((&day(&r, 2)["agreed_seconds"], &day(&r, 2)["target_seconds"]), (&hours(8), &hours(0)));
    assert_eq!(day(&r, 2)["holiday"]["name"], "Christmas Eve");
    assert_eq!(day(&r, 2)["absences"], json!([{ "kind": "vacation", "half_day": false }]));
    assert_eq!(day(&r, 3)["holiday"]["code"], "christmas");
    assert_eq!((&day(&r, 14)["holiday"], &day(&r, 14)["target_seconds"]), (&Value::Null, &hours(8)));

    // Sick leave applies at once; time in lieu leaves the target hours as they are.
    let r = request(off("sick", "2026-01-05", "2026-01-07")).await;
    assert_eq!((r.status, &r.body["status"], &r.body["days"]), (201, &json!("approved"), &json!(2.0)));
    let sick = r.body["id"].as_str().unwrap().to_owned();
    let lieu = with(off("time_in_lieu", "2026-01-08", "2026-01-08"), json!({ "user_id": anna_id }));
    e.create(&lead, "absences", lieu).await;
    let r = e.org(&anna, "GET", &account, Value::Null).await;
    assert_eq!(r.body["target_seconds"], hours(16));
    assert_eq!(day(&r, 17)["absences"][0]["kind"], "time_in_lieu");
    let r = e.org(&rita, "GET", "time-accounts", Value::Null).await;
    assert!(r.body["accounts"][0]["balance_seconds"].as_i64().unwrap() < 0, "the overview uses the same rules");

    // --- Without statutory holidays
    check!(e.org(&boss, "PATCH", "settings", json!({ "holidays": ["thanksgiving"] })).await, 422, "invalid_value");
    assert_eq!(e.org(&boss, "PATCH", "settings", json!({ "holidays": [] })).await.status, 200);
    let r = e.org(&anna, "GET", "holidays?year=2025", Value::Null).await;
    assert_eq!(year(&r), ["2025-12-24"]);
    let r = e.org(&anna, "GET", &account, Value::Null).await;
    assert_eq!(r.body["target_seconds"], hours(16), "25 and 26 December and 1 January are leave, 6 January sick");
    assert_eq!(e.org(&boss, "PATCH", "settings", json!({ "holidays": AUSTRIA })).await.status, 200);

    // --- Leave account
    let leave_account = format!("leave-accounts/{anna_id}");
    let (entitlements, bookings) = (format!("{leave_account}/entitlements"), format!("{leave_account}/bookings"));
    let r = e.org(&anna, "GET", &leave_account, Value::Null).await;
    assert_eq!((r.status, &r.body["year"]), (200, &Value::Null));
    let grant = |from: &str, days: f64| json!({ "valid_from": from, "days": days });
    let book = |days: f64| json!({ "day": "2025-01-01", "days": days, "reason": "brought along" });
    for who in [&anna, &lead, &rita] {
        check!(e.org(who, "POST", &entitlements, grant("2025-01-01", 25.0)).await, 403, "forbidden");
        check!(e.org(who, "POST", &bookings, book(1.0)).await, 403, "forbidden");
    }
    for bad in [-1.0, 0.25, 100.5, 1e300] {
        check!(e.org(&boss, "POST", &entitlements, grant("2025-01-01", bad)).await, 422, "invalid_value");
    }
    check!(e.org(&boss, "POST", &bookings, book(0.0)).await, 422, "invalid_value");
    let b = json!({ "day": "2099-01-01", "days": 1, "reason": "too early" });
    check!(e.org(&boss, "POST", &bookings, b).await, 422, "in_future");
    e.create(&boss, &entitlements, grant("2025-01-01", 20.0)).await;
    e.create(&boss, &entitlements, grant("2025-01-01", 25.0)).await;
    assert_eq!(e.audit("leave_entitlement.create").await["replaced_days"], 20.0);
    e.create(&boss, &bookings, book(3.5)).await;
    let r = e.org(&anna, "GET", &leave_account, Value::Null).await;
    let y = &r.body["year"];
    let sum = |y: &Value, names: &[&str]| names.iter().map(|n| y[format!("{n}_days")].as_f64().unwrap()).sum::<f64>();
    assert_eq!(
        sum(y, &["left"]),
        sum(y, &["carried", "granted", "booked"]) - sum(y, &["taken", "planned"]),
        "{}",
        r.body
    );
    assert_eq!((&y["granted_days"], &r.body["bookings"][0]["days"]), (&json!(25.0), &json!(3.5)));
    let list = e.org(&rita, "GET", "leave-accounts", Value::Null).await;
    let accounts = list.body["accounts"].as_array().unwrap();
    assert_eq!((accounts.len(), &accounts[0]["year"]), (5, y), "no kiosk, same numbers");
    check!(e.org(&anna, "GET", "leave-accounts", Value::Null).await, 403, "forbidden");
    check!(e.org(&anna, "GET", &format!("leave-accounts/{bert_id}"), Value::Null).await, 403, "forbidden");

    // --- Four days of sickness during leave give the leave back
    let days_of = |r: &Resp, id: &str| {
        let list = r.body["absences"].as_array().unwrap().iter();
        list.clone().find(|a| a["id"] == id).map(|a| a["days"].clone())
    };
    e.create(&anna, "absences", off("sick", "2025-12-29", "2025-12-31")).await;
    let r = e.org(&anna, "GET", "absences?from=2026-01-02&to=2026-01-02", Value::Null).await;
    assert_eq!(days_of(&r, &leave), Some(json!(6.5)), "three days are not enough: {}", r.body);
    e.create(&anna, "absences", off("sick", "2026-01-01", "2026-01-01")).await;
    let r = e.org(&anna, "GET", "absences?from=2026-01-02&to=2026-01-02", Value::Null).await;
    assert_eq!(days_of(&r, &leave), Some(json!(3.5)));

    // --- Who sees what; corrections
    let r = e.org(&bert, "GET", "absences", Value::Null).await;
    let list = r.body["absences"].as_array().unwrap();
    assert!(list.iter().any(|a| a["user_id"] == json!(anna_id)) && !list.iter().any(|a| a["name"] == "lead"));
    for a in list {
        let keys: Vec<_> = a.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["from", "half_day", "id", "kind", "name", "status", "to", "user_id"], "nothing else");
        assert_eq!(
            (&a["kind"], &a["status"]),
            (&Value::Null, &json!("approved")),
            "colleagues see who is away, not why"
        );
    }
    let r = e.org(&bert, "GET", &format!("absences?user_id={lead_id}&status=requested"), Value::Null).await;
    assert_eq!(r.body["absences"], json!([]), "requests stay between the person and whoever decides");
    let r = e.org(&anna, "GET", &format!("absences?user_id={anna_id}&status=rejected"), Value::Null).await;
    assert_eq!(r.body["absences"][0]["decision_reason"], "fair that day", "one's own in full");
    check!(e.org(&wall, "GET", "absences", Value::Null).await, 403, "forbidden");
    let r = e.org(&rita, "GET", &format!("absences?user_id={lead_id}"), Value::Null).await;
    assert_eq!(r.body["absences"].as_array().unwrap().len(), 1);
    check!(e.org(&lead, "POST", &path(&sick, "cancel"), Value::Null).await, 422, "reason_required");
    let r = e.org(&lead, "POST", &path(&sick, "cancel"), json!({ "reason": "was at work" })).await;
    assert_eq!(r.body["status"], "cancelled", "{}", r.body);
    let r = e.org(&anna, "GET", &account, Value::Null).await;
    assert_eq!(r.body["target_seconds"], hours(32));
    let remove = format!("holidays/{own}/remove");
    check!(e.org(&lead, "POST", &remove, Value::Null).await, 403, "forbidden");
    assert_eq!(e.org(&boss, "POST", &remove, Value::Null).await.status, 204);
    check!(e.org(&boss, "POST", &remove, Value::Null).await, 404, "not_found");
    e.audit_ok().await;
}

#[tokio::test]
async fn working_time_warnings() {
    let people = [
        ("boss", Role::Owner),
        ("lead", Role::Manager),
        ("anna", Role::Member),
        ("bert", Role::Member),
        ("rita", Role::Accountant),
        ("wall", Role::Kiosk),
    ];
    let mut e = Team::start(&people).await;
    let (boss, lead, anna, bert, rita, wall) = (
        e.login("boss").await,
        e.login("lead").await,
        e.login("anna").await,
        e.login("bert").await,
        e.login("rita").await,
        e.login("wall").await,
    );
    let r = e.org(&boss, "GET", "members", Value::Null).await;
    let id = |name: &str| {
        let list = r.body["members"].as_array().unwrap();
        list.iter().find(|m| m["name"] == name).unwrap()["user_id"].as_str().unwrap().to_owned()
    };
    let (anna_id, boss_id, wall_id) = (id("anna"), id("boss"), id("wall"));
    let lines = |r: &Resp| {
        let list = r.body["warnings"].as_array().unwrap_or_else(|| panic!("{}", r.body)).iter();
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        list.map(|w| format!("{} {} {} {}", text(&w["name"]), text(&w["day"]), text(&w["rule"]), w["minutes"]))
            .collect::<Vec<_>>()
    };

    // --- From time entries, in the time zone of the person
    let entry = |from: &str, to: &str| json!({ "start_at": from, "end_at": to });
    for (from, to) in [
        ("2026-03-02T06:00:00Z", "2026-03-02T18:30:00Z"),
        ("2026-03-03T04:00:00Z", "2026-03-03T08:00:00Z"),
        // Sunday from midnight on in Vienna, Saturday in UTC
        ("2026-03-07T23:00:00Z", "2026-03-08T01:00:00Z"),
        ("2026-04-06T08:00:00Z", "2026-04-06T09:00:00Z"),
    ] {
        e.create(&anna, "time-entries", entry(from, to)).await;
    }
    e.create(&bert, "time-entries", entry("2026-03-02T06:00:00Z", "2026-03-02T13:00:00Z")).await;
    let voided = e.create(&bert, "time-entries", entry("2026-03-08T06:00:00Z", "2026-03-08T07:00:00Z")).await;
    let void = format!("time-entries/{voided}/void");
    assert_eq!(e.org(&bert, "POST", &void, json!({ "reason": "wrong day" })).await.status, 200);

    let march = "warnings?from=2026-03-01&to=2026-03-31";
    let own = [
        "anna 2026-03-02 daily_max 750",
        "anna 2026-03-02 break 0",
        "anna 2026-03-03 daily_rest 570",
        "anna 2026-03-08 sunday 120",
    ];
    let r = e.org(&anna, "GET", march, Value::Null).await;
    assert_eq!(lines(&r), own);
    assert_eq!((&r.body["warnings"][0]["limit_minutes"], &r.body["people"][0]["checked"]), (&json!(720), &json!(true)));
    let everyone = [own[0], own[1], "bert 2026-03-02 break 0", own[2], own[3]];
    let r = e.org(&rita, "GET", march, Value::Null).await;
    assert_eq!((lines(&r), r.body["people"].as_array().unwrap().len()), (everyone.map(str::to_owned).to_vec(), 5));
    let r = e.org(&lead, "GET", &format!("{march}&user_id={anna_id}"), Value::Null).await;
    assert_eq!(lines(&r), own);
    let r = e.org(&anna, "GET", "warnings?from=2026-04-01&to=2026-04-30", Value::Null).await;
    assert_eq!(lines(&r), ["anna 2026-04-06 holiday 60"]);
    assert_eq!(r.body["warnings"][0]["holiday"], "easter_monday");
    let r = e.org(&lead, "GET", &format!("{march}&user_id={wall_id}"), Value::Null).await;
    assert_eq!((r.status, &r.body["people"]), (200, &json!([])), "no kiosk");

    check!(e.org(&bert, "GET", &format!("{march}&user_id={anna_id}"), Value::Null).await, 403, "forbidden");
    check!(e.org(&wall, "GET", march, Value::Null).await, 403, "forbidden");
    for (query, status, code) in [
        ("", 400, "invalid_input"),
        ("?from=2026-03-02&to=2026-03-01", 422, "invalid_range"),
        ("?from=2026-01-01&to=2027-01-02", 422, "report_too_large"),
        ("?from=2026-03-01&to=2026-03-02&user_id=x", 400, "invalid_input"),
    ] {
        check!(e.org(&lead, "GET", &format!("warnings{query}"), Value::Null).await, status, code);
    }

    // --- Limits of the tenant
    let r = e.org(&anna, "GET", "settings", Value::Null).await;
    let limits = ["max_daily_hours", "max_weekly_hours", "average_weeks", "min_break_minutes", "min_daily_rest_hours"];
    assert_eq!(limits.map(|k| r.body[k].as_i64().unwrap()), [12, 60, 17, 30, 11]);
    assert_eq!((&r.body["min_weekly_rest_hours"], &r.body["labour_rules"]), (&json!(36), &json!("AT")));
    for bad in [
        json!({ "max_daily_hours": 7 }),
        json!({ "average_weeks": 18 }),
        json!({ "min_break_minutes": 5 }),
        json!({ "labour_rules": "DE" }),
    ] {
        check!(e.org(&boss, "PATCH", "settings", bad).await, 422, "invalid_value");
    }
    check!(e.org(&boss, "PATCH", "settings", json!({ "max_daily_hours": null })).await, 400, "invalid_json");
    let change = json!({
        "max_daily_hours": 13, "min_daily_rest_hours": 9, "min_break_minutes": null, "warn_days_off": false,
    });
    check!(e.org(&lead, "PATCH", "settings", change.clone()).await, 403, "forbidden");
    let r = e.org(&boss, "PATCH", "settings", change).await;
    assert_eq!((r.status, &r.body["min_break_minutes"], &r.body["max_weekly_hours"]), (200, &Value::Null, &json!(60)));
    let r = e.org(&rita, "GET", march, Value::Null).await;
    assert_eq!(lines(&r), [""; 0]);
    let back =
        json!({ "max_daily_hours": 12, "min_daily_rest_hours": 11, "min_break_minutes": 30, "warn_days_off": true });
    assert_eq!(e.org(&boss, "PATCH", "settings", back).await.status, 200);

    // --- People the acts do not apply to, oneself included
    let person = format!("warnings/{anna_id}");
    check!(e.org(&lead, "PATCH", &person, json!({ "checked": false })).await, 403, "forbidden");
    check!(e.org(&boss, "PATCH", &person, json!({})).await, 400, "invalid_json");
    let nobody = format!("warnings/{}", Uuid::now_v7());
    check!(e.org(&boss, "PATCH", &nobody, json!({ "checked": false })).await, 404, "not_found");
    let r = e.org(&boss, "PATCH", &person, json!({ "checked": false })).await;
    assert_eq!((r.status, &r.body["checked"]), (200, &json!(false)));
    assert_eq!(e.audit("membership.update").await["changes"]["labour_rules"], json!({ "from": true, "to": false }));
    let r = e.org(&rita, "GET", march, Value::Null).await;
    assert_eq!((lines(&r), &r.body["people"][0]["checked"]), (vec![everyone[2].to_owned()], &json!(false)));
    assert_eq!(e.org(&boss, "PATCH", &person, json!({ "checked": true })).await.status, 200);
    let mine = format!("warnings/{boss_id}");
    assert_eq!(e.org(&boss, "PATCH", &mine, json!({ "checked": false })).await.status, 200);

    // --- From the stamps: a night shift across the change to summer time, 11 hours of rest by the clock are 10
    let stamp = |kind: &str, at: &str| {
        format!(
            "INSERT INTO clock_event (organization_id, id, user_id, kind, source, server_time)
             VALUES ('{}', '{}', '{anna_id}', '{kind}', 'web', '{at}');",
            e.org,
            Uuid::now_v7()
        )
    };
    let night = [
        stamp("in", "2026-03-28T14:00:00Z"),
        stamp("break_start", "2026-03-28T17:00:00Z"),
        stamp("break_end", "2026-03-28T17:20:00Z"),
        stamp("out", "2026-03-28T21:00:00Z"),
        stamp("in", "2026-03-29T07:00:00Z"),
        stamp("out", "2026-03-29T09:00:00Z"),
        stamp("in", "2026-03-30T04:00:00Z"),
    ];
    e.t.psql("ppc_time", &night.concat());
    assert_eq!(e.org(&boss, "PATCH", "settings", json!({ "time_account_source": "clock" })).await.status, 200);
    let r = e.org(&anna, "GET", march, Value::Null).await;
    assert_eq!(
        lines(&r),
        ["anna 2026-03-28 break 20", "anna 2026-03-29 daily_rest 600", "anna 2026-03-29 sunday 120"],
        "work still going on does not count"
    );

    // --- Switched off
    assert_eq!(e.org(&boss, "PATCH", "settings", json!({ "labour_rules": "none" })).await.status, 200);
    let r = e.org(&anna, "GET", march, Value::Null).await;
    assert_eq!((lines(&r), &r.body["labour_rules"]), (Vec::new(), &json!("none")));
    e.audit_ok().await;
}

#[tokio::test]
async fn working_time_record() {
    let people = [
        ("boss", Role::Owner),
        ("anna", Role::Member),
        ("bert", Role::Member),
        ("rita", Role::Accountant),
        ("wall", Role::Kiosk),
    ];
    let mut e = Team::start(&people).await;
    let (boss, anna, bert, rita) =
        (e.login("boss").await, e.login("anna").await, e.login("bert").await, e.login("rita").await);
    let r = e.org(&boss, "GET", "members", Value::Null).await;
    let id = |name: &str| {
        let list = r.body["members"].as_array().unwrap();
        list.iter().find(|m| m["name"] == name).unwrap()["user_id"].as_str().unwrap().to_owned()
    };
    let (anna_id, wall_id) = (id("anna"), id("wall"));
    let project = e.create(&boss, "projects", json!({ "name": "Notdienst" })).await;
    for (from, to, project, text) in [
        ("2026-02-28T07:00:00Z", "2026-02-28T09:00:00Z", None, ""),
        ("2026-03-02T07:00:00Z", "2026-03-02T09:00:00Z", None, ""),
        ("2026-03-02T09:00:00Z", "2026-03-02T11:00:00Z", Some(&project), ""),
        ("2026-03-02T11:30:00Z", "2026-03-02T15:00:30Z", None, ""),
        // Saturday 21:00 to Sunday 01:00 in Vienna
        ("2026-03-07T20:00:00Z", "2026-03-08T00:00:00Z", Some(&project), "Server; Netz"),
        // The week goes on in April.
        ("2026-03-31T08:00:00Z", "2026-03-31T09:00:00Z", None, ""),
        ("2026-04-01T08:00:00Z", "2026-04-01T10:00:00Z", None, ""),
    ] {
        let body = json!({ "start_at": from, "end_at": to, "project_id": project, "description": text });
        e.create(&anna, "time-entries", body).await;
    }
    e.create(&anna, "absences", json!({ "kind": "sick", "from": "2026-03-10", "to": "2026-03-10" })).await;

    // --- The month of a person, in their time zone
    let march = "?from=2026-03-01&to=2026-03-31";
    let path = format!("work-records/{anna_id}{march}");
    let r = e.org(&anna, "GET", &path, Value::Null).await;
    assert_eq!(r.status, 200, "{}", r.body);
    let day = |n: usize| &r.body["days"][n - 1];
    assert_eq!((r.body["days"].as_array().unwrap().len(), &r.body["running"]), (31, &json!(false)));
    assert_eq!(
        day(2)["work"],
        json!([{ "start": "08:00:00", "end": "12:00:00" }, { "start": "12:30:00", "end": "16:00:30" }])
    );
    assert_eq!(day(2)["breaks"], json!([{ "start": "12:00:00", "end": "12:30:00" }]));
    assert_eq!((&day(2)["seconds"], &day(2)["rest_work"]), (&json!(27_030), &Value::Null));
    assert_eq!(day(7)["work"], json!([{ "start": "21:00:00", "end": "24:00:00" }]));
    let sunday = json!({
        "work": [{ "start": "00:00:00", "end": "01:00:00" }], "seconds": 3600, "kinds": ["Notdienst / Server; Netz"],
    });
    assert_eq!((&day(8)["rest_work"], &day(8)["week_seconds"]), (&sunday, &json!(27_030 + 4 * 3600)));
    assert_eq!(day(10)["absences"], json!([{ "kind": "sick", "half_day": false }]));
    assert_eq!((&day(1)["week_seconds"], &day(31)["week_seconds"]), (&json!(7200), &json!(3 * 3600)));
    assert_eq!(r.body["seconds"], 27_030 + 5 * 3600);
    let april = format!("work-records/{anna_id}?from=2026-04-06&to=2026-04-06");
    assert_eq!(e.org(&rita, "GET", &april, Value::Null).await.body["days"][0]["holiday"]["code"], "easter_monday");

    // --- Rights and invalid requests
    check!(e.org(&bert, "GET", &path, Value::Null).await, 403, "forbidden");
    for (path, status, code) in [
        (format!("work-records/{wall_id}{march}"), 404, "not_found"),
        (format!("work-records/{}{march}", Uuid::now_v7()), 404, "not_found"),
        (format!("work-records/{anna_id}"), 400, "invalid_input"),
        (format!("work-records/{anna_id}?from=2026-03-02&to=2026-03-01"), 422, "invalid_range"),
        (format!("work-records/{anna_id}?from=2025-01-01&to=2026-01-02"), 422, "report_too_large"),
        (format!("work-records/{anna_id}?from=2099-01-01&to=2099-01-31"), 422, "in_future"),
        (format!("{path}&format=xlsx"), 400, "invalid_input"),
    ] {
        check!(e.org(&boss, "GET", &path, Value::Null).await, status, code);
    }

    // --- Files; the checksum of what was handed out is on record
    let german = Auth { lang: Some("de"), ..rita.clone() };
    let url = |format: &str| format!("/api/v1/orgs/{}/{path}&format={format}", e.org);
    let (status, headers, body) = raw(e.addr, "GET", &url("csv"), &german, None).await;
    assert_eq!(status, 200);
    assert!(headers.to_lowercase().contains("filename=\"ppc-time-record_2026-03-01_2026-03-31.csv\""));
    let text = String::from_utf8(body).unwrap();
    assert_eq!(text.lines().count(), 32);
    assert_eq!(
        text.lines().nth(2).unwrap(),
        "anna;2026-03-02;08:00:00;16:00:30;\"08:00–12:00, 12:30–16:00\";12:00–12:30;7:30:30;\"7,5083\";;;;"
    );
    assert!(text.lines().nth(8).unwrap().ends_with(";11:30:30;;1:00:00;\"Notdienst / Server; Netz\""));
    let (status, _, body) = raw(e.addr, "GET", &url("pdf"), &german, None).await;
    assert!(status == 200 && body.starts_with(b"%PDF-1.7"));
    let sum = ppc_time_server::crypto::sha256_hex(&body);
    let record = e.audit("work_record.export").await;
    assert_eq!((&record["sha256"], &record["user_id"]), (&json!(sum), &json!(anna_id)));

    // --- From the stamps; what is still running is mentioned but does not count
    let mut sql = String::new();
    for (kind, at) in [
        ("in", "2026-03-05T07:00:00Z"),
        ("break_start", "2026-03-05T11:00:00Z"),
        ("break_end", "2026-03-05T11:45:00Z"),
        ("out", "2026-03-05T15:00:00Z"),
        ("in", "2026-03-31T07:00:00Z"),
    ] {
        sql += &format!(
            "INSERT INTO clock_event (organization_id, id, user_id, kind, source, server_time)
             VALUES ('{}', '{}', '{anna_id}', '{kind}', 'web', '{at}');",
            e.org,
            Uuid::now_v7()
        );
    }
    e.t.psql("ppc_time", &sql);
    assert_eq!(e.org(&boss, "PATCH", "settings", json!({ "time_account_source": "clock" })).await.status, 200);
    let r = e.org(&anna, "GET", &path, Value::Null).await;
    assert_eq!(
        (&r.body["source"], &r.body["running"], &r.body["seconds"]),
        (&json!("clock"), &json!(true), &json!(26_100))
    );
    assert_eq!(r.body["days"][4]["breaks"], json!([{ "start": "12:00:00", "end": "12:45:00" }]));
    e.audit_ok().await;
}

#[tokio::test]
async fn submitting_approving_and_locking() {
    let people = [
        ("boss", Role::Owner),
        ("lead", Role::Manager),
        ("anna", Role::Member),
        ("bert", Role::Member),
        ("rita", Role::Accountant),
        ("wall", Role::Kiosk),
    ];
    let mut e = Team::start(&people).await;
    let (boss, lead, anna, bert, rita) = (
        e.login("boss").await,
        e.login("lead").await,
        e.login("anna").await,
        e.login("bert").await,
        e.login("rita").await,
    );
    let r = e.org(&boss, "GET", "members", Value::Null).await;
    let id = |name: &str| {
        let list = r.body["members"].as_array().unwrap();
        list.iter().find(|m| m["name"] == name).unwrap()["user_id"].as_str().unwrap().to_owned()
    };
    let (anna_id, bert_id, lead_id, wall_id) = (id("anna"), id("bert"), id("lead"), id("wall"));
    let times = |from: &str, to: &str| json!({ "start_at": from, "end_at": to });
    let month = |m: &str| json!({ "month": m });
    let why = || json!({ "reason": "Fahrt fehlt" });
    let march = e.create(&anna, "time-entries", times("2026-03-02T07:00:00Z", "2026-03-02T09:00:00Z")).await;
    // 23:00 to 01:00 in Vienna: belongs to March and April.
    let night = e.create(&anna, "time-entries", times("2026-03-31T21:00:00Z", "2026-03-31T23:00:00Z")).await;
    let april = e.create(&anna, "time-entries", times("2026-04-02T07:00:00Z", "2026-04-02T08:00:00Z")).await;
    let sick = json!({ "kind": "sick", "from": "2026-03-30", "to": "2026-04-01" });
    let sick = e.create(&anna, "absences", sick).await;

    // --- Without a submission everything is open
    let year = "timesheets?from=2026-02&to=2026-04";
    let r = e.org(&anna, "GET", year, Value::Null).await;
    let sheets = |r: &Resp| {
        let list = r.body["timesheets"].as_array().unwrap().clone();
        let line =
            |s: &Value| format!("{} {} {} {}", s["name"], s["month"], s["status"], s["seconds"]).replace('"', "");
        list.iter().map(line).collect::<Vec<_>>()
    };
    assert_eq!(sheets(&r), ["anna 2026-02 open 0", "anna 2026-03 open 10800", "anna 2026-04 open 7200"]);
    assert_eq!((&r.body["timesheets"][0]["empty"], &r.body["timesheets"][1]["empty"]), (&json!(true), &json!(false)));
    let r = e.org(&rita, "GET", "timesheets?from=2026-03&to=2026-03", Value::Null).await;
    assert_eq!(sheets(&r).len(), 5, "everyone except the kiosk");
    check!(e.org(&anna, "GET", &format!("{year}&user_id={bert_id}"), Value::Null).await, 403, "forbidden");
    for (path, status, code) in [
        ("timesheets", 400, "invalid_input"),
        ("timesheets?status=open", 400, "invalid_input"),
        ("timesheets?from=2026-03&to=2026-02", 422, "invalid_range"),
        ("timesheets?from=2025-01&to=2026-01", 422, "report_too_large"),
    ] {
        check!(e.org(&boss, "GET", path, Value::Null).await, status, code);
    }
    let r = e.org(&anna, "GET", "timesheets?from=2098-12&to=2099-11", Value::Null).await;
    assert_eq!(sheets(&r), [""; 0], "months that have not begun");

    // --- What cannot be submitted
    let submit = async |who: &Auth, body: Value| e.org(who, "POST", "timesheets", body).await;
    check!(submit(&anna, month("2099-01")).await, 422, "month_not_over");
    check!(submit(&anna, month("2026-3")).await, 400, "invalid_input");
    check!(submit(&anna, json!({ "month": "2026-03", "user_id": bert_id })).await, 403, "forbidden");
    check!(submit(&rita, json!({ "month": "2026-03", "user_id": bert_id })).await, 403, "forbidden");
    check!(submit(&boss, json!({ "month": "2026-03", "user_id": wall_id })).await, 422, "invalid_reference");
    let holiday = json!({ "kind": "vacation", "from": "2026-02-27", "to": "2026-03-01" });
    let holiday = e.create(&anna, "absences", holiday).await;
    check!(submit(&anna, month("2026-03")).await, 409, "absence_undecided");
    let r = e.org(&anna, "POST", &format!("absences/{holiday}/cancel"), Value::Null).await;
    assert_eq!(r.status, 200, "{}", r.body);
    e.t.psql(
        "ppc_time",
        &format!(
            "INSERT INTO clock_event (organization_id, id, user_id, kind, source, server_time)
             VALUES ('{}', '{}', '{anna_id}', 'in', 'web', '2026-03-31T20:00:00Z');",
            e.org,
            Uuid::now_v7()
        ),
    );
    check!(submit(&anna, month("2026-03")).await, 409, "still_running");
    assert_eq!(submit(&anna, month("2026-02")).await.status, 201, "the open stamp is later");
    assert_eq!(e.org(&anna, "POST", "clock", json!({ "kind": "out" })).await.status, 201);
    let timer = e.create(&anna, "timer/start", json!({})).await;
    let patch = json!({ "start_at": "2026-03-31T21:59:00Z" });
    let voided = e.org(&anna, "POST", &format!("time-entries/{night}/void"), why()).await;
    assert_eq!(voided.status, 200, "{}", voided.body);
    let voided = e.org(&anna, "POST", &format!("time-entries/{april}/void"), why()).await;
    assert_eq!(voided.status, 200, "{}", voided.body);
    assert_eq!(e.org(&anna, "PATCH", &format!("time-entries/{timer}"), patch).await.status, 200);
    check!(submit(&anna, month("2026-03")).await, 409, "still_running");
    let stop = json!({ "end_at": "2026-03-31T23:00:00Z" });
    assert_eq!(e.org(&anna, "PATCH", &format!("time-entries/{timer}"), stop).await.status, 200);
    let night = timer;
    let april = e.create(&anna, "time-entries", times("2026-04-02T07:00:00Z", "2026-04-02T08:00:00Z")).await;

    // --- Submitted: locked for everyone, also what only partly lies in the month
    let r = submit(&anna, month("2026-03")).await;
    assert_eq!((r.status, &r.body["status"], &r.body["decided_by"]), (201, &json!("submitted"), &Value::Null));
    let sheet = r.body["id"].as_str().unwrap().to_owned();
    check!(submit(&anna, month("2026-03")).await, 409, "timesheet_state");
    let act = async |who: &Auth, id: &str, what: &str, body: Value| {
        e.org(who, "POST", &format!("timesheets/{id}/{what}"), body).await
    };
    for who in [&anna, &lead, &boss] {
        let fix = json!({ "description": "x", "reason": "Fahrt fehlt" });
        for entry in [&march, &night] {
            check!(e.org(who, "PATCH", &format!("time-entries/{entry}"), fix.clone()).await, 409, "period_locked");
            check!(e.org(who, "POST", &format!("time-entries/{entry}/void"), why()).await, 409, "period_locked");
        }
        let mut new = times("2026-03-20T07:00:00Z", "2026-03-20T08:00:00Z");
        new["user_id"] = json!(anna_id);
        new["reason"] = json!("Fahrt fehlt");
        check!(e.org(who, "POST", "time-entries", new).await, 409, "period_locked");
        let mut off = json!({ "kind": "sick", "from": "2026-02-20", "to": "2026-03-20" });
        off["user_id"] = json!(anna_id);
        check!(e.org(who, "POST", "absences", off).await, 409, "period_locked");
    }
    check!(e.org(&lead, "POST", &format!("absences/{sick}/cancel"), why()).await, 409, "period_locked");
    let into = json!({ "start_at": "2026-03-31T21:30:00Z" });
    let r = e.org(&anna, "PATCH", &format!("time-entries/{april}"), into).await;
    assert_eq!((r.code(), r.body["title"].as_str().unwrap().contains("02/2026")), ("period_locked", false));
    assert!(r.body["title"].as_str().unwrap().contains("03/2026"), "{}", r.body);
    // The months around it and other people are not affected.
    assert_eq!(
        e.org(&anna, "PATCH", &format!("time-entries/{april}"), json!({ "description": "x" })).await.status,
        200
    );
    e.create(&anna, "time-entries", times("2026-03-31T23:00:00Z", "2026-03-31T23:30:00Z")).await;
    e.create(&bert, "time-entries", times("2026-03-03T07:00:00Z", "2026-03-03T09:00:00Z")).await;

    // --- Deciding
    let r = e.org(&rita, "GET", "timesheets?status=submitted", Value::Null).await;
    assert_eq!(sheets(&r), ["anna 2026-02 submitted 0", "anna 2026-03 submitted 7260"]);
    check!(act(&anna, &sheet, "approve", Value::Null).await, 403, "forbidden");
    check!(act(&rita, &sheet, "approve", Value::Null).await, 403, "forbidden");
    check!(act(&bert, &sheet, "approve", Value::Null).await, 404, "not_found");
    check!(act(&lead, &sheet, "withdraw", Value::Null).await, 403, "forbidden");
    check!(act(&lead, &sheet, "reject", Value::Null).await, 422, "reason_required");
    let r = act(&lead, &sheet, "reject", why()).await;
    assert_eq!((&r.body["status"], &r.body["reason"]), (&json!("rejected"), &json!("Fahrt fehlt")));
    check!(act(&lead, &sheet, "approve", Value::Null).await, 409, "timesheet_state");
    assert_eq!(
        e.org(&anna, "PATCH", &format!("time-entries/{march}"), json!({ "description": "Fahrt" })).await.status,
        200
    );

    let sheet = e.create(&anna, "timesheets", month("2026-03")).await;
    assert_eq!(act(&anna, &sheet, "withdraw", Value::Null).await.body["status"], "open");
    let sheet = e.create(&anna, "timesheets", month("2026-03")).await;
    let record = format!("work-records/{anna_id}?from=2026-03-01&to=2026-03-31");
    assert_eq!(e.org(&anna, "GET", &record, Value::Null).await.body["approval"], Value::Null);
    let r = act(&lead, &sheet, "approve", Value::Null).await;
    assert_eq!((&r.body["status"], &r.body["decided_by"]), (&json!("approved"), &json!("lead")));
    assert_eq!(e.org(&anna, "GET", &record, Value::Null).await.body["approval"]["by"], "lead");
    check!(act(&anna, &sheet, "withdraw", Value::Null).await, 409, "timesheet_state");
    check!(e.org(&boss, "POST", &format!("time-entries/{march}/void"), why()).await, 409, "period_locked");

    // --- Correction: only after opening the month again, with a reason
    check!(act(&anna, &sheet, "reopen", why()).await, 403, "forbidden");
    check!(act(&lead, &sheet, "reopen", Value::Null).await, 422, "reason_required");
    assert_eq!(act(&lead, &sheet, "reopen", why()).await.body["status"], "reopened");
    let fix = json!({ "description": "Bahn", "reason": "Fahrt fehlt" });
    assert_eq!(e.org(&lead, "PATCH", &format!("time-entries/{march}"), fix).await.status, 200);
    let r = submit(&lead, json!({ "month": "2026-03", "user_id": anna_id })).await;
    assert_eq!((r.status, &r.body["status"]), (201, &json!("approved")), "without a new submission");

    // --- One's own month: managers need somebody else, owners do not
    assert_eq!(submit(&lead, month("2026-03")).await.body["status"], "submitted");
    let r = e.org(&boss, "GET", &format!("timesheets?status=submitted&user_id={lead_id}"), Value::Null).await;
    let sheet = r.body["timesheets"][0]["id"].as_str().unwrap().to_owned();
    check!(act(&lead, &sheet, "approve", Value::Null).await, 403, "forbidden");
    assert_eq!(act(&boss, &sheet, "approve", Value::Null).await.status, 200);
    assert_eq!(submit(&boss, month("2026-03")).await.body["status"], "approved");

    let log = e.audit("timesheet.reopen").await;
    assert_eq!(
        (&log["month"], &log["seconds"], &log["reason"]),
        (&json!("2026-03"), &json!(7260), &json!("Fahrt fehlt"))
    );
    e.audit_ok().await;
}

#[tokio::test]
async fn hourly_rates_and_amounts() {
    let people = [
        ("boss", Role::Owner),
        ("vice", Role::Admin),
        ("lead", Role::Manager),
        ("anna", Role::Member),
        ("bert", Role::Member),
        ("rita", Role::Accountant),
        ("wall", Role::Kiosk),
    ];
    let mut e = Team::start(&people).await;
    let mut auth = Vec::new();
    for (name, _) in people {
        auth.push(e.login(name).await);
    }
    let [boss, vice, lead, anna, bert, rita, wall] = auth.try_into().ok().unwrap();
    let r = e.org(&boss, "GET", "members", Value::Null).await;
    let anna_id =
        r.body["members"].as_array().unwrap().iter().find(|m| m["name"] == "anna").unwrap()["user_id"].clone();
    let web = e.create(&lead, "projects", json!({ "name": "Web" })).await;
    let internal = e.create(&lead, "projects", json!({ "name": "Internal", "billable": false })).await;
    let design = e.create(&lead, &format!("projects/{web}/tasks"), json!({ "name": "Design" })).await;

    // --- Entries from before there were any rates
    let entry = |day: &str, minutes: u32, more: Value| {
        let mut b = json!({ "start_at": format!("{day}T08:00:00Z"),
                            "end_at": format!("{day}T{:02}:{:02}:00Z", 8 + minutes / 60, minutes % 60) });
        b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        b
    };
    e.create(&anna, "time-entries", entry("2026-03-02", 60, json!({ "project_id": web, "task_id": design }))).await;
    e.create(&anna, "time-entries", entry("2026-03-03", 90, json!({ "project_id": web }))).await;
    e.create(&anna, "time-entries", entry("2026-03-04", 60, json!({ "project_id": internal }))).await;
    e.create(&anna, "time-entries", entry("2026-03-05", 60, json!({ "billable": true }))).await;
    e.create(&bert, "time-entries", entry("2026-03-06", 20, json!({ "billable": true }))).await;
    // 23:30 UTC on 31 March is already April in Vienna.
    let late = json!({ "start_at": "2026-03-31T23:30:00Z", "end_at": "2026-04-01T00:30:00Z", "project_id": web });
    e.create(&anna, "time-entries", late).await;

    let report = "reports/summary?from=2026-03-01&to=2026-04-30&group=project&then=task";
    let amounts = format!("{report}&money=amounts");
    let costs = format!("{report}&money=costs");
    let get = async |who: &Auth, path: &str| e.org(who, "GET", path, Value::Null).await;
    let total = get(&boss, &amounts).await.body["total"].clone();
    assert_eq!((&total["amount_cents"], &total["unrated_seconds"]), (&json!(0), &json!(290 * 60)));

    // --- Who may do what: managers and members see neither rates nor amounts, not even their own
    let rate = |kind: &str, scope: &str, subject: &Value, from: &str, cents: Value| json!({ "kind": kind, "scope": scope, "subject_id": subject, "valid_from": from, "cents": cents });
    let standard = rate("hourly", "organization", &Value::Null, "2026-01-01", json!(8000));
    for who in [&lead, &anna, &rita, &wall] {
        check!(e.org(who, "POST", "rates", standard.clone()).await, 403, "forbidden");
        check!(get(who, &costs).await, 403, "forbidden");
        check!(get(who, &format!("{costs}&format=csv")).await, 403, "forbidden");
    }
    for who in [&lead, &anna, &wall] {
        check!(get(who, "rates").await, 403, "forbidden");
        for format in ["json", "csv", "pdf"] {
            check!(get(who, &format!("{amounts}&format={format}")).await, 403, "forbidden");
        }
    }

    // --- Invalid rates
    let someone = json!(Uuid::now_v7());
    for (bad, status, code) in [
        (rate("hourly", "organization", &json!(web), "2026-01-01", json!(1)), 422, "invalid_reference"),
        (rate("hourly", "project", &Value::Null, "2026-01-01", json!(1)), 422, "invalid_reference"),
        (rate("hourly", "project", &someone, "2026-01-01", json!(1)), 422, "invalid_reference"),
        (rate("hourly", "person", &json!(web), "2026-01-01", json!(1)), 422, "invalid_reference"),
        (rate("cost", "project", &json!(web), "2026-01-01", json!(1)), 422, "invalid_value"),
        (rate("wage", "person", &anna_id, "2026-01-01", json!(1)), 422, "invalid_value"),
        (rate("hourly", "client", &json!(web), "2026-01-01", json!(1)), 422, "invalid_value"),
        (rate("hourly", "person", &anna_id, "2026-01-01", json!(-1)), 422, "invalid_value"),
        (rate("hourly", "person", &anna_id, "1999-12-31", json!(1)), 422, "invalid_value"),
        (rate("hourly", "person", &anna_id, "2026-02-30", json!(1)), 400, "invalid_input"),
        (rate("hourly", "person", &anna_id, "2026-01-01", json!(1.5)), 400, "invalid_json"),
        (json!({ "kind": "hourly", "scope": "organization", "valid_from": "2026-01-01" }), 400, "invalid_json"),
    ] {
        let r = e.org(&boss, "POST", "rates", bad.clone()).await;
        assert_eq!((r.status, r.code()), (status, code), "{bad}");
    }

    // --- The most specific rate counts, on the day the entry starts
    let id = e.create(&boss, "rates", standard).await;
    let total = get(&boss, &amounts).await.body["total"].clone();
    // 1 h + 1.5 h + 1 h + 20 min (26.67) + 1 h; Internal is not billable
    assert_eq!((&total["amount_cents"], &total["unrated_seconds"]), (&json!(38_667), &json!(0)));
    e.create(&vice, "rates", rate("hourly", "person", &anna_id, "2026-01-01", json!(9000))).await;
    e.create(&vice, "rates", rate("hourly", "project", &json!(web), "2026-01-01", json!(10_000))).await;
    e.create(&vice, "rates", rate("hourly", "project", &json!(web), "2026-04-01", json!(11_000))).await;
    e.create(&vice, "rates", rate("hourly", "task", &json!(design), "2026-01-01", json!(12_050))).await;
    e.create(&boss, "rates", rate("cost", "organization", &Value::Null, "2026-01-01", json!(3000))).await;
    e.create(&boss, "rates", rate("cost", "person", &anna_id, "2026-03-04", json!(4000))).await;

    let r = get(&boss, &costs).await;
    assert_eq!((r.status, &r.body["currency"]), (200, &json!("EUR")), "{}", r.body);
    let money = |v: &Value| (v["amount_cents"].as_i64().unwrap(), v["cost_cents"].as_i64().unwrap());
    let groups = r.body["groups"].as_array().unwrap();
    // Internal; Web: 120.50 + 150.00 + 110.00; none: 90.00 + 26.67
    assert_eq!(groups.iter().map(money).collect::<Vec<_>>(), [(0, 4000), (38_050, 11_500), (11_667, 5000)]);
    assert_eq!(money(&groups[1]["groups"][0]), (12_050, 3000));
    assert_eq!(money(&r.body["total"]), (49_717, 20_500));

    let r = get(&boss, "reports/detailed?from=2026-03-04&to=2026-04-30&money=costs").await;
    let lines = r.body["entries"].as_array().unwrap();
    let line = |v: &Value| (v["rate_cents"].clone(), v["amount_cents"].clone(), v["cost_cents"].clone());
    assert_eq!(line(&lines[0]), (Value::Null, Value::Null, json!(4000)), "not billable");
    assert_eq!(line(&lines[2]), (json!(8000), json!(2667), json!(1000)));
    assert_eq!(line(&lines[3]), (json!(11_000), json!(11_000), json!(4000)), "April in Vienna");

    // --- Accounting sees amounts but no costs
    let r = get(&rita, &amounts).await;
    assert_eq!((r.status, &r.body["total"]["amount_cents"]), (200, &json!(49_717)));
    assert!(!r.body.to_string().contains("cost"), "{}", r.body);
    let r = get(&rita, "rates").await;
    assert_eq!((r.status, r.body["rates"].as_array().unwrap().len()), (200, 5));
    assert!(!r.body.to_string().contains("cost"), "{}", r.body);
    let r = get(&boss, "rates").await;
    let list = r.body["rates"].as_array().unwrap();
    assert_eq!((list.len(), &list[0]["valid_from"], &list[0]["project_id"]), (7, &json!("2026-04-01"), &Value::Null));
    assert_eq!(list.iter().find(|x| x["scope"] == "task").unwrap()["project_id"], json!(web));

    // --- Without asking there are no amounts anywhere
    for who in [&boss, &rita, &lead, &anna] {
        for path in [report, "reports/detailed?from=2026-03-01&to=2026-04-30", "projects", "time-entries", "settings"] {
            let r = get(who, path).await;
            assert_eq!(r.status, 200);
            assert!(!r.body.to_string().contains("_cents"), "{path}: {}", r.body);
        }
    }

    // --- Only billable, only the rest
    let r = get(&anna, &format!("{report}&billable=false")).await;
    assert_eq!(r.body["total"]["seconds"], json!(3600));
    let r = get(&anna, &format!("{report}&billable=true")).await;
    assert_eq!(r.body["total"]["seconds"], json!(270 * 60));
    check!(get(&anna, &format!("{report}&billable=x")).await, 400, "invalid_input");
    check!(get(&boss, &format!("{report}&money=all")).await, 400, "invalid_input");

    // --- Files
    let german = Auth { lang: Some("de"), ..boss.clone() };
    let base = format!("/api/v1/orgs/{}", e.org);
    let csv = async |path: String| {
        let (status, _, body) = raw(e.addr, "GET", &format!("{base}/{path}&format=csv"), &german, None).await;
        assert_eq!(status, 200);
        String::from_utf8(body).unwrap()
    };
    let text = csv("reports/summary?from=2026-03-01&to=2026-04-30&money=costs".into()).await;
    assert_eq!(
        text,
        "\u{feff}Kunde;Projekt;Dauer;Stunden (dezimal);Abrechenbar;Betrag (EUR);Kosten (EUR);Überschuss (EUR)\r\n\
         ;Internal;1:00:00;\"1,0000\";\"0,0000\";\"0,00\";\"40,00\";\"-40,00\"\r\n\
         ;Web;3:30:00;\"3,5000\";\"3,5000\";\"380,50\";\"115,00\";\"265,50\"\r\n\
         ;Kein Projekt;1:20:00;\"1,3333\";\"1,3333\";\"116,67\";\"50,00\";\"66,67\"\r\n"
    );
    let text = csv("reports/detailed?from=2026-03-04&to=2026-03-06&money=amounts".into()).await;
    assert!(text.lines().next().unwrap().ends_with(";Abrechenbar;Stundensatz (EUR);Betrag (EUR)"), "{text}");
    assert!(text.lines().nth(1).unwrap().ends_with(";\"0,0000\";;"), "{text}");
    assert!(text.lines().nth(2).unwrap().ends_with(";\"90,00\";\"90,00\""), "{text}");
    for path in [amounts.clone(), costs.clone(), "reports/detailed?from=2026-03-01&to=2026-04-30&money=costs".into()] {
        let (status, _, body) = raw(e.addr, "GET", &format!("{base}/{path}&format=pdf"), &german, None).await;
        assert!(status == 200 && body.starts_with(b"%PDF-1.7"));
    }

    // --- Ending, replacing and removing rates; currency
    e.create(&boss, "rates", rate("hourly", "project", &json!(web), "2026-04-01", Value::Null)).await;
    let april = "reports/summary?from=2026-04-01&to=2026-04-30&money=amounts";
    assert_eq!(get(&boss, april).await.body["total"]["amount_cents"], json!(9000), "back to the person's rate");
    check!(e.org(&rita, "POST", &format!("rates/{id}/remove"), Value::Null).await, 403, "forbidden");
    assert_eq!(e.org(&vice, "POST", &format!("rates/{id}/remove"), Value::Null).await.status, 204);
    check!(e.org(&vice, "POST", &format!("rates/{id}/remove"), Value::Null).await, 404, "not_found");
    let total = get(&boss, &amounts).await.body["total"].clone();
    assert_eq!(total["unrated_seconds"], json!(1200), "nothing is left for bert");
    check!(e.org(&boss, "PATCH", "settings", json!({ "currency": "XXX" })).await, 422, "invalid_value");
    assert_eq!(e.org(&boss, "PATCH", "settings", json!({ "currency": "CHF" })).await.status, 200);
    assert_eq!(get(&rita, "rates").await.body["currency"], "CHF");

    // --- Other tenants get nothing
    let other = admin::create_org(&mut e.o, "Fremd GmbH", "Europe/Vienna").await.unwrap();
    admin::add_user(&mut e.o, other, "stranger@ppc.at", "Other", Role::Owner, Some(PW)).await.unwrap();
    let stranger = e.login("stranger").await;
    check!(e.org(&stranger, "GET", "rates", Value::Null).await, 404, "not_found");
    let foreign =
        json!({ "kind": "hourly", "scope": "project", "subject_id": web, "valid_from": "2026-01-01", "cents": 1 });
    let r = call(e.addr, "POST", &format!("/api/v1/orgs/{other}/rates"), &stranger, Some(foreign)).await;
    check!(r, 422, "invalid_reference");

    let last = e.audit("rate.create").await;
    assert_eq!((&last["cents"], &last["replaced_cents"]), (&Value::Null, &json!(11_000)));
    assert_eq!(e.audit("rate.remove").await["cents"], json!(8000));
    assert_eq!(e.audit("report.export").await["money"], json!("costs"));
    e.audit_ok().await;
}

/// The rules that a tenant can change (0.2.22); the defaults are covered by the tests above.
#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn configurable_rules() {
    let people = [
        ("boss", Role::Owner),
        ("lead", Role::Manager),
        ("anna", Role::Member),
        ("bert", Role::Member),
        ("rita", Role::Accountant),
    ];
    let mut e = Team::start(&people).await;
    let (boss, lead, anna, bert, rita) = (
        e.login("boss").await,
        e.login("lead").await,
        e.login("anna").await,
        e.login("bert").await,
        e.login("rita").await,
    );
    let r = e.org(&boss, "GET", "members", Value::Null).await;
    let id = |name: &str| {
        let list = r.body["members"].as_array().unwrap();
        list.iter().find(|m| m["name"] == name).unwrap()["user_id"].as_str().unwrap().to_owned()
    };
    let (anna_id, lead_id, boss_id) = (id("anna"), id("lead"), id("boss"));
    let set = async |body: Value| {
        let r = e.org(&boss, "PATCH", "settings", body).await;
        assert_eq!(r.status, 200, "{}", r.body);
        r.body
    };
    let off = |kind: &str, from: &str, to: &str| json!({ "kind": kind, "from": from, "to": to });
    let path = |id: &str, what: &str| format!("absences/{id}/{what}");

    // --- Input: names in a fixed order, nothing unknown
    for bad in [
        json!({ "work_week": [480] }),
        json!({ "work_week": [1441, 0, 0, 0, 0, 0, 0] }),
        json!({ "rest_days": [0] }),
        json!({ "rest_days": [8] }),
        json!({ "rest_start_hour": 25 }),
        json!({ "day_start": 1440 }),
        json!({ "leave_carry_years": 11 }),
        json!({ "manager_rights": ["manage_org"] }),
        json!({ "accountant_rights": ["manage_members"] }),
    ] {
        check!(e.org(&boss, "PATCH", "settings", bad).await, 422, "invalid_value");
    }
    let body = set(json!({ "holidays": ["christmas", "good_friday", "christmas"], "rest_days": [7, 1, 7] })).await;
    assert_eq!((&body["holidays"], &body["rest_days"]), (&json!(["good_friday", "christmas"]), &json!([1, 7])));

    // --- Holidays: chosen ones, and days off that come back every year until they end
    let eve = json!({ "day": "2025-12-24", "name": "Christmas Eve", "yearly": true });
    let eve = e.create(&boss, "holidays", eve).await;
    let days = async |year: i32| {
        let r = e.org(&anna, "GET", &format!("holidays?year={year}"), Value::Null).await;
        let list = r.body["holidays"].as_array().unwrap().iter();
        list.map(|h| h["day"].as_str().unwrap()[5..].to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(days(2024).await, ["03-29", "12-25"]);
    assert_eq!(days(2026).await, ["04-03", "12-24", "12-25"]);
    let remove = format!("holidays/{eve}/remove");
    assert_eq!(e.org(&boss, "POST", &remove, json!({ "from_year": 2027 })).await.status, 204);
    assert_eq!((days(2026).await.len(), days(2027).await.len()), (3, 2), "the years before stay as they were");
    check!(e.org(&boss, "POST", &remove, json!({ "from_year": 2028 })).await, 404, "not_found");
    assert_eq!(e.org(&boss, "POST", &remove, json!({ "from_year": 2025 })).await.status, 204);
    assert_eq!(days(2026).await.len(), 2);

    // --- Working week: Tuesday to Saturday for everyone without target hours
    set(json!({ "work_week": [0, 300, 300, 300, 300, 300, 0] })).await;
    let r = e.org(&anna, "POST", "absences", off("vacation", "2026-03-02", "2026-03-08")).await;
    assert_eq!((r.status, &r.body["days"], &r.body["status"]), (201, &json!(5.0), &json!("requested")));
    let leave = r.body["id"].as_str().unwrap().to_owned();

    // --- Colleagues see the kind if the tenant says so
    assert_eq!(e.org(&lead, "POST", &path(&leave, "approve"), Value::Null).await.status, 200);
    let kind = async || e.org(&bert, "GET", "absences", Value::Null).await.body["absences"][0]["kind"].clone();
    assert_eq!(kind().await, Value::Null);
    set(json!({ "absence_kinds_public": true })).await;
    assert_eq!(kind().await, "vacation");

    // --- Without approval people also cancel by themselves; sick leave with approval
    check!(e.org(&anna, "POST", &path(&leave, "cancel"), Value::Null).await, 403, "forbidden");
    set(json!({ "absence_approval": false, "sick_approval": true, "absence_half_days": false })).await;
    assert_eq!(e.org(&anna, "POST", &path(&leave, "cancel"), Value::Null).await.status, 200);
    let r = e.org(&anna, "POST", "absences", off("special", "2026-03-10", "2026-03-10")).await;
    assert_eq!(r.body["status"], "approved");
    let r = e.org(&anna, "POST", "absences", off("sick", "2026-03-11", "2026-03-11")).await;
    assert_eq!(r.body["status"], "requested");
    let sick = r.body["id"].as_str().unwrap().to_owned();
    assert_eq!(e.org(&lead, "POST", &path(&sick, "approve"), Value::Null).await.status, 200);
    check!(e.org(&anna, "POST", &path(&sick, "cancel"), Value::Null).await, 403, "forbidden");
    let half = json!({ "kind": "vacation", "from": "2026-03-12", "to": "2026-03-12", "half_day": true });
    check!(e.org(&anna, "POST", "absences", half).await, 422, "invalid_value");

    // --- Leave: not more than is left, and it lapses
    set(json!({ "leave_overdraw": false, "work_week": [480, 480, 480, 480, 480, 0, 0] })).await;
    e.create(&bert, "absences", off("vacation", "2026-06-01", "2026-06-05")).await;
    let account = format!("leave-accounts/{anna_id}");
    let grant = json!({ "valid_from": "2024-01-01", "days": 5 });
    e.create(&boss, &format!("{account}/entitlements"), grant).await;
    set(json!({ "leave_carry_years": 0 })).await;
    check!(e.org(&anna, "POST", "absences", off("vacation", "2026-06-01", "2026-06-08")).await, 422, "leave_exceeded");
    e.create(&anna, "absences", off("vacation", "2026-06-01", "2026-06-05")).await;
    check!(e.org(&anna, "POST", "absences", off("vacation", "2026-06-08", "2026-06-08")).await, 422, "leave_exceeded");
    let year = e.org(&anna, "GET", &account, Value::Null).await.body["year"].clone();
    let (carried, lapsed) = (year["carried_days"].as_f64().unwrap(), year["lapsed_days"].as_f64().unwrap());
    assert!(carried == lapsed && year["left_days"].as_f64() <= Some(5.0), "{year}");

    // --- Rights of managers and accounting
    let schedule = json!({ "valid_from": "2026-01-01", "minutes": [480, 480, 480, 480, 480, 0, 0] });
    let schedules = |id: &str| format!("time-accounts/{id}/schedules");
    check!(e.org(&lead, "POST", &schedules(&anna_id), schedule.clone()).await, 403, "forbidden");
    let rights = json!({ "manager_rights": ["manage_hours", "manage_rates"], "accountant_rights": ["decide_team"] });
    set(rights).await;
    let me = call(e.addr, "GET", "/api/v1/me", &lead, None).await;
    assert_eq!(
        me.body["organizations"][0]["rights"],
        json!([
            "track_own",
            "view_team",
            "view_budgets",
            "view_presence",
            "manage_hours",
            "view_amounts",
            "manage_rates"
        ])
    );
    e.create(&lead, &schedules(&anna_id), schedule.clone()).await;
    check!(e.org(&lead, "POST", &schedules(&lead_id), schedule.clone()).await, 403, "forbidden");
    check!(e.org(&lead, "POST", "projects", json!({ "name": "P" })).await, 403, "forbidden");
    assert_eq!(e.org(&lead, "GET", "rates", Value::Null).await.status, 200);
    check!(e.org(&rita, "GET", "rates", Value::Null).await, 403, "forbidden");
    let r = e.org(&anna, "POST", "absences", off("sick", "2026-03-16", "2026-03-16")).await;
    let sick = r.body["id"].as_str().unwrap().to_owned();
    check!(e.org(&lead, "POST", &path(&sick, "approve"), Value::Null).await, 403, "forbidden");
    assert_eq!(e.org(&rita, "POST", &path(&sick, "approve"), Value::Null).await.status, 200);
    set(json!({ "manager_rights": ["decide_own", "manage_hours", "correct_team"] })).await;
    let r = e.org(&lead, "POST", "absences", off("sick", "2026-03-16", "2026-03-16")).await;
    assert_eq!(r.body["status"], "approved", "decides on their own");
    e.create(&lead, &schedules(&lead_id), schedule).await;

    // --- Rest days: closed on Mondays, open on Sundays; Good Friday is off but not statutory
    set(json!({ "rest_days": [1], "rest_start_hour": 24, "break_after_hours": 3 })).await;
    let entry = |day: &str, from: &str, to: &str| json!({ "start_at": format!("{day}T{from}:00Z"), "end_at": format!("{day}T{to}:00Z") });
    for day in ["2026-04-03", "2026-04-12", "2026-04-13"] {
        e.create(&anna, "time-entries", entry(day, "08:00", "12:00")).await;
    }
    let r = e.org(&anna, "GET", "warnings?from=2026-04-01&to=2026-04-30", Value::Null).await;
    let found: Vec<_> = r.body["warnings"].as_array().unwrap().iter().map(|w| (&w["day"], &w["rule"])).collect();
    let wanted = [("03", "break"), ("12", "break"), ("13", "break"), ("13", "rest_day")];
    let wanted = wanted.map(|(d, rule)| (json!(format!("2026-04-{d}")), json!(rule)));
    assert_eq!(found, wanted.iter().map(|(d, r)| (d, r)).collect::<Vec<_>>(), "{}", r.body);
    assert_eq!(r.body["warnings"][0]["after_hours"], 3);
    let record = format!("work-records/{anna_id}?from=2026-03-01&to=2026-04-30");
    let r = e.org(&anna, "GET", &record, Value::Null).await;
    let days = r.body["days"].as_array().unwrap();
    let rest: Vec<_> = days.iter().filter(|d| !d["rest_work"].is_null()).map(|d| &d["day"]).collect();
    assert_eq!(rest, ["2026-04-13"]);
    assert_eq!(days[9]["absences"][0]["kind"], "special");
    set(json!({ "record_absence_kinds": false, "record_signatures": false })).await;
    let r = e.org(&anna, "GET", &record, Value::Null).await;
    assert_eq!(r.body["days"][9]["absences"], json!([{ "kind": null, "half_day": false }]));

    // --- Locked only once approved
    let submit = json!({ "month": "2026-04" });
    set(json!({ "lock_on_submit": false })).await;
    let r = e.org(&anna, "POST", "timesheets", submit).await;
    assert_eq!((&r.body["status"], &r.body["locked"]), (&json!("submitted"), &json!(false)), "{}", r.body);
    let sheet = r.body["id"].as_str().unwrap().to_owned();
    e.create(&anna, "time-entries", entry("2026-04-14", "08:00", "10:00")).await;
    e.create(&anna, "absences", off("special", "2026-04-15", "2026-04-15")).await;
    let r = e.org(&boss, "POST", &format!("timesheets/{sheet}/approve"), Value::Null).await;
    assert_eq!((r.status, &r.body["locked"]), (200, &json!(true)));
    let late = entry("2026-04-16", "08:00", "10:00");
    check!(e.org(&anna, "POST", "time-entries", late).await, 409, "period_locked");

    // --- The current day in the time account
    let account = format!("time-accounts/{boss_id}?from=2026-01-01&to=2026-01-01");
    let r = e.org(&boss, "GET", &account, Value::Null).await;
    let from = r.body["today"].as_str().unwrap().to_owned();
    let schedule = json!({ "valid_from": from, "minutes": [60, 60, 60, 60, 60, 60, 60] });
    e.create(&boss, &schedules(&boss_id), schedule).await;
    let account = format!("time-accounts/{boss_id}?from={from}&to={from}");
    let r = e.org(&boss, "GET", &account, Value::Null).await;
    assert_eq!((&r.body["balance_seconds"], &r.body["counts_today"]), (&json!(0), &json!(false)));
    set(json!({ "account_counts_today": true, "holidays": [] })).await;
    let r = e.org(&boss, "GET", &account, Value::Null).await;
    assert_eq!((&r.body["balance_seconds"], &r.body["counts_today"]), (&json!(-3600), &json!(true)), "{}", r.body);
    e.audit_ok().await;
}

#[tokio::test]
async fn budgets() {
    let people = [
        ("boss", Role::Owner),
        ("lead", Role::Manager),
        ("anna", Role::Member),
        ("bert", Role::Member),
        ("rita", Role::Accountant),
        ("wall", Role::Kiosk),
    ];
    let mut e = Team::start(&people).await;
    let mut auth = Vec::new();
    for (name, _) in people {
        auth.push(e.login(name).await);
    }
    let [boss, lead, anna, bert, rita, wall] = auth.try_into().ok().unwrap();
    let web = e.create(&lead, "projects", json!({ "name": "Web" })).await;
    let old = e.create(&lead, "projects", json!({ "name": "Old" })).await;
    let path = format!("budgets/{web}");
    let line = async |who: &Auth| {
        let r = e.org(who, "GET", "budgets", Value::Null).await;
        assert_eq!(r.status, 200, "{}", r.body);
        r.body["budgets"].as_array().unwrap().iter().find(|b| b["name"] == "Web").unwrap().clone()
    };
    let entry = async |who: &Auth, day: &str, hours: u32, billable: bool| {
        let body = json!({ "start_at": format!("{day}T06:00:00Z"), "end_at": format!("{day}T{:02}:00:00Z", 6 + hours),
                           "project_id": web, "billable": billable });
        e.create(who, "time-entries", body).await
    };
    entry(&anna, "2026-03-02", 6, true).await;
    entry(&bert, "2026-03-03", 1, false).await;
    let void = entry(&bert, "2026-03-04", 5, true).await;
    let r = e.org(&bert, "POST", &format!("time-entries/{void}/void"), json!({ "reason": "wrong project" })).await;
    assert_eq!(r.status, 200);
    let rate = json!({ "kind": "hourly", "scope": "organization", "valid_from": "2026-03-03", "cents": 10_000 });
    e.create(&boss, "rates", rate).await;

    // --- Who may do what; amounts need a right of their own
    for who in [&anna, &wall] {
        check!(e.org(who, "GET", "budgets", Value::Null).await, 403, "forbidden");
    }
    for who in [&anna, &wall, &rita] {
        check!(e.org(who, "PATCH", &path, json!({ "minutes": 60 })).await, 403, "forbidden");
    }
    for cents in [json!(1000), Value::Null] {
        check!(e.org(&lead, "PATCH", &path, json!({ "cents": cents })).await, 403, "forbidden");
    }
    assert_eq!(line(&lead).await["hours"], Value::Null);

    // --- Invalid values
    for (bad, status, code) in [
        (json!({ "minutes": 0 }), 422, "invalid_value"),
        (json!({ "minutes": 600_000 }), 422, "invalid_value"),
        (json!({ "cents": -1 }), 422, "invalid_value"),
        (json!({ "period": "week" }), 422, "invalid_value"),
        (json!({ "period": null }), 400, "invalid_json"),
        (json!({ "hours": 5 }), 400, "invalid_json"),
        (json!({ "starts_on": "2026-02-30" }), 400, "invalid_input"),
    ] {
        let r = e.org(&boss, "PATCH", &path, bad.clone()).await;
        assert_eq!((r.status, r.code()), (status, code), "{bad}");
    }
    check!(
        e.org(&boss, "PATCH", &format!("budgets/{}", Uuid::now_v7()), json!({ "minutes": 1 })).await,
        404,
        "not_found"
    );
    e.org(&lead, "PATCH", &format!("projects/{old}"), json!({ "archived": true })).await;
    check!(e.org(&lead, "PATCH", &format!("budgets/{old}"), json!({ "minutes": 1 })).await, 422, "archived");

    // --- Hours of everyone, without voided ones
    let r = e.org(&lead, "PATCH", &path, json!({ "minutes": 600 })).await;
    let hours = |minutes: i64, used: i64, percent: i64, state: &str| json!({ "budget_minutes": minutes, "used_seconds": used * 3600, "percent": percent, "state": state });
    assert_eq!((r.status, &r.body["hours"]), (200, &hours(600, 7, 70, "ok")));
    let r = e.org(&boss, "PATCH", &path, json!({ "cents": 60_000 })).await;
    assert_eq!(r.body["hours"], hours(600, 7, 70, "ok"), "fields not named stay as they are");
    let amount =
        json!({ "budget_cents": 60_000, "used_cents": 0, "unrated_seconds": 6 * 3600, "percent": 0, "state": "ok" });
    assert_eq!(r.body["amount"], amount, "no rate on that day");
    entry(&anna, "2026-03-05", 1, true).await;
    assert_eq!(line(&rita).await["amount"]["used_cents"], json!(10_000));
    assert_eq!(line(&rita).await["hours"], hours(600, 8, 80, "warning"));

    // --- Managers do not learn that there is an amount, not even when they change the rest
    let r = e.org(&lead, "GET", "budgets", Value::Null).await;
    assert!(!r.body.to_string().contains("amount") && !r.body.to_string().contains("cents"), "{}", r.body);
    assert_eq!((&r.body["currency"], &r.body["warn_percent"]), (&Value::Null, &json!(80)));
    let r = e.org(&lead, "PATCH", &path, json!({ "minutes": 480 })).await;
    assert_eq!((&r.body["hours"], r.body.get("amount")), (&hours(480, 8, 100, "exhausted"), None));
    assert_eq!(line(&boss).await["amount"]["budget_cents"], json!(60_000));

    // --- Rules of the organisation
    for bad in [0, 100] {
        check!(e.org(&boss, "PATCH", "settings", json!({ "budget_warn_percent": bad })).await, 422, "invalid_value");
    }
    let set = async |value: Value| assert_eq!(e.org(&boss, "PATCH", "settings", value).await.status, 200);
    set(json!({ "budget_billable_only": true })).await;
    assert_eq!(line(&lead).await["hours"], hours(480, 7, 87, "warning"));
    set(json!({ "budget_warn_percent": null })).await;
    assert_eq!(line(&lead).await["hours"], hours(480, 7, 87, "ok"));
    set(json!({ "budget_billable_only": false, "budgets_public": true })).await;
    let me = call(e.addr, "GET", "/api/v1/me", &anna, None).await;
    assert_eq!(me.body["organizations"][0]["rights"], json!(["track_own", "view_budgets"]));
    let seen = line(&anna).await;
    assert_eq!((&seen["hours"], seen.get("amount")), (&hours(480, 8, 100, "exhausted"), None));
    check!(e.org(&anna, "PATCH", &path, json!({ "minutes": 1 })).await, 403, "forbidden");
    check!(e.org(&wall, "GET", "budgets", Value::Null).await, 403, "forbidden");

    // --- From a day on, anew every month or year
    let r = e.org(&lead, "PATCH", &path, json!({ "starts_on": "2026-03-03" })).await;
    assert_eq!((&r.body["hours"]["used_seconds"], &r.body["since"]), (&json!(2 * 3600), &json!("2026-03-03")));
    let r = e.org(&lead, "PATCH", &path, json!({ "starts_on": "2026-03-04" })).await;
    assert_eq!(r.body["hours"]["used_seconds"], json!(3600));
    let sql = "SELECT to_char(now() AT TIME ZONE 'Europe/Vienna', 'YYYY-MM-01')";
    let month: String = e.o.query_one(sql, &[]).await.unwrap().get(0);
    let r = e.org(&lead, "PATCH", &path, json!({ "period": "month" })).await;
    assert_eq!((&r.body["hours"]["used_seconds"], &r.body["since"]), (&json!(0), &json!(month)), "a new month");
    let first = json!({ "start_at": format!("{month}T00:00:00+01:00"), "end_at": format!("{month}T00:00:01+01:00"), "project_id": web });
    e.create(&bert, "time-entries", first).await;
    assert_eq!(line(&lead).await["hours"]["used_seconds"], json!(1), "the first day counts");
    let r = e.org(&lead, "PATCH", &path, json!({ "period": "year", "starts_on": null })).await;
    assert_eq!(r.body["since"], json!(format!("{}-01-01", &month[..4])));

    // --- Taking them back
    let r = e.org(&boss, "PATCH", &path, json!({ "minutes": null, "cents": null })).await;
    assert_eq!((r.status, &r.body["hours"], &r.body["amount"]), (200, &Value::Null, &Value::Null));

    // --- Other tenants get nothing
    let other = admin::create_org(&mut e.o, "Fremd GmbH", "Europe/Vienna").await.unwrap();
    admin::add_user(&mut e.o, other, "stranger@ppc.at", "Other", Role::Owner, Some(PW)).await.unwrap();
    let stranger = e.login("stranger").await;
    check!(e.org(&stranger, "GET", "budgets", Value::Null).await, 404, "not_found");
    let foreign = format!("/api/v1/orgs/{other}/budgets/{web}");
    check!(call(e.addr, "PATCH", &foreign, &stranger, Some(json!({ "minutes": 1 }))).await, 404, "not_found");

    let last = e.audit("budget.update").await;
    assert_eq!(last["changes"]["minutes"], json!({ "from": 480, "to": null }));
    e.audit_ok().await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn overview() {
    let people = [
        ("boss", Role::Owner),
        ("lead", Role::Manager),
        ("anna", Role::Member),
        ("bert", Role::Member),
        ("cara", Role::Member),
        ("rita", Role::Accountant),
        ("wall", Role::Kiosk),
    ];
    let mut e = Team::start(&people).await;
    let mut auth = Vec::new();
    for (name, _) in people {
        auth.push(e.login(name).await);
    }
    let [boss, lead, anna, bert, cara, rita, wall] = auth.try_into().ok().unwrap();
    let r = e.org(&boss, "GET", "members", Value::Null).await;
    let id = |name: &str| {
        let list = r.body["members"].as_array().unwrap();
        list.iter().find(|m| m["name"] == name).unwrap()["user_id"].as_str().unwrap().to_owned()
    };
    let (bert_id, cara_id) = (id("bert"), id("cara"));
    let get = async |who: &Auth, query: &str| {
        let r = e.org(who, "GET", &format!("overview{query}"), Value::Null).await;
        assert_eq!(r.status, 200, "{}", r.body);
        r.body
    };
    let person = |body: &Value, name: &str| {
        let list = body["people"].as_array().unwrap();
        list.iter().find(|p| p["name"] == name).unwrap_or(&Value::Null).clone()
    };
    let set = async |value: Value| assert_eq!(e.org(&boss, "PATCH", "settings", value).await.status, 200);
    let stamp = async |who: &Auth, kind: &str| {
        assert_eq!(e.org(who, "POST", "clock", json!({ "kind": kind })).await.status, 201, "{kind}");
    };
    // Every day is a working day, so that the test does not depend on the date.
    set(json!({ "work_week": [480, 480, 480, 480, 480, 480, 480], "holidays": [] })).await;

    // --- Who may see it
    for who in [&anna, &wall] {
        check!(e.org(who, "GET", "overview", Value::Null).await, 403, "forbidden");
    }
    check!(e.org(&lead, "GET", "overview?week=2026-02-30", Value::Null).await, 400, "invalid_input");
    check!(e.org(&lead, "GET", "overview?week=1999-12-31", Value::Null).await, 422, "invalid_range");
    let body = get(&rita, "").await;
    let today = body["today"].as_str().unwrap().to_owned();
    assert_eq!(body["people"].as_array().unwrap().len(), 6, "without kiosk");
    let p = person(&body, "anna");
    assert_eq!((&p["state"], &p["since"], &p["day_off"]), (&json!("out"), &Value::Null, &json!(false)));
    assert_eq!((&p["target_seconds"], &p["actual_seconds"]), (&Value::Null, &json!(0)));

    // --- Stamps, timer, break, absence
    let web = e.create(&lead, "projects", json!({ "name": "Web" })).await;
    stamp(&anna, "in").await;
    let timer = json!({ "project_id": web, "description": "Layout" });
    assert_eq!(e.org(&bert, "POST", "timer/start", timer).await.status, 201);
    let off = json!({ "kind": "sick", "from": today, "to": today });
    e.create(&cara, "absences", off).await;
    let body = get(&lead, "").await;
    let state = |body: &Value| ["anna", "bert", "cara", "lead"].map(|n| person(body, n)["state"].clone());
    assert_eq!(state(&body), ["working", "working", "away", "out"]);
    let p = person(&body, "bert");
    assert_eq!((&p["timer"]["project"], &p["timer"]["description"]), (&json!("Web"), &json!("Layout")));
    assert_eq!(p["since"], p["timer"]["start_at"]);
    assert_eq!(person(&body, "cara")["absence"], json!({ "kind": "sick", "half_day": false, "to": today }));
    stamp(&anna, "break_start").await;
    stamp(&bert, "in").await;
    stamp(&bert, "break_start").await;
    assert_eq!(state(&get(&lead, "").await), ["break", "break", "away", "out"], "a stamped break hides the timer");
    stamp(&bert, "out").await;
    assert_eq!(person(&get(&lead, "").await, "bert")["state"], "working", "the timer goes on");

    // --- What counts as present
    check!(e.org(&boss, "PATCH", "settings", json!({ "presence_source": "gps" })).await, 422, "invalid_value");
    set(json!({ "presence_source": "clock" })).await;
    let body = get(&lead, "").await;
    assert_eq!(state(&body), ["break", "out", "away", "out"]);
    assert!(person(&body, "bert")["since"].is_string(), "left today");
    set(json!({ "presence_source": "timer" })).await;
    assert_eq!(state(&get(&lead, "").await), ["out", "working", "away", "out"]);

    // --- Colleagues learn the state if the tenant says so, but no times and not why someone is away
    set(json!({ "presence_source": "both", "presence_public": true })).await;
    let me = call(e.addr, "GET", "/api/v1/me", &anna, None).await;
    assert_eq!(me.body["organizations"][0]["rights"], json!(["track_own", "view_presence"]));
    let body = get(&anna, "").await;
    assert_eq!(state(&body), ["break", "working", "away", "out"]);
    let absence = json!({ "kind": null, "half_day": false, "to": today });
    let seen = json!({ "user_id": cara_id, "name": "cara", "state": "away", "absence": absence });
    assert_eq!(person(&body, "cara"), seen);
    let keys: Vec<_> = body.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["holiday", "people", "today"]);
    assert!(!body.to_string().contains("Layout"));
    check!(e.org(&wall, "GET", "overview", Value::Null).await, 403, "forbidden");

    // --- Hours of a week, with a day of leave
    let account = format!("time-accounts/{bert_id}/schedules");
    let schedule = json!({ "valid_from": "2026-03-01", "minutes": [480, 480, 480, 480, 360, 0, 0] });
    e.create(&boss, &account, schedule).await;
    for (day, hours) in [("2026-03-02", 9), ("2026-03-08", 2), ("2026-03-09", 4)] {
        let entry =
            json!({ "start_at": format!("{day}T06:00:00Z"), "end_at": format!("{day}T{:02}:00:00Z", 6 + hours) });
        e.create(&bert, "time-entries", entry).await;
    }
    let off = json!({ "kind": "vacation", "from": "2026-03-06", "to": "2026-03-06", "user_id": bert_id });
    e.create(&boss, "absences", off).await;
    let body = get(&lead, "?week=2026-03-05").await;
    assert_eq!((&body["from"], &body["to"]), (&json!("2026-03-02"), &json!("2026-03-08")));
    let hours = |p: &Value| ["target_seconds", "actual_seconds", "running_seconds"].map(|k| p[k].clone());
    assert_eq!(hours(&person(&body, "bert")), [32 * 3600, 11 * 3600, 0].map(|s| json!(s)));

    // --- What is still running counts on top, by the basis of the time accounts
    let ago = "UPDATE time_entry SET start_at = greatest(start_at - interval '2 hours',
                   date_trunc('week', now() AT TIME ZONE 'Europe/Vienna') AT TIME ZONE 'Europe/Vienna')
               WHERE end_at IS NULL RETURNING floor(extract(epoch FROM now() - start_at))::bigint";
    let tx = e.o.transaction().await.unwrap();
    db::set_tenant(&tx, e.org).await.unwrap();
    let least: i64 = tx.query_one(ago, &[]).await.unwrap().get(0);
    tx.commit().await.unwrap();
    let get = async |query: &str| e.org(&lead, "GET", &format!("overview{query}"), Value::Null).await.body;
    let running = person(&get("").await, "bert")["running_seconds"].as_i64().unwrap();
    assert!((least..least + 60).contains(&running), "{running} {least}");
    let r = e.org(&boss, "PATCH", "settings", json!({ "time_account_source": "clock" })).await;
    assert_eq!(r.status, 200);
    let p = person(&get("").await, "bert");
    assert_eq!(p["running_seconds"], json!(0), "stamped out");
    assert!(p["actual_seconds"].as_i64().unwrap() < 60);

    // --- Former members only in weeks with hours of theirs
    let r = e.org(&boss, "PATCH", "settings", json!({ "time_account_source": "entries" })).await;
    assert_eq!(r.status, 200);
    assert_eq!(e.org(&bert, "POST", "timer/stop", Value::Null).await.status, 200);
    let r = e.org(&boss, "PATCH", &format!("members/{bert_id}"), json!({ "status": "disabled" })).await;
    assert_eq!(r.status, 200);
    let p = person(&get("?week=2026-03-02").await, "bert");
    assert_eq!((&p["state"], &p["actual_seconds"]), (&Value::Null, &json!(11 * 3600)));
    assert_eq!(person(&get("?week=2026-03-16").await, "bert"), Value::Null);
    let r = e.org(&anna, "GET", "overview", Value::Null).await;
    assert_eq!(person(&r.body, "bert"), Value::Null);

    // --- Other tenants get nothing
    let other = admin::create_org(&mut e.o, "Fremd GmbH", "Europe/Vienna").await.unwrap();
    admin::add_user(&mut e.o, other, "stranger@ppc.at", "Other", Role::Owner, Some(PW)).await.unwrap();
    let stranger = e.login("stranger").await;
    check!(e.org(&stranger, "GET", "overview", Value::Null).await, 404, "not_found");
    e.audit_ok().await;
}
