<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# API (draft v1)

Base: `https://<host>/api/v1`. JSON (UTF-8), times as RFC 3339 with offset,
IDs as UUIDv7. The machine-readable specification is created in phase 1 as
`api/openapi.yaml` and is the binding source; this document describes
the principles.

## Principles

- **Versioning in the path** (`/api/v1`). Only additive changes within v1; removing/renaming only in v2 with at least 6 months of parallel operation.
- **Authentication:** session cookie (web), `Authorization: Bearer ppt_…` (API token), device signature (apps, in addition to the token).
- **Idempotency:** `Idempotency-Key` for every `POST` that creates something.
- **Optimistic locking:** `ETag` / `If-Match` for `PATCH`/`DELETE`; conflict → 412.
- **Pagination:** cursor-based (`?cursor=…&limit=…`, max. 500).
- **Error format** (RFC 9457 Problem Details):

  ```json
  {"type":"https://time.ppc.at/problems/overlap","title":"overlap","status":409,"code":"time_entry_overlap","detail":"…","request_id":"…"}
  ```

- **Rate limits:** headers `RateLimit-Policy` / `RateLimit` (IETF draft), 429 with `Retry-After`.

## Implemented

Base `/api/v1`, reachable only through SeDat. Errors as RFC 9457 with a stable `code`.

