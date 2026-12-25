// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Emails against a replica of M-Con: invitation, password reset, timer reminder, delivery
//! reports, retries and TLS. No real message is ever sent.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ppc_time_server::config::{Config, DEFAULT_CONFIG, Secrets};
use ppc_time_server::http::{self, AppState, Listener, Runtime};
use ppc_time_server::mcon::{Mailer, SendError};
use ppc_time_server::rbac::Role;
use ppc_time_server::{admin, crypto, db, mail};
use ring::hmac;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use uuid::Uuid;

const PW: &str = "a very good password";
const SECRET: &str = "secret-for-requests-0123456789-abcdef";
const HOOK_SECRET: &str = "secret-for-webhooks-0123456789-abcdef";
/// Not opened as long as `base_url` is not https.
const NO_CA: &str = "/dev/null";

/// Request as received by the replica.
#[derive(Debug, Clone, PartialEq)]
struct Received {
    key: String,
    body: Value,
}

impl Received {
    fn text(&self) -> &str {
        self.body["text"].as_str().unwrap()
    }
    /// Token from the link `…/#/<page>/<token>`.
    fn token(&self, page: &str) -> String {
        let start = format!("https://time.ppc.at/#/{page}/");
        self.text().lines().find_map(|l| l.strip_prefix(&start)).unwrap_or_else(|| panic!("{self:?}")).to_owned()
    }
}

/// Replica of M-Con: checks the signature on its own and answers as planned, otherwise with 202.
#[derive(Clone, Default)]
struct Mcon {
    received: Arc<Mutex<Vec<Received>>>,
    plan: Arc<Mutex<VecDeque<(u16, &'static str)>>>,
}

fn sign(secret: &str, text: &str) -> String {
    crypto::hex_encode(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()), text.as_bytes()).as_ref())
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

async fn read_http<S: AsyncRead + Unpin>(s: &mut S) -> (String, Vec<u8>) {
    let mut buf = Vec::new();
    loop {
        let mut chunk = [0u8; 4096];
        let n = s.read(&mut chunk).await.unwrap();
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8(buf[..p].to_vec()).unwrap();
            let len = head
                .lines()
                .find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(|v| v.parse::<usize>().unwrap()))
                .unwrap_or(0);
            if buf.len() >= p + 4 + len {
                return (head, buf.split_off(p + 4));
            }
        }
        assert_ne!(n, 0, "connection closed early");
    }
}

impl Mcon {
    async fn start() -> (Self, SocketAddr) {
        let m = Self::default();
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let me = m.clone();
        tokio::spawn(async move {
            loop {
                let (s, _) = l.accept().await.unwrap();
                me.answer(s).await;
            }
        });
        (m, addr)
    }

    async fn answer<S: AsyncRead + AsyncWrite + Unpin>(&self, mut s: S) {
        let (head, body) = read_http(&mut s).await;
        let h = |name: &str| {
            let v = head.lines().find_map(|l| l.split_once(": ").filter(|(k, _)| k.eq_ignore_ascii_case(name)));
            v.unwrap_or_else(|| panic!("{name} missing: {head}")).1.to_owned()
        };
        let (key, nonce, timestamp) = (h("idempotency-key"), h("x-mcon-nonce"), h("x-mcon-timestamp"));
        let text = format!(
            "mcon-request-v2\nppc-time\nPOST\n/v1/messages\n{timestamp}\n{nonce}\n{key}\n{}",
            crypto::sha256_hex(&body)
        );
        assert!(head.starts_with("POST /v1/messages HTTP/1.1"));
        assert_eq!((h("x-mcon-key").as_str(), h("x-mcon-signature-version").as_str()), ("ppc-time", "2"));
        assert_eq!(h("x-mcon-signature"), sign(SECRET, &text));
        assert!(timestamp.parse::<u64>().unwrap().abs_diff(unix_now()) < 10);
        let n = {
            let mut r = self.received.lock().unwrap();
            r.push(Received { key, body: serde_json::from_slice(&body).unwrap() });
            r.len()
        };
        let (status, answer) = self.plan.lock().unwrap().pop_front().map_or_else(
            || (202, format!("{{\"id\":\"01H{n}\",\"state\":\"received\",\"content_sha256\":\"x\"}}")),
            |(s, a)| (s, a.to_owned()),
        );
        let r = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
        s.write_all(r.as_bytes()).await.unwrap();
        s.shutdown().await.unwrap();
    }

