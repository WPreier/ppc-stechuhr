<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Architecture

## 1. Components

| Component | Kind | Task | Port (default) |
|-----------|------|------|----------------|
| `ppc-timed` | Rust daemon | API, MCP, rules, jobs, persistence | `127.0.0.1:8720` (public API behind SeDat), `127.0.0.1:8721` (admin) |
| `ppc-time-ctl` | Rust CLI | admin tasks: users, backup, restore, migration, health | – |
| Web UI | static PWA | interface, served from RAM by **Seda** | via Seda |
| Android app | Kotlin | mobile tracking, offline | – |
| iOS app | Swift | mobile tracking, offline | – |

External components from the PPC ecosystem: SeDat, Seda, M-Con, tannbru/ALTCHA,
secure-acme-dns. See [INTEGRATIONS.md](INTEGRATIONS.md).

## 2. Deployment view

```text
                    Internet
                        │ 443/tcp, 443/udp (h3)
┌───────────────────────▼──────────────────────────────────────────┐
│ Debian 13 Host kmbhelp                                           │
│                                                                  │
│  SeDat ──PROXY v2──► ppc-timed :8720  ──HMAC v2──► M-Con :8687   │
│    │                    │  └── PostgreSQL (Unix socket, local)   │
│    └──PROXY v2──► Seda :8006 (PWA + /ppc-time docs)              │
│                                                                  │
│  ppc-timed Admin :8721 (loopback / WireGuard only)               │
│  Backup timer ─► /var/backups/ppc-time ─► encrypted, off-site    │
└──────────────────────────────────────────────────────────────────┘
          ▲ DNS-01 / certificates
   secure-acme-dns (separate host, port 53 public, API internal)
```

## 3. Building blocks of `ppc-timed`

What is implemented is listed in [STATUS.md](STATUS.md); the rest is the target picture.

```text
Cargo workspace, `#![forbid(unsafe_code)]` in all own crates except `hardening`:

crates/ppc-timed/       main, arguments, signals, sd_notify, watchdog
crates/ppc-time-ctl/    CLI (admin socket, backup, restore, audit check)
crates/core/            domain: organisation, user, project, time entry,
                        time off, approval; no I/O dependencies
  rules                 AZG/ARG checks, working-time models, time accounts, public holidays
crates/server/
  config                TOML schema, validation (fail-closed, line numbers), reload
  http                  hyper service, router, middleware: request ID, limits, auth, CSRF
  i18n                  language catalogues, choice of language, texts for console and log
  proxy_protocol        PROXY v1/v2 parser (own, fuzzed, test vectors from SeDat)
  auth                  Argon2id, TOTP, WebAuthn/passkeys, sessions, API tokens
  rbac                  roles, rights, tenant boundaries
  store                 PostgreSQL (tokio-postgres), migrations, tenant context (RLS)
  audit                 hash chain, export, verification
  worktime              target hours and time account, calculated day by day
  report, pdf           CSV and PDF files for reports; own PDF writer, embedded font Roboto
  mcon                  M-Con client (HMAC v2, TLS) + check of incoming webhooks (webhook v2)
  mail                  texts, outbox with retries, reminders of running timers
  altcha                ALTCHA verification (compatible with tannbru)
  acmehook              receiver for the secure-acme-dns webhook (X-Signature-256)
  mcp                   MCP server (Streamable HTTP), tools with user rights
  sync                  offline sync protocol for apps (signed events)
  jobs                  scheduled tasks (reminders, reports, backups)
  metrics               Prometheus text format without a third-party library
crates/hardening/       privilege drop, Landlock, seccomp BPF (pattern SeDat)
fuzz/                   cargo-fuzz targets (PROXY, HTTP headers, sync events, CSV import)
i18n/                   language register and text catalogues for server, web and apps
web/                    PWA (HTML, CSS, JS modules), served by Seda
```

## 4. Data storage

- **PostgreSQL** local (Debian package), connection over the Unix socket with peer authentication only, no password, no TCP.
- Two roles: `ppc_time_owner` (owner, only for migrations through `ppc-time-ctl migrate` as root) and `ppc_time_app` (service, DML only, no `BYPASSRLS`). The service does not start while migrations are pending (fail-closed).
- **Double tenant separation:** every query in code uses `organization_id`, plus row-level security; every transaction sets `SET LOCAL ppc_time.org_id` ([ADR-0006](adr/0006-multi-tenancy.md)).
- Numbered migrations (`0001_init.sql` …), table `schema_migrations`, forward only, each in one transaction; automatic backup before each migration.
- Timestamps as `timestamptz` (UTC) plus the IANA time zone of the place of recording.
- Time entries are **never physically deleted** but voided (`voided_at`, `void_reason`). Physical deletion happens only through the GDPR deletion concept after the retention period.
- Data model: [DATA_MODEL.md](DATA_MODEL.md).

## 5. Runtime behaviour

### 5.1 Stamping (web)
1. Browser → SeDat (TLS) → `ppc-timed` with a PROXY v2 header (real client IP).
2. Middleware: check peer allowlist, request ID, size limit, session, CSRF token, RBAC.
3. Domain logic: overlaps, rules (breaks, rest period), result + warnings.
4. Write worker: transaction with entry + audit link (hash of the previous row).
5. Response 201 with warnings; event in the webhook outbox.

### 5.2 Stamping (mobile, offline)
1. The app creates an event `{device_id, seq, type, client_time, monotonic, payload}` and signs it with the device key (Android Keystore / Secure Enclave, ECDSA P-256).
2. The event goes into the local queue.
3. When online: `POST /api/v1/sync/events` (batch, idempotent through `device_id+seq`).
4. The server checks signature, sequence and time plausibility (the difference between client and server time is stored and flagged).
5. Conflicts (e.g. a period already entered manually) → entry "to be clarified", never a silent overwrite.

## 6. Cross-cutting topics

- **Configuration:** TOML like SeDat/Seda ([ADR-0003](adr/0003-configuration-format.md)), hidden active copy, `--validate`, `--resetconfig`. Secrets separate in `secrets.toml` (mode 0640, `root:ppc-time`).
- **Logging:** structured (`tracing`, JSON, non-blocking like SeDat), never passwords/tokens/secrets; personal data only pseudonymised.
- **Metrics:** `/metrics` (admin port, bearer token).
- **Health:** `/healthz` (alive), `/readyz` (DB writable, migrations current), `/version`.
- **Time:** the server synchronises through `systemd-timesyncd`/chrony; deviation > 2 s → warning in `/readyz`.
- **Internationalisation:** texts in embedded JSON catalogues (`i18n/`), 22 languages; the server returns stable error codes together with the text chosen by `Accept-Language` ([I18N.md](I18N.md)).
