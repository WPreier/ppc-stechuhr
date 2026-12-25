// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Members and invitations.
//!
//! An invitation is a token that is valid once. New people create their account with it,
//! existing ones accept while signed in. It is sent by email through M-Con; without M-Con, or if
//! the inviting person wants it that way, they pass on the token themselves.

use super::*;

/// Validity of an invitation in days.
const INVITE_DAYS: i32 = 7;
/// How long sending is attempted: M-Con recognises repetitions for 24 hours by default.
const MAIL_MINUTES: i32 = 23 * 60;

const MEMBER_SQL: &str = "SELECT u.id, u.name, u.email, m.role, m.status, u.status = 'disabled' FROM membership m
     JOIN app_user u ON u.id = m.user_id WHERE m.organization_id = $1";

fn member_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "user_id": r.get::<_, Uuid>(0),
        "name": r.get::<_, String>(1),
        "email": r.get::<_, String>(2),
        "role": r.get::<_, String>(3),
        "status": r.get::<_, String>(4),
        "account_disabled": r.get::<_, bool>(5),
    })
}

fn parse_role(s: &str) -> Result<Role, ApiError> {
    s.parse().map_err(|_: String| ApiError::unprocessable("invalid_role", "error.invalid_role"))
}

/// Role from the database (valid because of CHECK).
fn stored_role(s: &str) -> Result<Role, ApiError> {
    s.parse().map_err(|e: String| ApiError::internal("log.what.role", &e))
}

pub(super) async fn list(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ViewTeam).await?;
    let rows = tx.query(&format!("{MEMBER_SQL} ORDER BY lower(u.name), u.id LIMIT $2"), &[&m.org, &LIST_LIMIT]).await?;
    let list: Vec<Value> = rows.iter().map(member_json).collect();
    Ok(json_resp(StatusCode::OK, &json!({ "members": list })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberPatch {
    #[serde(default, deserialize_with = "present")]
    role: Option<String>,
    #[serde(default, deserialize_with = "present")]
    status: Option<String>,
}

/// Changes role or status. The own membership is locked; because only owners may change other
/// owners, at least one owner always remains.
pub(super) async fn update(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, user: Uuid) -> ApiResult {
    let req: MemberPatch = ctx.json()?;
    enter_org(tx, s, org, Permission::ManageMembers).await?;
    // Two owners changing each other at the same time: the second one is checked again after the lock.
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&format!("members:{org}")]).await?;
    let m = enter_org(tx, s, org, Permission::ManageMembers).await?;
    if user == s.user_id {
        return Err(ApiError::conflict("own_membership", "error.own_membership"));
    }
    let sql = format!("{MEMBER_SQL} AND m.user_id = $2");
    let row = tx.query_opt(&sql, &[&m.org, &user]).await?.ok_or_else(ApiError::not_found)?;
    let current = stored_role(&row.get::<_, String>(3))?;
    let role = req.role.as_deref().map(parse_role).transpose()?.unwrap_or(current);
    if !m.role.may_assign(current) || !m.role.may_assign(role) {
        return Err(ApiError::forbidden());
    }
    if req.status.as_deref().is_some_and(|st| !matches!(st, "active" | "disabled")) {
        return Err(ApiError::unprocessable("invalid_value", "error.invalid_value"));
    }
    tx.execute(
        "UPDATE membership SET role = $3, status = coalesce($4, status), updated_at = now()
         WHERE organization_id = $1 AND user_id = $2",
        &[&m.org, &user, &role.as_str(), &req.status],
    )
    .await?;
    let after = member_json(&tx.query_one(&sql, &[&m.org, &user]).await?);
    audit_changes(tx, &m, s, "membership", user, &member_json(&row), &after, json!({})).await?;
    Ok(json_resp(StatusCode::OK, &after))
}

// ---------------------------------------------------------------- Invitations

const INVITE_COLUMNS: &str =
    "id, email, role, invited_by, ppc_time_rfc3339(created_at), ppc_time_rfc3339(expires_at), expires_at <= now(),
     (SELECT o.status FROM mail_outbox o WHERE o.kind = 'invitation' AND o.reference_id = invitation.id)";

fn invite_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, Uuid>(0),
        "email": r.get::<_, String>(1),
        "role": r.get::<_, String>(2),
        "invited_by": r.get::<_, Uuid>(3),
        "created_at": r.get::<_, String>(4),
        "expires_at": r.get::<_, String>(5),
        "expired": r.get::<_, bool>(6),
        // null: the link was passed on personally
        "mail": r.get::<_, Option<String>>(7),
    })
}

