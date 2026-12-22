<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Threat model (STRIDE)

[Deutsch](../THREAT_MODEL.md) · **English**

## Assets worth protecting

1. Working-time data (legally relevant, basis for pay)
2. Personal data (name, email, time off incl. sick leave = especially sensitive in this context)
3. Credentials, sessions, API tokens, device keys
4. Availability of stamping (start of work without a stamp = problem of proof)
5. Billing data (hourly rates, clients)

## Trust boundaries

```text
[Internet] ─┤TB1├─ SeDat ─┤TB2├─ stechuhrd ─┤TB3├─ PostgreSQL (Unix socket)
                                   │
                                   ├─┤TB4├─ M-Con / secure-acme-dns
[Mobile device] ─┤TB5├─ (offline queue, device keys)
[Kiosk tablet] ─┤TB6├─ (physically accessible)
```

## Threats and measures

| ID | STRIDE | Threat | Measure |
|----|--------|--------|---------|
| T01 | S | Account takeover through credential stuffing | passkeys, mandatory MFA for privileged roles, rate limits, ALTCHA, leak list |
| T02 | S | Forged client IP through headers | only PROXY v2 from the allowlist, headers ignored |
| T03 | S | Colleague stamps for a colleague ("buddy punching") at the kiosk | PIN + NFC/QR, optional photo-free two factors (PIN + personal tag), evaluation of conspicuous patterns |
| T04 | T | Later manipulation of times by admin/DB access | hash chain, daily signed anchor via M-Con, voiding instead of deleting |
| T05 | T | Manipulated client time on a mobile device | server time is authoritative, monotonic clock + deviation stored, flag |
| T06 | R | Employee disputes a stamp | device signature, audit, signable working-time record |
| T07 | I | IDOR: access to another organisation/person | tenant filter in the store **plus** PostgreSQL row-level security, app role without `BYPASSRLS`, UUIDv7, automated foreign-access tests |
| T08 | I | Data leak through reports/exports/shared links | rights check on export, shared links with expiry and revocation, audit |
| T09 | I | Data leak through MCP/AI client | token scopes, read scopes only by default, logging of every tool use, no mass exports via MCP |
| T10 | I | Loss/theft of a mobile device | keys not exportable, device can be blocked on the server, local DB encrypted, biometrics |
| T11 | D | Overload of the API | SeDat limits/bans, own limits, write worker with a queue limit |
| T12 | D | Server failure at the start of work | offline stamping in apps/kiosk, watchdog restart, restore ≤ 1 h |
| T13 | E | Privilege escalation through a role change | owner/admin only, MFA confirmation (step-up), audit, session rotation |
| T14 | E | Breakout from the process | systemd sandbox, no root, seccomp filter, no capabilities |
| T15 | T | Compromised dependency (supply chain) | minimal principle, `Cargo.lock`, `cargo deny` (crates.io only, no Git sources), `cargo audit`, register, `cargo vendor` + review of updates |
| T16 | S | Forged webhook (M-Con, secure-acme-dns) | HMAC check, time window, deduplication, only from allowed source IPs |
| T17 | I | Sensitive data in logs | structured logs with a field allowlist, pseudonymisation |

The model is reviewed for every new interface and before every minor release.