    fn plan(&self, status: u16, answer: &'static str) {
        self.plan.lock().unwrap().push_back((status, answer));
    }

    /// Everything received since the last call.
    fn take(&self) -> Vec<Received> {
        std::mem::take(&mut *self.received.lock().unwrap())
    }

    fn one(&self) -> Received {
        let mut all = self.take();
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }
}

fn runtime(base_url: Option<&str>, ca: &str) -> Runtime {
    let mut config =
        DEFAULT_CONFIG.replace("login_attempts_per_minute = 10 ", "login_attempts_per_minute = 1000 ").to_owned();
    if let Some(u) = base_url {
        config.push_str(&format!(
            "\n[mail]\nbase_url = \"{u}\"\nfrom = \"time@ppc.at\"\npublic_url = \"https://time.ppc.at\"\nca_file = \"{ca}\"\n"
        ));
    }
    let key = "0123456789abcdef".repeat(4);
    let secrets = format!(
        "admin_token = \"{}\"\ndata_key = \"{key}\"\nmcon_secret = \"{SECRET}\"\nmcon_webhook_secret = \"{HOOK_SECRET}\"",
        "x".repeat(40)
    );
    let config = Config::parse(&config, Path::new("t.toml")).unwrap();
    Runtime::new(config, Secrets::parse(&secrets, Path::new("s")).unwrap()).unwrap()
}

struct Env {
    t: common::TestDb,
    o: tokio_postgres::Client,
    org: Uuid,
    state: Arc<AppState>,
    addr: SocketAddr,
    mcon: Mcon,
    _stop: watch::Sender<bool>,
}

struct Resp {
    status: u16,
    body: Value,
}

impl Resp {
    fn code(&self) -> (u16, &str) {
        (self.status, self.body["code"].as_str().unwrap_or_default())
    }
}

impl Env {
    async fn start(mail: bool) -> Self {
        let t = common::TestDb::start();
        let mut o = db::connect(&t.cfg, &t.cfg.owner_role).await.unwrap();
        db::migrate(&mut o).await.unwrap();
        let org = admin::create_org(&mut o, "PPC", "Europe/Vienna").await.unwrap();
        for (name, role) in [("boss", Role::Owner), ("anna", Role::Member), ("bert", Role::Member)] {
            admin::add_user(&mut o, org, &format!("{name}@ppc.at"), name, role, Some(PW)).await.unwrap();
        }
        let (mcon, at) = Mcon::start().await;
        let url = format!("http://{at}");
        let pool = db::app_pool(&t.cfg).unwrap();
        let state = Arc::new(AppState::new(runtime(mail.then_some(url.as_str()), NO_CA), Some(pool)));
        let (stop, rx) = watch::channel(false);
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(http::serve(l, Listener::Public, Arc::clone(&state), rx, Duration::from_secs(1)));
        Self { t, o, org, state, addr, mcon, _stop: stop }
    }

