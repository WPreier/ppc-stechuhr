<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0002: Datenbank

**Status:** vorgeschlagen

## Kontext
Wenige Betriebsabhängigkeiten, einfache Sicherung, Zielgröße bis einige hundert Benutzer je Installation.

## Entscheidung (Vorschlag)
**SQLite** eingebettet über `rusqlite` mit Feature `bundled` (SQLite-Quelltext fest
versioniert im Build, Public Domain; keine Abhängigkeit von der System-Bibliothek),
WAL-Modus, ein Schreib-Thread (`spawn_blocking`/eigener Worker), Lese-Pool.
Zugriff nur über eine schmale `store`-Schicht, damit ab Phase 5 ein
**PostgreSQL-Adapter** (Crate nach Prüfung, z. B. `tokio-postgres`, MIT/Apache-2.0) ergänzt werden kann.

## Konsequenzen
- Kein separater DB-Server, Backup über die SQLite-Online-Backup-API (`rusqlite::backup`).
- Schreibdurchsatz begrenzt (ausreichend für Stempelvolumen; Batch-Commits für Sync).
- SQLite-Updates kommen über `rusqlite`/`libsqlite3-sys`-Releases und werden im Register vermerkt.
