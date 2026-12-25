// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Budgets per project in hours, as an amount or both, and what is used of them (F-PR-04).
//!
//! What is used is always calculated, like amounts in reports: only entries that are over count. A day is
//! that of the entry's own time zone, as with rates, so that everyone sees the same figures.
//! Amounts need `ViewAmounts`; without it nobody learns that there is a budget of this kind.

use super::rates::Money;
use super::reports::{AMOUNT, SECONDS};
use super::*;

/// One of the two budgets of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Usage {
    /// Seconds or cents.
    pub budget: i64,
    pub used: i64,
}

impl Usage {
    /// Whole percent, rounded down so that 100 means used up.
    pub(crate) fn percent(self) -> i64 {
        self.used.saturating_mul(100) / self.budget.max(1)
    }

    fn state(self, warn: Option<i16>) -> &'static str {
        match self.percent() {
            100.. => "exhausted",
            p if warn.is_some_and(|w| p >= i64::from(w)) => "warning",
            _ => "ok",
        }
    }
}

struct Project {
    id: Uuid,
    name: String,
    color: String,
    client: Option<String>,
    period: String,
    starts_on: Option<String>,
    /// First day that counts, `None` if all do.
    since: Option<String>,
    minutes: Option<i32>,
    cents: Option<i64>,
    seconds: i64,
    amount: i64,
    /// Billable seconds without an hourly rate.
    unrated: i64,
}

impl Project {
    fn hours(&self) -> Option<Usage> {
        self.minutes.map(|m| Usage { budget: i64::from(m) * 60, used: self.seconds })
    }

    fn amount(&self) -> Option<Usage> {
        self.cents.map(|budget| Usage { budget, used: self.amount })
    }

    fn json(&self, money: Money, warn: Option<i16>) -> Value {
        let hours = self.hours().map(|u| {
            json!({ "budget_minutes": u.budget / 60, "used_seconds": u.used, "percent": u.percent(), "state": u.state(warn) })
        });
        let mut v = json!({
            "project_id": self.id, "name": self.name, "color": self.color, "client": self.client,
            "period": self.period, "starts_on": self.starts_on, "since": self.since, "hours": hours,
        });
        if money >= Money::Amounts {
            v["amount"] = json!(self.amount().map(|u| {
                json!({ "budget_cents": u.budget, "used_cents": u.used, "unrated_seconds": self.unrated,
                        "percent": u.percent(), "state": u.state(warn) })
            }));
        }
        v
    }
}

/// Projects that are not archived, with or without a budget; amounts are 0 unless `money` includes them.
async fn load(
    tx: &Transaction<'_>,
    org: Uuid,
    money: Money,
    project: Option<Uuid>,
) -> Result<Vec<Project>, tokio_postgres::Error> {
    let rows = tx
        .query(
            &format!(
                "SELECT p.id, p.name, p.color, c.name, coalesce(b.period, 'total'), b.starts_on::text, d.since::text,
                        b.minutes, b.cents, coalesce(u.seconds, 0)::bigint, coalesce(u.amount, 0)::bigint,
                        coalesce(u.unrated, 0)::bigint
                 FROM project p
                 JOIN organization o ON o.id = p.organization_id
                 LEFT JOIN client c ON c.organization_id = p.organization_id AND c.id = p.client_id
                 LEFT JOIN project_budget b ON b.organization_id = p.organization_id AND b.project_id = p.id
                 CROSS JOIN LATERAL (
                     SELECT greatest(b.starts_on, CASE WHEN b.period <> 'total'
                         THEN date_trunc(b.period, now() AT TIME ZONE o.time_zone)::date END) AS since) d
                 LEFT JOIN LATERAL (
                     SELECT sum({SECONDS}) FILTER (WHERE e.billable OR NOT o.budget_billable_only) AS seconds,
                            sum({AMOUNT}) AS amount,
                            sum({SECONDS}) FILTER (WHERE e.billable AND r.hourly IS NULL) AS unrated
                     FROM time_entry e {}
                     WHERE e.organization_id = p.organization_id AND e.project_id = p.id
                       AND e.voided_at IS NULL AND e.end_at IS NOT NULL
                       AND (d.since IS NULL OR (e.start_at AT TIME ZONE e.time_zone)::date >= d.since)
                 ) u ON b.minutes IS NOT NULL OR b.cents IS NOT NULL
                 WHERE p.organization_id = $1 AND p.archived_at IS NULL AND ($2::uuid IS NULL OR p.id = $2)
                 ORDER BY lower(p.name), p.id LIMIT {LIST_LIMIT}",
                money.join()
            ),
            &[&org, &project],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| Project {
            id: r.get(0),
            name: r.get(1),
            color: r.get(2),
            client: r.get(3),
            period: r.get(4),
            starts_on: r.get(5),
            since: r.get(6),
            minutes: r.get(7),
            cents: r.get(8),
            seconds: r.get(9),
            amount: r.get(10),
            unrated: r.get(11),
        })
        .collect())
}

