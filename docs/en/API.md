<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# API (draft v1)

[Deutsch](../API.md) · **English**

Base: `https://<host>/api/v1`. JSON (UTF-8), times as RFC 3339 with offset,
IDs as UUIDv7. The machine-readable specification is created in phase 1 as
`api/openapi.yaml` and is the binding source; this document describes
the principles.

## Principles

- **Versioning in the path** (`/api/v1`). Only additive changes within v1; removing/renaming only in v2 with at least 6 months of parallel operation.
- **Authentication:** session cookie (web), `Authorization: Bearer stu_…` (API token), device signature (apps, in addition to the token).
- **Idempotency:** `Idempotency-Key` for every `POST` that creates something.
- **Optimistic locking:** `ETag` / `If-Match` for `PATCH`/`DELETE`; conflict → 412.
- **Pagination:** cursor-based (`?cursor=…&limit=…`, max. 500).
- **Error format** (RFC 9457 Problem Details):

  ```json
  {"type":"https://zeit.example.at/problems/overlap","title":"overlap","status":409,"code":"time_entry_overlap","detail":"…","request_id":"…"}
  ```

- **Rate limits:** headers `RateLimit-Policy` / `RateLimit` (IETF draft), 429 with `Retry-After`.

## Implemented (0.2.1)

Base `/api/v1`, reachable only through SeDat. Errors as RFC 9457 with a stable `code`.

| Method | Path | Permission | Purpose |
|--------|------|------------|---------|
| `GET` | `/languages` | – | supported languages with links to the catalogues ([I18N.md](I18N.md)) |
| `GET` | `/i18n/{code}` | – | text catalogue of one language |
| `POST` | `/auth/login` | – | `{email, password, totp?, client: "web"\|"app"}`. Browser: cookie + `csrf_token`; app: `token` |
| `POST` | `/auth/logout` | session | end the session (browser: the cookie is deleted) |
| `GET` | `/me` | session | profile, `mfa_enabled`, memberships |
| `PATCH` | `/me` | session | `{locale}`, e.g. `sl` or `de-AT`; returns the profile. Not supported: 422 `invalid_locale` |
| `POST` | `/me/password` | session | `{current_password, new_password}`; ends all other sessions |
| `POST` | `/me/totp/setup` | session | `{current_password}` → `secret` (Base32) and `otpauth_uri` |
| `POST` | `/me/totp/confirm` | session | `{code}` switches TOTP on |
| `GET` | `/orgs/{org}/clock` | `ClockOwn` | state `out`/`in`/`break`, since when, whether location stamping is allowed |
| `POST` | `/orgs/{org}/clock` | `ClockOwn` | `{kind, client_time?, location?: {lat, lon, accuracy_m?}}` |
| `GET` | `/orgs/{org}/clock/events?from=&to=&user_id=` | `ClockOwn`, another person `ViewTeam` | stamps (default: last 7 days, max. 1000) |
| `GET` | `/orgs/{org}/timer` | `TrackOwn` | running timer or `null` |
| `POST` | `/orgs/{org}/timer/start` | `TrackOwn` | `{project_id?, task_id?, description?, billable?}` |
| `POST` | `/orgs/{org}/timer/stop` | `TrackOwn` | stop the running timer |
| `GET` | `/orgs/{org}/time-entries?from=&to=&user_id=` | `TrackOwn`, another person `ViewTeam` | time entries |
| `GET` | `/orgs/{org}/projects` | `TrackOwn` | active projects |
| `POST` | `/orgs/{org}/projects` | `ManageProjects` | `{name, color?, billable?}` |
| `GET` | `/orgs/{org}/members` | `ViewTeam` | members with their role |

Rules:

- **Language:** `title` in errors follows `Accept-Language` (German if absent); `code` does not depend on the language. Clients evaluate `code` only.
- **Authentication:** browsers with the cookie `__Host-stechuhr_session`, apps with `Authorization: Bearer <token>`. A token is only valid on the path it was issued for.
- **CSRF:** browser requests other than `GET` need `X-CSRF-Token` from the sign-in response, otherwise 403 `csrf`.
- **Sign-in errors** are always 401 `invalid_credentials` (unknown account, wrong password, locked). If TOTP is set up and the code is missing: 401 `mfa_required`. Too many attempts per IP: 429 with `Retry-After`.
- **Stamp transitions:** `in` only when absent, `break_start` only while working, `break_end` only during a break, `out` from work or break; otherwise 409 `invalid_transition`. Location only with `in`/`out` and only if the tenant allows location stamping (otherwise 422 `location_disabled`).
- **Times** as RFC 3339; responses always in UTC with microseconds. Encode `+` as `%2B` in query parameters.
- **Foreign tenants** and tenants without a membership answer with 404.
- Body at most 64 KiB, only `application/json`.

## Resources (plan, excerpt)

| Method | Path | Purpose |
|--------|------|---------|
| `POST` | `/auth/login` | password sign-in (+ TOTP), ALTCHA after failed attempts |
| `POST` | `/auth/webauthn/begin` · `/auth/webauthn/finish` | passkey sign-in |
| `POST` | `/auth/logout` | end the session |
| `GET` | `/me` | own profile, roles, settings |
| `GET/POST` | `/orgs/{org}/clients` | clients |
| `GET/POST/PATCH` | `/orgs/{org}/projects` | projects |
| `GET/POST` | `/orgs/{org}/projects/{id}/tasks` | tasks |
| `GET/POST` | `/orgs/{org}/tags` | tags |
| `GET/POST` | `/orgs/{org}/time-entries` | time entries (filters: user, project, period) |
| `PATCH` | `/orgs/{org}/time-entries/{id}` | change (with a reason if locked/someone else's) |
| `POST` | `/orgs/{org}/time-entries/{id}/void` | void with a reason |
| `POST` | `/orgs/{org}/timer/start` · `/timer/stop` | timer |
| `POST` | `/orgs/{org}/clock` | stamp `in` / `out` / `break_start` / `break_end` |
| `GET` | `/orgs/{org}/reports/summary` · `/detailed` · `/weekly` | reports (`format=json|csv|pdf`) |
| `GET/POST` | `/orgs/{org}/timesheets` · `/{id}/submit` · `/{id}/approve` · `/{id}/reject` | approvals |
| `GET/POST` | `/orgs/{org}/time-off/requests` | time-off requests |
| `GET/POST` | `/orgs/{org}/members` | members, invitations |
| `GET/POST/DELETE` | `/orgs/{org}/api-tokens` | API tokens |
| `GET/POST/DELETE` | `/orgs/{org}/webhooks` | webhooks |
| `POST` | `/devices/register` | device registration (public key, attestation) |
| `POST` | `/sync/events` | offline events (batch, signed) |
| `GET` | `/sync/changes?since=…` | changes for apps |
| `POST` | `/hooks/mcon` | incoming M-Con webhook |
| `POST` | `/hooks/acme` | incoming secure-acme-dns webhook (internal only) |

Admin port (loopback): `/healthz`, `/readyz`, `/version`, `/metrics`, `/admin/v1/…`.

## Sync event (mobile/kiosk)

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

`stechuhrd` provides a **Model Context Protocol server** at `/mcp`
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
