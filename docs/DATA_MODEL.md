<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Data model (draft)

All tables have `id` (UUIDv7, type `uuid`), `created_at`, `updated_at` (`timestamptz`) and —
except global tables — `organization_id`. Foreign keys are enforced.

```text
organization 1─* membership *─1 user
organization 1─* client 1─* project 1─* task
organization 1─* tag *─* time_entry
project 1─* project_member *─1 user
user 1─* time_entry *─1 project/task
user 1─* clock_event                 (in/out/break, raw data)
user 1─* timesheet
user 1─* absence
user 1─* leave_entitlement
user 1─* leave_booking
user 1─* work_schedule
user 1─* time_account_booking
organization 1─* company_holiday
project 1─0..1 project_budget 1─* budget_notice
organization 1─* rate *─0..1 user/project/task
user 1─* device 1─* sync_event
organization 1─* api_token, webhook, webhook_delivery
global: session, webauthn_credential, totp_secret, audit_log, mail_outbox, password_reset, schema_migrations
```

## Core tables

| Table | Important fields | Notes |
|-------|------------------|-------|
| `organization` | name, status, time_zone, location_stamping, require_project, require_task, require_description, timer_reminder_hours, time_account_source, holidays, labour_rules and its limits, currency, the rules since schema 0012 | mandatory fields since schema 0005, reminder since 0006 (`NULL` = never), basis of the time accounts (`entries`/`clock`) since 0007, public holidays since 0008 (since 0012 a list of codes), working-time rules since 0009; `membership.labour_rules` switches them off for a person; currency of all rates since 0011; working week, rest days, rules for absences, accounts, approval and record, `manager_rights` and `accountant_rights` since 0012; rules for budgets since 0013, `presence_source` and `presence_public` since 0014, `calendar_step` since 0015 ([API.md](API.md#settings)) |
| `user` (`app_user`) | email (unique, case-insensitive), name, locale, tz, status | credentials separate in `user_credential` |
| `user_credential` | password_hash (Argon2id PHC), failed_logins, locked_until, totp_secret_enc, totp_enabled_at, totp_last_step | RLS: visible only with the person's `ppc_time.user_id` (since 0.2.0) |
| `user_session` | token_sha256, csrf_sha256 (browser only), kind (`web`/`app`), expires_at, idle_secs, last_seen_at, client_ip, user_agent, revoked_at | only hashes of the tokens; RLS by token hash or own person (since 0.2.0) |
| `membership` | user_id, organization_id, role, labour_rules, pin_hash, nfc_tag_hash | role per organisation |
| `invitation` | email, role, token_sha256, invited_by, expires_at, accepted_at, accepted_user_id, revoked_at | only the hash of the token; at most one open invitation per e-mail and tenant (since 0.2.3) |
| `project` | client_id, name, color, billable, visibility, archived_at | |
| `time_entry` | user_id, project_id, task_id, description, start_at, end_at, tz, billable, source (`web`/`app`/`kiosk`/`api`/`mcp`/`import`), voided_at, void_reason | end `NULL` = running timer (max. 1 per user) |
| `clock_event` | user_id, type, server_time, client_time, device_id, location (optional: lat, lon, accuracy_m; only if the tenant allows it), sig | immutable; working time is calculated from it |
| `timesheet` | user_id, month, status (`submitted`/`approved`/`rejected`/`withdrawn`/`reopened`), submitted_by, submitted_at, decided_by, decided_at, decision_reason | since schema 0010; one row per submission, at most one per month is `submitted` or `approved` and locks it (`submitted` only with `lock_on_submit`); a month without a row is open |
| `absence` | user_id, kind (`vacation`/`sick`/`time_in_lieu`/`special`), status (`requested`/`approved`/`rejected`/`cancelled`), from_day, to_day, half_day, note, created_by, decided_by, decided_at, decision_reason | since schema 0008; never deleted; a constraint keeps notes off sick leave |
| `leave_entitlement` | user_id, valid_from, half_days, removed_at | since schema 0008; leave per year, repeated on every anniversary until the next one; replaced ones are kept |
| `leave_booking` | user_id, day, half_days, reason, created_by | since schema 0008; immutable, corrected by a counter-booking |
| `company_holiday` | day, name, half_day, yearly, last_year, removed_at | since schema 0008; days off in addition to the public holidays, which are calculated; since 0012 also every year from `day` up to `last_year` |
| `work_schedule` | user_id, valid_from, minutes (Monday to Sunday), removed_at | since schema 0007; applies until the next one; the first one opens the time account; replaced ones are kept |
| `time_account_booking` | user_id, day, minutes, reason, created_by | since schema 0007; immutable, corrected by a counter-booking |
| `rate` | kind (`hourly`/`cost`), scope (`organization`/`person`/`project`/`task`), user_id, project_id or task_id, valid_from, cents (`NULL` = no rate of its own), created_by, removed_at | since schema 0011; applies until the next one for the same subject; replaced ones are kept |
| `project_budget` | project_id, minutes, cents (`NULL` = no budget of this kind), period (`total`/`month`/`year`), starts_on | since schema 0013; what is used is always calculated |
| `budget_notice` | project_id, measure (`hours`/`amount`), budget, percent, since | since schema 0013; which emails about budgets are done |
| `device` | user_id, public_key (SPKI), platform, attestation, last_seq, revoked_at | |
| `audit_log` | seq, ts, actor, action, entity, entity_id, before_hash, after_hash, prev_hash, hash | append-only, a trigger prevents UPDATE/DELETE |
| `mail_outbox` | kind (`invitation`/`password_reset`/`timer_reminder`/`budget`), reference_id, body_enc, status, attempts, next_attempt_at, expires_at, mcon_id, last_error | since schema 0006; body encrypted and only present while queued; one message per occasion; deleted after 90 days |
| `password_reset` | user_id, token_sha256, expires_at, used_at | since schema 0006; only the hash of the token |

## Rules

- At most one running timer per user (partial index `WHERE end_at IS NULL`).
- Overlapping entries of the same user are forbidden, checked in the service under a lock per person (since 0.2.3; an exception per tenant is planned).
- Amounts are always calculated from the rate that is valid on the day of the entry (since schema 0011), not from a copy in the entry. A new rate from a later day on therefore does not alter old reports; one for the past does so on purpose. `time_entry.rate_cents` and `currency` from schema 0001 are unused.
- The time account is always calculated (`crates/server/src/worktime.rs`), day by day; no balance is stored. The same goes for holidays, days of leave and what is left of them (`crates/server/src/leave.rs`) and for warnings (`crates/server/src/labour.rs`).
- Amounts of money in whole cents; one ISO 4217 currency per organisation.
- Context per transaction (always `set_config(…, true)`, valid only until the end of the transaction): `ppc_time.org_id` (tenant), `ppc_time.user_id` (signed-in person), `ppc_time.login_email` (only during sign-in), `ppc_time.session_token` (hash of the presented token), `ppc_time.invite_token` (hash of the presented invitation token), `ppc_time.reset_token` (hash of the presented password reset token), `ppc_time.mail_worker` (only while the service works on the outbox), `ppc_time.audit_system` (tenant-less audit chain).
- Audit chain: `hash = SHA-256(prev_hash ‖ canonical JSON)` per tenant and for sign-ins; check with `ppc-time-ctl audit verify`.
- Every tenant table has row-level security on `organization_id` ([ADR-0006](adr/0006-multi-tenancy.md)); unique indexes start with `organization_id`.