| Method | Path | Permission | Purpose |
|--------|------|------------|---------|
| `GET` | `/languages` | – | supported languages with links to the catalogues ([I18N.md](I18N.md)) |
| `GET` | `/i18n/{code}` | – | text catalogue of one language |
| `POST` | `/auth/login` | – | `{email, password, totp?, client: "web"\|"app"}`. Browser: cookie + `csrf_token`; app: `token` |
| `POST` | `/auth/logout` | session | end the session (browser: the cookie is deleted) |
| `GET` | `/auth/options` | – | `{password_reset}`: whether a forgotten password can be reset by email |
| `POST` | `/auth/password-reset` | – | `{email}`: send a link; always 202, 404 if email is not set up |
| `POST` | `/auth/password-reset/confirm` | – | `{token, password}`: set the new password; ends all sessions |
| `GET` | `/me` | session | profile, `mfa_enabled`, memberships with `role` and `rights`, the names of everything the member may do there |
| `PATCH` | `/me` | session | `{locale}`, e.g. `sl` or `de-AT`; returns the profile. Not supported: 422 `invalid_locale` |
| `POST` | `/me/password` | session | `{current_password, new_password}`; ends all other sessions |
| `POST` | `/me/totp/setup` | session | `{current_password}` → `secret` (Base32) and `otpauth_uri` |
| `POST` | `/me/totp/confirm` | session | `{code}` switches TOTP on |
| `GET` | `/orgs/{org}/clock` | `ClockOwn` | state `out`/`in`/`break`, since when, whether location stamping is allowed |
| `POST` | `/orgs/{org}/clock` | `ClockOwn` | `{kind, client_time?, location?: {lat, lon, accuracy_m?}}` |
| `GET` | `/orgs/{org}/clock/events?from=&to=&user_id=` | `ClockOwn`, another person `ViewTeam` | stamps (default: last 7 days, max. 1000) |
| `GET` | `/orgs/{org}/timer` | `TrackOwn` | running timer or `null` |
| `POST` | `/orgs/{org}/timer/start` | `TrackOwn` | `{project_id?, task_id?, description?, billable?, tag_ids?}` |
| `POST` | `/orgs/{org}/timer/stop` | `TrackOwn` | stop the running timer |
| `GET` | `/orgs/{org}/time-entries?from=&to=&user_id=&include_voided=` | `TrackOwn`, another person `ViewTeam` | time entries; voided ones only with `include_voided=true` |
| `POST` | `/orgs/{org}/time-entries` | `TrackOwn`, another person `CorrectTeam` | add time later: `{start_at, end_at, project_id?, task_id?, description?, billable?, tag_ids?, user_id?, reason?}`; `reason` is mandatory if `user_id` names another person |
| `PATCH` | `/orgs/{org}/time-entries/{id}` | `TrackOwn`, another person `CorrectTeam` | the same fields plus `reason` (mandatory for other people's entries) |
| `POST` | `/orgs/{org}/time-entries/{id}/void` | `TrackOwn`, another person `CorrectTeam` | `{reason}`: void |
| `GET` | `/orgs/{org}/projects?include_archived=` | `TrackOwn` | projects |
| `POST` | `/orgs/{org}/projects` | `ManageProjects` | `{name, color?, billable?, client_id?}` |
| `PATCH` | `/orgs/{org}/projects/{id}` | `ManageProjects` | `{name?, color?, billable?, client_id?, archived?}` |
| `GET` | `/orgs/{org}/projects/{id}/tasks?include_archived=` | `TrackOwn` | tasks of a project |
| `POST` | `/orgs/{org}/projects/{id}/tasks` | `ManageProjects` | `{name}` |
| `PATCH` | `/orgs/{org}/tasks/{id}` | `ManageProjects` | `{name?, archived?}` |
| `GET` | `/orgs/{org}/clients?include_archived=`, `/tags?include_archived=` | `TrackOwn` | clients, tags |
| `POST` | `/orgs/{org}/clients`, `/tags` | `ManageProjects` | `{name}`; tag names are unique per tenant (409 `conflict`) |
| `PATCH` | `/orgs/{org}/clients/{id}`, `/tags/{id}` | `ManageProjects` | `{name?, archived?}` |
| `GET` | `/orgs/{org}/reports/summary?from=&to=&group=&then=` | `TrackOwn`, other people `ViewTeam` | hours grouped by `person`, `client`, `project` (default), `task`, `week` or `day`, optionally with a second level `then` |
| `GET` | `/orgs/{org}/reports/detailed?from=&to=` | `TrackOwn`, other people `ViewTeam` | single entries with names |
| `GET` | `/orgs/{org}/settings` | `TrackOwn` | settings of the tenant, see [Settings](#settings); read-only: `mail_enabled` |
| `PATCH` | `/orgs/{org}/settings` | `ManageOrg` | the same fields, all optional; returns the settings |
| `GET` | `/orgs/{org}/time-accounts` | `ViewTeam` | balance and weekly target hours of everyone except kiosk accounts; `null` without a schedule |
| `GET` | `/orgs/{org}/time-accounts/{user_id}?from=&to=` | `TrackOwn`, another person `ViewTeam` | time account day by day (at most 366 days) with schedules and the bookings of the period |
| `POST` | `/orgs/{org}/time-accounts/{user_id}/schedules` | `ManageHours` | `{valid_from, minutes: [Mon, …, Sun]}`: target hours from a day on; replaces the schedule that starts on the same day |
| `POST` | `/orgs/{org}/time-accounts/{user_id}/schedules/{id}/remove` | `ManageHours` | take a schedule back; the one before it applies again |
| `POST` | `/orgs/{org}/time-accounts/{user_id}/bookings` | `ManageHours` | `{day, minutes, reason}`: book hours by hand, negative to deduct |
| `GET` | `/orgs/{org}/holidays?year=` | `TrackOwn` | days off for everyone in a year: statutory ones with `code`, the tenant's own with `id` and `name`; `half_day`, `yearly` |
| `POST` | `/orgs/{org}/holidays` | `ManageOrg` | `{day, name, half_day?, yearly?}`: a further day off for everyone, with `yearly` also in all later years; one per day (409 `conflict`) |
| `POST` | `/orgs/{org}/holidays/{id}/remove` | `ManageOrg` | `{from_year?}`: remove it again; a yearly one with `from_year` only from that year on |
| `GET` | `/orgs/{org}/absences?from=&to=&user_id=&status=` | `TrackOwn` | absences that touch the period, all parameters optional; without `user_id` those of everyone. Without `ViewTeam` other people's are limited, see below |
| `POST` | `/orgs/{org}/absences` | `TrackOwn`, another person `DecideTeam` | `{kind, from, to, half_day?, note?, user_id?}`; `kind` is `vacation`, `sick`, `time_in_lieu` or `special` |
| `POST` | `/orgs/{org}/absences/{id}/approve` · `/reject` · `/cancel` | `DecideTeam`, own `DecideOwn` | `{reason?}`: decide on a request, cancel an absence; everyone may cancel their own open requests |
| `GET` | `/orgs/{org}/leave-accounts` | `ViewTeam` | current leave year of everyone except kiosk accounts; `null` without an entitlement |
| `GET` | `/orgs/{org}/leave-accounts/{user_id}` | `TrackOwn`, another person `ViewTeam` | leave year, entitlements and bookings of one person |
| `POST` | `/orgs/{org}/leave-accounts/{user_id}/entitlements` | `ManageHours` | `{valid_from, days}`: leave per year from a day on; replaces the entitlement that starts on the same day |
| `POST` | `/orgs/{org}/leave-accounts/{user_id}/entitlements/{id}/remove` | `ManageHours` | take an entitlement back |
| `POST` | `/orgs/{org}/leave-accounts/{user_id}/bookings` | `ManageHours` | `{day, days, reason}`: book days of leave by hand, negative to deduct |
| `GET` | `/orgs/{org}/warnings?from=&to=&user_id=` | `TrackOwn`, other people `ViewTeam` | warnings according to AZG and ARG (at most 366 days); without `user_id` everyone if the role has `ViewTeam` |
| `PATCH` | `/orgs/{org}/warnings/{user_id}` | `ManageMembers` | `{checked}`: whether the acts apply to this person; also for oneself |
| `GET` | `/orgs/{org}/work-records/{user_id}?from=&to=&format=` | `TrackOwn`, another person `ViewTeam` | working-time record of one person (at most 366 days) as `json` (default), `csv` or `pdf` to sign |
| `GET` | `/orgs/{org}/timesheets?from=&to=&user_id=` or `?status=submitted` | `TrackOwn`, other people `ViewTeam` | months (`YYYY-MM`, at most 12) with status and hours, or everything that waits for approval; without `user_id` everyone if the role has `ViewTeam` |
| `POST` | `/orgs/{org}/timesheets` | `TrackOwn`, another person `DecideTeam` | `{month, user_id?}`: submit a month; approved at once if whoever does it could approve it |
| `POST` | `/orgs/{org}/timesheets/{id}/approve` · `/reject` · `/reopen` | `DecideTeam`, own `DecideOwn` | `{reason?}`: decide on a submitted month, open an approved one again |
| `POST` | `/orgs/{org}/timesheets/{id}/withdraw` | `TrackOwn`, own only | take one's own submission back |
| `GET` | `/orgs/{org}/rates` | `ViewAmounts` | `currency` and all `rates`, the latest first: `kind`, `scope`, `subject_id`, `valid_from`, `cents`, for tasks also `project_id`; those of the kind `cost` only with `ManageRates` |
| `POST` | `/orgs/{org}/rates` | `ManageRates` | `{kind: "hourly"\|"cost", scope: "organization"\|"person"\|"project"\|"task", subject_id?, valid_from, cents}`: rate per hour from a day on; replaces the one that starts on the same day |
| `POST` | `/orgs/{org}/rates/{id}/remove` | `ManageRates` | take a rate back; the one before it applies again |
| `GET` | `/orgs/{org}/budgets` | `ViewBudgets` | all projects that are not archived with `period`, `starts_on`, `since` and their budgets: `hours` and, only with `ViewAmounts`, `amount`; `null` without one |
| `PATCH` | `/orgs/{org}/budgets/{project_id}` | `ManageProjects`, `cents` also `ViewAmounts` | `{minutes?, cents?, period?: "total"\|"month"\|"year", starts_on?}`: set, change or, with `null`, remove the budgets of a project |
| `GET` | `/orgs/{org}/overview?week=` | `ViewPresence`; times and hours also `ViewTeam` | who is present now and the hours of the week that contains the day `week` (default: the current one) |
| `GET` | `/orgs/{org}/members` | `ViewTeam` | members with role, status and `account_disabled` (disabled by operations for all tenants) |
| `PATCH` | `/orgs/{org}/members/{user_id}` | `ManageMembers` | `{role?, status?: "active"\|"disabled"}` |
| `GET` | `/orgs/{org}/invitations` | `ManageMembers` | open invitations with the delivery status `mail` (`queued`, `accepted`, `sent`, `blocked`, `failed` or `null`); `mail_enabled` |
| `POST` | `/orgs/{org}/invitations` | `ManageMembers` | `{email, role, delivery?: "email"\|"link"}`; with `link` the response contains `token` once |
| `POST` | `/orgs/{org}/invitations/{id}/revoke` | `ManageMembers` | revoke an invitation |
| `POST` | `/invitations/accept` | – | `{token, name, password}`: create a new account and join |
| `POST` | `/hooks/mcon` | HMAC signature | delivery reports from M-Con ([INTEGRATIONS.md](INTEGRATIONS.md)) |
| `POST` | `/me/invitations/accept` | session | `{token}`: join with an existing account |

Rules:

- **Language:** `title` in errors follows `Accept-Language` (German if absent); `code` does not depend on the language. Clients evaluate `code` only.
- **Authentication:** browsers with the cookie `__Host-ppc_time_session`, apps with `Authorization: Bearer <token>`. A token is only valid on the path it was issued for.
- **CSRF:** browser requests other than `GET` need `X-CSRF-Token` from the sign-in response, otherwise 403 `csrf`.
- **Sign-in errors** are always 401 `invalid_credentials` (unknown account, wrong password, locked). If TOTP is set up and the code is missing: 401 `mfa_required`. Too many attempts per IP: 429 with `Retry-After`.
- **Stamp transitions:** `in` only when absent, `break_start` only while working, `break_end` only during a break, `out` from work or break; otherwise 409 `invalid_transition`. Location only with `in`/`out` and only if the tenant allows location stamping (otherwise 422 `location_disabled`).
- **Times** as RFC 3339; responses always in UTC with microseconds. Encode `+` as `%2B` in query parameters.
- **Foreign tenants** and tenants without a membership answer with 404.
- **PATCH:** fields that are not named stay unchanged. `null` is only allowed for `project_id`, `task_id` and `client_id`, where it removes the reference, for `minutes`, `cents` and `starts_on` of a budget, for `budget_warn_percent`, where only used-up budgets are reported, for `timer_reminder_hours`, where it switches the reminder off, and for `min_break_minutes`, where breaks are no longer checked. If the project changes without a new `task_id`, the task is dropped. `billable` stays unchanged when the project changes.
- **Time entries:** end after start (422 `invalid_range`), not in the future (422 `in_future`, one minute of tolerance), no overlap with other entries or the running timer of the person the time belongs to (409 `time_entry_overlap`). Setting `end_at` on the running timer stops it. `user_id` must be a member of the tenant (otherwise 422 `invalid_reference`); disabled members are allowed so that their last hours can be entered.
- **Mandatory fields:** if the tenant demands project, task or description, an entry without them can neither be added nor changed and a timer cannot be stopped (422 `missing_field`). The task is only demanded if the project has tasks that are not archived. A timer may be started and changed without them; they are checked as soon as the entry has an end. Existing entries stay as they are until someone changes them; voiding is always possible.
- **Reason:** 3 to 500 characters, mandatory when voiding and when adding, changing or voiding for other people (422 `reason_required`); it is recorded in the audit chain together with whoever made the change. Voided entries can no longer be changed (409 `voided`). The old and new value of every changed field are in the audit chain.
- **Time accounts:** the account begins with the first schedule; before that nothing counts except bookings, which are always included. Per day the difference is actual minus target hours; the current day only counts once it is over (`counted`), unless `account_counts_today` is set. `balance_seconds` is the balance now, `opening_seconds` and `closing_seconds` those before and after the period. Days follow the time zone of the person the account belongs to. With `entries` an entry belongs to the day on which it starts, running timers do not count; with `clock` working time between stamps is split at midnight and counts once the next stamp is made. Balances are never stored: later changes to times, schedules or the source apply to the past as well. Bookings cannot be dated in the future (422 `in_future`) nor changed. Whoever has `ManageHours` needs `DecideOwn` as well to change their own account; the same goes for the leave account.
- **Days off in the time account:** public holidays and approved absences reduce the target hours of a day (`target_seconds`; `agreed_seconds` is what the schedule says) by a half or the whole. Work on such a day counts in full. `time_in_lieu` leaves the target hours as they are, so the balance goes down. Every day names its `holiday` and its `absences`. Like everything in the account this is calculated anew each time: later changes apply to the past as well.
- **Public holidays:** `holidays` in the settings lists the codes that apply; preset are the 13 statutory holidays according to § 7 (2) ARG ([USP](https://www.usp.gv.at/mitarbeiter/arbeitszeit/woechentliche-ruhezeit-und-feiertagsruhe.html)), calculated for 2000 to 2099. Good Friday can be chosen in addition (`good_friday`) but is not a statutory holiday, so work on it causes no warning. 24 and 31 December and the days of the patron saints of the federal states are added as days off of the tenant, once or every year; one from 29 February falls on 1 March in other years.
- **Absences:** at most 366 days, `half_day` only for a single day and if `absence_half_days` is set. What needs no approval and everything entered by someone who could approve it applies at once (`approved`), the rest starts as `requested`. `absence_approval` and, for sick leave, `sick_approval` say what needs approval. Everyone may cancel their own open requests, and approved absences other than sick leave if they need no approval. Rejecting, and cancelling for other people, needs a reason. Only `requested` can be approved or rejected, only `requested` and `approved` cancelled (otherwise 409 `absence_closed`). Absences must not overlap (409 `absence_overlap`), except for two half days and for sick leave during leave. Sick leave takes no `note`, so that no diagnosis is stored (422 `invalid_value`). `days` are the working days it costs.
- **Colleagues' absences:** without `ViewTeam` a member sees who is away and when: only approved absences of active members, with `name`, `from`, `to`, `half_day` and `status`. `kind` is `null` unless `absence_kinds_public` is set, because sick leave is health data. Notes, days, decisions and leave accounts of others are never included.
- **Leave:** counted in working days, that is days with target hours, or those of `work_week` without a schedule. Public holidays cost nothing. Sick leave of more than `leave_sick_days` (3) calendar days in a row gives the leave back (§ 5 UrlG). A leave year begins on `valid_from` and on every anniversary, until the next entitlement; it is granted in full on its first day. What is left is carried over and by default never lapses by itself, because lapsing depends on the employer's notice (ECJ C-120/21); it is deducted by a booking. With `leave_carry_years` it lapses that many years after the end of its leave year (`lapsed_days`); the oldest leave is used up first. `left_days` = carried + granted + booked − taken − planned − lapsed. Requests may exceed what is left and whoever approves sees the balance; without `leave_overdraw` they are refused (422 `leave_exceeded`), open requests included, also when entered by someone who could approve them. Leave before the first entitlement does not count. Days are multiples of 0.5; bookings cannot be dated in the future (422 `in_future`) nor changed.
- **Warnings:** `rule` is `daily_max`, `break`, `daily_rest`, `sunday`, `rest_day` (another day of `rest_days`), `holiday` (with the code of the `holiday`), `weekly_max`, `weekly_rest` or `weekly_average`. `minutes` is what was recorded (`null` for `weekly_rest`), `limit_minutes` what is allowed or demanded (`null` for work on days off), `after_hours` for `break` the hours of work from which one is due. `day` is the first day of the working day, for `weekly_max` the day on which the limit was passed, for `weekly_rest` and `weekly_average` the Sunday of the week. `people` lists everyone covered with `checked`; kiosk accounts are left out. Days follow the time zone of the person the warning is about. Warnings are never stored: later changes to times, absences or limits apply to the past as well. The rules are in [COMPLIANCE.md](COMPLIANCE.md).
- **Working-time record:** `days` contains every day up to today at the latest; a period that begins in the future is refused (422 `in_future`). `work` and `breaks` are times of day `HH:MM:SS` in the time zone of the person, an end at midnight is `24:00:00`. `week_seconds` is set on Sundays and on the last day and counts the whole week, also outside the period. `rest_work` is the part of the work that lies in the weekly rest (`rest_days`, from `rest_start_hour` on the day before) or on a statutory public holiday, `kinds` what was done according to the time entries. `running` says whether times were left out because they are still running. `approval` is `{by, day}` if the period is exactly one approved month. Files follow `Accept-Language` as in the reports; every CSV and PDF is recorded in the audit chain with its SHA-256 (`work_record.export`). The `kind` of an absence is `null` without `record_absence_kinds`, the PDF has no lines for signatures without `record_signatures`. The rules are in [COMPLIANCE.md](COMPLIANCE.md).
- **Submitting and approving:** `status` is `open`, `submitted`, `approved`, `rejected` or `reopened`; withdrawing leads back to `open`. A month can be submitted once it is over in the time zone of the person (422 `month_not_over`), nothing of it is still running, neither a timer nor a stamp (409 `still_running`), and no absence request in it is undecided (409 `absence_undecided`). Rejecting and reopening need a reason. If the month has another status by now: 409 `timesheet_state`. Every submission is kept. `seconds` are calculated anew from the basis of the time accounts, `empty` says that there is neither work nor an absence, `over` that the month can be submitted.
- **Locked months:** as long as a month is `locked`, that is `submitted` (unless `lock_on_submit` is off) or `approved`, nobody can add, change or void time entries or add, decide on or cancel absences that touch it, not even in part (409 `period_locked`); corrections need the month to be rejected, withdrawn or reopened first. New stamps never fall into it because it is over. Without a submission nothing is locked. **Not locked:** target hours, bookings, holidays and settings, which only owners, administrators and whoever has `ManageHours` change and which are in the audit chain; they can still change the balance of a locked month.
- **Reports:** `from` and `to` are days (`YYYY-MM-DD`), both included and mandatory. An entry belongs to the day on which it starts, in the time zone of the person's profile; weeks start on Monday. Further filters: `user_id`, `client_id`, `project_id`. Without `user_id` a report covers everyone if the role has `ViewTeam`, otherwise only the person asking. Voided entries and running timers do not count; `running` says how many timers were left out. Durations are whole seconds per entry, so that the lines add up to the total.
- **Rates:** the most specific rate counts: task, then project, person and organisation. Each applies from `valid_from` until the next one for the same subject; what matters is the day on which the entry starts, in the time zone stored with the entry. `cents: null` ends a rate of its own, so that the next general one applies; the field has to be named. Cost rates only exist for the organisation and for people (otherwise 422 `invalid_value`). `currency` is one of `EUR`, `CHF`, `CZK`, `DKK`, `GBP`, `HUF`, `NOK`, `PLN`, `RON`, `SEK`, `USD`; changing it converts nothing.
- **Amounts in reports:** `money=amounts` (`ViewAmounts`) adds `amount_cents` and `unrated_seconds`, the billable time without a rate, `money=costs` (`ManageRates`) also `cost_cents` and `uncosted_seconds`; single entries get `rate_cents`, `amount_cents` and `cost_cents`, `null` without a rate. Without the right: 403. Only billable entries have an amount, all entries have costs. Every entry is rounded to whole cents, so that the lines add up to the total. Amounts are never stored: rates set for the past apply to existing entries, also in locked months. `billable=true` or `false` limits a report to billable or other entries; everyone may use it.
- **Budgets:** `percent` is what has been used, rounded down; `state` is `ok`, `warning` from `budget_warn_percent` on or `exhausted` from 100. All entries of the project that are over count, whoever they belong to, for hours only the billable ones with `budget_billable_only`; an amount follows from the hourly rates as in reports, and `unrated_seconds` names billable time without a rate. Entries count from the later of `starts_on` and the first day of the current calendar month or year (`since`, `null` for all); the current period follows the time zone of the organisation, the day of an entry its own. What is left of a month is not carried over. Budgets are never stored as used: later changes to times or rates count at once. They block nothing. Archived projects are left out and cannot be given a budget (422 `archived`).
- **Emails about budgets:** with `budget_mail` active members with `ManageProjects` are told once per threshold, budget and period, about amounts only those with `ViewAmounts`. Whoever passes both thresholds at once hears of the higher one. A changed budget counts as a new one.
- **Overview:** `state` is `working`, `break`, `away` (approved absence for the whole day) or `out`, always as of now, whatever `week` says, and `null` for former members, who are only listed in weeks with hours of theirs. It follows `presence_source`: with `both` a stamp or a running timer is enough, but a stamped break hides the timer. `since` says since when someone is working or on a break, otherwise when they were last there if that was today. `timer` describes the running timer, `day_off` says that today is no working day of the person. `target_seconds` is that of the whole week without days off (`null` without a schedule), `actual_seconds` the finished time as in the time account, `running_seconds` what is still running on top; a timer belongs to the week in which it was started, working time between stamps is split. Without `ViewTeam` there are only `user_id`, `name`, `state` and `absence` of active members, with `kind` only if `absence_kinds_public` is set.
- **Report formats:** `format=json` (default), `csv` or `pdf`; the files follow `Accept-Language`. CSV is UTF-8 with a byte order mark and ISO dates; the separator is `;` with a decimal comma, in English `,` with a decimal point. Texts that a spreadsheet would run as a formula start with `'`. JSON shows at most 1,000 single entries (`total.entries` has the full number). More than 20,000 lines are refused with 422 `report_too_large`. CSV and PDF exports are recorded in the audit chain (`report.export`).
- **Archiving:** `archived: true` hides master data and blocks it for new references (422 `archived` for projects, otherwise `invalid_reference`); existing entries keep it, `false` brings it back. Projects of an archived client stay active. Nothing is deleted.
- **Members:** nobody can change their own membership (409 `own_membership`); only an owner changes an owner. Role and status take effect with the next request. A running timer keeps running when a member is disabled and has to be ended with `PATCH`.
- **Invitations:** valid for 7 days and once; a new invitation to the same address replaces the open one. It is only valid while the inviting person may still assign the role (otherwise 422 `invitation_invalid`). If the address already has an account: 409 `account_exists`, then sign in and use `/me/invitations/accept`; the address has to match (403 `invitation_email`). Accepting counts towards the sign-in rate limit.
- **Delivery of invitations:** `email` is the default if email is set up, otherwise `link`. With `email` the token goes only to the invited address and is not in the response. `email` without M-Con: 422 `mail_disabled`. Revoking cancels a message that has not been sent yet.
- **Password reset:** the answer is the same and takes the same time whether or not the account exists. At most three links per account and hour, each valid for 60 minutes; using one invalidates the others. Expired, used or unknown: 422 `reset_invalid`; a password that is too weak (422 `weak_password`) does not use up the link. A lock after failed attempts is removed, the second factor stays. Both calls count towards the sign-in rate limit.
- Body at most 64 KiB, only `application/json`.

### Settings

All fields can be changed on their own; unknown fields are refused (400 `invalid_json`), as are values outside the range (422 `invalid_value`). The defaults are what applied before 0.2.22. Everyone who tracks time can read them.

| Field | Default | Meaning |
|-------|---------|---------|
| `require_project`, `require_task`, `require_description` | `false` | mandatory for time entries |
| `location_stamping` | `false` | allow a location with stamps |
| `timer_reminder_hours` | `null` | 1 to 24: remind of a running timer by email |
| `work_week` | 480 × 5, 0, 0 | usual minutes from Monday to Sunday; working days of everyone without a schedule, suggestion for new ones |
| `day_start` | 480 | usual start in minutes after midnight; new times in the timesheet begin here |
| `rest_days` | `[7]` | weekdays of the weekly rest, 1 is Monday |
| `rest_start_hour` | 13 | hour of the day before at which the weekly rest begins; 24 is not before midnight |
| `holidays` | the 13 statutory ones | codes of the public holidays that apply |
| `absence_kinds_public` | `false` | colleagues see the kind of an absence |
| `absence_approval`, `sick_approval` | `true`, `false` | whether absences and sick leave need approval |
| `absence_half_days`, `leave_overdraw` | `true` | allow half days; allow more leave than is left |
| `leave_carry_years` | `null` | 0 to 10: leave lapses this many years after its leave year |
| `leave_sick_days` | 3 | 0 to 30: longer sick leave gives leave back |
| `time_account_source` | `entries` | or `clock` |
| `account_counts_today` | `false` | the balance includes the current day |
| `labour_rules` | `AT` | or `none` |
| `max_daily_hours`, `max_weekly_hours`, `max_average_hours`, `average_weeks`, `break_after_hours`, `min_break_minutes`, `min_break_part_minutes`, `min_daily_rest_hours`, `min_weekly_rest_hours`, `warn_days_off` | statutory | limits for the warnings, see [COMPLIANCE.md](COMPLIANCE.md) |
| `lock_on_submit` | `true` | a month is locked from its submission on, otherwise from its approval on |
| `record_signatures`, `record_absence_kinds` | `true` | content of the working-time record |
| `budget_warn_percent` | 80 | 1 to 99: warn when this share of a budget is used, `null` for only when all of it is |
| `budget_billable_only` | `false` | only billable time counts towards budgets in hours |
| `budgets_public` | `false` | members see the budgets in hours and what everyone together has used |
| `budget_mail` | `true` | tell everyone who manages projects by email; without M-Con nothing is sent |
| `presence_source` | `both` | what says that someone is present: `clock` (stamps), `timer` or `both` |
| `presence_public` | `false` | members see who is present, on a break or away right now, without times and hours |
| `calendar_step` | 15 | minutes to which times snap when they are dragged in the calendar: 1, 5, 6, 10, 15, 30 or 60. Only a help of the interface; the API accepts any time |
| `manager_rights` | `correct_team`, `decide_team`, `manage_projects` | see [SECURITY.md](SECURITY.md), section 3 |
| `accountant_rights` | `view_amounts` | likewise |
| `currency` | `EUR` | of all rates |

## Resources (plan, excerpt)

| Method | Path | Purpose |
|--------|------|---------|
| `POST` | `/auth/login` | password sign-in (+ TOTP), ALTCHA after failed attempts |
| `POST` | `/auth/webauthn/begin` · `/auth/webauthn/finish` | passkey sign-in |
| `POST` | `/auth/logout` | end the session |
| `GET` | `/me` | own profile, roles, settings |
| `GET/POST` | `/orgs/{org}/timesheets` · `/{id}/submit` · `/{id}/approve` · `/{id}/reject` | approvals |
| `GET/POST/DELETE` | `/orgs/{org}/api-tokens` | API tokens |
| `GET/POST/DELETE` | `/orgs/{org}/webhooks` | webhooks |
| `POST` | `/devices/register` | device registration (public key, attestation) |
| `POST` | `/sync/events` | offline events (batch, signed) |
| `GET` | `/sync/changes?since=…` | changes for apps |
| `POST` | `/hooks/acme` | incoming secure-acme-dns webhook (internal only) |

Admin port (loopback): `/healthz`, `/readyz`, `/version`, `/metrics`, `/admin/v1/…`.

## Sync event (mobile)

```json
{
  "device_id": "0194…-…",
  "seq": 4711,
  "type": "clock_in",
  "client_time": "2026-12-19T07:58:12+01:00",
  "monotonic_ms": 123456789,
  "payload": {"project_id": null, "location": null},
  "sig": "base64(ECDSA-P256-SHA256 over canonical JSON without sig)"
}
```

The server answers each event with `accepted`, `duplicate` or `conflict` (+ reason).

## MCP

`ppc-timed` provides a **Model Context Protocol server** at `/mcp`
(transport "Streamable HTTP"). Authentication by API token with
scopes; every tool use is audited.

| Tool | Scope | Description |
|------|-------|-------------|
| `time_entries_query` | `time:read` | entries by period/project/user |
| `report_summary` | `reports:read` | grouped totals |
| `timer_status` | `time:read` | running timer |
| `timer_start` / `timer_stop` | `time:write` | control the timer |
| `time_entry_create` | `time:write` | manual entry (with a confirmation hint) |
| `projects_list` | `projects:read` | projects/tasks |
| `time_off_balance` | `timeoff:read` | holiday account |

Limits: at most 1,000 entries per response, no mass exports, no
administrative functions (roles, tokens) via MCP. The MCP specification version
is fixed when implementation starts and shown in `/version`.
