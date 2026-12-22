<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0006: Multi-tenancy

[Deutsch](../../adr/0006-mandantenfaehigkeit.md) · **English**

**Status:** accepted (decision by Wolfgang Preier, 2026-12-19)

## Context
One installation is to serve several organisations (tenants). A mistake in
tenant separation would be the most serious data protection incident imaginable.

## Decision
1. **One database, one schema, column `organization_id`** in every tenant table
   (foreign key, part of every unique index).
2. **Two layers of protection:**
   - Code: the `store` layer requires a `TenantContext` for every query; without it the call does not compile (type system).
   - Database: **row-level security** `USING (organization_id = current_setting('stechuhr.org_id')::uuid)`
     on all tenant tables, `FORCE ROW LEVEL SECURITY`, app role without `BYPASSRLS`.
     Every transaction sets `SET LOCAL stechuhr.org_id`.
3. A user can be a member of several tenants (`membership`); the active organisation is in the path (`/organizations/{org}/…`) and is checked against the membership.
4. Tenant-wide settings: legal rules (AZG profile), public-holiday calendar, mandatory fields, retention periods, GPS permission, M-Con sender.
5. Platform administration (create, suspend, delete tenants) only through `stechuhr-ctl` on the host.
6. Export and deletion per tenant (GDPR, end of contract) as separate, audited operations.

## Addendum 0.2.0: access without a tenant

Sign-in, own profile and sessions need access before a tenant is known.
Instead of switching RLS off for this, there are narrowly limited policies with their own context variables:
`stechuhr.login_email` (only `SELECT` on that one account during sign-in),
`stechuhr.session_token` (only the session with this token hash) and `stechuhr.user_id`
(own person, own memberships and the names of their tenants, own credentials).
The tenant tables themselves remain reachable exclusively through `stechuhr.org_id`.

## Consequences
- Tests: an automatic foreign-tenant test for every endpoint; in addition SQL tests that check RLS without a code filter.
- Resource fairness: rate limits per tenant, reports with a time limit.
