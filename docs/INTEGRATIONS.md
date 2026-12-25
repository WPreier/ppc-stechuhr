<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Interfaces to the PPC repositories

State of the counterparts when this document was written:

| Repository | Version | Role for PPC-Time |
|------------|---------|-------------------------|
| [sedat](https://github.com/WPreier/sedat) | 0.3.1 | edge: TLS, ACME, rate limits, IP bans, routing, PROXY v2 |
| [seda](https://github.com/WPreier/seda) | 0.2.11 | serves the web interface (PWA) and documentation from RAM |
| [M-Con](https://github.com/WPreier/M-Con) | 0.2.8 | sending email (HMAC v2), delivery status through webhook v2 |
| [tannbru](https://github.com/WPreier/tannbru) | 0.1.0.7 | ALTCHA bot protection, contact/demo request form |
| [secure-acme-dns](https://github.com/WPreier/secure-acme-dns) | 0.0.10 | certificates for internal endpoints (admin, replication) |

Every interface gets **contract tests** in the PPC-Time CI that use the
signature/protocol examples of the counterparts as test vectors. If a
counterpart changes incompatibly, CI fails.

## 1. SeDat (edge)

```toml
[proxy_protocol]
outbound = "v2"

[[routes.hosts]]
host = "time.ppc.at"

[[routes.hosts.paths]]
prefix = "/api/"
upstream = "http://127.0.0.1:8720"
strip_prefix = false

[[routes.hosts.paths]]
prefix = "/mcp"
upstream = "http://127.0.0.1:8720"
strip_prefix = false

[[routes.hosts.paths]]
prefix = "/"
upstream = "http://127.0.0.1:8006"   # Seda site with the PWA
response_headers = [
  { name = "Permissions-Policy", value = "accelerometer=(), camera=(), geolocation=(self), gyroscope=(), magnetometer=(), microphone=(), payment=(), usb=()" },
  { name = "Referrer-Policy", value = "no-referrer" },
  { name = "X-Content-Type-Options", value = "nosniff" },
  { name = "Cross-Origin-Opener-Policy", value = "same-origin" },
  { name = "Cache-Control", value = "no-cache" },
]
```

- `strip_prefix = false` is required: SeDat removes the prefix by default, and `ppc-timed` would answer 404.
- `response_headers` on the route `/` is required: SeDat's global `[security_headers]` send `geolocation=()`, which blocks location stamps in the browser, and `Referrer-Policy: strict-origin-when-cross-origin`; the other three headers are missing. The values of a route overwrite the global ones for this route only ([SECURITY.md](SECURITY.md), section 6). Check: `curl -sI https://time.ppc.at/`.
- All three routes are needed: Seda on 8006 only serves static files. `/api/` must go **directly** to `ppc-timed` on 8720. If the host has only the route to 8006, the page loads but sign-in and all texts fail. Check: `curl https://time.ppc.at/api/v1/version` must return JSON with `"service":"ppc-timed"`.

- `ppc-timed` accepts connections only from `trust.allowed_peers` (default `127.0.0.1/32`, `::1/128`) and reads the client IP exclusively from PROXY v1/v2 (own parser, fuzzed; test vectors from `sedat/tests/proxy_protocol.rs`).
- `x-request-id` from SeDat is adopted and correlated in logs/audit; invalid values are replaced.
- Body limits: `/api/` 1 MiB, `/api/v1/import` 20 MiB (own route).
- Additional rate limits in SeDat for `/api/v1/auth/*`.
- SeDat obtains certificates for the public domain itself through ACME DNS-01.

## 2. Seda (web interface)

- PWA files (HTML, CSS, JS modules, icons, `manifest.webmanifest`, service worker) are loaded into RAM as a separate `[[sites.site1.roots]]` entry on start/reload.
- No symlinks in the root (Seda rule); deployment by `ppc-time-install`, which restarts Seda after changes ([DEPLOY_KMBHELP.md](DEPLOY_KMBHELP.md), part F).
- The PPC-Time documentation is built to HTML and served at `/ppc-time-docs` (like `/sedat`, `/seda`).
- Security headers (CSP etc.) are set by the SeDat or Seda configuration; the PWA needs no inline scripts. What to serve: [WEB.md](WEB.md#6-delivery).

## 3. M-Con (email)

In use since 0.2.15, checked against M-Con 0.2.9. Without the section `[mail]` in `ppc-time.toml` or without
`mcon_secret` in `secrets.toml` nothing is sent and PPC-Time works as before: invitations are passed on as a link,
and there is no "Forgotten password?" on the sign-in page.

**Outgoing** `ppc-timed → M-Con POST /v1/messages`:

- Headers `X-MCon-Key`, `X-MCon-Timestamp`, `X-MCon-Nonce`, `X-MCon-Signature-Version: 2`, `X-MCon-Signature`, `Idempotency-Key`.
- Canonical string (without a trailing LF):

  ```text
  mcon-request-v2
  KEY_ID
  POST
  /v1/messages
  TIMESTAMP
  NONCE
  IDEMPOTENCY_KEY
  hex(sha256(body))
  ```

- HMAC-SHA256, secret ≥ 32 characters, own client key `ppc-time` in M-Con, `from` out of `allowed_from`.
- Idempotency-Key = `ppc-time:<kind>:<uuid>`; a retry sends exactly the same body → no duplicate mails after network errors.
- `mail.base_url` only `https://` (TLS 1.3, certificate checked against `ca_file`) or literal loopback `http://`, no redirects.
- Outbox in PostgreSQL (`mail_outbox`), worked off every 5 seconds. 400, 409 and 413 are final; everything else is tried again after
  10 seconds, doubling up to 15 minutes, until the message expires. The body is encrypted and removed once M-Con has it.

| Message | When | Sending is attempted for |
|---------|------|--------------------------|
| `invitation` | a person is invited by email; language of the inviting person | 23 hours |
| `password_reset` | "Forgotten password?" with the address of an active account; at most three per hour and account | 60 minutes |
| `timer_reminder` | a timer runs longer than the organisation allows (10 hours by default); once per timer | 2 hours |
| `budget` | a budget reaches the threshold of the organisation (80 % by default) or is used up; to everyone who manages projects, once each | 24 hours |

Later: reminders of missing hours and approvals, weekly/monthly reports, time-off requests, daily audit anchor.

**Incoming** `M-Con → ppc-timed POST /api/v1/hooks/mcon` (webhook v2, optional):

```text
mcon-webhook-v2
CLIENT
EVENT
EVENT_ID
TIMESTAMP
ENDPOINT
hex(sha256(body))
```

Check: `X-MCon-Signature: sha256=<hex>`, time window ± 300 s. `ENDPOINT` is `mail.webhook_url` and must match `webhook_url` in
M-Con character by character. The events `sent`, `blocked` and `dead` update the delivery status, which is shown next to the
invitation. Applying an event twice changes nothing and `sent` is final, so event IDs are not stored. An unknown message ID is
answered with 404 so that M-Con tries again if it was faster than the outbox; after `ppc-time-ctl mail test` this is normal.
Without the webhook the status stays at "handed over".

**Setup**

1. In M-Con, `mcon.yaml`: a client for PPC-Time. `webhook_url` may stay empty.

   ```yaml
   clients:
     ppc-time:
       allowed_from: [time@example.at]
       max_recipients: 1
       rate_limit: { rps: 2, burst: 10 }
       webhook_url: "http://127.0.0.1:8720/api/v1/hooks/mcon"   # same host; otherwise https://time.example.at/api/v1/hooks/mcon
   ```

2. In M-Con, `secrets.yaml`: `clients.ppc-time.hmac_secret` and, for the webhook, `clients.ppc-time.webhook_secret`,
   each generated with `head -c 32 /dev/urandom | base64`. Then restart M-Con.
3. In `/etc/ppc-time/ppc-time.toml` the section `[mail]` (template: [`configs/ppc-time.toml.example`](../configs/ppc-time.toml.example)).
   If M-Con listens on anything but loopback it requires TLS; the host name in `base_url` must then be in its certificate.
4. In `/etc/ppc-time/secrets.toml` the same two values as `mcon_secret` and `mcon_webhook_secret`.
5. Check, test and switch on:

   ```bash
   ppc-timed --validate
   ppc-time-ctl mail test --to you@example.at
   systemctl reload ppc-time
   ```

Messages contain links that are valid once. M-Con keeps every message in its archive, and its spam check hands the text to
the configured model. With `mode: openrouter` that is an outside service: switch the check off or use `ollama`.

## 4. tannbru / ALTCHA (bot protection)

- Public forms (demo/contact request on the product page) run directly through **tannbru-contact** (`/api/contact`), no own development.
- For sign-in after failed attempts, self-registration and password reset, `ppc-timed` implements the **ALTCHA challenge/verification** itself with the vetted crypto provider (SHA-256 proof of work + HMAC signature, no additional crate), compatible with the ALTCHA widget shipped with tannbru. Reason: no additional runtime dependency in the sign-in path. Test vectors from `tannbru/contact/main_test.go`.
- Like tannbru: a solution is valid only once, expiry (`expires`), separate secret ≥ 32 characters.
- Alternative (decision open): outsource ALTCHA verification to tannbru through an internal call.

## 5. secure-acme-dns (internal certificates)

Used where SeDat does **not** terminate TLS:

- Admin access over the internal network/WireGuard with **mTLS** (`admin.zeit.intern`).
- Replication to the standby server.

Procedure:

1. Create the domain in secure-acme-dns: `POST /api/v1/certs` with `webhook_url=https://admin.zeit.intern/api/v1/hooks/acme` and its own `webhook_secret`.
2. After renewal secure-acme-dns sends a `POST` with `X-Acme-Event: cert.renewed` and `X-Signature-256: sha256=<hex>`.
3. `ppc-timed` checks the signature (constant time) and timestamp (`sent_at` ± 300 s), writes certificate/key atomically to `/var/lib/ppc-time/tls/` (0600) and reloads the TLS listener without a restart.
4. Fallback: periodic retrieval of `GET /api/v1/certs/{id}/fullchain.pem` with a bearer token.

Note on secure-acme-dns: the webhook transmits the private key; the
receiving endpoint may therefore only be reachable internally (WireGuard/LAN, never publicly through SeDat).

## 6. PPC-Time's own interfaces

- REST API v1: [API.md](API.md)
- Webhooks (outgoing), canonicalisation as with M-Con:

  ```text
  ppc-time-webhook-v1
  ORGANIZATION_ID
  EVENT
  EVENT_ID
  TIMESTAMP
  ENDPOINT
  hex(sha256(body))
  ```

- MCP server at `/mcp`: [API.md#mcp](API.md#mcp)
