// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Emails: texts, outbox and the task that hands the outbox over to M-Con.
//!
//! Messages are written into `mail_outbox` in the same transaction as the event that causes them.
//! The task sends them afterwards; if M-Con is not reachable, it tries again until they expire.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use serde_json::json;
use tokio::sync::watch;
use tokio_postgres::{GenericClient, Transaction};
use uuid::Uuid;

use crate::api::budgets::{self, Notice};
use crate::crypto::{CryptoError, DataKey};
use crate::db::{self, DbError};
use crate::http::AppState;
use crate::i18n::{Lang, message, op};
use crate::mcon::{Mailer, SendError};
use crate::report;

/// How often the task looks for due messages.
const POLL: Duration = Duration::from_secs(5);
/// How often it looks for forgotten timers and budgets running out and cleans up, in rounds of `POLL`.
const SCAN_ROUNDS: u32 = 12;
/// A claimed message is taken up again after this time if the service stopped in between.
/// Longer than one attempt can take.
const CLAIM_SECS: i32 = 60;
/// A reminder that could not be sent for this long is out of date.
const REMINDER_MINUTES: i32 = 120;
/// The same for news about a budget.
const BUDGET_MINUTES: i32 = 24 * 60;
/// How long the delivery status is kept.
const KEEP_DAYS: i32 = 90;

/// Rough check; only delivery shows whether the address exists.
#[must_use]
pub fn valid_address(e: &str) -> bool {
    e.len() <= 254
        && !e.chars().any(|c| c.is_whitespace() || c.is_control() || "<>()[],;:\\\"".contains(c))
        && e.split_once('@').is_some_and(|(l, d)| !l.is_empty() && !d.is_empty() && !d.contains('@'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Invitation,
    PasswordReset,
    TimerReminder,
    Budget,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Invitation => "invitation",
            Self::PasswordReset => "password_reset",
            Self::TimerReminder => "timer_reminder",
            Self::Budget => "budget",
        }
    }
}

/// A finished text; deliberately without HTML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    kind: Kind,
    subject: String,
    text: String,
}

