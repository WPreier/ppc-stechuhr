<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# PPC-Time — project plan

As of: version see [`VERSION`](../VERSION) · Status: **planning (phase 0)**

This plan describes how PPC-Time is built: an electronic time clock and
project time tracker modelled on
[Clockify](https://clockify.me/feature-list), but self-hosted, on
Linux, with as few external dependencies as possible, licensed under Apache 2.0 and
embedded in the existing PPC platform (SeDat, Seda, M-Con, tannbru,
secure-acme-dns).

## 1. Goals

| # | Goal | Measured by |
|---|------|-------------|
| Z1 | Clockify's range of functions for time tracking, projects, reports, team, approvals and time off | feature matrix in [REQUIREMENTS.md](REQUIREMENTS.md) 100 % fulfilled for "must" |
| Z2 | Legally compliant working-time records for Austria/EU (AZG, ARG, ECJ C‑55/18, GDPR) | checklist in [COMPLIANCE.md](COMPLIANCE.md), legal sign-off |
| Z3 | Maximum operational reliability: one binary, fail-closed configuration, systemd hardening, tested backup/restore | restore drill, chaos tests, SLO 99.9 % |
| Z4 | Access security: passkeys, MFA, RBAC, tenant separation, tamper-evident audit log | penetration test without critical/high findings |
| Z5 | Offline-capable mobile apps (Android, iOS), plus PWA | 7 days of offline stamping, sync without data loss |
| Z6 | Minimal, vetted dependencies with Apache-2.0-compatible licences | dependency register, CI licence and vulnerability checks green |
| Z7 | Open interfaces: REST API, webhooks, MCP server | OpenAPI specification, contract tests |

## 2. What "better than Clockify" means

1. **Sovereign and self-hosted** — no mandatory cloud, data stays in your own data centre.
2. **Legally sound for Austria** — AZG rules (maximum working time, rest periods, breaks) are checked and warned about, not just counted.
3. **Tamper-evident** — every stamp and every correction becomes part of a hash chain; corrections need a reason and are traceable.
4. **Data-minimising** — no screenshots, no activity tracking, GPS only as an opt-in with a defined purpose.
5. **Offline-first mobile** — stamping works without a network, signed with a device key.
6. **AI access via MCP** — questions such as "How many hours on project X this week?" directly from Claude or other MCP clients, with the same rights as the user.
7. **Open source** under Apache 2.0, traceably documented and versioned.

## 3. Solution overview

```text
Browser / PWA / Android / iOS / MCP client
        │ HTTPS (TLS 1.3, PQ hybrid KEX)
        ▼
SeDat (Edge: TLS, ACME, rate limits, IP bans, h1/h2/h3)
        │ PROXY Protocol v2, Loopback
        ├──► Seda           (web interface + docs, static from RAM)
        └──► ppc-timed      (Rust binary: API, MCP, rules, jobs) ── PostgreSQL
                 ├─► M-Con              (email: invitations, reminders, reports; HMAC v2)
                 ├─► tannbru/ALTCHA     (bot protection for public forms)
                 └─◄ secure-acme-dns    (certificates for internal endpoints, signed webhook)
```

Details: [ARCHITECTURE.md](ARCHITECTURE.md), [INTEGRATIONS.md](INTEGRATIONS.md).

**Technology decision (see [ADR-0001](adr/0001-language-and-runtime.md), decided on 2026-12-19):**
server in **Rust** (same vetted stack as SeDat/Seda), database **PostgreSQL**
local on the host (Unix socket, row-level security for tenant separation), web interface
without a framework (standard web components, no npm dependency tree), mobile
apps **maintained separately**: Android native in **Kotlin**, iOS native in **Swift**,
without a shared code base, each using platform SDKs only.

## 4. Phases and milestones

Each phase ends with a tagged release (SemVer, see
[VERSIONING.md](VERSIONING.md)), a security report and updated
documentation. Durations are guideline values for one developer plus AI support.

### Phase 0 — planning and foundation (0.0.x) · 1–2 weeks
- [x] Project plan, requirements, architecture, security concept, operations concept
- [x] Versioning (VERSION, CHANGELOG, bump script, CI consistency check)
- [x] Dependency policy and register
- [x] Review of the plans by Wolfgang Preier, open decisions (section 8) settled
- [ ] Preliminary legal review of AZG/GDPR (works council, works agreement)

### Phase 1 — core server MVP (0.1.x) · 4–6 weeks

Implementation state: [STATUS.md](STATUS.md).

- Rust foundation `ppc-timed` and `ppc-time-ctl` as a Cargo workspace (pattern: SeDat/Seda), `cargo deny` from the first commit
- Fail-closed TOML configuration with schema version, `--validate`, `--resetconfig` (pattern: Seda/SeDat)
- PostgreSQL over a Unix socket (peer auth), separate roles for migration and operation, migrations with a version table, backup with `pg_dump` + WAL archive
- **Multi-tenancy from the start:** `organization_id` in all tables, row-level security ([ADR-0006](adr/0006-multi-tenancy.md))
- Data model: organisation, users, roles, clients, projects, tasks, tags, time entries
- Start/stop timer, manual entries, stamping in/out/break
- Authentication: password (Argon2id) + TOTP, sessions, CSRF protection
- REST API v1 (JSON), OpenAPI file, audit hash chain
- systemd unit with notify/watchdog and sandbox, operation behind SeDat with PROXY v2
- Tests: unit, integration, fuzzing of the parsers (`cargo fuzz`), `cargo deny`, `cargo audit`, `clippy -D warnings`

### Phase 2 — web interface and reports (0.2.x) · 4–5 weeks
- PWA (offline cache, installable), served by Seda, multilingual through `web/i18n.js` ([I18N.md](I18N.md))
- Time tracking (timer, weekly timesheet, calendar), projects, clients
- Reports: summary, detailed, weekly; export CSV, PDF (server-side, without a third-party library), JSON
- Hourly rates, billable/non-billable, budgets and estimates
- Email via M-Con: invitation, password reset, "timer still running" reminder, weekly report
- ALTCHA protection for sign-in after failed attempts and for self-registration

### Phase 3 — team, approvals, time off, law (0.3.x) · 4–6 weeks
- Roles: owner, admin, manager (team/project), employee, accounting (read only)
- Timesheet submission and approval, locking of past periods
- Time off: holiday, sick leave, time in lieu, public holidays (AT per federal state)
- Working-time models (target hours, flexitime, overtime, time accounts)
- AZG/ARG rule checks with warnings (breaks, rest period, maximum limits)
- Correction workflow with reason and countersignature

### Phase 4 — mobile apps (0.4.x) · 6–8 weeks
- Android (Kotlin, Jetpack Compose) and iOS (Swift, SwiftUI)
- Device registration with a hardware key, signed stamps, offline queue
- Biometric unlock, push-free synchronisation (polling/background fetch) as the default
- Location stamp when clocking in/out (opt-in per tenant, off by default); no geofencing, no continuous tracking

### Phase 5 — integrations and expansion (0.5.x) · 4 weeks
- Webhooks (signed, pattern M-Con webhook v2), API tokens with scopes
- MCP server (tools: query times, start/stop timer, reports) with user rights
- Export for payroll (BMD, CSV)
- Calendar sync: show appointments from Outlook and Google next to the times
- Tenant self-registration with ALTCHA (optional)

### Phase 6 — hardening and 1.0 (0.9.x → 1.0.0) · 3–4 weeks
- External penetration test, fixes, remediation document (pattern: SECURITY_REMEDIATION_x.y.z.md)
- Load and endurance tests, restore drill, upgrade/downgrade tests
- Accessibility (WCAG 2.2 AA), approval of the 20 draft translations by native speakers ([I18N.md](I18N.md))
- Release 1.0.0 with a stable API v1

### Priorities after the Clockify comparison (decided on 2026-12-25)

Wolfgang Preier rated these ten functions as important. They come before everything else that is
still open in phases 2 to 5, in this order (6 to 10 build on each other):

| # | Function | Requirement | Phase |
|---|----------|-------------|-------|
| 1 | Reports by person, client, project, week; export PDF and CSV | F-BE-01, F-BE-02 | 2 |
| 2 | Weekly timesheet | F-ZE-03 | 2 |
| 3 | Add times for other people | F-ZE-13 | 2 |
| 4 | Organisation settings in the web interface (mandatory fields, location stamp) | F-ZE-10, F-TM-12 | 2 |
| 5 | E-mail through M-Con: invitation, password reset, reminder of a running timer | F-TM-01, F-TM-13, F-ZE-06 | 2 |
| 6 | Target hours, overtime, time account | F-TM-07 | 3 |
| 7 | Holiday, sick leave, public holidays | F-TM-05, F-TM-06 | 3 |
| 8 | Warnings according to AZG/ARG | F-TM-14 | 3 |
| 9 | Working-time record per person | F-BE-06 | 3 |
| 10 | Submit, approve, lock | F-TM-03, F-TM-04 | 3 |

After that, also approved, in the phase given:

| Function | Requirement | Phase |
|----------|-------------|-------|
| Hourly rates, billable entries (done in 0.2.21) | F-PR-03 | 2 |
| Rules, working week and holidays per organisation (done in 0.2.22) | F-TM-05, F-TM-06 | 3 |
| Budget per project with warnings (done in 0.2.23) | F-PR-04 | 2 |
| Overview for managers (who is present, hours of the week; done in 0.2.24) | F-BE-05 | 2 |
| Calendar view (done in 0.2.25) | F-ZE-04 | 2 |
| Favourites, copy the previous week, project templates, split and bulk-edit entries | F-ZE-09, F-ZE-14, F-PR-05 | 2 |
| Share reports by link, send them by e-mail | F-BE-03, F-BE-04 | 2 |
| Projects only for certain people | F-PR-02 | 3 |
| Custom fields | F-PR-06 | 3 |
| Apps for Android and iOS | F-ZE-12, [MOBILE.md](MOBILE.md) | 4 |
| Export for payroll | F-BE-07 | 5 |
| MCP server | F-IF-04 | 5 |
| API tokens, webhooks | F-IF-02, F-IF-03 | 5 |
| Calendar sync with Outlook and Google | F-IF-07 | 5 |

Declined and not planned: kiosk terminal, invoices, expenses, scheduling, import from Clockify,
single sign-on (OIDC), desktop program or browser extension with idle detection and Pomodoro,
activity monitoring, GPS tracking, photo when stamping, automatic recording of programs used,
ready-made connections to third-party services such as Jira, QuickBooks, Xero or Zapier.
The location stamp when clocking in/out stays.

## 5. Way of working

- **Branches:** `main` is always releasable; work happens in feature branches, merge by pull request with green CI.
- **Commits:** Conventional Commits (`feat:`, `fix:`, `docs:`, `security:`, `BREAKING CHANGE:`).
- **Definition of done:** tests green, documentation updated, CHANGELOG entry, security report without new findings, dependency register up to date.
- **Reviews:** every security-relevant change (auth, crypto, rights, parsers) gets a second review and, where possible, a fuzz test.

## 6. Risks

| Risk | Impact | Countermeasure |
|------|--------|----------------|
| Legal situation (AZG, works council, GDPR) implemented wrongly | high | legal review in phases 0 and 3, configurable rules |
| Mobile platform rules (app store, background operation) | medium | early prototype, PWA as a fallback |
| Data leak across tenants | high | row-level security in PostgreSQL in addition to checks in code, foreign-access tests per endpoint |
| Shared host kmbhelp with SeDat, Seda, websites | medium | own system user, systemd sandbox, resource limits, PostgreSQL over Unix socket only |
| A dependency becomes insecure or unmaintained | medium | register, weekly check, replacement plan per dependency |
| Data loss | high | WAL, hourly online backup, encrypted off-site copy, monthly restore drill |
| One-person project (bus factor) | high | complete documentation, reproducible build, ADRs |

## 7. Deliverables per release

`VERSION`, `CHANGELOG.md`, signed release artefacts (binary, SHA-256 sums,
SBOM in CycloneDX or SPDX format), security report, updated documentation.

## 8. Open decisions

Decided on 2026-12-19 by Wolfgang Preier:

- ~~Server language~~ → **Rust** ([ADR-0001](adr/0001-language-and-runtime.md))
- ~~Mobile~~ → **Android and iOS separate**, native, no shared code base ([MOBILE.md](MOBILE.md))
- ~~Licences~~ → **all licences compatible with Apache 2.0 are allowed** ([DEPENDENCIES.md](DEPENDENCIES.md))
- ~~Cryptography provider~~ → **`ring`** ([DEPENDENCIES.md](DEPENDENCIES.md#4-server-register-planned))
- ~~Configuration format~~ → **TOML** ([ADR-0003](adr/0003-configuration-format.md))
- ~~Multi-tenancy~~ → **yes, several organisations per installation** ([ADR-0006](adr/0006-multi-tenancy.md))
- ~~Database~~ → **PostgreSQL, local** ([ADR-0002](adr/0002-database.md))
- ~~GPS~~ → **location stamp when clocking in/out, opt-in per tenant**, no geofencing ([MOBILE.md](MOBILE.md))
- ~~Target host~~ → **Debian 13 `kmbhelp`**: static websites via Seda, services native or behind SeDat ([DEPLOY_KMBHELP.md](DEPLOY_KMBHELP.md))

Still open:

1. **DNS record** for the host name `time.ppc.at` (decided on 2026-12-25).
