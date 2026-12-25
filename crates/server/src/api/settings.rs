// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Settings of a tenant: mandatory fields of time entries, location stamps, timer reminder, time account, public holidays.

use super::*;

const COLUMNS: &str = "location_stamping, require_project, require_task, require_description,
     timer_reminder_hours, time_account_source, public_holidays";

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
                        public_holidays = coalesce($9, public_holidays), updated_at = now()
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
            ],
        )
        .await?;
    let settings = Settings::from_row(&row);
    let after = json!(settings);
    audit_changes(tx, &m, s, "organization", m.org, &before, &after, json!({})).await?;
    Ok(respond(ctx, &settings))
}