fn visible(m: &Member) -> Money {
    if m.allows(Permission::ViewAmounts) { Money::Amounts } else { Money::None }
}

pub(super) async fn list(tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ViewBudgets).await?;
    let settings = settings::Settings::load(tx, m.org).await?;
    let money = visible(&m);
    let projects = load(tx, m.org, money, None).await?;
    let mut v = json!({
        "warn_percent": settings.budget_warn_percent,
        "billable_only": settings.budget_billable_only,
        "budgets": projects.iter().map(|p| p.json(money, settings.budget_warn_percent)).collect::<Vec<_>>(),
    });
    if money >= Money::Amounts {
        v["currency"] = json!(settings.currency);
    }
    Ok(json_resp(StatusCode::OK, &v))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BudgetPatch {
    /// `null`: no budget in hours.
    #[serde(default, deserialize_with = "present")]
    minutes: Option<Option<i32>>,
    /// `null`: no amount.
    #[serde(default, deserialize_with = "present")]
    cents: Option<Option<i64>>,
    #[serde(default, deserialize_with = "present")]
    period: Option<String>,
    #[serde(default, deserialize_with = "present")]
    starts_on: Option<Option<String>>,
}

pub(super) async fn update(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, id: Uuid) -> ApiResult {
    let req: BudgetPatch = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageProjects).await?;
    let money = visible(&m);
    if req.cents.is_some() && money < Money::Amounts {
        return Err(ApiError::forbidden());
    }
    if let Some(Some(day)) = &req.starts_on {
        parse_day(day)?;
    }
    // Locked so that parallel changes come one after the other, also the first ones.
    tx.query_opt("SELECT 1 FROM project WHERE organization_id = $1 AND id = $2 FOR UPDATE", &[&m.org, &id])
        .await?
        .ok_or_else(ApiError::not_found)?;
    if catalog::project_archived(tx, m.org, id).await? {
        return Err(ApiError::unprocessable("archived", "error.project_archived"));
    }
    let stored = async || -> Result<Value, ApiError> {
        let row = tx
            .query_opt(
                "SELECT minutes, cents, period, starts_on::text FROM project_budget
                 WHERE organization_id = $1 AND project_id = $2",
                &[&m.org, &id],
            )
            .await?;
        Ok(row.map_or_else(
            || json!({ "minutes": null, "cents": null, "period": "total", "starts_on": null }),
            |r| {
                json!({ "minutes": r.get::<_, Option<i32>>(0), "cents": r.get::<_, Option<i64>>(1),
                        "period": r.get::<_, String>(2), "starts_on": r.get::<_, Option<String>>(3) })
            },
        ))
    };
    let before = stored().await?;
    tx.execute(
        "INSERT INTO project_budget (organization_id, project_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        &[&m.org, &id],
    )
    .await?;
    tx.execute(
        "UPDATE project_budget SET
             minutes = CASE WHEN $3 THEN $4::integer ELSE minutes END,
             cents = CASE WHEN $5 THEN $6::bigint ELSE cents END,
             period = coalesce($7, period),
             starts_on = CASE WHEN $8 THEN $9::text::date ELSE starts_on END,
             updated_at = now()
         WHERE organization_id = $1 AND project_id = $2",
        &[
            &m.org,
            &id,
            &req.minutes.is_some(),
            &req.minutes.flatten(),
            &req.cents.is_some(),
            &req.cents.flatten(),
            &req.period,
            &req.starts_on.is_some(),
            &req.starts_on.as_ref().and_then(Option::as_ref),
        ],
    )
    .await?;
    audit_changes(tx, &m, s, "budget", id, &before, &stored().await?, json!({})).await?;
    let warn = settings::Settings::load(tx, m.org).await?.budget_warn_percent;
    let projects = load(tx, m.org, money, Some(id)).await?;
    let project = projects.first().ok_or_else(ApiError::not_found)?;
    Ok(json_resp(StatusCode::OK, &project.json(money, warn)))
}