/// Open invitations (neither accepted nor revoked).
pub(super) async fn invitations(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ManageMembers).await?;
    let rows = tx
        .query(
            &format!(
                "SELECT {INVITE_COLUMNS} FROM invitation
                 WHERE organization_id = $1 AND accepted_at IS NULL AND revoked_at IS NULL
                 ORDER BY created_at, id LIMIT $2"
            ),
            &[&m.org, &LIST_LIMIT],
        )
        .await?;
    let list: Vec<Value> = rows.iter().map(invite_json).collect();
    Ok(json_resp(
        StatusCode::OK,
        &json!({ "invitations": list, "mail_enabled": ctx.state.runtime.load().mail.is_some() }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InviteReq {
    email: String,
    role: String,
    /// `email` or `link`; default: by email if M-Con is configured.
    #[serde(default)]
    delivery: Option<String>,
}

/// Invites a person. An earlier open invitation to the same address lapses.
pub(super) async fn invite(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: InviteReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageMembers).await?;
    let role = parse_role(&req.role)?;
    if !m.role.may_assign(role) {
        return Err(ApiError::forbidden());
    }
    let email = req.email.trim().to_lowercase();
    let rt = ctx.state.runtime.load_full();
    let mailer = match req.delivery.as_deref() {
        None => rt.mail.as_ref(),
        Some("link") => None,
        Some("email") => {
            Some(rt.mail.as_ref().ok_or_else(|| ApiError::unprocessable("mail_disabled", "error.mail_disabled"))?)
        }
        Some(_) => return Err(ApiError::unprocessable("invalid_value", "error.invalid_value")),
    };
    if !valid_address(&email) {
        return Err(ApiError::unprocessable("invalid_email", "error.invalid_email"));
    }
    // Row-level security only shows members of this tenant here; accounts of other
    // tenants are not revealed.
    let member = tx
        .query_opt(
            "SELECT 1 FROM membership m JOIN app_user u ON u.id = m.user_id
             WHERE m.organization_id = $1 AND lower(u.email) = $2",
            &[&m.org, &email],
        )
        .await?;
    if member.is_some() {
        return Err(ApiError::conflict("already_member", "error.already_member"));
    }
    let open = tx
        .query(
            "SELECT id, role FROM invitation
             WHERE organization_id = $1 AND email = $2 AND accepted_at IS NULL AND revoked_at IS NULL FOR UPDATE",
            &[&m.org, &email],
        )
        .await?;
    for r in &open {
        revoke(tx, &m, s, r.get(0), &r.get::<_, String>(1)).await?;
    }
    let token = auth::new_token()?;
    let id = Uuid::now_v7();
    let row = tx
        .query_one(
            &format!(
                "INSERT INTO invitation (organization_id, id, email, role, token_sha256, invited_by, expires_at)
                 VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(days => $7)) RETURNING {INVITE_COLUMNS}"
            ),
            &[&m.org, &id, &email, &role.as_str(), &crypto::sha256_hex(token.as_bytes()), &s.user_id, &INVITE_DAYS],
        )
        .await?;
    let delivery = if mailer.is_some() { "email" } else { "link" };
    let payload = json!({ "role": role.as_str(), "delivery": delivery });
    org_audit(tx, &m, s, "invitation.create", "invitation", id, payload).await?;
    let mut body = invite_json(&row);
    if let Some(mailer) = mailer {
        // The token only goes to the invited address, not to the inviting person.
        let names = tx
            .query_one(
                "SELECT u.name, u.locale, o.name FROM app_user u, organization o WHERE u.id = $1 AND o.id = $2",
                &[&s.user_id, &m.org],
            )
            .await?;
        // The language of the invited person is unknown; the inviting person's is the best guess.
        let lang = Lang::from_tag(names.get(1)).unwrap_or_else(Lang::fallback);
        let link = format!("{}/#/invite/{token}", mailer.public_url);
        let msg = mail::invitation(lang, names.get(0), names.get(2), &link, INVITE_DAYS);
        let key = rt.secrets.data_key().ok_or(mail::MailError::NoKey)?;
        mail::enqueue(tx, key, mailer, Some(m.org), id, &email, &msg, MAIL_MINUTES).await?;
        body["mail"] = json!("queued");
    } else {
        body["token"] = json!(token);
    }
    Ok(json_resp(StatusCode::CREATED, &body))
}

/// Revokes an open invitation; only for those who may also grant the role.
async fn revoke(tx: &Transaction<'_>, m: &Member, s: &Session, id: Uuid, role: &str) -> Result<(), ApiError> {
    if !m.role.may_assign(stored_role(role)?) {
        return Err(ApiError::forbidden());
    }
    tx.execute("UPDATE invitation SET revoked_at = now() WHERE organization_id = $1 AND id = $2", &[&m.org, &id])
        .await?;
    mail::cancel(tx, mail::Kind::Invitation, id).await?;
    org_audit(tx, m, s, "invitation.revoke", "invitation", id, json!({})).await
}

pub(super) async fn invitation_revoke(tx: &Transaction<'_>, s: &Session, org: Uuid, id: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ManageMembers).await?;
    let role: String = tx
        .query_opt(
            "SELECT role FROM invitation
             WHERE organization_id = $1 AND id = $2 AND accepted_at IS NULL AND revoked_at IS NULL FOR UPDATE",
            &[&m.org, &id],
        )
        .await?
        .ok_or_else(ApiError::not_found)?
        .get(0);
    revoke(tx, &m, s, id, &role).await?;
    Ok(no_content())
}

/// Presented, valid invitation; the tenant context is set.
struct Claim {
    org: Uuid,
    id: Uuid,
    email: String,
    role: Role,
}

/// Checks a token and locks the invitation until the end of the transaction. It is only valid
/// as long as the inviting person may still grant the role.
async fn claim(ctx: &Ctx<'_>, tx: &Transaction<'_>, token: &str) -> Result<Claim, ApiError> {
    ctx.rate_limit()?;
    let invalid = || ApiError::unprocessable("invitation_invalid", "error.invitation_invalid");
    if !auth::is_token(token) {
        return Err(invalid());
    }
    let hash = crypto::sha256_hex(token.as_bytes());
    set_ctx(tx, "ppc_time.invite_token", &hash).await?;
    let found = tx.query_opt("SELECT organization_id, id FROM invitation WHERE token_sha256 = $1", &[&hash]).await?;
    set_ctx(tx, "ppc_time.invite_token", "").await?;
    let found = found.ok_or_else(invalid)?;
    let (org, id): (Uuid, Uuid) = (found.get(0), found.get(1));
    db::set_tenant(tx, org).await.map_err(|e| ApiError::internal("log.what.tenant", &e))?;
    let row = tx
        .query_opt(
            "SELECT i.email, i.role, m.role FROM invitation i
             JOIN membership m ON m.organization_id = i.organization_id AND m.user_id = i.invited_by
             JOIN organization o ON o.id = i.organization_id
             WHERE i.organization_id = $1 AND i.id = $2 AND i.accepted_at IS NULL AND i.revoked_at IS NULL
               AND i.expires_at > now() AND m.status = 'active' AND o.status = 'active'
             FOR UPDATE OF i",
            &[&org, &id],
        )
        .await?
        .ok_or_else(invalid)?;
    let role = stored_role(&row.get::<_, String>(1))?;
    if !stored_role(&row.get::<_, String>(2))?.may_assign(role) {
        return Err(invalid());
    }
    Ok(Claim { org, id, email: row.get(0), role })
}

/// Makes `user` a member and uses up the invitation.
async fn join(tx: &Transaction<'_>, c: &Claim, user: Uuid, new_user: bool) -> ApiResult {
    let added = tx
        .execute(
            "INSERT INTO membership (organization_id, user_id, role) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            &[&c.org, &user, &c.role.as_str()],
        )
        .await?;
    if added == 0 {
        return Err(ApiError::conflict("already_member", "error.already_member"));
    }
    tx.execute(
        "UPDATE invitation SET accepted_at = now(), accepted_user_id = $3 WHERE organization_id = $1 AND id = $2",
        &[&c.org, &c.id, &user],
    )
    .await?;
    audit::append(
        tx,
        &Event {
            organization_id: Some(c.org),
            actor_user_id: Some(user),
            action: "membership.create",
            entity: "user",
            entity_id: Some(user),
            payload: json!({ "role": c.role.as_str(), "new_user": new_user, "invitation_id": c.id }),
        },
    )
    .await?;
    Ok(json_resp(
        StatusCode::CREATED,
        &json!({ "user_id": user, "organization_id": c.org, "role": c.role.as_str(), "email": c.email }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptNewReq {
    token: String,
    name: String,
    password: String,
}

/// Acceptance without an account: creates person and password. They have to sign in themselves afterwards.
pub(super) async fn accept_new(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> ApiResult {
    let req: AcceptNewReq = ctx.json()?;
    let c = claim(ctx, tx, &req.token).await?;
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(ApiError::unprocessable("invalid_value", "error.invalid_name").arg("max", 200));
    }
    password::check_policy(&req.password, &c.email).map_err(ApiError::weak_password)?;
    set_ctx(tx, "ppc_time.login_email", &c.email).await?;
    let exists = tx.query_opt("SELECT 1 FROM app_user WHERE lower(email) = $1", &[&c.email]).await?.is_some();
    set_ctx(tx, "ppc_time.login_email", "").await?;
    if exists {
        return Err(ApiError::conflict("account_exists", "error.account_exists"));
    }
    let phc = hash_password(ctx.state, &req.password).await?;
    let user = Uuid::now_v7();
    tx.execute(
        "INSERT INTO app_user (id, email, name, time_zone)
         VALUES ($1, $2, $3, (SELECT time_zone FROM organization WHERE id = $4))",
        &[&user, &c.email, &name, &c.org],
    )
    .await?;
    set_ctx(tx, "ppc_time.user_id", &user.to_string()).await?;
    tx.execute("INSERT INTO user_credential (user_id, password_hash) VALUES ($1, $2)", &[&user, &phc]).await?;
    join(tx, &c, user, true).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptReq {
    token: String,
}

/// Acceptance with an existing account: only signed in and only with the invited address.
pub(super) async fn accept(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session) -> ApiResult {
    let req: AcceptReq = ctx.json()?;
    let c = claim(ctx, tx, &req.token).await?;
    let email: String = tx.query_one("SELECT lower(email) FROM app_user WHERE id = $1", &[&s.user_id]).await?.get(0);
    if email != c.email {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "invitation_email", "error.invitation_email"));
    }
    join(tx, &c, s.user_id, false).await
}
