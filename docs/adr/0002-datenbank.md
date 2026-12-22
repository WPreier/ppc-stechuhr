<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0002: Datenbank

**Deutsch** · [English](../en/adr/0002-datenbank.md)

**Status:** angenommen (Entscheidung Wolfgang Preier, 2026-12-19: lokale PostgreSQL)

## Kontext
Der Zielhost `kmbhelp` (Debian 13) soll eine lokale PostgreSQL-Datenbank nutzen.
Die Stechuhr ist mandantenfähig; die Trennung soll zusätzlich in der Datenbank erzwungen werden.

## Entscheidung
- **PostgreSQL** aus den Debian-Paketen, lokal auf dem Host.
- Verbindung **nur über den Unix-Socket** `/run/postgresql` mit **Peer-Authentifizierung**
  (Systembenutzer `stechuhr` → DB-Rolle): kein Passwort, kein TCP-Port, kein TLS nötig.
- Client: `tokio-postgres` ohne TLS-Feature, Pool `deadpool-postgres`.
- Rollen: `stechuhr_owner` (Schema, Migrationen; Peer-Zuordnung nur für root via `stechuhr-ctl migrate`), `stechuhr_app` (Dienst, DML, kein `BYPASSRLS`). Die Rollen sind nicht ineinander Mitglied, ein `SET ROLE` vom Dienst zum Eigentümer ist unmöglich.
- **Row-Level-Security** für alle Mandantentabellen ([ADR-0006](0006-mandantenfaehigkeit.md)).
- `audit_log` ist für `stechuhr_app` nur `INSERT`/`SELECT`; ein Trigger verhindert `UPDATE`/`DELETE`.

## Konsequenzen
- Backups mit `pg_dump -Fc` plus WAL-Archivierung (Point-in-Time-Recovery).
- CI testet gegen einen echten PostgreSQL-Dienst derselben Major-Version wie auf dem Host.
- PostgreSQL-Updates kommen über Debian-Sicherheitsupdates; Major-Upgrades sind geplante Wartungen.
- SQLite entfällt; die Mobile Apps nutzen weiterhin lokal SQLite für die Offline-Warteschlange.
