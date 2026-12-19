<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# API (Entwurf v1)

Basis: `https://<host>/api/v1`. JSON (UTF-8), Zeiten als RFC 3339 mit Offset,
IDs als UUIDv7. Die maschinenlesbare Spezifikation entsteht in Phase 1 als
`api/openapi.yaml` und ist die verbindliche Quelle; dieses Dokument beschreibt
die Grundsätze.

## Grundsätze

- **Versionierung im Pfad** (`/api/v1`). Innerhalb v1 nur additive Änderungen; Entfernen/Umbenennen erst in v2 mit mindestens 6 Monaten Parallelbetrieb.
- **Authentifizierung:** Sitzungs-Cookie (Web), `Authorization: Bearer stu_…` (API-Token), Geräte-Signatur (Apps, zusätzlich zum Token).
- **Idempotenz:** `Idempotency-Key` für alle `POST`, die etwas anlegen.
- **Optimistic Locking:** `ETag` / `If-Match` bei `PATCH`/`DELETE`; Konflikt → 412.
- **Paginierung:** Cursor-basiert (`?cursor=…&limit=…`, max. 500).
- **Fehlerformat** (RFC 9457 Problem Details):

  ```json
  {"type":"https://zeit.example.at/problems/overlap","title":"overlap","status":409,"code":"time_entry_overlap","detail":"…","request_id":"…"}
  ```

- **Rate-Limits:** Header `RateLimit-Policy` / `RateLimit` (IETF-Entwurf), 429 mit `Retry-After`.

## Ressourcen (Auszug)

| Methode | Pfad | Zweck |
|---------|------|-------|
| `POST` | `/auth/login` | Passwort-Login (+ TOTP), ALTCHA nach Fehlversuchen |
| `POST` | `/auth/webauthn/begin` · `/auth/webauthn/finish` | Passkey-Login |
| `POST` | `/auth/logout` | Sitzung beenden |
| `GET` | `/me` | eigenes Profil, Rollen, Einstellungen |
| `GET/POST` | `/organizations/{org}/clients` | Kunden |
| `GET/POST/PATCH` | `/organizations/{org}/projects` | Projekte |
| `GET/POST` | `/organizations/{org}/projects/{id}/tasks` | Tätigkeiten |
| `GET/POST` | `/organizations/{org}/tags` | Tags |
| `GET/POST` | `/organizations/{org}/time-entries` | Zeiteinträge (Filter: Benutzer, Projekt, Zeitraum) |
| `PATCH` | `/organizations/{org}/time-entries/{id}` | Ändern (mit Begründung, wenn gesperrt/fremd) |
| `POST` | `/organizations/{org}/time-entries/{id}/void` | Stornieren mit Begründung |
| `POST` | `/organizations/{org}/timer/start` · `/timer/stop` | Timer |
| `POST` | `/organizations/{org}/clock` | Stempel `in` / `out` / `break_start` / `break_end` |
| `GET` | `/organizations/{org}/reports/summary` · `/detailed` · `/weekly` | Berichte (`format=json|csv|pdf`) |
| `GET/POST` | `/organizations/{org}/timesheets` · `/{id}/submit` · `/{id}/approve` · `/{id}/reject` | Freigaben |
| `GET/POST` | `/organizations/{org}/time-off/requests` | Abwesenheitsanträge |
| `GET/POST` | `/organizations/{org}/members` | Mitglieder, Einladungen |
| `GET/POST/DELETE` | `/organizations/{org}/api-tokens` | API-Tokens |
| `GET/POST/DELETE` | `/organizations/{org}/webhooks` | Webhooks |
| `POST` | `/devices/register` | Geräte-Registrierung (Public Key, Attestierung) |
| `POST` | `/sync/events` | Offline-Ereignisse (Batch, signiert) |
| `GET` | `/sync/changes?since=…` | Änderungen für Apps |
| `POST` | `/hooks/mcon` | Eingehender M-Con-Webhook |
| `POST` | `/hooks/acme` | Eingehender secure-acme-dns-Webhook (nur intern) |

Admin-Port (Loopback): `/healthz`, `/readyz`, `/version`, `/metrics`, `/admin/v1/…`.

## Sync-Ereignis (Mobile/Kiosk)

```json
{
  "device_id": "0194…-…",
  "seq": 4711,
  "type": "clock_in",
  "client_time": "2026-12-19T07:58:12+01:00",
  "monotonic_ms": 123456789,
  "payload": {"project_id": null, "location": null},
  "sig": "base64(ECDSA-P256-SHA256 über kanonisches JSON ohne sig)"
}
```

Server antwortet je Ereignis mit `accepted`, `duplicate` oder `conflict` (+ Grund).

## MCP

`stechuhrd` stellt unter `/mcp` einen **Model-Context-Protocol-Server**
(Transport „Streamable HTTP“) bereit. Authentifizierung per API-Token mit
Scopes; jede Werkzeugnutzung wird auditiert.

| Werkzeug | Scope | Beschreibung |
|----------|-------|--------------|
| `time_entries_query` | `time:read` | Einträge nach Zeitraum/Projekt/Benutzer |
| `report_summary` | `reports:read` | Summen gruppiert |
| `timer_status` | `time:read` | laufender Timer |
| `timer_start` / `timer_stop` | `time:write` | Timer steuern |
| `time_entry_create` | `time:write` | manueller Eintrag (mit Bestätigungshinweis) |
| `projects_list` | `projects:read` | Projekte/Tätigkeiten |
| `time_off_balance` | `timeoff:read` | Urlaubskonto |

Grenzen: maximal 1 000 Einträge je Antwort, keine Massenexporte, keine
Verwaltungsfunktionen (Rollen, Tokens) über MCP. Die MCP-Spezifikationsversion
wird beim Implementierungsbeginn festgelegt und in `/version` ausgewiesen.