/// Names come from users: line breaks in them must not change the structure of the message.
fn plain(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

fn compose(kind: Kind, lang: Lang, subject: String, paragraphs: &[String]) -> Message {
    let footer = message::<&str>(lang, "mail.footer", &[]);
    Message { kind, subject, text: format!("{}\n\n-- \n{footer}\n", paragraphs.join("\n\n")) }
}

#[must_use]
pub fn invitation(lang: Lang, inviter: &str, organization: &str, link: &str, days: i32) -> Message {
    let args = [("name", plain(inviter)), ("organization", plain(organization)), ("days", days.to_string())];
    compose(
        Kind::Invitation,
        lang,
        message(lang, "mail.invitation.subject", &args),
        &[message(lang, "mail.invitation.text", &args), link.to_owned(), message(lang, "mail.invitation.note", &args)],
    )
}

#[must_use]
pub fn password_reset(lang: Lang, name: &str, link: &str, minutes: i32) -> Message {
    let args = [("name", plain(name)), ("minutes", minutes.to_string())];
    compose(
        Kind::PasswordReset,
        lang,
        message(lang, "mail.reset.subject", &args),
        &[
            message(lang, "mail.greeting", &args),
            message(lang, "mail.reset.text", &args),
            link.to_owned(),
            message(lang, "mail.reset.note", &args),
        ],
    )
}

#[must_use]
pub fn timer_reminder(lang: Lang, name: &str, organization: &str, date: &str, time: &str, link: &str) -> Message {
    let args = [
        ("name", plain(name)),
        ("organization", plain(organization)),
        ("date", report::date(date, lang)),
        ("time", time.to_owned()),
    ];
    compose(
        Kind::TimerReminder,
        lang,
        message(lang, "mail.timer.subject", &args),
        &[message(lang, "mail.greeting", &args), message(lang, "mail.timer.text", &args), link.to_owned()],
    )
}

#[must_use]
pub(crate) fn budget(lang: Lang, name: &str, organization: &str, notice: &Notice, link: &str) -> Message {
    let text = |value: i64| match notice.currency {
        Some(_) => report::money(value, lang),
        None => report::hours(value, 2, lang),
    };
    let unit = notice.currency.as_deref().unwrap_or("h");
    let args = [
        ("name", plain(name)),
        ("organization", plain(organization)),
        ("project", plain(&notice.project)),
        ("percent", notice.usage.percent().to_string()),
        ("used", format!("{} {unit}", text(notice.usage.used))),
        ("budget", format!("{} {unit}", text(notice.usage.budget))),
    ];
    compose(
        Kind::Budget,
        lang,
        message(lang, "mail.budget.subject", &args),
        &[message(lang, "mail.greeting", &args), message(lang, "mail.budget.text", &args), link.to_owned()],
    )
}

/// Body for `POST /v1/messages`.
#[must_use]
pub fn request_body(from: &str, to: &str, kind: &str, subject: &str, text: &str) -> Bytes {
    let body = json!({
        "from": from,
        "to": [to],
        "subject": subject,
        "text": text,
        "headers": { "Auto-Submitted": "auto-generated" },
        "tags": [kind],
        "spam": { "hint": "Transactional message of the time tracking application PPC-Time, not a contact form" },
    });
    Bytes::from(body.to_string())
}

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error(transparent)]
    Db(#[from] tokio_postgres::Error),
    #[error(transparent)]
    Schema(#[from] DbError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error("{0}")]
    Pool(#[from] deadpool_postgres::PoolError),
    #[error("{}", op("err.data_key_missing", &[]))]
    NoKey,
}

/// Writes a message into the outbox. `reference` names the occasion; there is at most one message
/// per occasion, so a second call does nothing and returns `false`.
#[allow(clippy::too_many_arguments)]
pub async fn enqueue<C: GenericClient>(
    tx: &C,
    key: &DataKey,
    mailer: &Mailer,
    org: Option<Uuid>,
    reference: Uuid,
    to: &str,
    msg: &Message,
    expires_minutes: i32,
) -> Result<bool, MailError> {
    let id = Uuid::now_v7();
    let kind = msg.kind.as_str();
    let body = request_body(&mailer.from, to, kind, &msg.subject, &msg.text);
    let sealed = key.seal(&body, id.as_bytes())?;
    let n = tx
        .execute(
            "INSERT INTO mail_outbox (id, organization_id, kind, reference_id, body_enc, expires_at)
             SELECT $1, $2, $3, $4, $5, now() + make_interval(mins => $6)",
            &[&id, &org, &kind, &reference, &sealed, &expires_minutes],
        )
        .await?;
    Ok(n == 1)
}

/// Takes back a message that has not been sent yet.
pub async fn cancel<C: GenericClient>(tx: &C, kind: Kind, reference: Uuid) -> Result<(), tokio_postgres::Error> {
    tx.execute(
        "UPDATE mail_outbox SET status = 'failed', body_enc = NULL, last_error = 'cancelled', updated_at = now()
         WHERE kind = $1 AND reference_id = $2 AND status = 'queued'",
        &[&kind.as_str(), &reference],
    )
    .await?;
    Ok(())
}

/// The following statements concern messages of all tenants.
async fn as_worker(tx: &Transaction<'_>) -> Result<(), tokio_postgres::Error> {
    tx.execute("SELECT set_config('ppc_time.mail_worker', 'on', true)", &[]).await?;
    Ok(())
}

/// Takes over a delivery report. `false` if the message is unknown (not stored yet or already deleted).
pub async fn delivery_report(tx: &Transaction<'_>, mcon_id: &str, event: &str) -> Result<bool, tokio_postgres::Error> {
    let status = match event {
        "sent" => "sent",
        "blocked" => "blocked",
        "dead" | "cancelled" => "failed",
        // "accepted" and events of later versions of M-Con: nothing to do.
        _ => return Ok(true),
    };
    as_worker(tx).await?;
    let known = tx.query_opt("SELECT 1 FROM mail_outbox WHERE mcon_id = $1 LIMIT 1", &[&mcon_id]).await?.is_some();
    // Reports can arrive twice or in the wrong order; "sent" is final.
    tx.execute(
        "UPDATE mail_outbox SET status = $2, last_error = CASE WHEN $2 = 'sent' THEN NULL ELSE 'M-Con: ' || $3::text END,
                updated_at = now()
         WHERE mcon_id = $1 AND status NOT IN ('sent', 'queued')",
        &[&mcon_id, &status, &event],
    )
    .await?;
    Ok(known)
}

/// Runs until `stop` changes. Without M-Con in the configuration it does nothing.
pub async fn run(state: Arc<AppState>, mut stop: watch::Receiver<bool>) {
    let mut round = 0u32;
    loop {
        if let Err(e) = work(&state, round.is_multiple_of(SCAN_ROUNDS)).await {
            tracing::warn!(error = %e, "{}", op("log.mail_worker", &[]));
        }
        round = round.wrapping_add(1);
        tokio::select! {
            () = tokio::time::sleep(POLL) => {}
            _ = stop.changed() => return,
        }
    }
}

/// One round: optionally look for forgotten timers and budgets running out, then send everything that is due.
pub async fn work(state: &AppState, scan: bool) -> Result<(), MailError> {
    let runtime = state.runtime.load_full();
    let (Some(mailer), Some(pool)) = (&runtime.mail, &state.pool) else { return Ok(()) };
    let key = runtime.secrets.data_key().ok_or(MailError::NoKey)?;
    let mut conn = pool.get().await?;
    let client: &mut tokio_postgres::Client = &mut conn;
    if scan {
        clean_up(client).await?;
        remind(client, key, mailer).await?;
        budgets_running_out(client, key, mailer).await?;
    }
    while let Some(due) = claim(client).await? {
        let result = match key.open(&due.sealed, due.id.as_bytes()) {
            Ok(body) => mailer.send(&format!("ppc-time:{}:{}", due.kind, due.id), Bytes::from(body)).await,
            // `data_key` was replaced: nobody can read this message any more.
            Err(e) => Err(SendError::Refused(e.to_string())),
        };
        let outcome = match &result {
            Ok(_) => "accepted",
            Err(SendError::Retry(_)) => "retry",
            Err(SendError::Refused(_)) => "failed",
        };
        state.metrics.record_mail(outcome);
        match &result {
            Ok(a) => {
                tracing::info!(mail = %due.id, kind = due.kind, mcon_id = a.id, "{}", op("log.mail_accepted", &[]))
            }
            Err(e) => {
                tracing::warn!(mail = %due.id, kind = due.kind, attempt = due.attempts, outcome, error = %e, "{}", op("log.mail_failed", &[]));
            }
        }
        finish(client, &due, &result).await?;
        if matches!(result, Err(SendError::Retry(_))) {
            // M-Con is not available: the others would fail too. They are due in the next round.
            break;
        }
    }
    Ok(())
}

struct Due {
    id: Uuid,
    kind: String,
    sealed: Vec<u8>,
    attempts: i32,
}

/// Takes the next due message and sets it aside, so that it is sent again after a crash.
/// M-Con recognises the repetition by the idempotency key.
async fn claim(client: &mut tokio_postgres::Client) -> Result<Option<Due>, MailError> {
    let tx = client.transaction().await?;
    as_worker(&tx).await?;
    let row = tx
        .query_opt(
            "UPDATE mail_outbox SET attempts = attempts + 1, next_attempt_at = now() + make_interval(secs => $1::int),
                    updated_at = now()
             WHERE id = (SELECT id FROM mail_outbox
                         WHERE status = 'queued' AND next_attempt_at <= now() AND expires_at > now()
                         ORDER BY next_attempt_at, id LIMIT 1 FOR UPDATE SKIP LOCKED)
             RETURNING id, kind, body_enc, attempts",
            &[&CLAIM_SECS],
        )
        .await?;
    tx.commit().await?;
    Ok(row.map(|r| Due { id: r.get(0), kind: r.get(1), sealed: r.get(2), attempts: r.get(3) }))
}

/// Seconds until the next attempt: 10 s, doubling up to 15 minutes.
fn backoff(attempts: i32) -> i32 {
    let doublings = u32::try_from(attempts - 1).unwrap_or(0).min(10);
    (10 << doublings).min(900)
}

async fn finish(
    client: &mut tokio_postgres::Client,
    due: &Due,
    result: &Result<crate::mcon::Accepted, SendError>,
) -> Result<(), MailError> {
    let tx = client.transaction().await?;
    as_worker(&tx).await?;
    match result {
        Ok(a) => {
            let status = if a.state == "blocked" { "blocked" } else { "accepted" };
            // Also if it was cancelled in the meantime: it has been sent.
            tx.execute(
                "UPDATE mail_outbox SET status = $2, mcon_id = $3, body_enc = NULL, last_error = NULL, updated_at = now()
                 WHERE id = $1",
                &[&due.id, &status, &a.id],
            )
            .await?;
        }
        Err(SendError::Refused(e)) => {
            tx.execute(
                "UPDATE mail_outbox SET status = 'failed', body_enc = NULL, last_error = left($2, 300), updated_at = now()
                 WHERE id = $1 AND status = 'queued'",
                &[&due.id, e],
            )
            .await?;
        }
        Err(SendError::Retry(e)) => {
            tx.execute(
                "UPDATE mail_outbox SET next_attempt_at = now() + make_interval(secs => $2::int),
                        last_error = left($3, 300), updated_at = now()
                 WHERE id = $1 AND status = 'queued'",
                &[&due.id, &backoff(due.attempts), e],
            )
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Gives up expired messages and deletes old ones.
async fn clean_up(client: &mut tokio_postgres::Client) -> Result<(), MailError> {
    let tx = client.transaction().await?;
    as_worker(&tx).await?;
    tx.execute(
        "UPDATE mail_outbox SET status = 'failed', body_enc = NULL, updated_at = now(),
                last_error = coalesce(last_error, 'expired')
         WHERE status = 'queued' AND expires_at <= now()",
        &[],
    )
    .await?;
    tx.execute("DELETE FROM mail_outbox WHERE updated_at < now() - make_interval(days => $1)", &[&KEEP_DAYS]).await?;
    tx.commit().await?;
    Ok(())
}

/// Reminds everyone whose timer has been running longer than their organisation allows, once per timer.
async fn remind(client: &mut tokio_postgres::Client, key: &DataKey, mailer: &Mailer) -> Result<(), MailError> {
    let tx = client.transaction().await?;
    as_worker(&tx).await?;
    let orgs = tx
        .query("SELECT id FROM organization WHERE status = 'active' AND timer_reminder_hours IS NOT NULL", &[])
        .await?;
    tx.commit().await?;
    for org in orgs {
        let org: Uuid = org.get(0);
        // One transaction per tenant: from here on row-level security only shows this one.
        let tx = client.transaction().await?;
        db::set_tenant(&tx, org).await?;
        let rows = tx
            .query(
                "SELECT e.id, u.email, u.name, u.locale, o.name,
                        to_char(e.start_at AT TIME ZONE u.time_zone, 'YYYY-MM-DD'),
                        to_char(e.start_at AT TIME ZONE u.time_zone, 'HH24:MI')
                 FROM time_entry e
                 JOIN organization o ON o.id = e.organization_id
                 JOIN membership m ON m.organization_id = e.organization_id AND m.user_id = e.user_id
                 JOIN app_user u ON u.id = e.user_id
                 WHERE e.organization_id = $1 AND e.end_at IS NULL AND e.voided_at IS NULL
                   AND e.start_at <= now() - make_interval(hours => o.timer_reminder_hours)
                   AND m.status = 'active' AND u.status = 'active'
                   AND NOT EXISTS (SELECT 1 FROM mail_outbox x
                                   WHERE x.kind = 'timer_reminder' AND x.reference_id = e.id)",
                &[&org],
            )
            .await?;
        for r in rows {
            let lang = Lang::from_tag(r.get(3)).unwrap_or_else(Lang::fallback);
            let link = format!("{}/", mailer.public_url);
            let msg = timer_reminder(lang, r.get(2), r.get(4), r.get(5), r.get(6), &link);
            enqueue(&tx, key, mailer, Some(org), r.get(0), r.get(1), &msg, REMINDER_MINUTES).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

/// Tells everyone who manages projects about budgets that have reached a threshold.
async fn budgets_running_out(
    client: &mut tokio_postgres::Client,
    key: &DataKey,
    mailer: &Mailer,
) -> Result<(), MailError> {
    let tx = client.transaction().await?;
    as_worker(&tx).await?;
    let orgs = tx.query("SELECT id, name FROM organization WHERE status = 'active' AND budget_mail", &[]).await?;
    tx.commit().await?;
    for row in orgs {
        let (org, organization): (Uuid, String) = (row.get(0), row.get(1));
        let tx = client.transaction().await?;
        db::set_tenant(&tx, org).await?;
        let notices = budgets::due(&tx, org).await?;
        let recipients = if notices.is_empty() { Vec::new() } else { budgets::recipients(&tx, org).await? };
        let link = format!("{}/#/budgets", mailer.public_url);
        for notice in &notices {
            for r in recipients.iter().filter(|r| notice.concerns(r)) {
                let lang = Lang::from_tag(&r.locale).unwrap_or_else(Lang::fallback);
                let msg = budget(lang, &r.name, &organization, notice, &link);
                enqueue(&tx, key, mailer, Some(org), Uuid::now_v7(), &r.email, &msg, BUDGET_MINUTES).await?;
            }
        }
        tx.commit().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for ok in ["a@b", "anna.b+c@ppc.at"] {
            assert!(valid_address(ok), "{ok}");
        }
        for bad in ["", "@", "a@", "@b", "a", "a@b@c", "a b@c", "a@b\n", "A <a@b>", "a@b,c"] {
            assert!(!valid_address(bad), "{bad:?}");
        }
    }

    #[test]
    fn texts_are_filled_and_harmless() {
        for lang in ["de", "en", "ca", "hu"].map(|l| Lang::from_tag(l).unwrap()) {
            let m = invitation(lang, "Eva\r\nBcc: x@y", "PPC\n", "https://t/#/invite/1", 7);
            assert!(!m.subject.contains(['\r', '\n', '{']), "{m:?}");
            assert!(m.text.contains("Eva  Bcc: x@y") && m.text.contains("\n\nhttps://t/#/invite/1\n\n"), "{m:?}");
            let r = password_reset(lang, "Eva", "https://t/#/reset/1", 60);
            assert!(r.text.contains("60") && !r.text.contains('{'), "{r:?}");
            let t = timer_reminder(lang, "Eva", "PPC", "2026-12-25", "08:00", "https://t/");
            let notice = Notice {
                project: "Web\nBcc: x".into(),
                usage: budgets::Usage { budget: 100_000, used: 82_550 },
                currency: Some("EUR".into()),
            };
            let b = budget(lang, "Eva", "PPC", &notice, "https://t/#/budgets");
            assert!(!b.subject.contains(['\n', '{']) && b.subject.contains("82"), "{b:?}");
            assert!(b.text.contains("50 EUR") && !b.text.contains('{'), "{b:?}");
            assert!(t.text.contains("08:00") && !t.text.contains('{'), "{t:?}");
        }
    }

    #[test]
    fn waiting_time_grows_up_to_a_limit() {
        assert_eq!([1, 2, 3, 7, 8, 100].map(backoff), [10, 20, 40, 640, 900, 900]);
        assert_eq!(backoff(0), 10);
    }
}
