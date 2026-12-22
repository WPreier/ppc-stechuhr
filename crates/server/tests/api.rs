// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Ende-zu-Ende-Tests der REST-API: Anmeldung, Sessions, CSRF, TOTP, Sperre,
//! Rollen, Mandantentrennung, Stempeln, Timer und Audit-Kette.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use stechuhr_server::audit::Verdict;
use stechuhr_server::config::{Config, DEFAULT_CONFIG, Secrets};
use stechuhr_server::http::{self, AppState, Listener, Runtime};
use stechuhr_server::rbac::Role;
use stechuhr_server::{admin, crypto, db, totp};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use uuid::Uuid;

const PW: &str = "ein sehr gutes Passwort";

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

async fn call(addr: SocketAddr, method: &str, path: &str, auth: &Auth, body: Option<Value>) -> Resp {
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: zeit.ppc.at\r\nConnection: close\r\n");
    if let Some(t) = &auth.bearer {
        head.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    if let Some(c) = &auth.cookie {
        head.push_str(&format!("Cookie: __Host-stechuhr_session={c}\r\n"));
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
    let text = String::from_utf8(out).unwrap();
    let (headers, body) = text.split_once("\r\n\r\n").unwrap();
    let status = headers[9..12].parse().unwrap();
    let body = if body.is_empty() { Value::Null } else { serde_json::from_str(body).unwrap() };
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

#[tokio::test]
async fn full_flow() {
    let t = common::TestDb::start();
    let mut o = db::connect(&t.cfg, &t.cfg.owner_role).await.unwrap();
    db::migrate(&mut o).await.unwrap();

    let org = admin::create_org(&mut o, "PPC", "Europe/Vienna").await.unwrap();
    let other = admin::create_org(&mut o, "Fremd GmbH", "Europe/Vienna").await.unwrap();
    let (boss, _) = admin::add_user(&mut o, org, "chef@ppc.at", "Chef", Role::Owner, Some(PW)).await.unwrap();
    let (worker, _) = admin::add_user(&mut o, org, "anna@ppc.at", "Anna", Role::Member, Some(PW)).await.unwrap();
    admin::add_user(&mut o, org, "bert@ppc.at", "Bert", Role::Member, Some(PW)).await.unwrap();
    admin::add_user(&mut o, other, "fremd@example.at", "Fremd", Role::Owner, Some(PW)).await.unwrap();
    // Bestehende Person in zweitem Mandanten: kein zweites Konto.
    let (again, created) = admin::add_user(&mut o, other, "ANNA@ppc.at", "Anna", Role::Member, None).await.unwrap();
    assert_eq!((again, created), (worker, false));

    let config = DEFAULT_CONFIG.replace("login_attempts_per_minute = 10", "login_attempts_per_minute = 1000");
    let config = Config::parse(&config, Path::new("t.toml")).unwrap();
    let key = crypto::hex_encode(&crypto::random::<32>().unwrap());
    let secrets =
        Secrets::parse(&format!("admin_token = \"{}\"\ndata_key = \"{key}\"", "x".repeat(40)), Path::new("s")).unwrap();
    let state = Arc::new(AppState::new(Runtime { config, secrets }, Some(db::app_pool(&t.cfg).unwrap())));
    let (_stop, rx) = watch::channel(false);
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(http::serve(l, Listener::Public, state, rx, Duration::from_secs(1)));
    let none = Auth::default();

    // --- Anmeldung
    let r = login(addr, "anna@ppc.at", "falsches passwort", "app", None).await;
    assert_eq!((r.status, r.code()), (401, "invalid_credentials"));
    let r = login(addr, "niemand@ppc.at", PW, "app", None).await;
    assert_eq!((r.status, r.code()), (401, "invalid_credentials"), "gleiche Antwort für unbekannte Konten");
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

    // --- Sprachen: Fehlertexte nach Accept-Language, Katalog, eigene Einstellung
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

    // --- Browser-Session: Cookie + CSRF
    let r = login(addr, "anna@ppc.at", PW, "web", None).await;
    assert_eq!(r.status, 200);
    assert!(r.body.get("token").is_none(), "Browser bekommt das Token nur als Cookie");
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
    // Ein Browser-Token im Bearer-Header wird nicht akzeptiert (und umgekehrt).
    let swapped = Auth { bearer: Some(cookie.clone()), ..Auth::default() };
    assert_eq!(call(addr, "GET", "/api/v1/me", &swapped, None).await.status, 401);
    // Richtiges CSRF-Token aus derselben Anmeldung (Bert).
    let r = login(addr, "bert@ppc.at", PW, "web", None).await;
    let bert_web = Auth { cookie: Some(cookie_of(&r)), csrf: Some(r_csrf(&r)), ..Auth::default() };
    let r = call(addr, "POST", &clock, &bert_web, Some(json!({ "kind": "in" }))).await;
    assert_eq!(r.status, 201, "{}", r.body);
    let r = call(addr, "POST", "/api/v1/auth/logout", &bert_web, None).await;
    assert_eq!(r.status, 204);
    assert!(r.headers.contains("max-age=0"), "Cookie wird gelöscht");
    assert_eq!(call(addr, "GET", &clock, &bert_web, None).await.status, 401);

    // --- Stempeln (App-Session)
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
    // Anna darf die Stempel anderer nicht lesen, der Chef schon.
    let r = call(addr, "GET", &format!("{clock}/events?user_id={boss}"), &anna, None).await;
    assert_eq!(r.status, 403);
    let chef = app_login(addr, "chef@ppc.at").await;
    let r = call(addr, "GET", &format!("{clock}/events?user_id={worker}"), &chef, None).await;
    assert_eq!((r.status, r.body["events"].as_array().unwrap().len()), (200, 3));

    // --- Timer und Projekte
    let projects = format!("/api/v1/orgs/{org}/projects");
    let r = call(addr, "POST", &projects, &anna, Some(json!({ "name": "Kundenprojekt" }))).await;
    assert_eq!(r.status, 403, "Mitglieder legen keine Projekte an");
    let r = call(addr, "POST", &projects, &chef, Some(json!({ "name": "Kundenprojekt", "color": "#AA0000" }))).await;
    assert_eq!(r.status, 201, "{}", r.body);
    let project = r.body["id"].as_str().unwrap().to_owned();
    let r = call(addr, "GET", &projects, &anna, None).await;
    assert_eq!(r.body["projects"][0]["color"], "#aa0000");

    let start = format!("/api/v1/orgs/{org}/timer/start");
    let r = call(addr, "POST", &start, &anna, Some(json!({ "project_id": project, "description": "Analyse" }))).await;
    assert_eq!(r.status, 201, "{}", r.body);
    assert_eq!(r.body["billable"], true, "vom Projekt übernommen");
    assert_eq!(call(addr, "POST", &start, &anna, Some(json!({}))).await.code(), "timer_running");
    let r = call(addr, "GET", &format!("/api/v1/orgs/{org}/timer"), &anna, None).await;
    assert_eq!(r.body["running"]["description"], "Analyse");
    let stop = format!("/api/v1/orgs/{org}/timer/stop");
    assert_eq!(call(addr, "POST", &stop, &anna, None).await.status, 200);
    assert_eq!(call(addr, "POST", &stop, &anna, None).await.code(), "no_timer");
    let r = call(addr, "GET", &format!("/api/v1/orgs/{org}/time-entries"), &anna, None).await;
    let entries = r.body["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0]["end_at"].is_string());

    // --- Rollen und Mandantentrennung
    let members = format!("/api/v1/orgs/{org}/members");
    assert_eq!(call(addr, "GET", &members, &anna, None).await.status, 403);
    let r = call(addr, "GET", &members, &chef, None).await;
    assert_eq!(r.body["members"].as_array().unwrap().len(), 3);
    let fremd = app_login(addr, "fremd@example.at").await;
    let r = call(addr, "GET", &clock, &fremd, None).await;
    assert_eq!(r.status, 404, "fremder Mandant wird nicht bestätigt");
    let r = call(addr, "GET", &format!("/api/v1/orgs/{}/clock", Uuid::now_v7()), &chef, None).await;
    assert_eq!(r.status, 404);

    // --- Sperre nach Fehlversuchen
    for _ in 0..5 {
        assert_eq!(login(addr, "bert@ppc.at", "falsch falsch falsch", "app", None).await.status, 401);
    }
    let r = login(addr, "bert@ppc.at", PW, "app", None).await;
    assert_eq!((r.status, r.code()), (401, "invalid_credentials"), "gesperrt trotz richtigem Passwort");
    admin::set_password(&mut o, "bert@ppc.at", "ein neues gutes Passwort").await.unwrap();
    assert_eq!(login(addr, "bert@ppc.at", "ein neues gutes Passwort", "app", None).await.status, 200);

    // --- TOTP
    let setup = "/api/v1/me/totp/setup";
    let r = call(addr, "POST", setup, &anna, Some(json!({ "current_password": "falsch" }))).await;
    assert_eq!((r.status, r.code()), (403, "invalid_password"));
    let r = call(addr, "POST", setup, &anna, Some(json!({ "current_password": PW }))).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(r.body["otpauth_uri"].as_str().unwrap().starts_with("otpauth://totp/PPC%20Stechuhr:anna@ppc.at?"));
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
    assert_eq!(r.status, 401, "derselbe Code zweimal (Replay)");
    let r = login(addr, "anna@ppc.at", PW, "app", Some(code(step + 1))).await;
    assert_eq!(r.status, 200, "{}", r.body);

    // --- Passwort ändern beendet andere Sessions
    let r = call(
        addr,
        "POST",
        "/api/v1/me/password",
        &chef,
        Some(json!({ "current_password": PW, "new_password": "kurz" })),
    )
    .await;
    assert_eq!((r.status, r.code()), (422, "weak_password"));
    assert_eq!(r.body["title"], "Passwort muss mindestens 12 Zeichen haben");
    let chef2 = app_login(addr, "chef@ppc.at").await;
    let r = call(
        addr,
        "POST",
        "/api/v1/me/password",
        &chef,
        Some(json!({ "current_password": PW, "new_password": "ganz neues Passwort 2027" })),
    )
    .await;
    assert_eq!((r.status, r.body["revoked_sessions"].as_u64()), (200, Some(1)), "{}", r.body);
    assert_eq!(call(addr, "GET", "/api/v1/me", &chef2, None).await.code(), "session_expired");
    assert_eq!(call(addr, "GET", "/api/v1/me", &chef, None).await.status, 200);

    // --- Abmelden
    assert_eq!(call(addr, "POST", "/api/v1/auth/logout", &chef, None).await.status, 204);
    assert_eq!(call(addr, "GET", "/api/v1/me", &chef, None).await.status, 401);

    // --- Audit-Ketten sind lückenlos; Manipulation wird erkannt
    match admin::verify_audit(&mut o, Some(org)).await.unwrap() {
        Verdict::Ok { entries } => assert!(entries >= 10, "{entries}"),
        v => panic!("{v:?}"),
    }
    match admin::verify_audit(&mut o, None).await.unwrap() {
        Verdict::Ok { entries } => assert!(entries >= 15, "{entries}"),
        v => panic!("{v:?}"),
    }
    // Simulierte Manipulation durch einen Superuser (Trigger abschalten, Inhalt ändern).
    t.psql(
        "stechuhr",
        &format!(
            "ALTER TABLE audit_log DISABLE TRIGGER audit_log_immutable;
             UPDATE audit_log SET payload = '{{\"kind\":\"out\"}}' WHERE seq = (SELECT min(seq) FROM audit_log
               WHERE organization_id = '{org}' AND action = 'clock.event');
             ALTER TABLE audit_log ENABLE TRIGGER audit_log_immutable;"
        ),
    );
    assert!(matches!(admin::verify_audit(&mut o, Some(org)).await.unwrap(), Verdict::Broken { .. }));

    // Datenbank-Rolle des Dienstes sieht ohne Kontext keine Zugangsdaten.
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
