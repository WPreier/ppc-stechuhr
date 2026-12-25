<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Dependency policy and register

## 1. Principle

> As few crates as possible, each one justified, vetted and with an exit plan.
> Whatever can safely be done in a few lines is done in-house.

An external library or piece of software is only accepted if **all** criteria are met
and the review is documented in this register. Where SeDat or Seda already use a vetted
crate, the same crate in the same major version is preferred.

## 2. Review criteria

| # | Criterion | Minimum requirement |
|---|-----------|---------------------|
| K1 | **Licence** | compatible with Apache-2.0 (section 3), including all transitive dependencies |
| K2 | **Necessity** | an own implementation would be less safe or > 500 lines of security-critical code |
| K3 | **Maintenance** | release or security fix within the last 12 months, ≥ 2 active maintainers or an organisation behind it |
| K4 | **Security** | no open RustSec advisories, `cargo deny`/`cargo audit` clean, security policy present, `unsafe` justified and limited |
| K5 | **Stability** | version ≥ 1.0 or a demonstrably stable API; SemVer |
| K6 | **Size** | `default-features = false`, only needed features; few transitive dependencies |
| K7 | **Origin** | crates.io only (no Git sources), `Cargo.lock` checked in, checksums |
| K8 | **Exit plan** | documented how the dependency can be replaced |

Updates are not adopted automatically: Dependabot opens PRs, a human
checks the changelog and diff (`cargo vet`-style note in the PR), CI must be green.

## 3. Licences

**Decision by Wolfgang Preier (2026-12-19): all licences compatible with Apache-2.0 are allowed.**

The yardstick for "compatible" is the classification of the Apache Software Foundation
(category A: may be included in Apache-2.0 products).