    async fn call(&self, method: &str, path: &str, token: Option<&str>, body: Value, extra: &str) -> Resp {
        let body = if body.is_null() { String::new() } else { body.to_string() };
        let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
        let req = format!(
            "{method} /api/v1/{path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n{auth}{extra}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut s = TcpStream::connect(self.addr).await.unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        let (head, body) = read_http(&mut s).await;
        Resp { status: head[9..12].parse().unwrap(), body: serde_json::from_slice(&body).unwrap_or(Value::Null) }
    }

    async fn post(&self, path: &str, body: Value) -> Resp {
        self.call("POST", path, None, body, "").await
    }

    async fn try_login(&self, name: &str, password: &str) -> Resp {
        let b = json!({ "email": format!("{name}@ppc.at"), "password": password, "client": "app" });
        self.post("auth/login", b).await
    }

    async fn login(&self, name: &str) -> String {
        let r = self.try_login(name, PW).await;
        assert_eq!(r.status, 200, "{}", r.body);
        r.body["token"].as_str().unwrap().to_owned()
    }

    async fn org(&self, token: &str, method: &str, path: &str, body: Value) -> Resp {
        self.call(method, &format!("orgs/{}/{path}", self.org), Some(token), body, "").await
    }

    async fn work(&self, scan: bool) {
        mail::work(&self.state, scan).await.unwrap();
    }

    fn sql(&self, sql: &str) {
        self.t.psql("ppc_time", sql);
    }

    /// Raises an error in the database if the condition is not met.
    fn holds(&self, condition: &str) {
        self.sql(&format!("DO $$ BEGIN ASSERT ({condition}), 'violated'; END $$"));
    }

    async fn report(&self, id: &str, event: &str, secret: &str, age: u64) -> Resp {
        let body = json!({ "id": id, "event": event, "state": event, "provider": "p", "at": "x" });
        let ts = unix_now() - age;
        let text = format!(
            "mcon-webhook-v2\nppc-time\n{event}\n7\n{ts}\nhttps://time.ppc.at/api/v1/hooks/mcon\n{}",
            crypto::sha256_hex(body.to_string().as_bytes())
        );
        let extra = format!(
            "X-MCon-Client: ppc-time\r\nX-MCon-Event: {event}\r\nX-MCon-Event-ID: 7\r\nX-MCon-Timestamp: {ts}\r\nX-MCon-Signature-Version: 2\r\nX-MCon-Signature: sha256={}\r\n",
            sign(secret, &text)
        );
        self.call("POST", "hooks/mcon", None, body, &extra).await
    }

    async fn audit_ok(&mut self) {
        for org in [Some(self.org), None] {
            let v = admin::verify_audit(&mut self.o, org).await.unwrap();
            assert!(matches!(v, ppc_time_server::audit::Verdict::Ok { .. }), "{v:?}");
        }
    }
}

#[tokio::test]
async fn without_mcon_everything_stays_as_it_was() {
    let e = Env::start(false).await;
    let boss = e.login("boss").await;
    let r = e.org(&boss, "POST", "invitations", json!({ "email": "new@ppc.at", "role": "member" })).await;
    assert_eq!((r.status, r.body["token"].as_str().unwrap().len(), &r.body["mail"]), (201, 64, &Value::Null));
    let mail = json!({ "email": "new@ppc.at", "role": "member", "delivery": "email" });
    assert_eq!(e.org(&boss, "POST", "invitations", mail).await.code(), (422, "mail_disabled"));
    let r = e.org(&boss, "GET", "invitations", Value::Null).await;
    assert_eq!((&r.body["mail_enabled"], r.body["invitations"].as_array().unwrap().len()), (&json!(false), 1));
    let options = e.call("GET", "auth/options", None, Value::Null, "").await;
    assert_eq!((options.status, options.body), (200, json!({ "password_reset": false })));
    assert_eq!(e.post("auth/password-reset", json!({ "email": "anna@ppc.at" })).await.code(), (404, "not_found"));
    assert_eq!(e.report("01H1", "sent", HOOK_SECRET, 0).await.code(), (404, "not_found"));
    let anna = e.login("anna").await;
    assert_eq!(e.org(&anna, "POST", "timer/start", json!({})).await.status, 201);
    e.sql("UPDATE time_entry SET start_at = now() - interval '20 hours'");
    e.work(true).await;
    e.holds("NOT EXISTS (SELECT 1 FROM mail_outbox)");
}

#[tokio::test]
async fn invitation_by_email() {
    let mut e = Env::start(true).await;
    let boss = e.login("boss").await;
    let invite = |email: &str| json!({ "email": email, "role": "member" });
    let status = async |e: &Env| {
        let r = e.org(&boss, "GET", "invitations", Value::Null).await;
        assert_eq!(r.body["mail_enabled"], true);
        r.body["invitations"][0]["mail"].clone()
    };

    // --- The token only goes to the invited address
    let r = e.org(&boss, "POST", "invitations", invite("eva@ppc.at")).await;
    assert_eq!((r.status, &r.body["mail"], &r.body["token"]), (201, &json!("queued"), &Value::Null));
    e.holds("(SELECT position('eva' in encode(body_enc, 'escape')) FROM mail_outbox) = 0");

    // --- M-Con is away for a while: same key and same content at the next attempt
    e.mcon.plan(503, "{\"error\":\"not ready\"}");
    e.work(false).await;
    let first = e.mcon.one();
    assert_eq!(status(&e).await, "queued");
    e.holds("(SELECT last_error = 'HTTP 503 not ready' AND attempts = 1 AND next_attempt_at > now() FROM mail_outbox)");
    e.work(false).await;
    assert!(e.mcon.take().is_empty(), "waits before the next attempt");
    e.sql("UPDATE mail_outbox SET next_attempt_at = now()");
    e.work(true).await;
    assert_eq!(e.mcon.one(), first);
    assert_eq!((&first.body["from"], &first.body["to"]), (&json!("time@ppc.at"), &json!(["eva@ppc.at"])));
    assert_eq!(first.body["subject"], "Einladung zu PPC");
    assert!(first.key.starts_with("ppc-time:invitation:"), "{}", first.key);
    e.holds("(SELECT body_enc IS NULL AND last_error IS NULL FROM mail_outbox)");
    assert_eq!(status(&e).await, "accepted");

    // --- Delivery reports
    assert_eq!(e.report("01H1", "sent", SECRET, 0).await.code(), (401, "invalid_signature"));
    assert_eq!(e.report("01H1", "sent", HOOK_SECRET, 400).await.code(), (401, "invalid_signature"));
    assert_eq!(e.report("01H9", "sent", HOOK_SECRET, 0).await.code(), (404, "not_found"));
    for (event, expected) in [("accepted", "accepted"), ("dead", "failed"), ("sent", "sent"), ("dead", "sent")] {
        assert_eq!(e.report("01H1", event, HOOK_SECRET, 0).await.status, 204, "{event}");
        assert_eq!(status(&e).await, expected, "{event}");
    }
    let b = json!({ "token": first.token("invite"), "name": "Eva", "password": PW });
    assert_eq!(e.post("invitations/accept", b).await.status, 201);

    // --- Refused, suppressed, revoked before sending, passed on personally
    e.mcon.plan(400, "{\"error\":\"from is not allowed\"}");
    e.org(&boss, "POST", "invitations", invite("a@ppc.at")).await;
    e.work(false).await;
    assert_eq!(status(&e).await, "failed");
    e.mcon.plan(202, "{\"id\":\"01HB\",\"state\":\"blocked\"}");
    let r = e.org(&boss, "POST", "invitations", invite("a@ppc.at")).await;
    e.work(false).await;
    assert_eq!((status(&e).await, e.mcon.take().len()), (json!("blocked"), 2));
    e.org(&boss, "POST", &format!("invitations/{}/revoke", r.body["id"].as_str().unwrap()), Value::Null).await;
    let r = e.org(&boss, "POST", "invitations", invite("b@ppc.at")).await;
    e.org(&boss, "POST", &format!("invitations/{}/revoke", r.body["id"].as_str().unwrap()), Value::Null).await;
    let link = json!({ "email": "c@ppc.at", "role": "member", "delivery": "link" });
    let r = e.org(&boss, "POST", "invitations", link).await;
    assert!(r.body["token"].is_string() && status(&e).await.is_null());
    let wrong = json!({ "email": "c@ppc.at", "role": "member", "delivery": "post" });
    assert_eq!(e.org(&boss, "POST", "invitations", wrong).await.code(), (422, "invalid_value"));
    e.work(true).await;
    assert!(e.mcon.take().is_empty());

    // --- Given up when it expires
    e.org(&boss, "POST", "invitations", invite("d@ppc.at")).await;
    e.sql("UPDATE mail_outbox SET expires_at = now() WHERE status = 'queued'");
    e.work(true).await;
    assert!(e.mcon.take().is_empty());
    e.holds("NOT EXISTS (SELECT 1 FROM mail_outbox WHERE status = 'queued' OR body_enc IS NOT NULL)");
    e.audit_ok().await;
}

#[tokio::test]
async fn password_reset() {
    let mut e = Env::start(true).await;
    let options = e.call("GET", "auth/options", None, Value::Null, "").await;
    assert_eq!(options.body, json!({ "password_reset": true }));
    let request = |email: &str| e.post("auth/password-reset", json!({ "email": email }));
    let confirm = |token: String, password: &str| {
        e.post("auth/password-reset/confirm", json!({ "token": token, "password": password }))
    };

    // --- Same answer and same duration for everyone
    for email in ["anna@ppc.at", "nobody@ppc.at", "no address"] {
        let started = Instant::now();
        let r = request(email).await;
        assert_eq!((r.status, r.body), (202, json!({ "status": "accepted" })), "{email}");
        assert!(started.elapsed() >= Duration::from_millis(500), "{email}");
    }
    e.work(false).await;
    let m = e.mcon.one();
    assert_eq!(m.body["to"], json!(["anna@ppc.at"]));
    let token = m.token("reset");
    e.holds(&format!("NOT EXISTS (SELECT 1 FROM password_reset WHERE token_sha256 = '{token}')"));

    // --- A refused password does not use up the link; success ends sessions and lock
    let session = e.login("anna").await;
    e.sql("UPDATE user_credential SET locked_until = now() + interval '1 hour', failed_logins = 9");
    assert_eq!(confirm("0".repeat(64), "another good password").await.code(), (422, "reset_invalid"));
    assert_eq!(confirm("x".into(), "another good password").await.code(), (422, "reset_invalid"));
    assert_eq!(confirm(token.clone(), "short").await.code(), (422, "weak_password"));
    let (a, b) =
        tokio::join!(confirm(token.clone(), "another good password"), confirm(token.clone(), "another good password"));
    let mut both = [a.status, b.status];
    both.sort_unstable();
    assert_eq!(both, [200, 422], "only once, also at the same time");
    assert_eq!(confirm(token, "a third good password").await.code(), (422, "reset_invalid"));
    assert_eq!(e.call("GET", "me", Some(&session), Value::Null, "").await.status, 401);
    assert_eq!(e.try_login("anna", PW).await.status, 401);
    assert_eq!(e.try_login("anna", "another good password").await.status, 200);

    // --- At most three per hour, the oldest stays valid until one is used
    for _ in 0..4 {
        assert_eq!(request("BERT@ppc.at").await.status, 202);
    }
    e.work(false).await;
    let sent = e.mcon.take();
    assert_eq!(sent.len(), 3);
    assert_eq!(confirm(sent[0].token("reset"), "another good password").await.status, 200);
    assert_eq!(confirm(sent[2].token("reset"), "another good password").await.code(), (422, "reset_invalid"));

    // --- Expired and disabled
    request("boss@ppc.at").await;
    e.work(false).await;
    let token = e.mcon.one().token("reset");
    e.sql("UPDATE password_reset SET expires_at = now() WHERE used_at IS NULL");
    assert_eq!(confirm(token.clone(), "another good password").await.code(), (422, "reset_invalid"));
    e.sql("UPDATE password_reset SET expires_at = now() + interval '1 hour'; UPDATE app_user SET status = 'disabled'");
    assert_eq!(confirm(token, "another good password").await.code(), (422, "reset_invalid"));
    request("boss@ppc.at").await;
    e.work(false).await;
    assert!(e.mcon.take().is_empty());
    e.audit_ok().await;
}

#[tokio::test]
async fn reminder_of_a_running_timer() {
    let mut e = Env::start(true).await;
    let (boss, anna, bert) = (e.login("boss").await, e.login("anna").await, e.login("bert").await);
    let locale = e.call("PATCH", "me", Some(&anna), json!({ "locale": "en-IE" }), "").await;
    assert_eq!(locale.status, 200);
    for who in [&anna, &bert] {
        assert_eq!(e.org(who, "POST", "timer/start", json!({})).await.status, 201);
    }
    // A second tenant with its own setting; nobody there is affected by the first one.
    let other = admin::create_org(&mut e.o, "Other", "Europe/Vienna").await.unwrap();
    admin::add_user(&mut e.o, other, "bert@ppc.at", "bert", Role::Member, None).await.unwrap();

    e.work(true).await;
    assert!(e.mcon.take().is_empty(), "timers have only just been started");
    e.sql("UPDATE time_entry SET start_at = '2026-01-15T07:05:00Z' WHERE user_id = (SELECT id FROM app_user WHERE name = 'anna')");
    e.sql("UPDATE time_entry SET start_at = now() - interval '9 hours' WHERE user_id = (SELECT id FROM app_user WHERE name = 'bert')");
    e.work(true).await;
    let m = e.mcon.one();
    assert_eq!((&m.body["to"], &m.body["subject"]), (&json!(["anna@ppc.at"]), &json!("Your timer is still running")));
    assert!(m.text().contains("PPC has been running since 2026-01-15, 08:05"), "{}", m.text());
    e.work(true).await;
    assert!(e.mcon.take().is_empty(), "once per timer");

    // --- The organisation decides
    for bad in [json!(0), json!(25)] {
        let r = e.org(&boss, "PATCH", "settings", json!({ "timer_reminder_hours": bad })).await;
        assert_eq!(r.code(), (422, "invalid_value"));
    }
    let r = e.org(&boss, "PATCH", "settings", json!({ "timer_reminder_hours": null })).await;
    assert_eq!((&r.body["timer_reminder_hours"], &r.body["mail_enabled"]), (&Value::Null, &json!(true)));
    e.sql("UPDATE time_entry SET start_at = now() - interval '30 hours' WHERE end_at IS NULL");
    e.work(true).await;
    assert!(e.mcon.take().is_empty(), "switched off");
    let r = e.org(&boss, "PATCH", "settings", json!({ "require_task": false })).await;
    assert_eq!(r.body["timer_reminder_hours"], Value::Null, "fields not named stay as they are");
    e.org(&boss, "PATCH", "settings", json!({ "timer_reminder_hours": 8 })).await;
    e.work(true).await;
    assert_eq!(e.mcon.one().body["to"], json!(["bert@ppc.at"]));
    e.audit_ok().await;
}

#[tokio::test]
async fn budgets_running_out() {
    let mut e = Env::start(true).await;
    admin::add_user(&mut e.o, e.org, "lead@ppc.at", "lead", Role::Manager, Some(PW)).await.unwrap();
    let (boss, anna, lead) = (e.login("boss").await, e.login("anna").await, e.login("lead").await);
    for who in [&boss, &lead] {
        assert_eq!(e.call("PATCH", "me", Some(who), json!({ "locale": "en-IE" }), "").await.status, 200);
    }
    let r = e.org(&boss, "POST", "projects", json!({ "name": "Web" })).await;
    let web = r.body["id"].as_str().unwrap().to_owned();
    let budget = format!("budgets/{web}");
    let work = async |day: u8, hours: u8| {
        let r = e
            .org(
                &anna,
                "POST",
                "time-entries",
                json!({ "start_at": format!("2026-03-{day:02}T06:00:00Z"), "end_at": format!("2026-03-{day:02}T{:02}:00:00Z", 6 + hours),
                        "project_id": web, "billable": true }),
            )
            .await;
        assert_eq!(r.status, 201, "{}", r.body);
    };
    /// Addresses and subjects of what was sent, in the order of the addresses.
    async fn sent(e: &Env) -> Vec<(String, String)> {
        e.work(true).await;
        let mut list: Vec<_> = e
            .mcon
            .take()
            .iter()
            .map(|m| (m.body["to"][0].as_str().unwrap().into(), m.body["subject"].as_str().unwrap().into()))
            .collect();
        list.sort();
        list
    }
    let both = |percent: u32| {
        ["boss@ppc.at", "lead@ppc.at"].map(|to| (to.to_owned(), format!("{percent}% of the budget of Web used")))
    };

    assert_eq!(e.org(&boss, "PATCH", &budget, json!({ "minutes": 600 })).await.status, 200);
    work(2, 7).await;
    assert!(sent(&e).await.is_empty(), "below the threshold");
    work(3, 1).await;
    e.work(true).await;
    let mails = e.mcon.take();
    assert_eq!(mails.len(), 2, "whoever manages projects, not anna and bert");
    assert!(mails.iter().all(|m| m.text().contains("8.00 h of 10.00 h") && m.text().contains("/#/budgets")));
    assert!(sent(&e).await.is_empty(), "once per threshold");
    work(4, 3).await;
    assert_eq!(sent(&e).await, both(110));

    // --- A larger budget is a new one; passing both thresholds at once is one message
    e.org(&boss, "PATCH", &budget, json!({ "minutes": 780 })).await;
    assert_eq!(sent(&e).await, both(84));
    e.org(&boss, "PATCH", &budget, json!({ "minutes": 60 })).await;
    assert_eq!(sent(&e).await, both(1100));

    // --- Amounts only go to those who may see them
    let rate = json!({ "kind": "hourly", "scope": "organization", "valid_from": "2026-01-01", "cents": 10_000 });
    assert_eq!(e.org(&boss, "POST", "rates", rate).await.status, 201);
    e.org(&boss, "PATCH", &budget, json!({ "minutes": null, "cents": 120_000 })).await;
    e.work(true).await;
    let m = e.mcon.one();
    assert_eq!(m.body["to"], json!(["boss@ppc.at"]));
    assert!(m.text().contains("1100.00 EUR of 1200.00 EUR"), "{}", m.text());

    // --- The organisation decides
    e.org(&boss, "PATCH", "settings", json!({ "budget_mail": false })).await;
    e.org(&boss, "PATCH", &budget, json!({ "minutes": 120 })).await;
    assert!(sent(&e).await.is_empty(), "switched off");
    e.audit_ok().await;
}

#[tokio::test]
async fn the_outbox_is_separated_by_tenant() {
    let e = Env::start(true).await;
    let boss = e.login("boss").await;
    e.org(&boss, "POST", "invitations", json!({ "email": "new@ppc.at", "role": "member" })).await;
    e.post("auth/password-reset", json!({ "email": "anna@ppc.at" })).await;
    let mut app = db::connect(&e.t.cfg, &e.t.cfg.app_role).await.unwrap();
    for (org, expected) in [(None, 0i64), (Some(e.org), 1), (Some(Uuid::now_v7()), 0)] {
        let tx = app.transaction().await.unwrap();
        if let Some(org) = org {
            db::set_tenant(&tx, org).await.unwrap();
        }
        let n: i64 = tx.query_one("SELECT count(*) FROM mail_outbox", &[]).await.unwrap().get(0);
        let resets: i64 = tx.query_one("SELECT count(*) FROM password_reset", &[]).await.unwrap().get(0);
        assert_eq!((n, resets), (expected, 0), "{org:?}");
    }
}

/// Creates a CA and a server certificate for 127.0.0.1 with the `openssl` program, so that no private
/// key has to be in the repository.
fn certificates(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let san = "subjectAltName=IP:127.0.0.1";
    let leaf = "basicConstraints=critical,CA:FALSE";
    for (name, more) in
        [("ca", vec![]), ("server", vec!["-CA", "ca.pem", "-CAkey", "ca.key", "-addext", san, "-addext", leaf])]
    {
        let (key, cert, subject) = (format!("{name}.key"), format!("{name}.pem"), format!("/CN=PPC-Time test {name}"));
        let out = std::process::Command::new("openssl")
            .current_dir(dir)
            .args(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "2"])
            .args(["-subj", &subject, "-keyout", &key, "-out", &cert])
            .args(more)
            .output()
            .expect("the program openssl is missing");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
}

#[tokio::test]
async fn tls_with_a_trusted_certificate_only() {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let tmp = std::env::temp_dir().join(format!("ppct-tls-{}", std::process::id()));
    certificates(&tmp);
    let dir = tmp.to_str().unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from_pem_file(format!("{dir}/server.pem")).unwrap()],
            PrivateKeyDer::from_pem_file(format!("{dir}/server.key")).unwrap(),
        )
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let mcon = Mcon::default();
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let me = mcon.clone();
    tokio::spawn(async move {
        loop {
            let (s, _) = l.accept().await.unwrap();
            if let Ok(s) = acceptor.accept(s).await {
                me.answer(s).await;
            }
        }
    });
    let mailer =
        |host: &str, ca: &str| -> Mailer { runtime(Some(&format!("https://{host}:{port}")), ca).mail.unwrap() };
    let body = || mail::request_body("time@ppc.at", "a@ppc.at", "test", "S", "T");
    let ca = format!("{dir}/ca.pem");
    let ok = mailer("127.0.0.1", &ca).send("ppc-time:test:1", body()).await.unwrap();
    assert_eq!((ok.id.as_str(), mcon.take().len()), ("01H1", 1));

    let refused =
        |r: Result<_, SendError>| assert!(matches!(&r, Err(SendError::Retry(e)) if e.contains("certificate")), "{r:?}");
    // The certificate is only valid for 127.0.0.1.
    refused(mailer("localhost", &ca).send("ppc-time:test:2", body()).await);
    let unknown = format!("{dir}/server.pem");
    refused(mailer("127.0.0.1", &unknown).send("ppc-time:test:3", body()).await);
    assert!(mcon.take().is_empty());
    std::fs::remove_dir_all(tmp).unwrap();
}
