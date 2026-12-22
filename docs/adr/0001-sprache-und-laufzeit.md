<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0001: Sprache und Laufzeit des Servers

**Deutsch** · [English](../en/adr/0001-sprache-und-laufzeit.md)

**Status:** angenommen (Entscheidung Wolfgang Preier, 2026-12-19)

## Kontext
Der Server soll unter Linux laufen, möglichst wenige externe Abhängigkeiten haben
und maximal betriebssicher sein. Im PPC-Ökosystem gibt es Go (M-Con, tannbru,
secure-acme-dns) und Rust (SeDat, Seda).

## Entscheidung
**Rust** (Edition 2024, fixierte Toolchain über `rust-toolchain.toml`).

Begründung:
- Speichersicherheit ohne Garbage Collector, keine Datenrennen zur Compile-Zeit.
- **Gleicher, bereits geprüfter Stack wie SeDat:** `tokio`, `hyper`, `rustls`, Krypto-Provider,
  `serde`, `toml`, `tracing`. Eine Prüfung und ein `deny.toml` gelten für die ganze Plattform.
- Härtungsbausteine (Privilege-Drop, Landlock, Seccomp-BPF, Admin-Socket, fail-closed Reload)
  aus SeDat/Seda übertragbar.
- Fehler als Werte (`Result`), kein `unwrap()` im Produktionscode (Clippy-Lint `unwrap_used = deny`).

## Konsequenzen
- Mehr Crates als bei Go, weil HTTP/async nicht in der Standardbibliothek liegen. Ausgleich:
  strenge Aufnahmeprüfung ([DEPENDENCIES.md](../DEPENDENCIES.md)), `cargo deny` mit Verbotsliste,
  nur crates.io als Quelle, `default-features = false` überall.
- `#![forbid(unsafe_code)]` in allen eigenen Crates außer `hardening`.
- Statisches Binary über `x86_64-unknown-linux-musl` / `aarch64-unknown-linux-musl` oder glibc-Build für Debian 13 — Entscheidung in Phase 1 nach Messung.
- MSRV wird in `Cargo.toml` (`rust-version`) festgehalten und nur in Minor-Releases angehoben.
