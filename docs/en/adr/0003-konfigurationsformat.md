<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0003: Configuration format

[Deutsch](../../adr/0003-konfigurationsformat.md) · **English**

**Status:** accepted (decision by Wolfgang Preier, 2026-12-19)

## Context
SeDat and Seda (Rust) use TOML with a schema version, a hidden active copy,
fail-closed validation with line numbers and `--resetconfig`. M-Con/tannbru use YAML.

## Decision
**TOML** through `serde` + `toml` with `#[serde(deny_unknown_fields)]`, `schema_version`,
a separate `secrets.toml` and the same operating habits as SeDat/Seda
(`--validate`, `--resetconfig`, reload via `SIGHUP`/admin socket, the old configuration stays active on error).
