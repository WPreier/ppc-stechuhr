<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0004: Edge and delivery through SeDat/Seda

[Deutsch](../../adr/0004-edge-und-auslieferung.md) · **English**

**Status:** accepted (client's requirement: use the existing interfaces)

## Decision
- `stechuhrd` listens only on loopback/private addresses; **SeDat** takes care of TLS, ACME, rate limits and IP bans.
- Client IP exclusively through **PROXY v2** from allowed peers.
- The web interface is static and served from RAM by **Seda**.
- Internal TLS endpoints (kiosk mTLS, admin, replication) obtain certificates through **secure-acme-dns**.
- Email exclusively through **M-Con**, bot protection following the **tannbru/ALTCHA** pattern.

## Consequences
`stechuhrd` needs neither its own public TLS stack nor ACME logic. Details: [INTEGRATIONS.md](../INTEGRATIONS.md).
