// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Public holidays and further days off of a tenant (F-TM-06). The statutory ones are in `leave`.

use super::*;
use crate::leave::{Holidays, WHOLE, austrian_holidays};
use crate::worktime::{self, Day, civil};

/// Years that can be stored and shown.
const YEARS: std::ops::RangeInclusive<i32> = 2000..=2099;

pub(super) struct Holiday {
    pub day: Day,
    /// Statutory holidays have a code that clients translate, further days off an ID and a name.
    code: Option<&'static str>,
    own: Option<(Uuid, String)>,
    half: bool,
}

impl Holiday {
    pub(super) fn statutory(&self) -> bool {
        self.code.is_some()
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
        })
    }
}

/// All holidays of the tenant by day. If a further day off falls on a statutory one, that comes first.
pub(super) async fn load(tx: &Transaction<'_>, org: Uuid) -> Result<Vec<Holiday>, ApiError> {
    let calendar: String =
        tx.query_one("SELECT public_holidays FROM organization WHERE id = $1", &[&org]).await?.get(0);
    let mut list: Vec<Holiday> = Vec::new();
    if calendar == "AT" {
        let statutory = YEARS.flat_map(austrian_holidays);
        list.extend(statutory.map(|(day, code)| Holiday { day, code: Some(code), own: None, half: false }));
    }
    let own = tx
        .query(
            concat!(
                "SELECT ",
                day_no!("day"),
                ", id, name, half_day FROM company_holiday WHERE organization_id = $1 AND removed_at IS NULL"
            ),
            &[&org],
        )
        .await?;
    list.extend(own.iter().map(|r| Holiday {
        day: r.get(0),
        code: None,
        own: Some((r.get(1), r.get(2))),
        half: r.get(3),
    }));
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
}

pub(super) async fn create(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: HolidayReq = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageOrg).await?;
    let day = parse_day(&req.day)?;
    let name = req.name.trim().to_owned();
    let id = Uuid::now_v7();
    tx.execute(
        "INSERT INTO company_holiday (organization_id, id, day, name, half_day)
         VALUES ($1, $2, $3::text::date, $4, $5)",
        &[&m.org, &id, &req.day, &name, &req.half_day],
    )
    .await?;
    let holiday = Holiday { day, code: None, own: Some((id, name)), half: req.half_day }.json();
    org_audit(tx, &m, s, "company_holiday.create", "company_holiday", id, holiday.clone()).await?;
    Ok(json_resp(StatusCode::CREATED, &holiday))
}

pub(super) async fn remove(tx: &Transaction<'_>, s: &Session, org: Uuid, id: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::ManageOrg).await?;
    let row = tx
        .query_opt(
            "UPDATE company_holiday SET removed_at = now()
             WHERE organization_id = $1 AND id = $2 AND removed_at IS NULL RETURNING day::text, name, half_day",
            &[&m.org, &id],
        )
        .await?
        .ok_or_else(ApiError::not_found)?;
    let payload =
        json!({ "day": row.get::<_, String>(0), "name": row.get::<_, String>(1), "half_day": row.get::<_, bool>(2) });
    org_audit(tx, &m, s, "company_holiday.remove", "company_holiday", id, payload).await?;
    Ok(no_content())
}
