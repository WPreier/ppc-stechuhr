// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Forgotten password: a link by email, valid once and for a short time (F-TM-13).
//! The second factor stays in place and is asked for at the next sign-in as usual.

use super::*;

/// Validity of the link in minutes.
const RESET_MINUTES: i32 = 60;
/// Requests per account and hour; further ones are ignored so that nobody's mailbox is flooded.
const MAX_PER_HOUR: i64 = 3;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestReq {
    email: String,
}

/// The answer is always the same and does not reveal whether the account exists.
/// `handle` also makes it take equally long.
pub(super) async fn request(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> ApiResult {
    ctx.rate_limit()?;
    let req: RequestReq = ctx.json()?;
    let rt = ctx.state.runtime.load_full();
    let mailer = rt.mail.as_ref().ok_or_else(ApiError::not_found)?;
    let done = || Ok(json_resp(StatusCode::ACCEPTED, &json!({ "status": "accepted" })));
    let email = req.email.trim().to_lowercase();
    if !valid_address(&email) {
        return done();
    }
    let ip = ctx.ip.to_string();
    set_ctx(tx, "ppc_time.login_email", &email).await?;
    let user = tx
        .query_opt("SELECT id, email, name, locale, status = 'active' FROM app_user WHERE lower(email) = $1", &[&email])
        .await?;
    set_ctx(tx, "ppc_time.login_email", "").await?;
    let ignored = |user: Option<Uuid>, reason: &'static str| async move {
        system_audit(tx, user, "auth.password_reset_ignored", json!({ "reason": reason, "ip": ip })).await?;
        done()
    };
    let Some(user) = user else { return ignored(None, "unknown_account").await };
    let id: Uuid = user.get(0);
    if !user.get::<_, bool>(4) {
        return ignored(Some(id), "disabled").await;
    }
    set_ctx(tx, "ppc_time.user_id", &id.to_string()).await?;
    // One request after the other, otherwise parallel ones would get past the limit.
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&format!("reset:{id}")]).await?;
    tx.execute("DELETE FROM password_reset WHERE user_id = $1 AND created_at < now() - interval '1 day'", &[&id])
        .await?;
    let recent: i64 = tx
        .query_one(
            "SELECT count(*) FROM password_reset WHERE user_id = $1 AND created_at > now() - interval '1 hour'",
            &[&id],
        )
        .await?
        .get(0);
    if recent >= MAX_PER_HOUR {
        return ignored(Some(id), "too_many").await;
    }
    let token = auth::new_token()?;
    let reset = Uuid::now_v7();
    tx.execute(
        "INSERT INTO password_reset (id, user_id, token_sha256, expires_at)
         VALUES ($1, $2, $3, now() + make_interval(mins => $4))",
        &[&reset, &id, &crypto::sha256_hex(token.as_bytes()), &RESET_MINUTES],
    )
    .await?;
    let link = format!("{}/#/reset/{token}", mailer.public_url);
    let lang = Lang::from_tag(user.get(3)).unwrap_or_else(Lang::fallback);
    let msg = mail::password_reset(lang, user.get(2), &link, RESET_MINUTES);
    let key = rt.secrets.data_key().ok_or(mail::MailError::NoKey)?;
    mail::enqueue(tx, key, mailer, None, reset, user.get(1), &msg, RESET_MINUTES).await?;
    system_audit(tx, Some(id), "auth.password_reset_requested", json!({ "ip": ctx.ip.to_string() })).await?;
    done()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfirmReq {
    token: String,
    password: String,
}

/// Sets the new password, removes a lock and ends all sessions. A password that is refused
/// does not use up the link.
pub(super) async fn confirm(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> ApiResult {
    ctx.rate_limit()?;
    let req: ConfirmReq = ctx.json()?;
    let invalid = || ApiError::unprocessable("reset_invalid", "error.reset_invalid");
    if !auth::is_token(&req.token) {
        return Err(invalid());
    }
    let hash = crypto::sha256_hex(req.token.as_bytes());
    set_ctx(tx, "ppc_time.reset_token", &hash).await?;
    let user = tx.query_opt("SELECT user_id FROM password_reset WHERE token_sha256 = $1", &[&hash]).await?;
    set_ctx(tx, "ppc_time.reset_token", "").await?;
    let user: Uuid = user.ok_or_else(invalid)?.get(0);
    set_ctx(tx, "ppc_time.user_id", &user.to_string()).await?;
    let email: String = tx
        .query_opt(
            "SELECT u.email FROM password_reset r JOIN app_user u ON u.id = r.user_id
             WHERE r.token_sha256 = $1 AND r.used_at IS NULL AND r.expires_at > now() AND u.status = 'active'
             FOR UPDATE OF r",
            &[&hash],
        )
        .await?
        .ok_or_else(invalid)?
        .get(0);
    password::check_policy(&req.password, &email).map_err(ApiError::weak_password)?;
    let phc = hash_password(ctx.state, &req.password).await?;
    tx.execute(
        "INSERT INTO user_credential (user_id, password_hash) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET password_hash = EXCLUDED.password_hash, password_changed_at = now(),
             failed_logins = 0, locked_until = NULL, updated_at = now()",
        &[&user, &phc],
    )
    .await?;
    // Other links that are still on their way become invalid too.
    tx.execute("UPDATE password_reset SET used_at = now() WHERE user_id = $1 AND used_at IS NULL", &[&user]).await?;
    let revoked = tx
        .execute("UPDATE user_session SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL", &[&user])
        .await?;
    system_audit(
        tx,
        Some(user),
        "auth.password_reset",
        json!({ "via": "email", "revoked_sessions": revoked, "ip": ctx.ip.to_string() }),
    )
    .await?;
    Ok(json_resp(StatusCode::OK, &json!({ "revoked_sessions": revoked })))
}

#[derive(Deserialize)]
struct Report {
    id: String,
    event: String,
}

/// Delivery report from M-Con (webhook v2).
pub(super) async fn hook(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> ApiResult {
    let rt = ctx.state.runtime.load_full();
    let mailer = rt.mail.as_ref().filter(|m| m.accepts_webhooks()).ok_or_else(ApiError::not_found)?;
    if !mailer.verify_webhook(&ctx.headers, &ctx.body, unix_now()) {
        return Err(ApiError::unauthorized("invalid_signature", "error.unauthenticated"));
    }
    let report: Report = ctx.json()?;
    if mail::delivery_report(tx, &report.id, &report.event).await? {
        Ok(no_content())
    } else {
        // M-Con tries again: the report can be faster than the answer to our own request.
        Err(ApiError::not_found())
    }
}
