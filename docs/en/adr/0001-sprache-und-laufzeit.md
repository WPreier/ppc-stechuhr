<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0001: Server language and runtime

[Deutsch](../../adr/0001-sprache-und-laufzeit.md) · **English**

**Status:** accepted (decision by Wolfgang Preier, 2026-12-19)

## Context
The server is to run on Linux, have as few external dependencies as possible
and be as reliable as possible. The PPC ecosystem contains Go (M-Con, tannbru,
secure-acme-dns) and Rust (SeDat, Seda).

## Decision
**Rust** (edition 2024, toolchain pinned through `rust-toolchain.toml`).

Reasons:
- Memory safety without a garbage collector, no data races at compile time.
- **Same, already vetted stack as SeDat:** `tokio`, `hyper`, `rustls`, crypto provider,
  `serde`, `toml`, `tracing`. One review and one `deny.toml` cover the whole platform.
- Hardening building blocks (privilege drop, Landlock, seccomp BPF, admin socket, fail-closed reload)
  can be taken over from SeDat/Seda.
- Errors as values (`Result`), no `unwrap()` in production code (Clippy lint `unwrap_used = deny`).

## Consequences
- More crates than with Go, because HTTP/async are not in the standard library. Compensation:
  strict acceptance review ([DEPENDENCIES.md](../DEPENDENCIES.md)), `cargo deny` with a ban list,
  crates.io as the only source, `default-features = false` everywhere.
- `#![forbid(unsafe_code)]` in all own crates except `hardening`.
- Static binary via `x86_64-unknown-linux-musl` / `aarch64-unknown-linux-musl` or a glibc build for Debian 13 — decided in phase 1 after measuring.
- The MSRV is recorded in `Cargo.toml` (`rust-version`) and only raised in minor releases.
