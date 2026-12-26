<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Status

Version see [`VERSION`](../VERSION). Phase 1 (core server) is under way; plan: [PLAN.md](PLAN.md).

## Implemented (0.1.0 to 0.2.5)

| Area | State | Tests |
|------|-------|-------|
| Cargo workspace `crates/server`, `crates/ppc-timed`, `crates/ppc-time-ctl` | `unsafe_code = forbid`, Clippy without `unwrap`/`expect`/`panic` in production code | CI |
| TOML configuration, schema 1 | fail-closed: unknown fields with line number, only loopback/private bind addresses, range checks, identifier check | unit |
| Secrets | own file, 0640 at most, ≥ 32 characters, never in error messages or debug output | unit |
| PROXY protocol v1/v2 | own parser without I/O, modes `auto`/`required`/`off`, peer allowlist | unit + random input + E2E |
| HTTP server (hyper, HTTP/1.1 behind SeDat) | header timeout, header limit, request timeout, connection limit, security headers, `x-request-id`, RFC 9457 errors | E2E |
| Endpoints | public `GET /api/v1/version`; admin `GET /healthz`, `/readyz`, `/version`, `/metrics` (bearer) | E2E |
| PostgreSQL | Unix socket only, pool with timeouts, start only with a current schema (fail-closed) | integration |
| Migrations | embedded, checksums (SHA-256), advisory lock, one transaction per migration; `ppc-time-ctl migrate`/`status` | integration |
| Schema 0001 | tenants, people, memberships, clients, projects, tasks, tags, time entries, stamps, audit | integration |
| Tenant separation | RLS with `FORCE` on all tenant tables, composite foreign keys | integration |
| Immutability | stamps and audit protected by triggers against UPDATE/DELETE/TRUNCATE, for the owner as well | integration |
| Operation | systemd unit (notify, watchdog, sandbox), sysusers, tmpfiles, reload via SIGHUP (fail-closed) | – |
| Sign-in (0.2.0) | Argon2id 64 MiB/t=3, dummy hash against account detection, lock with doubling, rate limit per IP, rehash for new parameters | unit + E2E |
| Sessions (0.2.0) | browser cookie `__Host-` with CSRF token, app bearer token, only hashes stored, idle and absolute expiry, sign-out, password change ends other sessions | E2E |
| TOTP (0.2.0) | own RFC 6238 implementation, test vectors from RFC 4226/6238, replay protection, secret encrypted with ChaCha20-Poly1305 | unit + E2E |
| Roles (0.2.0) | fixed matrix role × permission, check per endpoint, foreign tenants → 404 | unit + E2E |
| API (0.2.0) | `/auth/login`, `/auth/logout`, `/me`, `/me/password`, `/me/totp/*`, `/orgs/{org}/clock`, `/clock/events`, `/timer`, `/timer/start`, `/timer/stop`, `/time-entries`, `/projects`, `/members` | E2E |
| Audit chain (0.2.0) | SHA-256 chain per tenant and for sign-ins, advisory lock against forks, `ppc-time-ctl audit verify` detects manipulation | unit + E2E |
| Administration (0.2.0) | `ppc-time-ctl org create`, `user add`, `user set-password`, `user reset-mfa` (password via stdin only) | E2E |
| Accounts (0.2.9) | `ppc-time-ctl org list`, `user list`, `user disable`, `user enable`; schema 0004 | unit + E2E |
| Multilingual support (0.2.1) | 22 languages: German and English complete, 20 as drafts; API errors by `Accept-Language`, `GET /languages`, `GET /i18n/{code}`, `PATCH /me`; console and log in German/English; `web/i18n.js` for the interface ([I18N.md](I18N.md)) | unit + E2E + Node |
| Time entries (0.2.3) | add later (also for other people), change, void; other people's times only with `CorrectTeam` and a reason; no overlaps (even with parallel requests); audit with old and new value | E2E |
| Master data (0.2.3) | clients, projects, tasks, tags: create, change, archive; tags on time entries | E2E |
| Members (0.2.3) | change role and status, invite, revoke, accept (new or existing account); schema 0003 | unit + E2E |
| Web interface (0.2.4) | PWA without third-party libraries: sign-in with second factor, clocking, timer, time entries, master data, members, invitations, settings; not deployed yet ([WEB.md](WEB.md)) | Node; browser flows checked with a script outside CI |
| Reports | grouped totals and single entries as JSON, CSV and PDF; own PDF writer with embedded Roboto glyphs; exports in the audit chain | unit + E2E + Node; files checked with `qpdf` and `pdftotext` outside CI |
| Weekly timesheet | table project/task × day in the web interface on top of the existing API; hours become entries in free time | Node; browser flows checked with a script outside CI |
| Email through M-Con | invitation, forgotten password, reminder of a running timer; encrypted outbox with retries, delivery reports; off until configured; schema 0006 | unit + E2E against a replica (also TLS); checked with M-Con 0.2.9 without sending outside CI |
| Target hours and time account | schedules per person from a day on, balance, immutable bookings, overview for managers; from time entries or stamps; schema 0007 | unit + E2E + Node; browser flows checked with a script outside CI |
| Absences and public holidays | requests with approval, sick leave, time in lieu, special leave, leave account, statutory holidays AT and own days off; they reduce the target hours; schema 0008 | unit + E2E + Node; browser flows and the upgrade from 0.2.16 checked with a script outside CI |
| Warnings according to AZG/ARG | daily and weekly maximum, average, breaks, rest periods, Sundays and public holidays; limits per organisation, switch per person; schema 0009 | unit + E2E + Node; browser flows and the upgrade from 0.2.17 checked with a script outside CI |
| Working-time record | month of a person with start, end, breaks, weekly totals and work during rest periods; PDF with lines to sign, CSV; no new schema | unit + E2E + Node; browser flows and the PDF checked with a script outside CI |
| Submitting, approving, locking | months per person: submit, approve, reject, reopen with a reason; time entries and absences in them are locked; schema 0010 | unit + E2E + Node; browser flows and the upgrade from 0.2.19 checked with a script outside CI |
| Hourly rates and amounts | rates for organisation, person, project and task from a day on, cost rates, amounts and surplus in the reports; visible only to those who need them; schema 0011 | unit + E2E + Node; browser flows, the PDF and the upgrade from 0.2.20 checked with a script outside CI |
| Rules per organisation | working week, rest days, public holidays, days off every year, absences, lapse of leave, time account, limits, lock, record, rights of managers and accounting; everyone sees who is away; schema 0012 | unit + E2E + Node; browser flows and the upgrade from 0.2.21 checked with a script outside CI |
| Budgets | hours, amount or both per project, once or per month or year; thresholds, emails, rules per organisation; schema 0013 | unit + E2E (emails against a replica of M-Con) + Node; browser flows checked with a script outside CI |
| Overview | who is present, hours of the week per person and project, what waits for someone; source and visibility per organisation; schema 0014 | unit + E2E + Node; browser flows checked with a script outside CI |
| Calendar | day, work week and week with entries, stamps, holidays and absences; add, move, lengthen and shorten by mouse and touch; step per organisation; schema 0015 | E2E (setting) + Node (arithmetic); browser flows with mouse, touch and keyboard checked with a script outside CI |
| Organisation settings | mandatory fields for time entries, location stamps; page for owner and admin; schema 0005 | E2E; browser flows checked with a script outside CI |

## Open in phase 1

- Mandatory MFA per role (owner, admin, manager, accounting), recovery codes, passkeys (WebAuthn)
- ALTCHA (tannbru) after failed attempts, `Origin` check in addition to the CSRF token
- `Idempotency-Key`, `ETag`/`If-Match`, pagination
- `ppc-time-ctl backup`, cleaning up expired sessions
- OpenAPI file `api/openapi.yaml`
- cargo-fuzz targets, `hardening` crate (Landlock, seccomp)
- Security report script
- Have the draft translations reviewed by native speakers
