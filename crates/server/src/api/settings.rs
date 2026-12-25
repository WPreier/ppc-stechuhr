// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Settings of a tenant: mandatory fields of time entries, location stamps, timer reminder, time account, public holidays,
//! working-time rules, currency.

use super::*;

const COLUMNS: &str = "location_stamping, require_project, require_task, require_description,
     timer_reminder_hours, time_account_source, public_holidays, labour_rules, max_daily_hours, max_weekly_hours,
     average_weeks, min_break_minutes, min_daily_rest_hours, min_weekly_rest_hours, warn_days_off, currency";

#[derive(Debug, Clone, Serialize)]
pub(super) struct Settings {
    pub location_stamping: bool,
    pub require_project: bool,
    /// Only applies to projects that have tasks to choose from.
    pub require_task: bool,
    pub require_description: bool,
    /// Remind people by email after this many hours; `null` for never.
    pub timer_reminder_hours: Option<i16>,
    /// What target hours are compared with: `entries` or `clock`.
    pub time_account_source: String,
    /// Statutory public holidays that apply: `AT` or `none`.
    pub public_holidays: String,
    /// Working-time acts that are checked: `AT` or `none`.
    pub labour_rules: String,
    /// Limits for the warnings, see `labour`.
    pub max_daily_hours: i16,
    pub max_weekly_hours: i16,
    pub average_weeks: i16,
    /// `null` if breaks are not checked.
    pub min_break_minutes: Option<i16>,
    pub min_daily_rest_hours: i16,
    pub min_weekly_rest_hours: i16,
    /// Warn about work on Sundays and public holidays.
    pub warn_days_off: bool,
    /// Of all rates and amounts. Changing it converts nothing.
    pub currency: String,
}

/// With the information whether emails are sent at all: without M-Con the reminder has no effect.
fn respond(ctx: &Ctx<'_>, settings: &Settings) -> Resp {
    let mut body = json!(settings);
    body["mail_enabled"] = json!(ctx.state.runtime.load().mail.is_some());
    json_resp(StatusCode::OK, &body)
}

impl Settings {
    fn from_row(r: &tokio_postgres::Row) -> Self {
        Self {
            location_stamping: r.get(0),
            require_project: r.get(1),
            require_task: r.get(2),
            require_description: r.get(3),
            timer_reminder_hours: r.get(4),
            time_account_source: r.get(5),
            public_holidays: r.get(6),
            labour_rules: r.get(7),
            max_daily_hours: r.get(8),
            max_weekly_hours: r.get(9),
            average_weeks: r.get(10),
            min_break_minutes: r.get(11),
            min_daily_rest_hours: r.get(12),
            min_weekly_rest_hours: r.get(13),
            warn_days_off: r.get(14),
            currency: r.get(15),
        }
    }

    pub(super) async fn load(tx: &Transaction<'_>, org: Uuid) -> Result<Self, ApiError> {
        let row = tx.query_one(&format!("SELECT {COLUMNS} FROM organization WHERE id = $1"), &[&org]).await?;
        Ok(Self::from_row(&row))
    }
}

/// Everyone who tracks time may read the settings: the interface needs the mandatory fields.
pub(super) async fn get(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    Ok(respond(ctx, &Settings::load(tx, m.org).await?))
}

/// Fields that are not named stay unchanged.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsPatch {
    #[serde(default, deserialize_with = "present")]
    location_stamping: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    require_project: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    require_task: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    require_description: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    timer_reminder_hours: Option<Option<i16>>,
    #[serde(default, deserialize_with = "present")]
    time_account_source: Option<String>,
    #[serde(default, deserialize_with = "present")]
    public_holidays: Option<String>,
    #[serde(default, deserialize_with = "present")]
    labour_rules: Option<String>,
    #[serde(default, deserialize_with = "present")]
    max_daily_hours: Option<i16>,
    #[serde(default, deserialize_with = "present")]
    max_weekly_hours: Option<i16>,
    #[serde(default, deserialize_with = "present")]
    average_weeks: Option<i16>,
    #[serde(default, deserialize_with = "present")]
    min_break_minutes: Option<Option<i16>>,
    #[serde(default, deserialize_with = "present")]
    min_daily_rest_hours: Option<i16>,
    #[serde(default, deserialize_with = "present")]
    min_weekly_rest_hours: Option<i16>,
    #[serde(default, deserialize_with = "present")]
    warn_days_off: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    currency: Option<String>,
}

pub(super) async fn update(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let req: SettingsPatch = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageOrg).await?;
    // Locked so that the audit chain names the right old value with parallel requests.
    tx.execute("SELECT 1 FROM organization WHERE id = $1 FOR UPDATE", &[&m.org]).await?;
    let before = json!(Settings::load(tx, m.org).await?);
    let row = tx
        .query_one(
            &format!(
                "UPDATE organization SET location_stamping = coalesce($2, location_stamping),
                        require_project = coalesce($3, require_project), require_task = coalesce($4, require_task),
                        require_description = coalesce($5, require_description),
                        timer_reminder_hours = CASE WHEN $6 THEN $7 ELSE timer_reminder_hours END,
                        time_account_source = coalesce($8, time_account_source),
                        public_holidays = coalesce($9, public_holidays),
                        labour_rules = coalesce($10, labour_rules),
                        max_daily_hours = coalesce($11, max_daily_hours),
                        max_weekly_hours = coalesce($12, max_weekly_hours),
                        average_weeks = coalesce($13, average_weeks),
                        min_break_minutes = CASE WHEN $14 THEN $15 ELSE min_break_minutes END,
                        min_daily_rest_hours = coalesce($16, min_daily_rest_hours),
                        min_weekly_rest_hours = coalesce($17, min_weekly_rest_hours),
                        warn_days_off = coalesce($18, warn_days_off), currency = coalesce($19, currency), updated_at = now()
                 WHERE id = $1 RETURNING {COLUMNS}"
            ),
            &[
                &m.org,
                &req.location_stamping,
                &req.require_project,
                &req.require_task,
                &req.require_description,
                &req.timer_reminder_hours.is_some(),
                &req.timer_reminder_hours.flatten(),
                &req.time_account_source,
                &req.public_holidays,
                &req.labour_rules,
                &req.max_daily_hours,
                &req.max_weekly_hours,
                &req.average_weeks,
                &req.min_break_minutes.is_some(),
                &req.min_break_minutes.flatten(),
                &req.min_daily_rest_hours,
                &req.min_weekly_rest_hours,
                &req.warn_days_off,
                &req.currency,
            ],
        )
        .await?;
    let settings = Settings::from_row(&row);
    let after = json!(settings);
    audit_changes(tx, &m, s, "organization", m.org, &before, &after, json!({})).await?;
    Ok(respond(ctx, &settings))
}
