<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Versioning

[Deutsch](../VERSIONING.md) · **English**

## 1. Product version

- **Semantic Versioning 2.0** `MAJOR.MINOR.PATCH`, single source: the file [`VERSION`](../../VERSION).
- `0.x`: development, a minor release may be incompatible (marked in the CHANGELOG under **BREAKING**).
- From `1.0.0`: incompatible API, configuration or data change → MAJOR.
- From phase 1 the same version is in `[workspace.package] version` in `Cargo.toml` (pattern Seda); `stechuhrd --version` and `GET /version` print it through `env!("CARGO_PKG_VERSION")`. `scripts/bump-version.sh` updates both, CI checks that they match.

| Phase | Version range |
|-------|---------------|
| 0 Planning | `0.0.x` |
| 1 Core server | `0.1.x` |
| 2 Web/reports | `0.2.x` |
| 3 Team/law | `0.3.x` |
| 4 Mobile/kiosk | `0.4.x` |
| 5 Integrations | `0.5.x` |
| 6 Hardening | `0.9.x` → `1.0.0` |

## 2. Other versions

| What | Scheme | Where |
|------|--------|-------|
| REST API | `/api/v1`, additive changes within v1 | path, `/version` → `api` |
| Configuration | `schema_version: 1` (integer, like Seda's configuration schema) | configuration file |
| Database | consecutive migration number | table `schema_migrations`, `/version` → `db_schema` |
| Sync protocol | `sync_protocol: 1` | sync endpoints |
| Signature contracts | prefix in the canonical string (`stechuhr-webhook-v1`) | webhooks |
| Mobile apps | own SemVer per app (Android, iOS separate) + build number | the respective app repository |

The documentation exists in two languages (`docs/`, `docs/en/`); both apply to the same product version.

## 3. Release procedure

1. Changes are listed under `## [Unreleased]` in [`CHANGELOG.md`](../../CHANGELOG.md) (format [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)).
2. `scripts/bump-version.sh patch|minor|major` raises `VERSION` and creates the dated CHANGELOG section.
3. Pull request → CI (tests, version consistency, security report) → merge into `main`.
4. Tag `vX.Y.Z` (signed), release with binaries, SHA-256 sums, SBOM, security report.

## 4. Commit convention

[Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/):
`feat:` → minor, `fix:`/`security:` → patch, `BREAKING CHANGE:` → major (from 1.0),
`docs:`, `test:`, `ci:`, `chore:` → no version change on their own.
