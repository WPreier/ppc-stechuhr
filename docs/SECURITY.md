<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Security concept

Yardstick: **OWASP ASVS 4.0 level 2** (server/web), **OWASP MASVS L2** (mobile),
principles from SeDat/Seda/M-Con: *fail-closed*, least privilege, no trust
in forwarded headers, no fallback to weaker methods.
Threat analysis: [THREAT_MODEL.md](THREAT_MODEL.md). Reporting
vulnerabilities: [SECURITY.md](../SECURITY.md).

## 1. Principles

1. **Fail-closed:** invalid configuration, missing secrets, unknown fields → start refused, reload rejected, old configuration stays active.
2. **Defence in depth:** SeDat (edge limits, bans) → `ppc-timed` (own limits, auth, RBAC) → systemd sandbox → file permissions.
3. **Least privilege:** own system user `ppc-time`, no shell, no capabilities, write access only to `/var/lib/ppc-time`.
4. **No home-made cryptography:** only the vetted crypto provider `ring` and `argon2` (RustCrypto). Own code uses `#![forbid(unsafe_code)]`.
5. **No trust in client headers:** client IP only from PROXY v2 of allowed peers, `X-Forwarded-For` is ignored (like Seda/tannbru).

## 2. Access security (authentication)

| Method | Use | Implementation |
|--------|-----|----------------|
| **Passkeys / WebAuthn** | preferred sign-in for web + apps | FIDO2, `userVerification=required`; library after review (see DEPENDENCIES) or a slim own implementation of the verification (ES256/EdDSA through the crypto provider) |
| Password + **TOTP** | fallback (implemented since 0.2.0) | Argon2id (`m=64 MiB, t=3, p=1`, 16-byte salt, RFC 9106), at most 4 calculations in parallel, minimum length 12 characters, no part of the email address; comparison with a local list of leaked passwords planned. TOTP according to RFC 6238 (SHA-1, 6 digits, 30 s, ±1 step), replay protection through the last used step, secret encrypted with ChaCha20-Poly1305 and `data_key` |
| Recovery codes | loss of MFA | 10 one-time codes, stored hashed |
| **Device keys** | mobile apps | ECDSA P-256 in the Android Keystore (StrongBox) / iOS Secure Enclave, registration only after sign-in + confirmation |
| **API tokens** | integrations, MCP | random 256 bits, only the hash (SHA-256) stored, scopes, expiry, prefix `ppt_` for secret scanning |

**Mandatory MFA** for the roles owner, admin, manager, accounting.

**Brute-force protection (0.2.0):** rate limit per client IP (default 10 attempts/minute, also for
password confirmations), account lock after 5 failed attempts for 15 min, twice as long for each further
failed attempt, at most 24 h (temporary only, no permanent lock-out). Unknown accounts,
wrong password and lock give the same response; for unknown accounts a dummy hash is
checked so that the response time reveals nothing. Every attempt is in the audit chain.
An ALTCHA challenge (tannbru) after 3 failed attempts is planned.

**Sessions (0.2.0):** browser: cookie `__Host-ppc_time_session` (`Secure`, `HttpOnly`,
`SameSite=Strict`, `Path=/`), absolute 12 h, idle 120 min. Mobile apps: bearer token,
absolute 90 days, idle 30 days. All values configurable in `[auth]`. Tokens are 256 bits of
randomness; only the SHA-256 is stored. A browser token is not accepted as a bearer token and
vice versa. New token at every sign-in; password change, `set-password` and `reset-mfa`
end the other or all sessions. Mandatory MFA per role will follow.

**CSRF (0.2.0):** `SameSite=Strict` + synchronizer token (`X-CSRF-Token`, hash in the session)
for all browser requests other than `GET`. An additional `Origin` check is planned.

## 3. Authorisation (RBAC)

| Role | Rights (excerpt) |
|------|------------------|
| Owner | everything, incl. deleting the organisation, assigning roles |
| Admin | users, projects, settings, locks; no owner rights |
| Manager | read team/project data, approvals, corrections with a reason |
| Employee | own times, own time-off requests, public projects |
| Accounting | read reports and exports, no changes |
| Kiosk | reserved, no function (terminal not planned) |
| API token / MCP | intersection of the token's scopes and the owner's rights |

Implemented matrix (`crates/server/src/rbac.rs`, fixed by tests). A tenant can give or take the rights marked with ◦ for
managers and accounting (since 0.2.22, `manager_rights` and `accountant_rights` in the settings); ✔ and – show the defaults:

| Permission | owner | admin | manager | member | accountant | kiosk |
|------------|:-----:|:-----:|:-------:|:------:|:----------:|:-----:|
| `ClockOwn` own stamps | ✔ | ✔ | ✔ | ✔ | ✔ | – |
| `TrackOwn` own times, timer, read projects | ✔ | ✔ | ✔ | ✔ | ✔ | – |
| `ViewTeam` members, other people's times | ✔ | ✔ | ✔ | – | ✔ | – |
| `CorrectTeam` add, change or void other people's times with a reason | ✔ | ✔ | ✔ ◦ | – | – ◦ | – |
| `DecideTeam` decide on other people's absences and months | ✔ | ✔ | ✔ ◦ | – | – ◦ | – |
| `DecideOwn` decide on one's own absences and months | ✔ | ✔ | – ◦ | – | – ◦ | – |
| `ManageProjects` clients, projects, tasks, tags | ✔ | ✔ | ✔ ◦ | – | – ◦ | – |
| `ManageHours` target hours, leave entitlement, bookings; one's own only with `DecideOwn` | ✔ | ✔ | – ◦ | – | – ◦ | – |
| `ManageMembers` | ✔ | ✔ | – | – | – | – |
| `ManageOrg` | ✔ | ✔ | – | – | – | – |
| `ViewAmounts` hourly rates and amounts | ✔ | ✔ | – ◦ | – | ✔ ◦ | – |
| `ViewBudgets` budgets in hours; members only if the tenant wants so (`budgets_public`) | ✔ | ✔ | ✔ | – ◦ | ✔ | – |
| `ViewPresence` who is present, on a break or away now; members only if the tenant wants so (`presence_public`) | ✔ | ✔ | ✔ | – ◦ | ✔ | – |
| `ManageRates` set hourly rates, see and set cost rates; includes `ViewAmounts` | ✔ | ✔ | – ◦ | – | – ◦ | – |
| `KioskClock` | ✔ | – | – | – | – | ✔ |

Assigning roles: `owner` all, `admin` all except `owner`, nobody else. Nobody can change their own
membership, so every tenant always keeps an owner.

**Fixed for every tenant:** members see only their own times, accounts and warnings, only owners and administrators manage members
and settings, and data of other tenants is out of reach. Reasons for corrections, the audit chain and voiding instead of deleting
cannot be switched off either.

**Absences (since 0.2.22):** all members see who is away and when, but not the kind, unless the tenant switches that on. Notes,
open requests and leave accounts stay with the person and whoever has `ViewTeam`.

**Rates and amounts (since 0.2.21):** cost rates come close to wages, so by default only owner and admin see them. Managers (by default) and members see neither
rates nor amounts, not even for their own entries, and no other answer hints at them. Reports and files contain amounts only if they
are asked for (`money`), costs only with a value of their own, so that a file for a customer does not contain them by accident.
Every change of a rate and every export is in the audit chain.

**Budgets (since 0.2.23):** a budget as an amount needs `ViewAmounts`; without it neither the page nor an email hints that there is one.
Budgets in hours show the sum of everyone's times on a project, so members see them only if the tenant switches that on. On a project
with two people this reveals the hours of the other one.

**Presence (since 0.2.24):** the overview shows managers and accounting what they can already see entry by entry, at a glance. Members see
the state of colleagues only if the tenant switches that on, and then neither times nor hours nor what someone works on. Asking again and
again still reveals when somebody comes and goes, so it should be agreed with the staff first. Nothing about presence is stored.

**Invitations (0.2.3):** 256-bit token, stored only as SHA-256, valid for 7 days and once. If the
inviting person loses the necessary rights, the invitation lapses. An existing account joins only
while signed in and with the same e-mail address; a password is never overwritten.
By email (since 0.2.15, needs M-Con) the token goes only to the invited address, not to the inviting person.
**Residual risk with `delivery: "link"`**, which is the only way without M-Con: the inviting person sees the token, so the address
counts as unconfirmed and they can create the account for a new address themselves. Whoever may invite can also find out whether an
address already has an account.

**Password reset (0.2.15):** 256-bit token, stored only as SHA-256, valid for 60 minutes and once. The answer does not reveal whether
an account exists (same content, fixed duration); at most three links per account and hour, plus the rate limit per IP. Success ends
all sessions; the second factor stays necessary, so a mailbox alone is not enough where TOTP is set up.
**Residual risk:** without TOTP whoever reads the mailbox, or the message archive of M-Con, can take over the account.

