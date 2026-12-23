<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# PPC-Stechuhr

[Deutsch](README.md) · **English**

PPC-Stechuhr is an electronic time clock and project time tracker for all
kinds of purposes, with a REST API and MCP server. It is modelled on Clockify, but
self-hosted on Linux, legally sound for Austria and the EU,
tamper-evident, data-minimising, with offline-capable mobile apps and under
the Apache 2.0 licence.

**Version:** [`0.2.4`](VERSION) · **Status:** phase 1 (core server) in progress, see [docs/en/STATUS.md](docs/en/STATUS.md) · **Licence:** [Apache-2.0](LICENSE)

```text
Browser / PWA / Android / iOS / Kiosk / MCP client
        │ HTTPS
        ▼
SeDat (TLS, ACME, Limits) ──PROXY v2──► stechuhrd (Rust) ── PostgreSQL (local)
        └──PROXY v2──► Seda (web interface from RAM)
stechuhrd ──HMAC v2──► M-Con (email) · ALTCHA (tannbru pattern) · secure-acme-dns (internal certificates)
```

## Documentation

| Topic | Document |
|-------|----------|
| **Project plan, phases, open decisions** | [docs/en/PLAN.md](docs/en/PLAN.md) |
| **Implementation status** | [docs/en/STATUS.md](docs/en/STATUS.md) |
| Requirements and comparison with Clockify | [docs/en/REQUIREMENTS.md](docs/en/REQUIREMENTS.md) |
| Architecture | [docs/en/ARCHITECTURE.md](docs/en/ARCHITECTURE.md) |
| Data model | [docs/en/DATA_MODEL.md](docs/en/DATA_MODEL.md) |
| API and MCP (draft) | [docs/en/API.md](docs/en/API.md) |
| Web interface | [docs/en/WEB.md](docs/en/WEB.md) |
| Multilingual support | [docs/en/I18N.md](docs/en/I18N.md) |
| Interfaces to SeDat, Seda, M-Con, tannbru, secure-acme-dns | [docs/en/INTEGRATIONS.md](docs/en/INTEGRATIONS.md) |
| Security and access concept | [docs/en/SECURITY.md](docs/en/SECURITY.md) |
| Threat model | [docs/en/THREAT_MODEL.md](docs/en/THREAT_MODEL.md) |
| Operation, backup, updates | [docs/en/OPERATIONS.md](docs/en/OPERATIONS.md) |
| Preparing and operating the target host kmbhelp | [docs/en/DEPLOY_KMBHELP.md](docs/en/DEPLOY_KMBHELP.md) |
| Mobile apps and kiosk | [docs/en/MOBILE.md](docs/en/MOBILE.md) |
| Dependencies and licences | [docs/en/DEPENDENCIES.md](docs/en/DEPENDENCIES.md) |
| Law and data protection (AZG, GDPR) | [docs/en/COMPLIANCE.md](docs/en/COMPLIANCE.md) |
| Versioning | [docs/en/VERSIONING.md](docs/en/VERSIONING.md) |
| Architecture decisions | [docs/en/adr/README.md](docs/en/adr/README.md) |
| Changes (German) | [CHANGELOG.md](CHANGELOG.md) |
| Reporting vulnerabilities | [SECURITY.en.md](SECURITY.en.md) |

## Building and testing

```sh
cargo test --workspace      # needs a local PostgreSQL server (initdb), no running service required
node --test web/*.test.mjs
cargo build --release --locked
./target/release/stechuhrd --lang en --config configs/stechuhr.en.toml.example --secrets /path/secrets.toml --validate
```

## Versioning

The version is in [`VERSION`](VERSION) and follows SemVer. `scripts/bump-version.sh patch|minor|major`
raises it and creates the CHANGELOG section. `scripts/check-version.sh` checks version,
CHANGELOG, licence notes, links and that both language versions exist; CI runs it on every push.

## Vendor

**Penguin Power Communication**, Ing. Wolfgang Preier
Sportplatzgasse 3, 7441 Pilgersdorf, Austria
[preier@ppc.at](mailto:preier@ppc.at) · [ppc.at](https://ppc.at)

Co-author: Claude (Anthropic). Details: [AUTHORS.md](AUTHORS.md), [NOTICE](NOTICE).

## Licence

Copyright 2026 Ing. Wolfgang Preier. Licensed under the [Apache License 2.0](LICENSE).
