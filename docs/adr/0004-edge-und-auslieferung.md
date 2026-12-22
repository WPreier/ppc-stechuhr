<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# ADR-0004: Edge und Auslieferung über SeDat/Seda

**Deutsch** · [English](../en/adr/0004-edge-und-auslieferung.md)

**Status:** angenommen (Vorgabe Auftraggeber: vorhandene Schnittstellen nutzen)

## Entscheidung
- `stechuhrd` lauscht nur auf Loopback/privaten Adressen; TLS, ACME, Rate-Limits und IP-Bans übernimmt **SeDat**.
- Client-IP ausschließlich über **PROXY v2** von erlaubten Peers.
- Die Web-Oberfläche ist statisch und wird von **Seda** aus dem RAM ausgeliefert.
- Interne TLS-Endpunkte (Kiosk-mTLS, Admin, Replikation) beziehen Zertifikate über **secure-acme-dns**.
- E-Mail ausschließlich über **M-Con**, Bot-Schutz nach dem **tannbru/ALTCHA**-Muster.

## Konsequenzen
`stechuhrd` braucht keinen eigenen öffentlichen TLS-Stack und keine ACME-Logik. Details: [INTEGRATIONS.md](../INTEGRATIONS.md).
