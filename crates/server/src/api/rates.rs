// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Hourly rates and cost rates (F-PR-03).
//!
//! Cost rates come close to wages, so only `ManageRates` sees them; hourly rates and the amounts
//! that follow from them need `ViewAmounts`. Everyone else does not even learn that rates exist.

use super::*;

/// Which amounts someone asks for in a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Money {
    None,
    Amounts,
    /// Also what the hours cost and what is left over.
    Costs,
}

impl Money {
    /// From the query, by default none, so that files never contain amounts by accident.
    pub(super) fn read(ctx: &Ctx<'_>, m: &Member) -> Result<Self, ApiError> {
        let (money, needed) = match ctx.query("money").as_deref() {
            None | Some("none") => return Ok(Self::None),
            Some("amounts") => (Self::Amounts, Permission::ViewAmounts),
            Some("costs") => (Self::Costs, Permission::ManageRates),
            Some(_) => return Err(ApiError::bad_request("invalid_input", "error.invalid_input")),
        };
        if m.role.allows(needed) { Ok(money) } else { Err(ApiError::forbidden()) }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Amounts => "amounts",
            Self::Costs => "costs",
        }
    }

    /// Join that adds the rates of the time entry `e` as `r.hourly` and `r.cost` in cents. The most specific
    /// rate counts. The day is that of the entry's own time zone, so that everyone gets the same amounts.
    pub(super) fn join(self) -> String {
        let rate = |kind: &str, scope: &str, subject: &str| {
            format!(
                "(SELECT x.cents FROM rate x
                  WHERE x.organization_id = e.organization_id AND x.kind = '{kind}' AND x.scope = '{scope}'
                    AND x.subject_id = {subject} AND x.removed_at IS NULL
                    AND x.valid_from <= (e.start_at AT TIME ZONE e.time_zone)::date
                  ORDER BY x.valid_from DESC LIMIT 1)"
            )
        };
        let general = |kind| {
            format!("{}, {}", rate(kind, "person", "e.user_id"), rate(kind, "organization", "e.organization_id"))
        };
        let hourly = if self >= Self::Amounts {
            format!(
                "CASE WHEN e.billable THEN coalesce({}, {}, {}) END",
                rate("hourly", "task", "e.task_id"),
                rate("hourly", "project", "e.project_id"),
                general("hourly")
            )
        } else {
            "NULL::integer".to_owned()
        };
        let cost = if self >= Self::Costs { format!("coalesce({})", general("cost")) } else { "NULL::integer".into() };
        // OFFSET 0: looked up once per entry, not once per use.
        format!("CROSS JOIN LATERAL (SELECT {hourly} AS hourly, {cost} AS cost OFFSET 0) r")
    }
}

const COLUMNS: &str = "id, kind, scope, CASE WHEN scope <> 'organization' THEN subject_id END, valid_from::text, cents,
     (SELECT t.project_id FROM task t WHERE t.organization_id = rate.organization_id AND t.id = rate.task_id)";

fn rate_json(r: &tokio_postgres::Row) -> Value {
    json!({
        "id": r.get::<_, Uuid>(0),
        "kind": r.get::<_, String>(1),
        "scope": r.get::<_, String>(2),
        "subject_id": r.get::<_, Option<Uuid>>(3),
        "valid_from": r.get::<_, String>(4),
        "cents": r.get::<_, Option<i32>>(5),
        // Only for tasks: the project they belong to.
        "project_id": r.get::<_, Option<Uuid>>(6),
    })
}

pub(super) async fn currency(tx: &Transaction<'_>, org: Uuid) -> Result<String, ApiError> {
    Ok(tx.query_one("SELECT currency FROM organization WHERE id = $1", &[&org]).await?.get(0))
}

/// All rates that apply or will apply, the latest first; cost rates only for those who manage them.
pub(super) async fn list(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ViewAmounts).await?;
    let costs = m.role.allows(Permission::ManageRates);
    let rows = tx
        .query(
            &format!(
                "SELECT {COLUMNS} FROM rate
                 WHERE organization_id = $1 AND removed_at IS NULL AND (kind = 'hourly' OR $2)
                 ORDER BY valid_from DESC, id"
            ),
            &[&m.org, &costs],
        )
        .await?;
    let rates: Vec<Value> = rows.iter().map(rate_json).collect();
    Ok(json_resp(StatusCode::OK, &json!({ "currency": currency(tx, m.org).await?, "rates": rates })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RateReq {
    kind: String,
    scope: String,
    /// Person, project or task; not for `organization`.
    #[serde(default)]
    subject_id: Option<Uuid>,
    valid_from: String,
    /// Per hour. `null`, which has to be named: no rate of its own from this day on.
    #[serde(deserialize_with = "Option::deserialize")]
    cents: Option<i32>,
}

/// Permission to change rates. Changes run one after the other.
async fn enter(tx: &Transaction<'_>, s: &Session, org: Uuid) -> Result<Member, ApiError> {
    let m = enter_org(tx, s, org, Permission::ManageRates).await?;
    tx.execute("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))", &[&format!("rates:{org}")]).await?;
    Ok(m)
}

/// Sets a rate from a day on; replaces the one that starts on the same day.
pub(super) async fn create(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: RateReq = ctx.json()?;
    let m = enter(tx, s, org).await?;
    parse_day(&req.valid_from)?;
    let subject = |scope: &str| req.subject_id.filter(|_| req.scope == scope);
    if (req.scope == "organization") != req.subject_id.is_none() {
        return Err(ApiError::unprocessable("invalid_reference", "error.invalid_reference"));
    }
    let replaced: Option<Option<i32>> = tx
        .query_opt(
            "UPDATE rate SET removed_at = now()
             WHERE organization_id = $1 AND kind = $2 AND scope = $3 AND subject_id = $4
               AND valid_from = $5::text::date AND removed_at IS NULL
             RETURNING cents",
            &[&m.org, &req.kind, &req.scope, &req.subject_id.unwrap_or(m.org), &req.valid_from],
        )
        .await?
        .map(|r| r.get(0));
    let id = Uuid::now_v7();
    let row = tx
        .query_one(
            &format!(
                "INSERT INTO rate (organization_id, id, kind, scope, user_id, project_id, task_id, valid_from, cents,
                                   created_by)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8::text::date, $9, $10) RETURNING {COLUMNS}"
            ),
            &[
                &m.org,
                &id,
                &req.kind,
                &req.scope,
                &subject("person"),
                &subject("project"),
                &subject("task"),
                &req.valid_from,
                &req.cents,
                &s.user_id,
            ],
        )
        .await?;
    let rate = rate_json(&row);
    let mut payload = rate.clone();
    if let Some(cents) = replaced {
        payload["replaced_cents"] = json!(cents);
    }
    org_audit(tx, &m, s, "rate.create", "rate", id, payload).await?;
    Ok(json_resp(StatusCode::CREATED, &rate))
}

/// Takes a rate back; the one before it applies again.
pub(super) async fn remove(tx: &Transaction<'_>, s: &Session, org: Uuid, id: Uuid) -> ApiResult {
    let m = enter(tx, s, org).await?;
    let row = tx
        .query_opt(
            &format!(
                "UPDATE rate SET removed_at = now()
                 WHERE organization_id = $1 AND id = $2 AND removed_at IS NULL RETURNING {COLUMNS}"
            ),
            &[&m.org, &id],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    org_audit(tx, &m, s, "rate.remove", "rate", id, rate_json(&row)).await?;
    Ok(no_content())
}