**Emails (0.2.15):** plain text without tracking. Until M-Con has accepted a message its body is encrypted in the outbox
(ChaCha20-Poly1305 with `data_key`), afterwards it is deleted; the status is kept for 90 days.

- Every query is bound to `organization_id` (tenant separation in the store, not only in the handler) and additionally enforced by PostgreSQL row-level security; tests check every endpoint for foreign access (IDOR).
- Database access only through the Unix socket with peer auth; the operating role `ppc_time_app` may not use DDL, `TRUNCATE`, or `DELETE` on `audit_log`, and does not bypass RLS.
- Platform admin (across all tenants) only through `ppc-time-ctl` on the host, not through the web API. Its overview uses read-only policies bound to the owner role (schema 0004).
- External IDs are UUIDv7 (random part 74 bits), no consecutive numbers.
- Changes of rights take effect immediately (session rotation).

## 4. Integrity of time data

- **Audit hash chain:** every write operation creates `audit(seq, ts, actor, action, entity, before_hash, after_hash, prev_hash, hash)` with `hash = SHA-256(prev_hash ‖ canonical JSON)`.
- Daily **anchor**: the last hash is signed (Ed25519, key can be created offline) and sent to an archive address via M-Con → later manipulation is detectable.
- `ppc-time-ctl audit verify` checks the chain completely.
- Mobile stamps carry a device signature and the client time; server time is authoritative, the deviation is stored.

## 5. Transport and cryptography

| Route | Protection |
|-------|------------|
| Client → SeDat | TLS 1.3 (1.2 only with AEAD), hybrid PQ KEX `X25519MLKEM768`, HSTS preload, certificate via ACME DNS-01 |
| SeDat → ppc-timed / Seda | loopback + PROXY v2, peer allowlist; on separate hosts: mTLS (certificates via secure-acme-dns / internal CA) |
| ppc-timed → M-Con | HMAC v2 (`mcon-request-v2`), nonce, Idempotency-Key, TLS 1.3 with a checked certificate or literal loopback |
| M-Con / secure-acme-dns → ppc-timed (webhooks) | HMAC-SHA256 signature, time window, idempotent processing |
| Apps → server | TLS, optional public-key pinning (SPKI, with a backup key), signed sync events |
| Data at rest | file-system encryption (LUKS) recommended; backups with AES-256-GCM through the crypto provider, keys offline |

Forbidden methods: MD5, SHA-1 (except HMAC-SHA1 for TOTP compatibility, see ADR), RC4, DES/3DES, RSA < 3072, own sources of randomness (only the operating system's CSPRNG through `getrandom`/crypto provider).

## 6. Web security

- Strict **Content Security Policy** (`default-src 'self'; script-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`), no inline scripts, no CDNs.
- `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, minimal `Permissions-Policy` (`geolocation=(self)` for location stamps, nothing else), `Cross-Origin-Opener-Policy: same-origin`.
- Output is escaped according to context (server side only a JSON API without HTML generation, client side `textContent`).
- Report exports: the same rights as on screen, every CSV or PDF export is in the audit chain, texts that start like a formula are neutralised in CSV.
- Uploads (import) only CSV/JSON, size limit, own parser, no formula export (CSV injection protection: leading `= + - @` are neutralised).

## 7. Operational security of the process

- systemd sandbox: `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp`, `PrivateDevices`, `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6`, `SystemCallFilter=@system-service`, `MemoryDenyWriteExecute`, `CapabilityBoundingSet=` (empty), `ReadWritePaths=/var/lib/ppc-time`.
- Optional Landlock self-restriction (like SeDat).
- Limits: headers 16 KiB, body 1 MiB (import 20 MiB, own endpoint), timeouts per phase, max. connections.
- Panics are caught per request, logged (without data) and answered with 500.

## 8. Secrets

- Separate file `/etc/ppc-time/secrets.toml` (`root:ppc-time`, `0640`), alternatively systemd `LoadCredential=`.
- Minimum length 32 bytes, different secrets per purpose (otherwise the start fails, pattern tannbru).
- No secrets in logs, error messages, metrics, crash dumps.
- Rotation without downtime: two valid key IDs during the transition.

## 9. Security process

- CI: `cargo clippy -D warnings`, `cargo deny` (licences, advisories, sources, bans), `cargo audit`, `cargo fuzz` of the parsers, secret scan, Miri for the `hardening` crate.
- One security report per release (`scripts/security-report.sh`, pattern M-Con) in the folder `reports/`.
- Findings are documented in `docs/SECURITY_REMEDIATION_<version>.md` (pattern SeDat/Seda/M-Con).
- External penetration test before 1.0.0.
