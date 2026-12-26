<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Changelog

All notable changes to PPC-Time are documented here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
versioning follows [Semantic Versioning](https://semver.org/) (see [docs/VERSIONING.md](docs/VERSIONING.md)).
Up to 0.2.4 the product was called PPC-Stechuhr; older entries use the names of that time.

## [Unreleased]

## [0.2.25] - 2026-12-26

### Added

- Calendar on a tab next to the timesheet: time entries as blocks in the colours of their projects, by day, work week or week, with stamps, public holidays and absences beside them. Click or draw in free time to add time, drag entries to move them, drag their edges to change start and end; on touch screens press and hold first. A move can be undone. Locked months stay locked, and managers see and correct the times of others with a reason ([docs/WEB.md](docs/WEB.md)).
- `calendar_step` in the rules of the organisation: the minutes to which dragging snaps, 15 by default ([docs/API.md](docs/API.md#settings)).

### Changed

- Schema 0015: setting for the calendar. Older versions do not start with it.

## [0.2.24] - 2026-12-25

### Added

- Overview for managers and accounting: who is present, on a break, away or not there right now and since when, with the running timer; hours of the week against the target hours per person; hours and billable share per project; open requests, submitted months, warnings of the week and tight budgets with links ([docs/WEB.md](docs/WEB.md)).
- Rules for the overview per organisation: whether stamps, timers or both say that someone is present, and whether members see who is there, without times and hours ([docs/API.md](docs/API.md#settings)).
- `/orgs/{org}/overview` ([docs/API.md](docs/API.md)).

### Changed

- `/me` can name the right `view_presence`.
- Schema 0014: settings for the overview. Older versions do not start with it.

## [0.2.23] - 2026-12-25

### Added

- Budgets per project on a tab next to the reports: hours, an amount or both, for the whole project or anew every month or year, optionally counting only from a day on. Bars show what is used and what is left; the list of projects names the percentage and sets budgets as well ([docs/WEB.md](docs/WEB.md)).
- Budgets are marked as almost used up from 80 % on and as used up from 100 % on. If email is set up, everyone who manages projects gets a message for each. A budget blocks nothing.
- Rules for budgets per organisation: the percentage, whether only billable hours count, whether members see the budgets in hours, emails on or off ([docs/API.md](docs/API.md#settings)).
- Budgets as an amount are only visible to those who see amounts ([docs/SECURITY.md](docs/SECURITY.md)).
- `/orgs/{org}/budgets` ([docs/API.md](docs/API.md)).

### Changed

- `/me` can name the right `view_budgets`.
- Schema 0013: budgets. Older versions do not start with it.

## [0.2.22] - 2026-12-25

### Added

- Page "Rules" for owners and administrators: usual working hours per weekday, rest days, usual start of work, which public holidays apply (Good Friday can be added), and rules for absences, time accounts, working-time limits, approval and the working-time record. The presets are what applied before ([docs/API.md](docs/API.md#settings)).
- Rights of managers and accounting can be set per organisation, for example who corrects times, approves, sets target hours or sees amounts ([docs/SECURITY.md](docs/SECURITY.md)).
- Days off of the organisation can come back every year.
- Leave can lapse after a number of years, and requests for more leave than is left can be refused.

### Changed

- Everyone in an organisation sees who is away and when. The kind of absence, for example sick leave, stays hidden from colleagues unless the organisation switches it on.
- `public_holidays` in the settings became `holidays`, a list of codes. `/me` names the `rights` of every membership; months have `locked`, warnings about breaks `after_hours`.
- Schema 0012: the rules of the organisation. Older versions do not start with it.

## [0.2.21] - 2026-12-25

### Added

- Hourly rates on a tab next to the reports: a default for everyone and rates for people, projects and tasks, each from a day on. The most specific one counts. Entries that already exist get their amount as soon as a rate covers their day ([docs/WEB.md](docs/WEB.md)).
- Cost rates for everyone or per person, and the surplus that is left over.
- Reports show amounts, and on request costs and surplus, also in the PDF and CSV files. They name billable time without a rate and can be limited to billable or other entries.
- Hourly rates and amounts are only visible to owners, administrators and accounting, cost rates only to owners and administrators ([docs/SECURITY.md](docs/SECURITY.md)).
- `/orgs/{org}/rates`, `money` and `billable` in the reports, `currency` in the settings ([docs/API.md](docs/API.md)).

### Changed

- Schema 0011: rates and the currency of the organisation. Older versions do not start with it.

## [0.2.20] - 2026-12-25

### Added

- Approval on a tab next to the warnings: members submit a month once it is over, managers approve or reject it with a reason. Submitted and approved months are locked; to correct something, the month has to be opened again with a reason. Nothing is locked without a submission ([docs/WEB.md](docs/WEB.md)).
- The working-time record names who approved the month and when.
- `/orgs/{org}/timesheets` ([docs/API.md](docs/API.md)).

### Changed

- Schema 0010: submitted months. Older versions do not start with it.

## [0.2.19] - 2026-12-25

### Added

- Working-time record per person on a tab next to the reports: start, end and breaks of every day, totals per week, public holidays and absences, and a table of the work during the weekend and public holiday rest. It can be saved as a PDF with lines to sign on or as CSV; members get their own, owners, administrators, managers and accounting that of everyone ([docs/COMPLIANCE.md](docs/COMPLIANCE.md)).
- `/orgs/{org}/work-records/{user_id}` ([docs/API.md](docs/API.md)). The checksum of every file handed out is in the audit log.

## [0.2.18] - 2026-12-25

### Added

- Warnings according to the Austrian Working Hours Act (AZG) and Rest Act (ARG): daily and weekly maximum, average of 48 hours in every period of 17 weeks, breaks, daily and weekly rest, work on Sundays and public holidays. They have a tab of their own and appear above the time entries of the week; nothing is blocked ([docs/COMPLIANCE.md](docs/COMPLIANCE.md)).
- Organisation settings for the limits that a collective or works agreement may change. The check can be switched off for the organisation or for people the acts do not apply to.
- `/orgs/{org}/warnings` and further fields in the settings ([docs/API.md](docs/API.md)).

### Changed

- Schema 0009: limits per organisation, check per member. It is switched on with the statutory values for everyone, also for the past. Older versions do not start with it.

## [0.2.17] - 2026-12-25

### Added

- Absences on a tab next to the time account: request holiday, time in lieu or special leave, report sick leave, half days included. Managers approve or reject with a reason and enter absences for others; owners and administrators need no approval ([docs/WEB.md](docs/WEB.md)).
- Holiday entitlement per person and year, with holiday left, taken and planned; days can be booked by hand, for example those brought along.
- The statutory public holidays of Austria are entered; organisations can switch them off and add their own days off, whole or half.
- `/orgs/{org}/absences`, `/orgs/{org}/leave-accounts`, `/orgs/{org}/holidays` and `public_holidays` in the settings ([docs/API.md](docs/API.md)).

### Changed

- Time account: public holidays and approved absences reduce the target hours, also for the past; time in lieu lowers the balance. Whoever offset holidays or absences by a booking until now has to take it back with a counter-booking.
- Schema 0008: absences, holiday entitlement and bookings, own days off. Older versions do not start with it.

## [0.2.16] - 2026-12-25

### Added

- Time account on a tab next to the timesheet: agreed hours per weekday and person, target and actual hours per day, and the balance with overtime or missing hours. Owners, administrators, managers and accounting see the balances of everyone, members their own ([docs/WEB.md](docs/WEB.md)).
- Owners and administrators set the target hours, valid from a day on, and book hours by hand with a reason, for example an opening balance or overtime paid out. Both are recorded in the audit log.
- Organisation setting: target hours are compared with the time entries (default) or with the stamps.
- `/orgs/{org}/time-accounts` and `time_account_source` in the settings ([docs/API.md](docs/API.md)).

### Changed

- Schema 0007: target hours, bookings and the basis of the time accounts. Nothing changes for people without target hours. Older versions do not start with it.

## [0.2.15] - 2026-12-25

### Added

- Emails through M-Con, off until `[mail]` and `mcon_secret` are configured ([docs/INTEGRATIONS.md](docs/INTEGRATIONS.md), section 3):
  - Invitations go directly to the invited address; the list shows whether they arrived. Passing on a link remains possible.
  - "Forgotten password?" on the sign-in page sends a link that is valid for one hour.
  - One reminder per timer that runs longer than 10 hours; the organisation settings change the limit or switch it off.
- `ppc-time-ctl mail test --to …` checks the connection to M-Con.
- `/auth/options`, `/auth/password-reset`, `/auth/password-reset/confirm`, `/hooks/mcon` ([docs/API.md](docs/API.md)).

### Changed

- Schema 0006: outbox, password resets and the limit for the reminder. Older versions do not start with it.
- New dependencies `rustls` and `tokio-rustls` with `ring`, only for the connection to M-Con ([docs/DEPENDENCIES.md](docs/DEPENDENCIES.md)).

## [0.2.14] - 2026-12-25

### Added

- Organisation settings in the web interface for owners and administrators: project, task and description can be made mandatory, and the location stamp can be allowed without access to the database ([docs/WEB.md](docs/WEB.md)).
- `GET` and `PATCH /orgs/{org}/settings`; every change is recorded in the audit log. Entries that lack a mandatory field are refused with 422 `missing_field` ([docs/API.md](docs/API.md)).

### Changed

- Schema 0005: mandatory fields per organisation, all off at first.

## [0.2.13] - 2026-12-25

### Added

- Owners, administrators and managers can add times for other people: choose the person on the time tracking page, then "Add time". A reason is mandatory and is recorded in the audit log together with who entered it ([docs/WEB.md](docs/WEB.md)).
- `POST /orgs/{org}/time-entries` accepts `user_id` and `reason` ([docs/API.md](docs/API.md)).

## [0.2.12] - 2026-12-25

### Added

- Weekly timesheet: a table of projects and days in which the hours of a week can be entered directly, on a tab next to the time tracking page. Every cell is saved at once; new hours are placed in the free time of the day from 08:00 on ([docs/WEB.md](docs/WEB.md)).

## [0.2.11] - 2026-12-25

### Added

- Reports: hours by person, client, project, task, week or day, optionally with a second level, or as single entries; filtered by period, person, client and project. Managers, administrators and accounting see everyone, members see themselves ([docs/WEB.md](docs/WEB.md), [docs/API.md](docs/API.md)).
- Export of every report as PDF and as CSV that spreadsheets open directly, in the language of the person. Each export is recorded in the audit log.
- `GET /orgs/{org}/reports/summary` and `/reports/detailed` with `format=json|csv|pdf`.
- The PDF writer is part of PPC-Time and needs no library. It embeds the font Roboto 2.138 (Apache-2.0), the first third-party file in the program ([docs/DEPENDENCIES.md](docs/DEPENDENCIES.md)).

### Changed

- Project plan: all functions from the Clockify comparison are decided; ten come next. The kiosk terminal, invoices, expenses, scheduling and OIDC, among others, are no longer planned ([docs/PLAN.md](docs/PLAN.md)).

## [0.2.10] - 2026-12-25

### Fixed

- `ppc-time-install` and `deploy/setup-web` restart Seda instead of reloading it, and `ppc-time-install` checks that Seda serves the new files. After a reload Seda kept the old web interface without an error.

## [0.2.9] - 2026-12-25

### Added

- `ppc-time-ctl org list` and `ppc-time-ctl user list [--org]` show organisations with their IDs and accounts with role and state.
- `ppc-time-ctl user disable` ends all sessions and blocks the sign-in; `user enable` reverses it. Recorded times are kept. A warning appears if an organisation has no active owner any more.
- The language can be switched in the header of every page, also before signing in and on invitations; until now the list was only below the sign-in form and in the settings.
- The member list of the API and the web interface shows accounts disabled by operations (`account_disabled`).

### Changed

- `ppc-time-ctl user add` needs no `--org` if there is only one organisation.
- Schema 0004: read-only overview across tenants, only for the owner role; the service role gains nothing.

## [0.2.8] - 2026-12-25

### Fixed

- `deploy/setup-web` creates `/var/www` if it is missing and reports a missing `rsync` or `curl` before it changes anything.
- The SeDat example sets the security headers for the web interface; without them the browser blocks location stamps.

## [0.2.7] - 2026-12-25

### Added

- `deploy/setup-web` adds the Seda site for the web interface on 127.0.0.1:8006 once and restores the previous Seda configuration if a check fails ([docs/DEPLOY_KMBHELP.md](docs/DEPLOY_KMBHELP.md), part F).
- `ppc-time-install` also updates the web interface if it is set up.

### Fixed

- The SeDat example routes for `/api/` and `/mcp` need `strip_prefix = false`.

## [0.2.6] - 2026-12-25

### Changed

- The GitHub repository is now called `ppc-time`; links, clone address and `deploy/rename-from-stechuhr` follow.
- On kmbhelp the web interface uses port 8006 instead of 8004. The documentation states that SeDat also needs the route `/api/` to 8720.
- `deploy/rename-from-stechuhr` checks access to the repository before it changes anything; the runbook describes a read-only deploy key for a private repository.

## [0.2.5] - 2026-12-25

### Changed

- **BREAKING:** the product is now called **PPC-Time**, and all technical names follow: programs `ppc-timed` and `ppc-time-ctl`, crates, `/etc/ppc-time/ppc-time.toml`, directories, system accounts, systemd unit, database `ppc_time` with its roles, functions and context variables, environment variables `PPC_TIME_*`, metrics `ppc_time_*`, cookie `__Host-ppc_time_session`. REST paths and fields were already in English and are unchanged.
- **BREAKING:** existing installations are converted once with `deploy/rename-from-stechuhr`; data, accounts and `data_key` are kept ([docs/DEPLOY_KMBHELP.md](docs/DEPLOY_KMBHELP.md), part E). Browser sessions have to sign in again.
- Documentation, changelog, configuration templates, scripts and code comments are in English only; `docs/en/` was merged into `docs/`, and the ADR files have English names. The 22 languages of the program are unchanged.
- The application address is `https://time.ppc.at` on the host `kmbhelp.kmbcloud.at`.

### Added

- `ppc-time-ctl migrate` converts databases from up to 0.2.4 to the new names in one transaction.
- German help texts of the programs moved to `i18n/ops/de.json`.

### Removed

- Configuration templates in two languages; `--resetconfig` always writes the English template.

## [0.2.4] - 2026-12-23

### Added

- Web interface as a PWA under `web/` ([docs/WEB.md](docs/WEB.md)), without third-party libraries: sign-in with second factor, clock in/break/clock out with a day strip, timer, time entries per week (add later, change, void, continue), correcting other people's times with a reason, projects with tasks, clients, tags, members, invitation links, password and TOTP setup with a QR code. For phone and desktop, light and dark. Not yet deployed on kmbhelp.
- 78 interface texts in all 22 languages (20 of them as drafts).
- Service worker for starting without a network; personal data is not cached.
- `scripts/web-dev.mjs`: development server with the security headers of production.

### Changed

- `scripts/bump-version.sh` and `scripts/check-version.sh` also maintain and check the version in `web/sw.js`.

## [0.2.3] - 2026-12-23

### Added

- Add time entries later (`POST /time-entries`), change them (`PATCH /time-entries/{id}`) and void them (`POST /time-entries/{id}/void`). Voiding and changes to other people's entries need a reason; overlaps and times in the future are rejected. `include_voided=true` shows voided entries.
- New permission `CorrectTeam` (owner, admin, manager) for corrections to other people's entries.
- Create, change and archive clients, tasks and tags; change and archive projects and assign clients; tags on timers and time entries.
- Members: change role and status, invite, revoke and accept invitations, with a new or an existing account. The inviting person passes on the token themselves until email is sent through M-Con ([docs/SECURITY.md](docs/SECURITY.md)).
- For changes, the audit chain contains the old and new value per field.
- Schema 0003: `invitation`, context variable `stechuhr.invite_token`. The update needs `stechuhr-ctl migrate` (`stechuhr-install` does this).
- Twelve new error texts in all 22 languages (20 of them as drafts).

### Changed

- `client_time` when clocking requires full RFC 3339 with seconds and time zone; values such as `now` or `infinity` are rejected.
- Time entries in responses additionally contain `tag_ids`, `voided_at` and `void_reason`, projects `client_id` and `archived`.

## [0.2.2] - 2026-12-23

### Added

- `deploy/stechuhr-install`: first installation and update on the host in one run (tests, build, configuration check, database backup, migration, restart, readiness check), plus `status` and `logs`. As root, the account `stechuhr-deploy` may only call this script ([docs/DEPLOY_KMBHELP.md](docs/DEPLOY_KMBHELP.md), part B).

## [0.2.1] - 2026-12-22

### Added

- Multilingual support ([docs/I18N.md](docs/I18N.md)): catalogues for 22 languages under `i18n/`. German and English complete; Catalan, Czech, Danish, Spanish, Estonian, Finnish, French, Galician, Croatian, Hungarian, Italian, Lithuanian, Latvian, Dutch, Polish, Portuguese, Romanian, Slovak, Slovenian and Swedish as drafts, not yet reviewed by native speakers.
- API: error texts by `Accept-Language` with `Content-Language` and `Vary`; `GET /api/v1/languages`, `GET /api/v1/i18n/{code}`; `PATCH /api/v1/me` changes the person's own language (audited).
- `stechuhrd` and `stechuhr-ctl` with `--lang de|en` and `STECHUHR_LANG`: help, output, configuration errors and log; `--resetconfig` writes the template in the chosen language.
- `web/i18n.js`: language choice, plurals, number and date formats and a selection list for the future web interface, without third-party libraries.
- English version of the documentation under `docs/en/`, `README.en.md`, `SECURITY.en.md` and of the configuration templates; links in both directions, checked by CI.

### Changed

- `stechuhr-ctl` follows the system language (`LC_ALL`, `LC_MESSAGES`, `LANG`): on systems set to English the output is now in English. `stechuhrd` stays German unless told otherwise.
- Some error texts (`title`) were reworded; `code` is unchanged.
- `scripts/bump-version.sh` also updates the version in the README files.

## [0.2.0] - 2026-12-19

### Added

- Sign-in with email and password (`POST /api/v1/auth/login`): Argon2id (64 MiB, t=3, RFC 9106), same response and duration for unknown accounts, lock after failed attempts (doubling, 24 h at most), rate limit per client IP.
- Sessions for browsers (cookie `__Host-stechuhr_session`, `HttpOnly`, `Secure`, `SameSite=Strict`, CSRF token) and mobile apps (bearer token); only the SHA-256 of tokens is stored, idle and absolute expiry, sign-out.
- Second factor TOTP (RFC 6238, own implementation, replay protection); secret encrypted with ChaCha20-Poly1305 and the new `data_key` in `secrets.toml`.
- Change password (ends all other sessions), `GET /api/v1/me`.
- Roles and permissions per tenant (`rbac.rs`), checked at every tenant endpoint; other tenants answer with 404.
- Clocking `in`/`out`/`break_start`/`break_end` with a state check, optional location stamp (only if the tenant allows it), list of stamps.
- Start/stop timer, running timer, time entries, create/list projects, list of members.
- Audit hash chain per tenant and for sign-ins; `stechuhr-ctl audit verify`.
- `stechuhr-ctl org create`, `user add`, `user set-password`, `user reset-mfa`.
- Schema 0002: `user_credential`, `user_session`, context variables `stechuhr.user_id`, `stechuhr.login_email`, `stechuhr.session_token`, `stechuhr.audit_system`.
- `[auth]` section in the configuration (expiry times, lock, rate limit, TOTP issuer).

### Changed

- `secrets.toml` additionally needs `data_key` (64 hex characters); without it the service does not start.
- New dependency `argon2` (RustCrypto, MIT/Apache-2.0) with `blake2`, `base64ct`, `cpufeatures`, `zeroize`; `uuid` with the feature `serde`.

## [0.1.0] - 2026-12-19

### Added

- Rust workspace with `stechuhrd` (daemon), `stechuhr-ctl` (administration) and `stechuhr-server` (library).
- TOML configuration schema 1 with fail-closed validation, `--validate`, `--resetconfig`, reload via SIGHUP; secrets file with permission check.
- Own PROXY v1/v2 parser, peer allowlist, HTTP/1.1 server with limits, timeouts, security headers and request ID.
- Endpoints `/api/v1/version`, `/healthz`, `/readyz`, `/version`, `/metrics` (bearer).
- PostgreSQL over a Unix socket, embedded migrations with checksums, `stechuhr-ctl migrate|status`.
- Schema 0001 with tenant separation through row-level security, immutable stamps and audit table.
- systemd unit (notify, watchdog, sandbox), sysusers/tmpfiles, `deny.toml`, CI with PostgreSQL 17, Clippy, format, cargo-deny.
- `docs/STATUS.md`.

## [0.0.7] - 2026-12-19

### Fixed

- Runbook kmbhelp: do not switch off PostgreSQL TCP globally (other services use `localhost:5432`); instead, `pg_hba.conf` lines reject TCP for the application roles.

## [0.0.6] - 2026-12-19

### Changed

- kmbhelp prepared (PostgreSQL roles, peer authentication, users, directories); state noted in the runbook.
- Web interface on Seda port 8004 because 8003 is in use on kmbhelp; host name `zeit.ppc.at`.
- Runbook A2: check for other PostgreSQL users before switching off TCP.

## [0.0.5] - 2026-12-19

### Changed

- GPS decided: location stamp only when clocking in/out, opt-in per tenant, no geofencing, no tracking.

## [0.0.4] - 2026-12-19

### Added

- Runbook `docs/DEPLOY_KMBHELP.md`: preparation of the target host kmbhelp (PostgreSQL, roles with peer authentication, system user, directories) and deployment access without passing on private keys.
- ADR-0006 multi-tenancy with row-level security.

### Changed

- Database **PostgreSQL**, local over a Unix socket, instead of SQLite (ADR-0002 accepted); backup with `pg_dump` and WAL archive; migrations through `stechuhr-ctl migrate` with a separate owner role.
- Configuration **TOML** accepted (ADR-0003).
- Several tenants per installation from phase 1 (F-TM-11 must).
- IDs as UUIDv7 instead of ULID (native PostgreSQL type `uuid`).
- Target host Debian 13 `kmbhelp`; web interface as a new Seda site `127.0.0.1:8003`.

## [0.0.3] - 2026-12-19

### Changed

- Crypto provider `ring` decided; `aws-lc-rs`/`aws-lc-sys` are excluded through `deny.toml`.

## [0.0.2] - 2026-12-19

### Changed

- Server language **Rust** instead of Go (ADR-0001 accepted); architecture as a Cargo workspace, dependency register switched to vetted crates from SeDat/Seda, `cargo deny`/`cargo audit`/`cargo fuzz` in the security process and CI plan.
- Licence policy: all licences compatible with Apache-2.0 allowed (ASF category A), MPL-2.0 with conditions.
- Mobile: Android and iOS kept separate, without a shared code base; only API, sync and signature contracts with test vectors are shared.
- Configuration in TOML like SeDat/Seda proposed (ADR-0003), SQLite through `rusqlite` (ADR-0002).

## [0.0.1] - 2026-12-19

### Added

- Project plan with phases 0–6 and comparison with Clockify (`docs/PLAN.md`, `docs/REQUIREMENTS.md`).
- System documentation: architecture, data model, API draft including MCP, mobile/kiosk, operation.
- Security concept, threat model (STRIDE), law and data protection (AZG, GDPR).
- Interface descriptions for SeDat 0.3.1, Seda 0.2.11, M-Con 0.2.8, tannbru 0.1.0.7, secure-acme-dns 0.0.10.
- Dependency policy with licence allowlist and register.
- Versioning: `VERSION`, `scripts/bump-version.sh`, CI check of version consistency.
- Architecture decisions ADR-0001 to ADR-0005.
