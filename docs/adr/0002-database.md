<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0002: Database

**Status:** accepted (decision by Wolfgang Preier, 2026-12-19: local PostgreSQL)

## Context
The target host `kmbhelp` (Debian 13) is to use a local PostgreSQL database.
PPC-Time is multi-tenant; the separation is to be enforced in the database as well.

## Decision
- **PostgreSQL** from the Debian packages, local on the host.
- Connection **only through the Unix socket** `/run/postgresql` with **peer authentication**
  (system user `ppc-time` → DB role): no password, no TCP port, no TLS needed.
- Client: `tokio-postgres` without the TLS feature, pool `deadpool-postgres`.
- Roles: `ppc_time_owner` (schema, migrations; peer mapping only for root through `ppc-time-ctl migrate`), `ppc_time_app` (service, DML, no `BYPASSRLS`). The roles are not members of each other, so `SET ROLE` from the service to the owner is impossible.
- **Row-level security** for all tenant tables ([ADR-0006](0006-multi-tenancy.md)).
- `audit_log` is `INSERT`/`SELECT` only for `ppc_time_app`; a trigger prevents `UPDATE`/`DELETE`.

## Consequences
- Backups with `pg_dump -Fc` plus WAL archiving (point-in-time recovery).
- CI tests against a real PostgreSQL service of the same major version as on the host.
- PostgreSQL updates come through Debian security updates; major upgrades are planned maintenance.
- SQLite is dropped; the mobile apps still use SQLite locally for the offline queue.
