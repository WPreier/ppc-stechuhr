<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Changelog

Alle relevanten Änderungen an der PPC-Stechuhr werden hier dokumentiert.

Das Format folgt [Keep a Changelog](https://keepachangelog.com/de/1.1.0/),
die Versionierung [Semantic Versioning](https://semver.org/lang/de/) (siehe [docs/VERSIONING.md](docs/VERSIONING.md)).

## [Unreleased]

## [0.1.0] - 2026-12-19

### Added

- Rust-Workspace mit `stechuhrd` (Daemon), `stechuhr-ctl` (Verwaltung) und `stechuhr-server` (Bibliothek).
- TOML-Konfiguration Schema 1 mit fail-closed Validierung, `--validate`, `--resetconfig`, Reload per SIGHUP; Secrets-Datei mit Rechteprüfung.
- Eigener PROXY-v1/v2-Parser, Peer-Allowlist, HTTP/1.1-Server mit Limits, Timeouts, Sicherheits-Headern und Request-ID.
- Endpunkte `/api/v1/version`, `/healthz`, `/readyz`, `/version`, `/metrics` (Bearer).
- PostgreSQL über Unix-Socket, eingebettete Migrationen mit Prüfsummen, `stechuhr-ctl migrate|status`.
- Schema 0001 mit Mandantentrennung per Row-Level-Security, unveränderlichen Stempeln und Audit-Tabelle.
- systemd-Unit (notify, Watchdog, Sandbox), sysusers/tmpfiles, `deny.toml`, CI mit PostgreSQL 17, Clippy, Format, cargo-deny.
- `docs/STATUS.md`.

## [0.0.7] - 2026-12-19

### Fixed

- Runbook kmbhelp: PostgreSQL-TCP nicht global abschalten (andere Dienste nutzen `localhost:5432`); stattdessen weisen `pg_hba.conf`-Zeilen TCP für die Stechuhr-Rollen ab.

## [0.0.6] - 2026-12-19

### Changed

- kmbhelp vorbereitet (PostgreSQL-Rollen, Peer-Auth, Benutzer, Verzeichnisse); Stand im Runbook vermerkt.
- Web-Oberfläche auf Seda-Port 8004, weil 8003 auf kmbhelp belegt ist; Hostname `zeit.ppc.at`.
- Runbook A2: Prüfung auf andere PostgreSQL-Nutzer vor dem Abschalten von TCP.

## [0.0.5] - 2026-12-19

### Changed

- GPS entschieden: Ortsstempel nur beim Kommen/Gehen, Opt-in je Mandant, kein Geofencing, kein Tracking.

## [0.0.4] - 2026-12-19

### Added

- Runbook `docs/DEPLOY_KMBHELP.md`: Vorbereitung des Zielhosts kmbhelp (PostgreSQL, Rollen mit Peer-Auth, Systembenutzer, Verzeichnisse) und Deploy-Zugang ohne Weitergabe privater Schlüssel.
- ADR-0006 Mandantenfähigkeit mit Row-Level-Security.

### Changed

- Datenbank **PostgreSQL** lokal über Unix-Socket statt SQLite (ADR-0002 angenommen); Backup mit `pg_dump` und WAL-Archiv; Migrationen über `stechuhr-ctl migrate` mit eigener Eigentümer-Rolle.
- Konfiguration **TOML** angenommen (ADR-0003).
- Mehrere Mandanten je Installation ab Phase 1 (F-TM-11 Muss).
- IDs als UUIDv7 statt ULID (nativer PostgreSQL-Typ `uuid`).
- Zielhost Debian 13 `kmbhelp`; Web-Oberfläche als neue Seda-Site `127.0.0.1:8003`.

## [0.0.3] - 2026-12-19

### Changed

- Krypto-Provider `ring` festgelegt; `aws-lc-rs`/`aws-lc-sys` werden per `deny.toml` ausgeschlossen.

## [0.0.2] - 2026-12-19

### Changed

- Server-Sprache **Rust** statt Go (ADR-0001 angenommen); Architektur als Cargo-Workspace, Abhängigkeitsregister auf geprüfte Crates aus SeDat/Seda umgestellt, `cargo deny`/`cargo audit`/`cargo fuzz` in Sicherheitsprozess und CI-Plan.
- Lizenzrichtlinie: alle mit Apache-2.0 kompatiblen Lizenzen erlaubt (ASF-Kategorie A), MPL-2.0 mit Auflage.
- Mobile: Android und iOS getrennt geführt, ohne gemeinsame Codebasis; gemeinsam sind nur API-, Sync- und Signaturverträge mit Testvektoren.
- Konfiguration TOML wie SeDat/Seda vorgeschlagen (ADR-0003), SQLite über `rusqlite` (ADR-0002).

## [0.0.1] - 2026-12-19

### Added

- Projektplan mit Phasen 0–6 und Clockify-Vergleich (`docs/PLAN.md`, `docs/REQUIREMENTS.md`).
- Systemdokumentation: Architektur, Datenmodell, API-Entwurf inkl. MCP, Mobile/Kiosk, Betrieb.
- Sicherheitskonzept, Bedrohungsmodell (STRIDE), Recht und Datenschutz (AZG, DSGVO).
- Schnittstellenbeschreibung zu SeDat 0.3.1, Seda 0.2.11, M-Con 0.2.8, tannbru 0.1.0.7, secure-acme-dns 0.0.10.
- Abhängigkeitsrichtlinie mit Lizenz-Allowlist und Register.
- Versionierung: `VERSION`, `scripts/bump-version.sh`, CI-Prüfung der Versions-Konsistenz.
- Architekturentscheidungen ADR-0001 bis ADR-0005.