// ---------------------------------------------------------------- Emails

/// Someone who is told about budgets.
pub(crate) struct Recipient {
    pub email: String,
    pub name: String,
    pub locale: String,
    amounts: bool,
}

/// A budget that has reached a threshold nobody has been told about yet.
pub(crate) struct Notice {
    pub project: String,
    pub usage: Usage,
    /// The currency of an amount, `None` for hours.
    pub currency: Option<String>,
}

impl Notice {
    /// Amounts only go to those who see them in the interface.
    pub(crate) fn concerns(&self, r: &Recipient) -> bool {
        self.currency.is_none() || r.amounts
    }
}

/// Everyone who manages projects.
pub(crate) async fn recipients(tx: &Transaction<'_>, org: Uuid) -> Result<Vec<Recipient>, tokio_postgres::Error> {
    let rows = tx
        .query(
            concat!(
                "SELECT u.email, u.name, u.locale, m.role, ",
                granted!(),
                " FROM membership m
                 JOIN organization o ON o.id = m.organization_id
                 JOIN app_user u ON u.id = m.user_id
                 WHERE m.organization_id = $1 AND m.status = 'active' AND u.status = 'active' ORDER BY u.id"
            ),
            &[&org],
        )
        .await?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let role: Role = r.get::<_, String>(3).parse().ok()?;
            let rights = Rights::new(role, &r.get::<_, Vec<String>>(4));
            rights.allows(Permission::ManageProjects).then(|| Recipient {
                email: r.get(0),
                name: r.get(1),
                locale: r.get(2),
                amounts: rights.allows(Permission::ViewAmounts),
            })
        })
        .collect())
}

/// Finds the thresholds that have been reached and notes them, so that each one is reported once per budget
/// and period. Whoever passes several at a time only hears of the highest.
pub(crate) async fn due(tx: &Transaction<'_>, org: Uuid) -> Result<Vec<Notice>, tokio_postgres::Error> {
    let row = tx.query_one("SELECT budget_warn_percent, currency FROM organization WHERE id = $1", &[&org]).await?;
    let (warn, currency): (Option<i16>, String) = (row.get(0), row.get(1));
    let mut out = Vec::new();
    for p in load(tx, org, Money::Amounts, None).await? {
        for (measure, usage) in [("hours", p.hours()), ("amount", p.amount())] {
            let Some(usage) = usage else { continue };
            let mut new = false;
            for level in warn.into_iter().chain([100]).filter(|l| usage.percent() >= i64::from(*l)) {
                // The last one is the highest and decides.
                new = tx
                    .execute(
                        "INSERT INTO budget_notice (organization_id, project_id, measure, budget, percent, since)
                         VALUES ($1, $2, $3, $4, $5, coalesce($6::text::date, '-infinity')) ON CONFLICT DO NOTHING",
                        &[&org, &p.id, &measure, &usage.budget, &level, &p.since],
                    )
                    .await?
                    == 1;
            }
            if new {
                let currency = (measure == "amount").then(|| currency.clone());
                out.push(Notice { project: p.name.clone(), usage, currency });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds() {
        let state = |used, warn| Usage { budget: 1000, used }.state(warn);
        assert_eq!(
            [0, 799, 800, 999, 1000, 5000].map(|u| state(u, Some(80))),
            ["ok", "ok", "warning", "warning", "exhausted", "exhausted"]
        );
        assert_eq!([999, 1000].map(|u| state(u, None)), ["ok", "exhausted"]);
        assert_eq!(Usage { budget: 3, used: 2 }.percent(), 66);
    }
}
