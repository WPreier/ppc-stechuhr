<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Versionierung

**Deutsch** · [English](en/VERSIONING.md)

## 1. Produktversion

- **Semantic Versioning 2.0** `MAJOR.MINOR.PATCH`, einzige Quelle: Datei [`VERSION`](../VERSION).
- `0.x`: Entwicklung, Minor darf inkompatibel sein (wird im CHANGELOG unter **BREAKING** markiert).
- Ab `1.0.0`: Inkompatible API-, Konfigurations- oder Datenänderung → MAJOR.
- Ab Phase 1 steht dieselbe Version in `[workspace.package] version` der `Cargo.toml` (Muster Seda); `stechuhrd --version` und `GET /version` geben sie über `env!("CARGO_PKG_VERSION")` aus. `scripts/bump-version.sh` aktualisiert beide, die CI prüft die Übereinstimmung.

| Phase | Versionsbereich |
|-------|-----------------|
| 0 Planung | `0.0.x` |
| 1 Kern-Server | `0.1.x` |
| 2 Web/Berichte | `0.2.x` |
| 3 Team/Recht | `0.3.x` |
| 4 Mobile/Kiosk | `0.4.x` |
| 5 Integrationen | `0.5.x` |
| 6 Härtung | `0.9.x` → `1.0.0` |

## 2. Weitere Versionen

| Was | Schema | Wo |
|-----|--------|-----|
| REST-API | `/api/v1`, additive Änderungen innerhalb v1 | Pfad, `/version` → `api` |
| Konfiguration | `schema_version: 1` (Ganzzahl, wie Seda „Konfigurationsschema“) | Konfigurationsdatei |
| Datenbank | fortlaufende Migrationsnummer | Tabelle `schema_migrations`, `/version` → `db_schema` |
| Sync-Protokoll | `sync_protocol: 1` | Sync-Endpunkte |
| Signaturverträge | Präfix in der kanonischen Zeichenkette (`stechuhr-webhook-v1`) | Webhooks |
| Mobile Apps | eigene SemVer je App (Android, iOS getrennt) + Build-Nummer | jeweiliges App-Repository |

Die Dokumentation liegt in zwei Sprachen vor (`docs/`, `docs/en/`); beide Fassungen gelten für dieselbe Produktversion.

## 3. Ablauf eines Releases

1. Änderungen stehen unter `## [Unreleased]` in [`CHANGELOG.md`](../CHANGELOG.md) (Format [Keep a Changelog](https://keepachangelog.com/de/1.1.0/)).
2. `scripts/bump-version.sh patch|minor|major` erhöht `VERSION` und legt den CHANGELOG-Abschnitt mit Datum an.
3. Pull Request → CI (Tests, Versions-Konsistenz, Security-Report) → Merge in `main`.
4. Tag `vX.Y.Z` (signiert), Release mit Binaries, SHA-256-Summen, SBOM, Security-Report.

## 4. Commit-Konvention

[Conventional Commits](https://www.conventionalcommits.org/de/v1.0.0/):
`feat:` → Minor, `fix:`/`security:` → Patch, `BREAKING CHANGE:` → Major (ab 1.0),
`docs:`, `test:`, `ci:`, `chore:` → keine Versionsänderung allein.
