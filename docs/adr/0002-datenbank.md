<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0002: Datenbank

**Status:** vorgeschlagen

## Kontext
Wenige Betriebsabhängigkeiten, einfache Sicherung, Zielgröße bis einige hundert Benutzer je Installation.

## Entscheidung (Vorschlag)
**SQLite** eingebettet über `modernc.org/sqlite` (kein cgo, bereits in M-Con im Einsatz),
WAL-Modus, ein Schreib-Worker. Zugriff ausschließlich über `database/sql` und eine
schmale Store-Schicht, damit ab Phase 5 ein **PostgreSQL-Adapter** (Treiber nach
Prüfung, z. B. `pgx`, MIT) ergänzt werden kann.

## Konsequenzen
- Kein separater DB-Server, Backup über Online-Backup-API.
- Schreibdurchsatz begrenzt (ausreichend für Stempelvolumen; Batch-Commits für Sync).
- SQL bleibt im portablen Teil (keine SQLite-Sonderfunktionen in Domänenlogik).
