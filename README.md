<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# PPC-Time

PPC-Time is an electronic time clock and project time tracker for all
kinds of purposes, with a REST API and MCP server. It is modelled on Clockify, but
self-hosted on Linux, legally sound for Austria and the EU,
tamper-evident, data-minimising, with offline-capable mobile apps and under
the Apache 2.0 licence.

**Version:** [`0.2.10`](VERSION) · **Status:** phase 1 (core server) in progress, see [docs/STATUS.md](docs/STATUS.md) · **Licence:** [Apache-2.0](LICENSE)

```text
Browser / PWA / Android / iOS / Kiosk / MCP client
        │ HTTPS
        ▼
SeDat (TLS, ACME, Limits) ──PROXY v2──► ppc-timed (Rust) ── PostgreSQL (local)
        └──PROXY v2──► Seda (web interface from RAM)
ppc-timed ──HMAC v2──► M-Con (email) · ALTCHA (tannbru pattern) · secure-acme-dns (internal certificates)
```

## Documentation

| Topic | Document |
|-------|----------|
| **Project plan, phases, open decisions** | [docs/PLAN.md](docs/PLAN.md) |
| **Implementation status** | [docs/STATUS.md](docs/STATUS.md) |
| Requirements and comparison with Clockify | [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) |
| Architecture | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Data model | [docs/DATA_MODEL.md](docs/DATA_MODEL.md) |
| API and MCP (draft) | [docs/API.md](docs/API.md) |
| Web interface | [docs/WEB.md](docs/WEB.md) |
| Multilingual support | [docs/I18N.md](docs/I18N.md) |
| Interfaces to SeDat, Seda, M-Con, tannbru, secure-acme-dns | [docs/INTEGRATIONS.md](docs/INTEGRATIONS.md) |
| Security and access concept | [docs/SECURITY.md](docs/SECURITY.md) |
| Threat model | [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md) |
| Operation, backup, updates | [docs/OPERATIONS.md](docs/OPERATIONS.md) |
| Preparing and operating the target host kmbhelp | [docs/DEPLOY_KMBHELP.md](docs/DEPLOY_KMBHELP.md) |
| Mobile apps and kiosk | [docs/MOBILE.md](docs/MOBILE.md) |
| Dependencies and licences | [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md) |
| Law and data protection (AZG, GDPR) | [docs/COMPLIANCE.md](docs/COMPLIANCE.md) |
| Versioning | [docs/VERSIONING.md](docs/VERSIONING.md) |
| Architecture decisions | [docs/adr/README.md](docs/adr/README.md) |
| Changes | [CHANGELOG.md](CHANGELOG.md) |
| Reporting vulnerabilities | [SECURITY.md](SECURITY.md) |

## Building and testing

```sh
cargo test --workspace      # needs a local PostgreSQL server (initdb), no running service required
node --test web/*.test.mjs
cargo build --release --locked
./target/release/ppc-timed --config configs/ppc-time.toml.example --secrets /path/secrets.toml --validate
```

## Versioning

The version is in [`VERSION`](VERSION) and follows SemVer. `scripts/bump-version.sh patch|minor|major`
raises it and creates the CHANGELOG section. `scripts/check-version.sh` checks version,
CHANGELOG, licence notes and links; CI runs it on every push.

## Vendor

**Penguin Power Communication**, Ing. Wolfgang Preier
Sportplatzgasse 3, 7441 Pilgersdorf, Austria
[preier@ppc.at](mailto:preier@ppc.at) · [ppc.at](https://ppc.at)

Co-author: Claude (Anthropic). Details: [AUTHORS.md](AUTHORS.md), [NOTICE](NOTICE).

## Licence

Copyright 2026 Ing. Wolfgang Preier. Licensed under the [Apache License 2.0](LICENSE).
