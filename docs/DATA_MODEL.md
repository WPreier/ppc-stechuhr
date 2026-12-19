<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Datenmodell (Entwurf)

Alle Tabellen tragen `id` (UUIDv7, Typ `uuid`), `created_at`, `updated_at` (`timestamptz`) und —
außer globalen Tabellen — `organization_id`. Fremdschlüssel sind erzwungen.

```text
organization 1─* membership *─1 user
organization 1─* client 1─* project 1─* task
organization 1─* tag *─* time_entry
project 1─* project_member *─1 user
user 1─* time_entry *─1 project/task
user 1─* clock_event                 (Kommen/Gehen/Pause, Rohdaten)
user 1─* timesheet 1─* approval
user 1─* time_off_request *─1 time_off_policy
organization 1─* work_schedule 1─* user_schedule
organization 1─* holiday_calendar 1─* holiday
user 1─* device 1─* sync_event
organization 1─* api_token, webhook, webhook_delivery
global: session, webauthn_credential, totp_secret, audit_log, outbox, schema_migrations
```

## Kerntabellen

| Tabelle | Wichtige Felder | Hinweise |
|---------|-----------------|----------|
| `user` | email (eindeutig), name, locale, tz, status | Passwort-Hash separat (`user_password`) |
| `membership` | user_id, organization_id, role, cost_rate, hourly_rate, pin_hash, nfc_tag_hash | Rolle je Organisation |
| `project` | client_id, name, color, billable, visibility, budget_hours, budget_amount, archived_at | |
| `time_entry` | user_id, project_id, task_id, description, start_at, end_at, tz, billable, rate_snapshot, source (`web`/`app`/`kiosk`/`api`/`mcp`/`import`), voided_at, void_reason, locked | Ende `NULL` = laufender Timer (max. 1 je Benutzer) |
| `clock_event` | user_id, type, server_time, client_time, device_id, location (optional: lat, lon, accuracy_m; nur bei Mandanten-Freigabe), sig | Unveränderlich; Arbeitszeit wird daraus berechnet |
| `timesheet` | user_id, period_start, period_end, status (`open`/`submitted`/`approved`/`rejected`) | Genehmigt → Einträge gesperrt |
| `time_off_request` | user_id, policy_id, from, to, half_day, status, approver_id | Krankenstand ohne Diagnose |
| `work_schedule` | Soll je Wochentag, Gleitzeitrahmen, Pausenregel, Überstundenregel | |
| `device` | user_id, public_key (SPKI), platform, attestation, last_seq, revoked_at | |
| `audit_log` | seq, ts, actor, action, entity, entity_id, before_hash, after_hash, prev_hash, hash | Append-only, Trigger verhindert UPDATE/DELETE |
| `outbox` | kind (`mail`/`webhook`), payload, attempts, next_at, state | |

## Regeln

- Höchstens ein laufender Timer je Benutzer (Teilindex `WHERE end_at IS NULL`).
- Überschneidende Einträge desselben Benutzers sind standardmäßig verboten (konfigurierbar).
- Stundensatz wird beim Speichern als `rate_snapshot` festgehalten; spätere Satzänderungen verändern alte Berichte nicht.
- Geldbeträge als `bigint` in Cent + ISO-4217-Währung.
- Jede Mandantentabelle hat Row-Level-Security auf `organization_id` ([ADR-0006](adr/0006-mandantenfaehigkeit.md)); eindeutige Indizes beginnen mit `organization_id`.
