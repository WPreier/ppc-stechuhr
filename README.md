<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# PPC-Stechuhr

**Deutsch** · [English](README.en.md)

PPC-Stechuhr ist eine elektronische Arbeits- und Projektzeiterfassung für alle
möglichen Zwecke, mit REST-API und MCP-Server. Vorbild ist Clockify, aber
selbst gehostet unter Linux, rechtssicher für Österreich und die EU,
manipulationssicher, datensparsam, mit offline-fähigen Mobile Apps und unter
der Apache-2.0-Lizenz.

**Version:** [`0.2.4`](VERSION) · **Status:** Phase 1 (Kern-Server) in Arbeit, siehe [docs/STATUS.md](docs/STATUS.md) · **Lizenz:** [Apache-2.0](LICENSE)

```text
Browser / PWA / Android / iOS / Kiosk / MCP-Client
        │ HTTPS
        ▼
SeDat (TLS, ACME, Limits) ──PROXY v2──► stechuhrd (Rust) ── PostgreSQL (lokal)
        └──PROXY v2──► Seda (Web-Oberfläche aus dem RAM)
stechuhrd ──HMAC v2──► M-Con (E-Mail) · ALTCHA (tannbru-Muster) · secure-acme-dns (interne Zertifikate)
```

## Dokumentation

| Thema | Dokument |
|-------|----------|
| **Projektplan, Phasen, offene Entscheidungen** | [docs/PLAN.md](docs/PLAN.md) |
| **Umsetzungsstand** | [docs/STATUS.md](docs/STATUS.md) |
| Anforderungen und Clockify-Vergleich | [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) |
| Architektur | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Datenmodell | [docs/DATA_MODEL.md](docs/DATA_MODEL.md) |
| API und MCP (Entwurf) | [docs/API.md](docs/API.md) |
| Web-Oberfläche | [docs/WEB.md](docs/WEB.md) |
| Mehrsprachigkeit | [docs/I18N.md](docs/I18N.md) |
| Schnittstellen zu SeDat, Seda, M-Con, tannbru, secure-acme-dns | [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md) |
| Sicherheits- und Zugriffskonzept | [docs/SECURITY.md](docs/SECURITY.md) |
| Bedrohungsmodell | [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md) |
| Betrieb, Backup, Updates | [docs/OPERATIONS.md](docs/OPERATIONS.md) |
| Zielhost kmbhelp vorbereiten und betreiben | [docs/DEPLOY_KMBHELP.md](docs/DEPLOY_KMBHELP.md) |
| Mobile Apps und Kiosk | [docs/MOBILE.md](docs/MOBILE.md) |
| Abhängigkeiten und Lizenzen | [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md) |
| Recht und Datenschutz (AZG, DSGVO) | [docs/COMPLIANCE.md](docs/COMPLIANCE.md) |
| Versionierung | [docs/VERSIONING.md](docs/VERSIONING.md) |
| Architekturentscheidungen | [docs/adr/README.md](docs/adr/README.md) |
| Änderungen | [CHANGELOG.md](CHANGELOG.md) |
| Schwachstellen melden | [SECURITY.md](SECURITY.md) |

## Bauen und testen

```sh
cargo test --workspace      # braucht einen lokalen PostgreSQL-Server (initdb), kein laufender Dienst nötig
node --test web/*.test.mjs
cargo build --release --locked
./target/release/stechuhrd --config configs/stechuhr.toml.example --secrets /pfad/secrets.toml --validate
```

## Versionierung

Die Version steht in [`VERSION`](VERSION) und folgt SemVer. `scripts/bump-version.sh patch|minor|major`
erhöht sie und legt den CHANGELOG-Abschnitt an. `scripts/check-version.sh` prüft Version,
CHANGELOG, Lizenzhinweise, Links und beide Sprachfassungen; die CI führt es bei jedem Push aus.

## Hersteller

**Penguin Power Communication**, Ing. Wolfgang Preier
Sportplatzgasse 3, 7441 Pilgersdorf, Österreich
[preier@ppc.at](mailto:preier@ppc.at) · [ppc.at](https://ppc.at)

Co-Autor: Claude (Anthropic). Details: [AUTHORS.md](AUTHORS.md), [NOTICE](NOTICE).

## Lizenz

Copyright 2026 Ing. Wolfgang Preier. Lizenziert unter der [Apache License 2.0](LICENSE).