**Allowed** (allowlist for `cargo deny`):
`Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `MIT`, `MIT-0`, `BSD-2-Clause`, `BSD-3-Clause`,
`ISC`, `0BSD`, `Zlib`, `Unicode-3.0`, `Unicode-DFS-2016`, `Unlicense`, `CC0-1.0`, `BSL-1.0`.

**Case-by-case review:** `OpenSSL`/`SSLeay` (legacy licence with an advertising clause, classification as
Apache-2.0-compatible not clear) — only concerns `aws-lc-sys`, see register.

**Allowed with conditions** (ASF category B, included unmodified only, noted in the register):
`MPL-2.0`.

**Not allowed** (not compatible): `GPL-*`, `AGPL-*`, `LGPL-*`, `SSPL`, `BUSL`,
`Commons Clause`, "Elastic License", `CC-BY-NC-*`, proprietary, no licence stated.

## 4. Server register (planned)

Status: **planned** = not in the code yet; the K1–K8 review is completed in the PR that adds the crate.
✔ = already used and vetted in SeDat/Seda.

| Crate | Licence | Purpose | SeDat/Seda | Exit |
|-------|---------|---------|------------|------|
| `tokio` (rt-multi-thread, net, time, sync, signal) | MIT | async runtime | ✔ SeDat | – (platform standard) |
| `hyper` + `hyper-util` + `http` + `http-body-util` + `bytes` | MIT | HTTP/1.1 server behind SeDat | ✔ SeDat | Seda pattern (synchronous server) |
| `rustls` 0.23 + `tokio-rustls` 0.26 — **in use since 0.2.15** | Apache-2.0/MIT/ISC | TLS client for M-Con; later internal mTLS endpoints. Without default features, only `ring` and `std`, TLS 1.3 only; review below | ✔ SeDat | M-Con on loopback of the same host needs no TLS |
| Crypto provider: **`ring`** (decided) | Apache-2.0 + ISC | SHA-256, HMAC, ECDSA P256 verify, Ed25519, AES-256-GCM, randomness; also as the `rustls` provider (feature `ring`) | – (SeDat uses aws-lc-rs) | `aws-lc-rs`, if its licence review turns out positive |
| `argon2` 0.6 (RustCrypto) — **in use since 0.2.0** | MIT/Apache-2.0 | password hashing Argon2id; without default features (no `password-hash`, no `rand`), only `alloc` + `zeroize`. Transitive: `blake2`, `digest`, `base64ct`, `cpufeatures`, `zeroize` (all RustCrypto, MIT/Apache-2.0). PHC string format implemented in-house | – | `scrypt` (RustCrypto) |
| `tokio-postgres` + `postgres-types` | MIT/Apache-2.0 | PostgreSQL client (Unix socket, without the TLS feature) | – | `sqlx` (MIT/Apache-2.0) |
| `deadpool-postgres` | MIT/Apache-2.0 | connection pool | – | own small pool |
| `serde` + `serde_json` | MIT/Apache-2.0 | (de)serialisation | ✔ both | – |
| `toml` | MIT/Apache-2.0 | configuration | ✔ both | – |
| `tracing` + `tracing-subscriber` | MIT | structured logging | ✔ both | own JSON logger |
| `jiff` | MIT/Unlicense | time zones (IANA, system tzdb), calendar arithmetic, daylight saving | ✔ SeDat | own tzdb evaluation |
| `clap` (derive) | MIT/Apache-2.0 | CLI arguments | ✔ both | `std::env::args` |
| `thiserror` | MIT/Apache-2.0 | error types | ✔ both | manual |
| `base64`, `hex` | MIT/Apache-2.0 | encoding | ✔ SeDat | own |
| `arc-swap` | MIT/Apache-2.0 | atomic configuration reload | ✔ SeDat | `RwLock` |
| `nix`, `libc` (unix) | MIT | privilege drop, sockets | ✔ both | `libc` directly |
| `seccompiler` (Linux) | Apache-2.0/BSD-3 | seccomp BPF | ✔ SeDat | – (optional) |
| `landlock` (Linux) | MIT/Apache-2.0 | file-system sandbox | – | – (optional) |
| WebAuthn verification | – | passkeys | – | **review pending**: `webauthn-rs` (MPL-2.0, conditions) vs. a slim own implementation only for ES256/EdDSA with "none" attestation through the crypto provider |

**Decided (Wolfgang Preier, 2026-12-19): the crypto provider is `ring`**, because the licence situation
is clearly Apache-2.0-compatible and the build is smaller. `ppc-timed` does not terminate any
public TLS connection and does not need SeDat's PQ key exchange.
`aws-lc-rs` and `aws-lc-sys` are banned in `deny.toml` so that no second provider
comes in transitively (`rustls` with `default-features = false`, feature `ring`).
The review of SeDat/`aws-lc-rs` runs separately and only changes this decision if it
gives a reason for a uniform provider.

**Review of `rustls`/`tokio-rustls` (2026-12-25, for 0.2.15):**

| # | Result |
|---|--------|
| K1 | Apache-2.0 OR ISC OR MIT. Transitive: `rustls-webpki` (ISC), `rustls-pki-types` (MIT OR Apache-2.0), `untrusted` (ISC), `subtle` (BSD-3-Clause), `once_cell`, `zeroize`, `log` (MIT OR Apache-2.0) |
| K2 | TLS must not be written in-house; M-Con demands it as soon as it does not listen on loopback |
| K3 | rustls project with several maintainers, regular releases |
| K4 | `cargo deny` clean. `rustls` forbids `unsafe` in its own code; the cryptography is in `ring`, which was already in use |
| K5 | 0.23 has been the stable version line for years; the API in use is limited to `crates/server/src/mcon.rs` |
| K6 | no default features, so no `aws-lc-rs`, no TLS 1.2, no logging |
| K7 | crates.io, `Cargo.lock` |
| K8 | operate M-Con on loopback, or a TLS proxy on the same host |

Note: `rustls` marks its built-in `ring` provider as deprecated since 0.23.48 because it has no post-quantum key exchange. It still
works and stays in use because of the decision above; the next major version of `rustls` needs a new look at the provider. The
trusted CAs come from the operating system (`mail.ca_file`), not from a crate.

Deliberately **implemented in-house** (small, testable, fuzzed): PROXY v1/v2 parser, router,
UUIDv7 generation, TOTP (RFC 6238, since 0.2.0), Base32/Base64/hex, PHC format for Argon2id, ALTCHA verification, HMAC v2 signatures for M-Con, Prometheus text format,
sd_notify/watchdog, minimal PDF generator for tabular reports, CSV.

Not used: ORMs, JWT libraries, OpenSSL bindings (`openssl`, `openssl-sys` banned in `deny.toml`), `chrono`, MD5/SHA-1/RC4/DES crates (ban list like Seda).

### Embedded files

| File | Licence | Purpose | Source and checksum (SHA-256) | Exit plan |
|------|---------|---------|-------------------------------|-----------|
| `crates/server/assets/fonts/Roboto-Regular.ttf`, version 2.138, unmodified | Apache-2.0 (Copyright 2011 Google Inc.) | text in PDF reports; the standard PDF fonts lack letters of several supported languages. Data only, no code; read by the PDF writer in `crates/server/src/pdf.rs`, which puts the glyphs in use into each file | [release v2.138](https://github.com/googlefonts/roboto/releases/tag/v2.138), `roboto-unhinted.zip`; `f3edb8058e523f5612bfd99d0745e661568ad85e1b6217bc62f786fabae624c6` | any TrueType font with a compatible licence |
| `crates/server/assets/fonts/Roboto-Bold.ttf`, version 2.138, unmodified | as above | headings and totals | as above; `2ca2b3bfc2c2d43fa8f2b7227982d735fd537ecf113a4c56cc2d292bcc3106c8` | as above |

### System software on the host

| Software | Licence | Source | Maintenance |
|----------|---------|--------|-------------|
| PostgreSQL (Debian 13: version 17) | PostgreSQL License (permissive, Apache-2.0-compatible) | Debian security updates | major upgrade planned with `pg_upgradecluster` |
| systemd, OpenSSH | Debian packages | Debian security updates | `unattended-upgrades` for security updates |

## 5. Web interface register

No runtime dependencies: HTML, CSS, JavaScript modules (ES2022), web components.
No npm dependency tree in the build. The only third-party file: the ALTCHA widget
(MIT, from tannbru `examples/static-form/assets/js/altcha.min.js`, pinned version, SHA-256 in the register).

## 6. Mobile register

Android and iOS are maintained separately (see [MOBILE.md](MOBILE.md)); each app keeps its own register using the same criteria.

| Platform | Dependency | Licence |
|----------|------------|---------|
| Android | Android SDK, AndroidX (Compose, Room, WorkManager, Biometric) | Apache-2.0 |
| Android | Kotlin standard library, kotlinx.serialization | Apache-2.0 |
| iOS | Apple SDKs (SwiftUI, CryptoKit, Security, SwiftData/SQLite) | platform |

## 7. Tools (build/CI only, not in the product)

`cargo-deny` (MIT/Apache-2.0), `cargo-audit` (MIT/Apache-2.0), `cargo-fuzz` (MIT/Apache-2.0),
`cargo-cyclonedx` (Apache-2.0) for the SBOM, `clippy`/`rustfmt` (toolchain).
Tools are installed with a fixed version.

## 8. Review process

1. Request as a pull request with a completed register entry (K1–K8).
2. `scripts/security-report.sh` (from phase 1, pattern Seda) creates the dependency and licence report.
3. Second review, then merge.
4. Weekly CI run: `cargo deny check`, `cargo audit`, check for "unmaintained" (last activity > 12 months → warning).
