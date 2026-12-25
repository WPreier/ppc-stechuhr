<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Law and data protection

> **Note:** This document is a technical implementation list, not
> legal advice. All values are configurable and must be legally reviewed
> before productive use (collective agreement, works agreement).

## 1. Working-time records (Austria / EU)

Sources: AZG § 26 ([RIS](https://www.ris.bka.gv.at/), [USP](https://www.usp.gv.at/mitarbeiter/arbeitszeit/arbeitszeitaufzeichnungen.html)),
ECJ C‑55/18 (CCOO, 2019): objective, reliable and accessible system.

| Requirement | Implementation |
|-------------|----------------|
| Record start, end, breaks | `clock_event` (immutable) + calculated working time |
| Objective and reliable | server time, hash chain, voiding instead of deleting, correction with a reason |
| Accessible to employees | self-service access and export at any time; working-time record as PDF/CSV |
| Presentation to the labour inspectorate | export per period/person, checksum and audit verification |
| Flexitime / balance records | working-time models, time accounts |

### Rule checks (warnings, AZG/ARG defaults — configurable)

| Rule | Default |
|------|---------|
| Maximum daily working time | 12 h |
| Maximum weekly working time | 60 h; average 48 h within the reference period |
| Break | 30 min for working time > 6 h |
| Daily rest period | 11 h |
| Weekend rest | 36 h (ARG) |
| Public holidays | statutory holidays AT (§ 7 ARG); further days, e.g. of a federal state, per organisation |

Violations are **not blocked** (reality must remain recordable) but
flagged as a warning and shown in the report.

## 2. GDPR

| Topic | Implementation |
|-------|----------------|
| Legal basis | Art. 6(1)(c) (legal obligation) for working time; project times (b)/(f) — document in the record of processing activities |
| Data minimisation | no screenshots, no activity tracking; location stamp only when clocking in/out, opt-in per tenant (works agreement), own short deletion period |
| Special categories | sick leave without a diagnosis or note, visible only to the person, owner, admin, manager and accounting; kiosk without biometrics |
| Access / export (Art. 15, 20) | `GET /me/export` (JSON + CSV) |
| Rectification (Art. 16) | traceable correction workflow |
| Erasure (Art. 17) | automatic after the retention period; before that, restriction instead of deletion |
| Retention | configurable, proposal 7 years for payroll-relevant data (BAO § 132) — to be reviewed |
| Processing on behalf | self-hosted; template for a processing agreement when operated for third parties |
| Works council | control measure under ArbVG § 96/96a → works agreement required |
| Technical and organisational measures | see [SECURITY.md](SECURITY.md) and [OPERATIONS.md](OPERATIONS.md) |

## 3. Accessibility

WCAG 2.2 AA (web interface and apps); relevant for public-sector clients
and the European Accessibility Act.
