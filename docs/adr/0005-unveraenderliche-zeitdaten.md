<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0005: Unveränderliche Zeitdaten mit Hash-Kette

**Deutsch** · [English](../en/adr/0005-unveraenderliche-zeitdaten.md)

**Status:** angenommen

## Kontext
Arbeitszeitaufzeichnungen müssen objektiv und verlässlich sein (EuGH C‑55/18) und sind lohnrelevant.

## Entscheidung
- Stempel (`clock_event`) sind unveränderlich; Zeiteinträge werden storniert, nicht gelöscht.
- Jede Schreiboperation erzeugt ein Glied in einer SHA-256-Hash-Kette (`audit_log`), das per DB-Trigger gegen UPDATE/DELETE geschützt ist.
- Täglicher, mit Ed25519 signierter Anker wird per M-Con an ein Archivpostfach gesendet.

## Konsequenzen
Manipulationen sind erkennbar (nicht verhinderbar für Root). Physische Löschung nur im DSGVO-Löschlauf, der selbst einen Anker erzeugt.
