<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0003: Konfigurationsformat

**Deutsch** · [English](../en/adr/0003-konfigurationsformat.md)

**Status:** angenommen (Entscheidung Wolfgang Preier, 2026-12-19)

## Kontext
SeDat und Seda (Rust) verwenden TOML mit Schema-Version, versteckter aktiver Kopie,
fail-closed Validierung mit Zeilennummer und `--resetconfig`. M-Con/tannbru verwenden YAML.

## Entscheidung
**TOML** über `serde` + `toml` mit `#[serde(deny_unknown_fields)]`, `schema_version`,
getrennter `secrets.toml` und denselben Betriebsgewohnheiten wie SeDat/Seda
(`--validate`, `--resetconfig`, Reload per `SIGHUP`/Admin-Socket, alte Konfiguration bleibt bei Fehler aktiv).
