<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# API (Entwurf v1)

**Deutsch** · [English](en/API.md)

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

## Umgesetzt (0.2.1)

Basis `/api/v1`, nur über SeDat erreichbar. Fehler als RFC 9457 mit stabilem `code`.

| Methode | Pfad | Berechtigung | Zweck |
|---------|------|--------------|-------|
| `GET` | `/languages` | – | unterstützte Sprachen mit Links auf die Kataloge ([I18N.md](I18N.md)) |
| `GET` | `/i18n/{code}` | – | Textkatalog einer Sprache |
| `POST` | `/auth/login` | – | `{email, password, totp?, client: "web"\|"app"}`. Browser: Cookie + `csrf_token`; App: `token` |
| `POST` | `/auth/logout` | Session | Session beenden (Browser: Cookie wird gelöscht) |
| `GET` | `/me` | Session | Profil, `mfa_enabled`, Mitgliedschaften |
| `PATCH` | `/me` | Session | `{locale}`, z. B. `sl` oder `de-AT`; liefert das Profil. Nicht unterstützt: 422 `invalid_locale` |
| `POST` | `/me/password` | Session | `{current_password, new_password}`; beendet alle anderen Sessions |
| `POST` | `/me/totp/setup` | Session | `{current_password}` → `secret` (Base32) und `otpauth_uri` |
| `POST` | `/me/totp/confirm` | Session | `{code}` schaltet TOTP ein |
| `GET` | `/orgs/{org}/clock` | `ClockOwn` | Zustand `out`/`in`/`break`, seit wann, ob Ortsstempel erlaubt |
| `POST` | `/orgs/{org}/clock` | `ClockOwn` | `{kind, client_time?, location?: {lat, lon, accuracy_m?}}` |
| `GET` | `/orgs/{org}/clock/events?from=&to=&user_id=` | `ClockOwn`, fremde Person `ViewTeam` | Stempel (Standard: letzte 7 Tage, max. 1000) |
| `GET` | `/orgs/{org}/timer` | `TrackOwn` | laufender Timer oder `null` |
| `POST` | `/orgs/{org}/timer/start` | `TrackOwn` | `{project_id?, task_id?, description?, billable?}` |
| `POST` | `/orgs/{org}/timer/stop` | `TrackOwn` | laufenden Timer beenden |
| `GET` | `/orgs/{org}/time-entries?from=&to=&user_id=` | `TrackOwn`, fremde Person `ViewTeam` | Zeiteinträge |
| `GET` | `/orgs/{org}/projects` | `TrackOwn` | aktive Projekte |
| `POST` | `/orgs/{org}/projects` | `ManageProjects` | `{name, color?, billable?}` |
| `GET` | `/orgs/{org}/members` | `ViewTeam` | Mitglieder mit Rolle |

Regeln:

- **Sprache:** `title` in Fehlern folgt `Accept-Language` (ohne Angabe Deutsch); `code` ist sprachunabhängig. Clients werten nur `code` aus.
- **Authentifizierung:** Browser mit Cookie `__Host-stechuhr_session`, Apps mit `Authorization: Bearer <token>`. Ein Token gilt nur auf dem Weg, für den es ausgestellt wurde.
- **CSRF:** Browser-Anfragen außer `GET` brauchen `X-CSRF-Token` aus der Login-Antwort, sonst 403 `csrf`.
- **Anmeldefehler** sind immer 401 `invalid_credentials` (unbekanntes Konto, falsches Passwort, gesperrt). Ist TOTP eingerichtet und fehlt der Code: 401 `mfa_required`. Zu viele Versuche je IP: 429 mit `Retry-After`.
- **Stempel-Übergänge:** `in` nur abwesend, `break_start` nur bei Arbeit, `break_end` nur in Pause, `out` aus Arbeit oder Pause; sonst 409 `invalid_transition`. Ort nur bei `in`/`out` und nur wenn der Mandant den Ortsstempel erlaubt (sonst 422 `location_disabled`).
- **Zeiten** als RFC 3339; Antworten immer UTC mit Mikrosekunden. In Query-Parametern `+` als `%2B` kodieren.
- **Fremde Mandanten** und Mandanten ohne Mitgliedschaft antworten mit 404.
- Body höchstens 64 KiB, nur `application/json`.

## Ressourcen (Plan, Auszug)

| Methode | Pfad | Zweck |
|---------|------|-------|
| `POST` | `/auth/login` | Passwort-Login (+ TOTP), ALTCHA nach Fehlversuchen |
| `POST` | `/auth/webauthn/begin` · `/auth/webauthn/finish` | Passkey-Login |
| `POST` | `/auth/logout` | Sitzung beenden |
| `GET` | `/me` | eigenes Profil, Rollen, Einstellungen |
| `GET/POST` | `/orgs/{org}/clients` | Kunden |
| `GET/POST/PATCH` | `/orgs/{org}/projects` | Projekte |
| `GET/POST` | `/orgs/{org}/projects/{id}/tasks` | Tätigkeiten |
| `GET/POST` | `/orgs/{org}/tags` | Tags |
| `GET/POST` | `/orgs/{org}/time-entries` | Zeiteinträge (Filter: Benutzer, Projekt, Zeitraum) |
| `PATCH` | `/orgs/{org}/time-entries/{id}` | Ändern (mit Begründung, wenn gesperrt/fremd) |
| `POST` | `/orgs/{org}/time-entries/{id}/void` | Stornieren mit Begründung |
| `POST` | `/orgs/{org}/timer/start` · `/timer/stop` | Timer |
| `POST` | `/orgs/{org}/clock` | Stempel `in` / `out` / `break_start` / `break_end` |
| `GET` | `/orgs/{org}/reports/summary` · `/detailed` · `/weekly` | Berichte (`format=json|csv|pdf`) |
| `GET/POST` | `/orgs/{org}/timesheets` · `/{id}/submit` · `/{id}/approve` · `/{id}/reject` | Freigaben |
| `GET/POST` | `/orgs/{org}/time-off/requests` | Abwesenheitsanträge |
| `GET/POST` | `/orgs/{org}/members` | Mitglieder, Einladungen |
| `GET/POST/DELETE` | `/orgs/{org}/api-tokens` | API-Tokens |
| `GET/POST/DELETE` | `/orgs/{org}/webhooks` | Webhooks |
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
