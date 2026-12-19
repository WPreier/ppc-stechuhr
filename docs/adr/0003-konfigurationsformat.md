<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0003: Konfigurationsformat

**Status:** vorgeschlagen

## Kontext
M-Con und tannbru verwenden YAML (`yaml.v3`), SeDat und Seda TOML. secure-acme-dns verwendet JSON (Stdlib).

## Optionen
1. **YAML** — gleiche Bedienung wie M-Con/tannbru, eine Fremdbibliothek (MIT/Apache-2.0).
2. **JSON** — null Abhängigkeiten, aber keine Kommentare.
3. **TOML** — wie SeDat/Seda, eine Fremdbibliothek.

## Entscheidung (Vorschlag)
**YAML** mit strikter Dekodierung (`KnownFields(true)`), getrennter `secrets.yaml`,
`schema_version` und Validierung mit Zeilennummer. Gleiche Betriebsgewohnheiten wie M-Con.
