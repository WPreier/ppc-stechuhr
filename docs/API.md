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

## Umgesetzt (0.2.3)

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
| `POST` | `/orgs/{org}/timer/start` | `TrackOwn` | `{project_id?, task_id?, description?, billable?, tag_ids?}` |
| `POST` | `/orgs/{org}/timer/stop` | `TrackOwn` | laufenden Timer beenden |
| `GET` | `/orgs/{org}/time-entries?from=&to=&user_id=&include_voided=` | `TrackOwn`, fremde Person `ViewTeam` | Zeiteinträge; stornierte nur mit `include_voided=true` |
| `POST` | `/orgs/{org}/time-entries` | `TrackOwn` | eigene Zeit nachtragen: `{start_at, end_at, project_id?, task_id?, description?, billable?, tag_ids?}` |
| `PATCH` | `/orgs/{org}/time-entries/{id}` | `TrackOwn`, fremde Person `CorrectTeam` | dieselben Felder, dazu `reason` (bei fremden Einträgen Pflicht) |
| `POST` | `/orgs/{org}/time-entries/{id}/void` | `TrackOwn`, fremde Person `CorrectTeam` | `{reason}`: stornieren |
| `GET` | `/orgs/{org}/projects?include_archived=` | `TrackOwn` | Projekte |
| `POST` | `/orgs/{org}/projects` | `ManageProjects` | `{name, color?, billable?, client_id?}` |
| `PATCH` | `/orgs/{org}/projects/{id}` | `ManageProjects` | `{name?, color?, billable?, client_id?, archived?}` |
| `GET` | `/orgs/{org}/projects/{id}/tasks?include_archived=` | `TrackOwn` | Tätigkeiten eines Projekts |
| `POST` | `/orgs/{org}/projects/{id}/tasks` | `ManageProjects` | `{name}` |
| `PATCH` | `/orgs/{org}/tasks/{id}` | `ManageProjects` | `{name?, archived?}` |
| `GET` | `/orgs/{org}/clients?include_archived=`, `/tags?include_archived=` | `TrackOwn` | Kunden, Tags |
| `POST` | `/orgs/{org}/clients`, `/tags` | `ManageProjects` | `{name}`; Tag-Namen sind je Mandant eindeutig (409 `conflict`) |
| `PATCH` | `/orgs/{org}/clients/{id}`, `/tags/{id}` | `ManageProjects` | `{name?, archived?}` |
| `GET` | `/orgs/{org}/members` | `ViewTeam` | Mitglieder mit Rolle und Status |
| `PATCH` | `/orgs/{org}/members/{user_id}` | `ManageMembers` | `{role?, status?: "active"\|"disabled"}` |
| `GET` | `/orgs/{org}/invitations` | `ManageMembers` | offene Einladungen |
| `POST` | `/orgs/{org}/invitations` | `ManageMembers` | `{email, role}`; die Antwort enthält einmalig `token` |
| `POST` | `/orgs/{org}/invitations/{id}/revoke` | `ManageMembers` | Einladung widerrufen |
| `POST` | `/invitations/accept` | – | `{token, name, password}`: neues Konto anlegen und beitreten |
| `POST` | `/me/invitations/accept` | Session | `{token}`: mit bestehendem Konto beitreten |

Regeln:

- **Sprache:** `title` in Fehlern folgt `Accept-Language` (ohne Angabe Deutsch); `code` ist sprachunabhängig. Clients werten nur `code` aus.
- **Authentifizierung:** Browser mit Cookie `__Host-stechuhr_session`, Apps mit `Authorization: Bearer <token>`. Ein Token gilt nur auf dem Weg, für den es ausgestellt wurde.
- **CSRF:** Browser-Anfragen außer `GET` brauchen `X-CSRF-Token` aus der Login-Antwort, sonst 403 `csrf`.
- **Anmeldefehler** sind immer 401 `invalid_credentials` (unbekanntes Konto, falsches Passwort, gesperrt). Ist TOTP eingerichtet und fehlt der Code: 401 `mfa_required`. Zu viele Versuche je IP: 429 mit `Retry-After`.
- **Stempel-Übergänge:** `in` nur abwesend, `break_start` nur bei Arbeit, `break_end` nur in Pause, `out` aus Arbeit oder Pause; sonst 409 `invalid_transition`. Ort nur bei `in`/`out` und nur wenn der Mandant den Ortsstempel erlaubt (sonst 422 `location_disabled`).
- **Zeiten** als RFC 3339; Antworten immer UTC mit Mikrosekunden. In Query-Parametern `+` als `%2B` kodieren.
- **Fremde Mandanten** und Mandanten ohne Mitgliedschaft antworten mit 404.
- **PATCH:** nicht genannte Felder bleiben unverändert. `null` ist nur bei `project_id`, `task_id` und `client_id` erlaubt und entfernt den Verweis. Wechselt das Projekt ohne neue `task_id`, entfällt die Tätigkeit. `billable` bleibt beim Projektwechsel unverändert.
- **Zeiteinträge:** Ende nach Beginn (422 `invalid_range`), nicht in der Zukunft (422 `in_future`, eine Minute Toleranz), keine Überschneidung mit eigenen Einträgen oder dem laufenden Timer (409 `time_entry_overlap`). Ein `end_at` am laufenden Timer beendet ihn.
- **Begründung:** 3 bis 500 Zeichen, Pflicht beim Stornieren und bei fremden Einträgen (422 `reason_required`). Stornierte Einträge sind nicht mehr änderbar (409 `voided`). Alter und neuer Wert jedes geänderten Feldes stehen in der Audit-Kette.
- **Archivieren:** `archived: true` blendet Stammdaten aus und sperrt sie für neue Verweise (422 `archived` bei Projekten, sonst `invalid_reference`); bestehende Einträge behalten sie, `false` holt sie zurück. Projekte eines archivierten Kunden bleiben aktiv. Gelöscht wird nichts.
- **Mitglieder:** Die eigene Mitgliedschaft ist nicht änderbar (409 `own_membership`), Inhaber ändert nur ein Inhaber. Rolle und Status wirken bei der nächsten Anfrage. Ein laufender Timer läuft beim Deaktivieren weiter und ist per `PATCH` zu beenden.
- **Einladungen:** 7 Tage und einmal gültig; eine neue Einladung an dieselbe Adresse ersetzt die offene. Sie gilt nur, solange die einladende Person die Rolle noch vergeben darf (sonst 422 `invitation_invalid`). Gibt es zur Adresse schon ein Konto: 409 `account_exists`, dann anmelden und `/me/invitations/accept` nutzen; die Adresse muss übereinstimmen (403 `invitation_email`). Annahmen zählen zum Ratenlimit der Anmeldung.
- Body höchstens 64 KiB, nur `application/json`.

## Ressourcen (Plan, Auszug)

| Methode | Pfad | Zweck |
|---------|------|-------|
| `POST` | `/auth/login` | Passwort-Login (+ TOTP), ALTCHA nach Fehlversuchen |
| `POST` | `/auth/webauthn/begin` · `/auth/webauthn/finish` | Passkey-Login |
| `POST` | `/auth/logout` | Sitzung beenden |
| `GET` | `/me` | eigenes Profil, Rollen, Einstellungen |
| `GET` | `/orgs/{org}/reports/summary` · `/detailed` · `/weekly` | Berichte (`format=json|csv|pdf`) |
| `GET/POST` | `/orgs/{org}/timesheets` · `/{id}/submit` · `/{id}/approve` · `/{id}/reject` | Freigaben |
| `GET/POST` | `/orgs/{org}/time-off/requests` | Abwesenheitsanträge |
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
