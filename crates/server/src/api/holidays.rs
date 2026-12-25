// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Public holidays and further days off of a tenant (F-TM-06). The statutory ones are in `leave`.

use super::*;
use crate::leave::{GOOD_FRIDAY, Holidays, WHOLE, public_holidays};
use crate::worktime::{self, Day, civil, day_of};

/// Years that can be stored and shown.
const YEARS: std::ops::RangeInclusive<i32> = 2000..=2099;

pub(super) struct Holiday {
    pub day: Day,
    /// Statutory holidays have a code that clients translate, further days off an ID and a name.
    code: Option<&'static str>,
    own: Option<(Uuid, String)>,
    half: bool,
    /// Comes back every year.
    yearly: bool,
}

impl Holiday {
    /// The code if it is a statutory holiday, on which working-time rules of its own apply.
    pub(super) fn statutory(&self) -> Option<&'static str> {
        self.code.filter(|c| *c != GOOD_FRIDAY)
    }

    pub(super) fn half(&self) -> bool {
        self.half
    }

    /// Name for print; `t` translates.
    pub(super) fn name(&self, t: impl Fn(&str) -> String) -> String {
        let own = self.own.as_ref().map(|o| o.1.clone());
        own.unwrap_or_else(|| t(&format!("ui.holiday.day.{}", self.code.unwrap_or_default())))
    }

    pub(super) fn json(&self) -> Value {
        json!({
            "day": worktime::iso(self.day),
            "code": self.code,
            "id": self.own.as_ref().map(|o| o.0),
            "name": self.own.as_ref().map(|o| &o.1),
            "half_day": self.half,
            "yearly": self.yearly,
        })
    }
}

/// All holidays of the tenant by day. If a further day off falls on a statutory one, that comes first.
pub(super) async fn load(tx: &Transaction<'_>, org: Uuid) -> Result<Vec<Holiday>, ApiError> {
    let chosen: Vec<String> = tx.query_one("SELECT holidays FROM organization WHERE id = $1", &[&org]).await?.get(0);
    let mut list: Vec<Holiday> = YEARS
        .flat_map(public_holidays)
        .filter(|(_, code)| chosen.iter().any(|c| c == code))
        .map(|(day, code)| Holiday { day, code: Some(code), own: None, half: false, yearly: true })
        .collect();
    let own = tx
        .query(
            concat!(
                "SELECT ",
                day_no!("day"),
                ", id, name, half_day, yearly, last_year FROM company_holiday WHERE organization_id = $1 AND removed_at IS NULL"
            ),
            &[&org],
        )
        .await?;
    for r in &own {
        let (first, yearly): (Day, bool) = (r.get(0), r.get(4));
        let (year, month, day) = civil(first);
        let last = if yearly { r.get::<_, Option<i16>>(5).map_or(*YEARS.end(), i32::from) } else { year };
        // 29 February moves to 1 March in other years.
        list.extend((year..=last).map(|y| Holiday {
            day: day_of(y, month, day),
            code: None,
            own: Some((r.get(1), r.get(2))),
            half: r.get(3),
            yearly,
        }));
    }
    list.sort_by_key(|h| h.day);
    Ok(list)
}

/// Halves off per day.
pub(super) fn halves(list: &[Holiday]) -> Holidays {
    let mut out = Holidays::new();
    for h in list {
        let day = out.entry(h.day).or_default();
        *day = (*day).max(if h.half { 1 } else { WHOLE });
    }
    out
}

pub(super) async fn list(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    let year = ctx
        .query("year")
        .and_then(|y| y.parse().ok())
        .filter(|y| YEARS.contains(y))
        .ok_or_else(|| ApiError::bad_request("invalid_input", "error.invalid_input"))?;
    let all = load(tx, m.org).await?;
    let holidays: Vec<Value> = all.iter().filter(|h| civil(h.day).0 == year).map(Holiday::json).collect();
    Ok(json_resp(StatusCode::OK, &json!({ "year": year, "holidays": holidays })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HolidayReq {
    day: String,
    name: String,
    #[serde(default)]
    half_day: bool,
    #[serde(default)]
    yearly: bool,
}

pub(super) async fn create(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: HolidayReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageOrg).await?;
    let day = parse_day(&req.day)?;
    let name = req.name.trim().to_owned();
    let id = Uuid::now_v7();
    tx.execute(
        "INSERT INTO company_holiday (organization_id, id, day, name, half_day, yearly)
         VALUES ($1, $2, $3::text::date, $4, $5, $6)",
        &[&m.org, &id, &req.day, &name, &req.half_day, &req.yearly],
    )
    .await?;
    let holiday = Holiday { day, code: None, own: Some((id, name)), half: req.half_day, yearly: req.yearly }.json();
    org_audit(tx, &m, s, "company_holiday.create", "company_holiday", id, holiday.clone()).await?;
    Ok(json_resp(StatusCode::CREATED, &holiday))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveReq {
    /// For a day that comes back every year: the first year without it. Without a year it never existed.
    #[serde(default)]
    from_year: Option<i16>,
}

/// Removes a day off. One that comes back every year can end instead, so that the years before stay as they were.
pub(super) async fn remove(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid, id: Uuid) -> ApiResult {
    let req: RemoveReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageOrg).await?;
    let row = tx
        .query_opt(
            "UPDATE company_holiday h SET removed_at = CASE WHEN e.ends THEN NULL ELSE now() END,
                    last_year = CASE WHEN e.ends THEN $3::smallint - 1 ELSE h.last_year END
             FROM (SELECT id, coalesce(yearly AND $3::smallint > extract(year FROM day), false) AS ends
                   FROM company_holiday WHERE organization_id = $1 AND id = $2) e
             WHERE h.organization_id = $1 AND h.id = e.id AND h.removed_at IS NULL
               AND ($3::smallint IS NULL OR h.last_year IS NULL OR h.last_year >= $3::smallint)
             RETURNING h.day::text, h.name, h.half_day, h.yearly, h.last_year",
            &[&m.org, &id, &req.from_year],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let payload = json!({
        "day": row.get::<_, String>(0), "name": row.get::<_, String>(1), "half_day": row.get::<_, bool>(2),
        "yearly": row.get::<_, bool>(3), "last_year": row.get::<_, Option<i16>>(4),
    });
    org_audit(tx, &m, s, "company_holiday.remove", "company_holiday", id, payload).await?;
    Ok(no_content())
}
