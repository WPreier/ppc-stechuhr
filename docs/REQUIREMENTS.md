<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Requirements

Priority: **M** = must (1.0), **S** = should, **C** = could. The "Phase" column refers to [PLAN.md](PLAN.md).
The template is the range of functions of [Clockify](https://clockify.me/feature-list);
deviations are deliberate and explained.

## 1. Functional requirements — comparison with Clockify

### 1.1 Time tracking

| ID | Requirement | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-ZE-01 | Start/stop timer with description, project, task, tags | yes | M | 1 |
| F-ZE-02 | Manual entries (start/end or duration) | yes | M | 1 |
| F-ZE-03 | Weekly timesheet (grid project × day) | yes | M | 2 |
| F-ZE-04 | Calendar view with drag & drop | yes | S | 2 |
| F-ZE-05 | Stamping in/out/break (working time, separate from project time) | partly | M | 1 |
| F-ZE-06 | Reminder for a forgotten timer / missing hours | yes | M | 2 |
| F-ZE-07 | Idle detection in the desktop/web client | yes | declined 2026-12-25 | – |
| F-ZE-08 | Pomodoro/focus timer | yes | declined 2026-12-25 | – |
| F-ZE-09 | Favourites and "continue last entry" | yes | S | 2 |
| F-ZE-10 | Mandatory fields per organisation (project, task, description) | yes | M | 2 |
| F-ZE-11 | Rounding (in reports only, raw data stays unchanged) | yes | S | 2 |
| F-ZE-12 | Offline tracking with later synchronisation | yes (apps) | M | 4 |
| F-ZE-13 | Add times for other people, with a reason | yes | M | 2 |
| F-ZE-14 | Copy the previous week, split entries, bulk-edit entries | yes | S | 2 |

### 1.2 Projects and master data

| ID | Requirement | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-PR-01 | Clients, projects, tasks, tags | yes | M | 1 |
| F-PR-02 | Project members and managers, public/private | yes | M | 3 |
| F-PR-03 | Hourly rates per organisation/project/member/task, cost rates | yes | M | 2 |
| F-PR-04 | Budgets and estimates (hours, amount), warning thresholds | yes | S | 2 |
| F-PR-05 | Project templates, archiving instead of deleting | yes | S | 2 |
| F-PR-06 | Custom fields | yes | S | 3 |

### 1.3 Reports

| ID | Requirement | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-BE-01 | Summary, detailed, weekly, grouped by any dimension | yes | M | 2 |
| F-BE-02 | Export CSV, PDF, JSON; Excel as CSV UTF-8 | yes | M | 2 |
| F-BE-03 | Saved and shared reports (link with expiry) | yes | S | 2 |
| F-BE-04 | Scheduled reports by email (M-Con) | yes | S | 2 |
| F-BE-05 | Dashboard (team, projects, billable) | yes | M | 2 |
| F-BE-06 | Working-time record per employee (AZG-compliant, signable) | no | M | 3 |
| F-BE-07 | Export for payroll (BMD-compatible CSV) | no | S | 5 |

### 1.4 Team and administration

| ID | Requirement | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-TM-01 | Invite users (email via M-Con), deactivate, groups | yes | M | 2 |
| F-TM-02 | Roles and rights (RBAC), see [SECURITY.md](SECURITY.md) | yes | M | 3 |
| F-TM-03 | Submit, approve and reject timesheets | yes | M | 3 |
| F-TM-04 | Lock periods, correction only with a reason | yes | M | 3 |
| F-TM-05 | Time off: holiday, sick leave, time in lieu, special leave, requests, allowances | yes | M | 3 |
| F-TM-06 | Public-holiday calendar for Austria per federal state, extensible | yes | M | 3 |
| F-TM-07 | Working-time models, target/actual, flexitime, overtime, time accounts | partly | M | 3 |
| F-TM-08 | Planning/shifts (scheduling) | yes | declined 2026-12-25 | – |
| F-TM-09 | Kiosk terminal (PIN, NFC, QR) | yes | declined 2026-12-25 | – |
| F-TM-10 | Expenses and invoices | yes | declined 2026-12-25 | – |
| F-TM-11 | Several organisations (tenants) per installation, strictly separated | yes | M | 1 |
| F-TM-12 | Organisation settings in the web interface | yes | M | 2 |
| F-TM-13 | Reset a forgotten password by e-mail (M-Con) | yes | M | 2 |
| F-TM-14 | Warnings according to AZG/ARG (breaks, rest periods, maximum limits) | not found | M | 3 |

### 1.5 Interfaces

| ID | Requirement | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-IF-01 | REST API v1 with OpenAPI specification | yes | M | 1 |
| F-IF-02 | API tokens with scopes and expiry date | yes | M | 5 |
| F-IF-03 | Signed webhooks (entry created/changed, approval, time off) | yes | S | 5 |
| F-IF-04 | MCP server (Model Context Protocol) | announced | S | 5 |
| F-IF-05 | Import from Clockify | – | declined 2026-12-25 | – |
| F-IF-06 | iCal feed for time off (token-protected) | partly | C | 5 |
| F-IF-07 | Show appointments from Outlook and Google Calendar next to the times | yes | S | 5 |

## 2. Deliberate deviations from Clockify

| Clockify | PPC-Time | Reason |
|----------|--------------|--------|
| Screenshots, app/URL tracking | **not planned** | GDPR data minimisation, works council |
| Permanent GPS tracking, geofencing | only a location stamp when clocking in/out, opt-in per tenant, off by default | purpose limitation, works agreement |
| Kiosk terminal, invoices, expenses, scheduling, single sign-on, third-party integrations (except calendar sync) | not planned | decision of 2026-12-25, see [PLAN.md](PLAN.md) |
| Cloud SaaS | self-hosted | sovereignty |
| Deleting entries | voiding with a reason, hash chain | verifiability (ECJ C‑55/18) |

## 3. Non-functional requirements

| ID | Requirement | Target |
|----|-------------|--------|
| NF-01 | Server platform | Linux; target host Debian 13 `kmbhelp` (x86_64), PostgreSQL from Debian packages |
| NF-02 | Delivery | one statically linked binary + systemd unit, no mandatory container |
| NF-03 | Availability | 99.9 % per month on a single server; RPO ≤ 1 h, RTO ≤ 1 h |
| NF-04 | Response time | p95 < 150 ms for API reads with 200 users |
| NF-05 | Resources | < 128 MiB RAM when idle, start < 1 s |
| NF-06 | Dependencies | only according to [DEPENDENCIES.md](DEPENDENCIES.md); target ≤ 20 direct crates, each justified in the register |
| NF-07 | Licence | Apache-2.0; dependencies only with allowed licences |
| NF-08 | Security | OWASP ASVS 4.0 level 2, mobile: OWASP MASVS L2 |
| NF-09 | Data protection | GDPR, deletion concept, access/export per person |
| NF-10 | Accessibility | WCAG 2.2 AA |
| NF-11 | Language | de-AT (default) and en complete; 20 more EU languages prepared ([I18N.md](I18N.md)) |
| NF-12 | Time | storage in UTC + IANA time zone; correct daylight-saving transitions |
| NF-13 | Traceability | every write access in the audit log with a hash chain |
| NF-14 | Reproducible build | same commit → bit-identical binary (`-trimpath`, pinned toolchain) |
