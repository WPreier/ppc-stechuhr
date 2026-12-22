<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0005: Immutable time data with a hash chain

[Deutsch](../../adr/0005-unveraenderliche-zeitdaten.md) · **English**

**Status:** accepted

## Context
Working-time records must be objective and reliable (ECJ C‑55/18) and are relevant for pay.

## Decision
- Stamps (`clock_event`) are immutable; time entries are voided, not deleted.
- Every write operation creates a link in a SHA-256 hash chain (`audit_log`) that is protected against UPDATE/DELETE by a DB trigger.
- A daily anchor signed with Ed25519 is sent to an archive mailbox via M-Con.

## Consequences
Manipulation is detectable (not preventable for root). Physical deletion only in the GDPR deletion run, which itself creates an anchor.
