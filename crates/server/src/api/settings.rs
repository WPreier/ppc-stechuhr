// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Settings of a tenant: mandatory fields, location stamps, timer reminder and the rules for working time,
//! days off, absences, approval, records, budgets, presence, calendar and rights. The defaults are in the migrations.

use tokio_postgres::types::ToSql;

use super::*;
use crate::leave::public_holidays;

/// Defines `Settings`, the matching patch in which every field may be left out, and the way to and from the
/// database, where the columns have the names of the fields.
macro_rules! settings {
    ($($(#[$doc:meta])* $name:ident: $type:ty,)*) => {
        #[derive(Debug, Clone, Serialize)]
        pub(super) struct Settings {
            $($(#[$doc])* pub $name: $type,)*
        }

        /// Fields that are not named stay unchanged.
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct SettingsPatch {
            $(#[serde(default, deserialize_with = "present")] $name: Option<$type>,)*
        }

        impl Settings {
            const COLUMNS: &[&str] = &[$(stringify!($name)),*];

            fn from_row(r: &tokio_postgres::Row) -> Self {
                Self { $($name: r.get(stringify!($name)),)* }
            }

            fn apply(&mut self, patch: SettingsPatch) {
                $(if let Some(value) = patch.$name { self.$name = value; })*
            }

            /// In the order of `COLUMNS`.
            fn values(&self) -> Vec<&(dyn ToSql + Sync)> {
                vec![$(&self.$name),*]
            }
        }
    };
}

settings! {
    location_stamping: bool,
    require_project: bool,
    /// Only applies to projects that have tasks to choose from.
    require_task: bool,
    require_description: bool,
    /// Remind people by email after this many hours; `null` for never.
    timer_reminder_hours: Option<i16>,
    /// Usual minutes from Monday to Sunday, 0 for a free day: suggestion for target hours, and the
    /// working days of people without them.
    work_week: Vec<i16>,
    /// When a day usually begins, in minutes after midnight.
    day_start: i16,
    /// Weekdays of the weekly rest; 1 is Monday.
    rest_days: Vec<i16>,
    /// When the weekly rest begins on the day before; 24 for not before midnight.
    rest_start_hour: i16,
    /// Codes of the public holidays that apply, see `leave::public_holidays`.
    holidays: Vec<String>,
    /// Colleagues see what kind of absence it is, not only that someone is away.
    absence_kinds_public: bool,
    /// Absences other than sick leave have to be approved.
    absence_approval: bool,
    sick_approval: bool,
    absence_half_days: bool,
    /// Requests may exceed the leave that is left.
    leave_overdraw: bool,
    /// Leave lapses this many years after the end of its leave year; `null` for never.
    leave_carry_years: Option<i16>,
    /// Sickness during leave gives the leave back if it lasts longer than this many calendar days.
    leave_sick_days: i16,
    /// What target hours are compared with: `entries` or `clock`.
    time_account_source: String,
    account_counts_today: bool,
    /// Working-time acts that are checked: `AT` or `none`.
    labour_rules: String,
    /// Limits for the warnings, see `labour`.
    max_daily_hours: i16,
    max_weekly_hours: i16,
    max_average_hours: i16,
    average_weeks: i16,
    break_after_hours: i16,
    /// `null` if breaks are not checked.
    min_break_minutes: Option<i16>,
    min_break_part_minutes: i16,
    min_daily_rest_hours: i16,
    min_weekly_rest_hours: i16,
    /// Warn about work on rest days and public holidays.
    warn_days_off: bool,
    /// A month is locked as soon as it is submitted, not only once it is approved.
    lock_on_submit: bool,
    record_signatures: bool,
    /// The working-time record names the kind of an absence.
    record_absence_kinds: bool,
    /// Warn when this share of a budget is used up; `null` for only when all of it is.
    budget_warn_percent: Option<i16>,
    /// Only billable time uses up a budget in hours.
    budget_billable_only: bool,
    /// Members see the budgets in hours.
    budgets_public: bool,
    /// Tell whoever manages projects by email.
    budget_mail: bool,
    /// What says that someone is present: `clock`, `timer` or `both`.
    presence_source: String,
    /// Members see who is present, on a break or away right now.
    presence_public: bool,
    /// Minutes between the times that dragging in the calendar offers.
    calendar_step: i16,
    /// See `Permission::GRANTABLE`.
    manager_rights: Vec<String>,
    accountant_rights: Vec<String>,
    /// Of all rates and amounts. Changing it converts nothing.
    currency: String,
}

/// With the information whether emails are sent at all: without M-Con the reminder has no effect.
fn respond(ctx: &Ctx<'_>, settings: &Settings) -> Resp {
    let mut body = json!(settings);
    body["mail_enabled"] = json!(ctx.state.runtime.load().mail.is_some());
    json_resp(StatusCode::OK, &body)
}

/// Sorts names in the order of `known` and drops repetitions. Unknown ones stay; the database refuses them.
fn arrange<'a>(list: &mut Vec<String>, known: impl Iterator<Item = &'a str> + Clone) {
    list.sort_by_key(|name| known.clone().position(|k| k == name).unwrap_or(usize::MAX));
    list.dedup();
}

impl Settings {
    pub(super) async fn load(tx: &Transaction<'_>, org: Uuid) -> Result<Self, ApiError> {
        let sql = format!("SELECT {} FROM organization WHERE id = $1", Self::COLUMNS.join(", "));
        Ok(Self::from_row(&tx.query_one(&sql, &[&org]).await?))
    }

    async fn store(&self, tx: &Transaction<'_>, org: Uuid) -> Result<(), ApiError> {
        let values: Vec<String> = (2..Self::COLUMNS.len() + 2).map(|i| format!("${i}")).collect();
        let sql = format!(
            "UPDATE organization SET ({}, updated_at) = ROW({}, now()) WHERE id = $1",
            Self::COLUMNS.join(", "),
            values.join(", ")
        );
        let mut params: Vec<&(dyn ToSql + Sync)> = vec![&org];
        params.extend(self.values());
        tx.execute(&sql, &params).await?;
        Ok(())
    }

    /// Which weekdays belong to the weekly rest, Monday to Sunday.
    pub(super) fn rest_week(&self) -> [bool; 7] {
        std::array::from_fn(|i| self.rest_days.iter().any(|d| usize::try_from(*d) == Ok(i + 1)))
    }
}

/// Everyone who tracks time may read the settings: the interface needs the mandatory fields.
pub(super) async fn get(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let m = enter_org(tx, s, org, Permission::TrackOwn).await?;
    Ok(respond(ctx, &Settings::load(tx, m.org).await?))
}

pub(super) async fn update(ctx: &Ctx<'_>, tx: &Transaction<'_>, s: &Session, org: Uuid) -> ApiResult {
    let patch: SettingsPatch = ctx.json()?;
    let m = enter_org(tx, s, org, Permission::ManageOrg).await?;
    // Locked so that parallel requests do not undo each other and the audit chain names the right old value.
    tx.execute("SELECT 1 FROM organization WHERE id = $1 FOR UPDATE", &[&m.org]).await?;
    let mut settings = Settings::load(tx, m.org).await?;
    let before = json!(settings);
    settings.apply(patch);
    settings.rest_days.sort_unstable();
    settings.rest_days.dedup();
    arrange(&mut settings.holidays, public_holidays(2000).iter().map(|h| h.1));
    let rights = Permission::GRANTABLE.iter().map(|(name, _)| *name);
    arrange(&mut settings.manager_rights, rights.clone());
    arrange(&mut settings.accountant_rights, rights);
    settings.store(tx, m.org).await?;
    let after = json!(settings);
    audit_changes(tx, &m, s, "organization", m.org, &before, &after, json!({})).await?;
    Ok(respond(ctx, &settings))
}
