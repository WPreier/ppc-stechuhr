<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Recht und Datenschutz

**Deutsch** · [English](en/COMPLIANCE.md)

> **Hinweis:** Dieses Dokument ist eine technische Umsetzungsliste, keine
> Rechtsberatung. Alle Werte sind konfigurierbar und vor Produktivbetrieb
> juristisch zu prüfen (Kollektivvertrag, Betriebsvereinbarung).

## 1. Arbeitszeitaufzeichnung (Österreich / EU)

Quellen: AZG § 26 ([RIS](https://www.ris.bka.gv.at/), [USP](https://www.usp.gv.at/mitarbeiter/arbeitszeit/arbeitszeitaufzeichnungen.html)),
EuGH C‑55/18 (CCOO, 2019): objektives, verlässliches und zugängliches System.

| Anforderung | Umsetzung |
|-------------|-----------|
| Aufzeichnung Beginn, Ende, Pausen | `clock_event` (unveränderlich) + berechnete Arbeitszeit |
| Objektiv und verlässlich | Server-Zeit, Hash-Kette, Storno statt Löschen, Korrektur mit Begründung |
| Zugänglich für Arbeitnehmer | Selbstauskunft und Export jederzeit; Arbeitszeitnachweis als PDF/CSV |
| Vorlage bei Arbeitsinspektorat | Export je Zeitraum/Person, Prüfsumme und Audit-Verifikation |
| Gleitzeit / Saldenaufzeichnung | Arbeitszeitmodelle, Zeitkonten |

### Regelprüfungen (Warnungen, Standardwerte AZG/ARG — konfigurierbar)

| Regel | Standard |
|-------|----------|
| Tägliche Höchstarbeitszeit | 12 h |
| Wöchentliche Höchstarbeitszeit | 60 h; Durchschnitt 48 h im Durchrechnungszeitraum |
| Ruhepause | 30 min bei Arbeitszeit > 6 h |
| Tägliche Ruhezeit | 11 h |
| Wochenendruhe | 36 h (ARG) |
| Feiertage | gesetzliche Feiertage AT, je Bundesland erweiterbar |

Verstöße werden **nicht blockiert** (die Realität muss erfassbar bleiben), sondern
als Warnung markiert und im Bericht ausgewiesen.

## 2. DSGVO

| Thema | Umsetzung |
|-------|-----------|
| Rechtsgrundlage | Art. 6 Abs. 1 lit. c (rechtliche Pflicht) für Arbeitszeit; Projektzeiten lit. b/f — im Verarbeitungsverzeichnis dokumentieren |
| Datenminimierung | keine Screenshots, kein Aktivitätstracking; Ortsstempel nur beim Kommen/Gehen, Opt-in je Mandant (Betriebsvereinbarung), eigene kurze Löschfrist |
| Besondere Kategorien | Krankenstand ohne Diagnose; Kiosk ohne Biometrie |
| Auskunft / Export (Art. 15, 20) | `GET /me/export` (JSON + CSV) |
| Berichtigung (Art. 16) | Korrekturworkflow mit Nachvollziehbarkeit |
| Löschung (Art. 17) | nach Ablauf der Aufbewahrungsfrist automatisch; vorher Sperre statt Löschung |
| Aufbewahrung | konfigurierbar, Vorschlag 7 Jahre für lohnrelevante Daten (BAO § 132) — zu prüfen |
| Auftragsverarbeitung | Selbst gehostet; bei Betrieb für Dritte AV-Vertrag-Vorlage |
| Betriebsrat | Kontrollmaßnahme nach ArbVG § 96/96a → Betriebsvereinbarung erforderlich |
| TOM | siehe [SECURITY.md](SECURITY.md) und [OPERATIONS.md](OPERATIONS.md) |

## 3. Barrierefreiheit

WCAG 2.2 AA (Web-Oberfläche und Apps); relevant für öffentliche Auftraggeber
und den European Accessibility Act.
