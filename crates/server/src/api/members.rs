// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Mitglieder und Einladungen.
//!
//! Eine Einladung ist ein einmal gültiges Token. Neue Personen legen damit ihr Konto an,
//! bestehende nehmen angemeldet an. Der Versand per E-Mail (M-Con) folgt; bis dahin gibt
//! die einladende Person das Token selbst weiter.

use super::*;

/// Gültigkeit einer Einladung in Tagen.
const INVITE_DAYS: i32 = 7;

const MEMBER_SQL: &str = "SELECT u.id, u.name, u.email, m.role, m.status FROM membership m
     JOIN app_user u ON u.id = m.user_id WHERE m.organization_id = $1";

fn member_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "user_id": r.get::<_, Uuid>(0),
        "name": r.get::<_, String>(1),
        "email": r.get::<_, String>(2),
        "role": r.get::<_, String>(3),
        "status": r.get::<_, String>(4),
    })
}

fn parse_role(s: &str) -> Result<Role, ApiError> {
    s.parse().map_err(|_: String| ApiError::unprocessable("invalid_role", "error.invalid_role"))
}

/// Rolle aus der Datenbank (durch CHECK gültig).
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

/// Ändert Rolle oder Status. Die eigene Mitgliedschaft ist gesperrt; weil nur Inhaber andere
/// Inhaber ändern dürfen, bleibt damit immer mindestens ein Inhaber übrig.
pub(super) async fn update(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, user: Uuid) -> ApiResult {
    let req: MemberPatch = ctx.json()?;
    enter_org(tx, s, org, Permission::ManageMembers).await?;
    // Zwei Inhaber, die einander gleichzeitig ändern: der zweite wird nach der Sperre neu geprüft.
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

// ---------------------------------------------------------------- Einladungen

const INVITE_COLUMNS: &str =
    "id, email, role, invited_by, stechuhr_rfc3339(created_at), stechuhr_rfc3339(expires_at), expires_at <= now()";

fn invite_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, Uuid>(0),
        "email": r.get::<_, String>(1),
        "role": r.get::<_, String>(2),
        "invited_by": r.get::<_, Uuid>(3),
        "created_at": r.get::<_, String>(4),
        "expires_at": r.get::<_, String>(5),
        "expired": r.get::<_, bool>(6),
    })
}

/// Offene Einladungen (nicht angenommen, nicht widerrufen).
pub(super) async fn invitations(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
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
    Ok(json_resp(StatusCode::OK, &json!({ "invitations": list })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InviteReq {
    email: String,
    role: String,
}

/// Grobe Prüfung; ob die Adresse existiert, zeigt erst die Zustellung.
fn valid_email(e: &str) -> bool {
    e.len() <= 254
        && !e.chars().any(|c| c.is_whitespace() || c.is_control())
        && e.split_once('@').is_some_and(|(l, d)| !l.is_empty() && !d.is_empty() && !d.contains('@'))
}

/// Lädt eine Person ein. Eine frühere offene Einladung an dieselbe Adresse verfällt.
pub(super) async fn invite(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: InviteReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageMembers).await?;
    let role = parse_role(&req.role)?;
    if !m.role.may_assign(role) {
        return Err(ApiError::forbidden());
    }
    let email = req.email.trim().to_lowercase();
    if !valid_email(&email) {
        return Err(ApiError::unprocessable("invalid_email", "error.invalid_email"));
    }
    // Row-Level-Security zeigt hier nur Mitglieder dieses Mandanten; Konten anderer
    // Mandanten werden nicht verraten.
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
    org_audit(tx, &m, s, "invitation.create", "invitation", id, json!({ "role": role.as_str() })).await?;
    let mut body = invite_json(&row);
    body["token"] = json!(token);
    Ok(json_resp(StatusCode::CREATED, &body))
}

/// Widerruft eine offene Einladung; nur, wer die Rolle auch vergeben dürfte.
async fn revoke(tx: &Transaction<'_>, m: &Member, s: &Session, id: Uuid, role: &str) -> Result<(), ApiError> {
    if !m.role.may_assign(stored_role(role)?) {
        return Err(ApiError::forbidden());
    }
    tx.execute("UPDATE invitation SET revoked_at = now() WHERE organization_id = $1 AND id = $2", &[&m.org, &id])
        .await?;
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

/// Vorgelegte, gültige Einladung; der Mandanten-Kontext ist gesetzt.
struct Claim {
    org: Uuid,
    id: Uuid,
    email: String,
    role: Role,
}

/// Prüft ein Token und sperrt die Einladung bis zum Ende der Transaktion. Sie gilt nur, solange
/// die einladende Person die Rolle noch vergeben dürfte.
async fn claim(ctx: &Ctx<'_>, tx: &Transaction<'_>, token: &str) -> Result<Claim, ApiError> {
    ctx.rate_limit()?;
    let invalid = || ApiError::unprocessable("invitation_invalid", "error.invitation_invalid");
    if !auth::is_token(token) {
        return Err(invalid());
    }
    let hash = crypto::sha256_hex(token.as_bytes());
    set_ctx(tx, "stechuhr.invite_token", &hash).await?;
    let found = tx.query_opt("SELECT organization_id, id FROM invitation WHERE token_sha256 = $1", &[&hash]).await?;
    set_ctx(tx, "stechuhr.invite_token", "").await?;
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

/// Macht `user` zum Mitglied und verbraucht die Einladung.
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

/// Annahme ohne Konto: legt Person und Passwort an. Anmelden muss sie sich danach selbst.
pub(super) async fn accept_new(ctx: &Ctx<'_>, tx: &Transaction<'_>) -> ApiResult {
    let req: AcceptNewReq = ctx.json()?;
    let c = claim(ctx, tx, &req.token).await?;
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(ApiError::unprocessable("invalid_value", "error.invalid_name").arg("max", 200));
    }
    password::check_policy(&req.password, &c.email).map_err(ApiError::weak_password)?;
    set_ctx(tx, "stechuhr.login_email", &c.email).await?;
    let exists = tx.query_opt("SELECT 1 FROM app_user WHERE lower(email) = $1", &[&c.email]).await?.is_some();
    set_ctx(tx, "stechuhr.login_email", "").await?;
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
    set_ctx(tx, "stechuhr.user_id", &user.to_string()).await?;
    tx.execute("INSERT INTO user_credential (user_id, password_hash) VALUES ($1, $2)", &[&user, &phc]).await?;
    join(tx, &c, user, true).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptReq {
    token: String,
}

/// Annahme mit bestehendem Konto: nur angemeldet und nur mit der eingeladenen Adresse.
pub(super) async fn accept(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session) -> ApiResult {
    let req: AcceptReq = ctx.json()?;
    let c = claim(ctx, tx, &req.token).await?;
    let email: String = tx.query_one("SELECT lower(email) FROM app_user WHERE id = $1", &[&s.user_id]).await?.get(0);
    if email != c.email {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "invitation_email", "error.invitation_email"));
    }
    join(tx, &c, s.user_id, false).await
}

#[cfg(test)]
mod tests {
    use super::valid_email;

    #[test]
    fn emails() {
        for ok in ["a@b", "anna.b+c@ppc.at"] {
            assert!(valid_email(ok), "{ok}");
        }
        for bad in ["", "@", "a@", "@b", "a", "a@b@c", "a b@c", "a@b\n"] {
            assert!(!valid_email(bad), "{bad:?}");
        }
    }
}
