<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# PPC-Stechuhr — Projektplan

**Deutsch** · [English](en/PLAN.md)

Stand: Version siehe [`VERSION`](../VERSION) · Status: **Planung (Phase 0)**

Dieser Plan beschreibt, wie die PPC-Stechuhr entsteht: eine elektronische
Arbeits- und Projektzeiterfassung nach dem Vorbild von
[Clockify](https://clockify.me/feature-list), aber selbst gehostet, unter
Linux, mit möglichst wenigen externen Abhängigkeiten, Apache-2.0-lizenziert und
eingebettet in die bestehende PPC-Plattform (SeDat, Seda, M-Con, tannbru,
secure-acme-dns).

## 1. Ziele

| # | Ziel | Messbar durch |
|---|------|---------------|
| Z1 | Funktionsumfang von Clockify für Zeiterfassung, Projekte, Berichte, Team, Freigaben und Abwesenheiten | Feature-Matrix in [REQUIREMENTS.md](REQUIREMENTS.md) zu 100 % für „Muss“ erfüllt |
| Z2 | Rechtskonforme Arbeitszeitaufzeichnung für Österreich/EU (AZG, ARG, EuGH C‑55/18, DSGVO) | Prüfliste in [COMPLIANCE.md](COMPLIANCE.md), juristische Abnahme |
| Z3 | Höchste Betriebssicherheit: ein Binary, fail-closed Konfiguration, systemd-Härtung, Backup/Restore getestet | Restore-Drill, Chaos-Tests, SLO 99,9 % |
| Z4 | Zugriffssicherheit: Passkeys, MFA, RBAC, Mandantentrennung, manipulationssicheres Audit-Log | Pen-Test ohne kritische/hohe Befunde |
| Z5 | Mobile Apps (Android, iOS) offline-fähig, plus PWA | Offline-Stempeln 7 Tage, Sync ohne Datenverlust |
| Z6 | Minimale, geprüfte Abhängigkeiten mit Apache-2.0-kompatiblen Lizenzen | Abhängigkeitsregister, CI-Lizenz- und Schwachstellenprüfung grün |
| Z7 | Offene Schnittstellen: REST-API, Webhooks, MCP-Server | OpenAPI-Spezifikation, Contract-Tests |

## 2. Was „besser als Clockify“ heißt

1. **Souverän und selbst gehostet** — keine Cloud-Pflicht, Daten bleiben im eigenen Rechenzentrum.
2. **Rechtssicher für Österreich** — AZG-Regeln (Höchstarbeitszeit, Ruhezeiten, Pausen) werden geprüft und gewarnt, nicht nur gezählt.
3. **Manipulationssicher** — jeder Stempel und jede Korrektur landet in einer Hash-Kette; Korrekturen brauchen Begründung und sind nachvollziehbar.
4. **Datensparsam** — keine Screenshots, kein Aktivitäts-Tracking, GPS nur als Opt-in mit Zweckbindung.
5. **Offline-first Mobile** — Stempeln funktioniert ohne Netz, signiert mit Geräte-Schlüssel.
6. **Kiosk/Terminal mit NFC/QR und PIN** — für Werkstatt, Baustelle, Empfang.
7. **KI-Anbindung über MCP** — Fragen wie „Wie viele Stunden auf Projekt X diese Woche?“ direkt aus Claude oder anderen MCP-Clients, mit denselben Rechten wie der Benutzer.
8. **Open Source** unter Apache 2.0, nachvollziehbar dokumentiert und versioniert.

## 3. Lösungsüberblick

```text
Browser / PWA / Android / iOS / Kiosk / MCP-Client
        │ HTTPS (TLS 1.3, PQ-Hybrid-KEX)
        ▼
SeDat (Edge: TLS, ACME, Rate-Limits, IP-Bans, h1/h2/h3)
        │ PROXY Protocol v2, Loopback
        ├──► Seda           (Web-Oberfläche + Doku statisch aus dem RAM)
        └──► stechuhrd      (Rust-Binary: API, MCP, Regeln, Jobs) ── PostgreSQL
                 ├─► M-Con              (E-Mail: Einladungen, Erinnerungen, Berichte; HMAC v2)
                 ├─► tannbru/ALTCHA     (Bot-Schutz für öffentliche Formulare)
                 └─◄ secure-acme-dns    (Zertifikate interner Endpunkte, signierter Webhook)
```

Details: [ARCHITECTURE.md](ARCHITECTURE.md), [INTEGRATIONS.md](INTEGRATIONS.md).

**Technologie-Entscheid (siehe [ADR-0001](adr/0001-sprache-und-laufzeit.md), entschieden am 2026-12-19):**
Server in **Rust** (gleicher geprüfter Stack wie SeDat/Seda), Datenbank **PostgreSQL**
lokal auf dem Host (Unix-Socket, Row-Level-Security für die Mandantentrennung), Web-Oberfläche
ohne Framework (Standard-Web-Komponenten, kein npm-Abhängigkeitsbaum), mobile
Apps **getrennt geführt**: Android nativ in **Kotlin**, iOS nativ in **Swift**,
ohne gemeinsame Codebasis, jeweils nur mit Plattform-SDKs.

## 4. Phasen und Meilensteine

Jede Phase endet mit einem getaggten Release (SemVer, siehe
[VERSIONING.md](VERSIONING.md)), einem Security-Report und aktualisierter
Dokumentation. Zeitangaben sind Richtwerte für einen Entwickler plus KI-Unterstützung.

### Phase 0 — Planung und Fundament (0.0.x) · 1–2 Wochen
- [x] Projektplan, Anforderungen, Architektur, Sicherheitskonzept, Betriebskonzept
- [x] Versionierung (VERSION, CHANGELOG, Bump-Skript, CI-Konsistenzprüfung)
- [x] Abhängigkeitsrichtlinie und Register
- [x] Review der Pläne durch Wolfgang Preier, offene Entscheidungen (Abschnitt 8) klären
- [ ] Juristische Vorprüfung AZG/DSGVO (Betriebsrat, Betriebsvereinbarung)

### Phase 1 — Kern-Server MVP (0.1.x) · 4–6 Wochen

Umsetzungsstand: [STATUS.md](STATUS.md).

- Rust-Grundgerüst `stechuhrd` und `stechuhr-ctl` als Cargo-Workspace (Muster: SeDat/Seda), `cargo deny` ab dem ersten Commit
- Fail-closed TOML-Konfiguration mit Schema-Version, `--validate`, `--resetconfig` (Muster: Seda/SeDat)
- PostgreSQL über Unix-Socket (Peer-Auth), getrennte Rollen für Migration und Betrieb, Migrationen mit Versionstabelle, Backup mit `pg_dump` + WAL-Archiv
- **Mandantenfähigkeit von Anfang an:** `organization_id` in allen Tabellen, Row-Level-Security ([ADR-0006](adr/0006-mandantenfaehigkeit.md))
- Datenmodell: Organisation, Benutzer, Rollen, Kunden, Projekte, Tätigkeiten, Tags, Zeiteinträge
- Timer starten/stoppen, manuelle Einträge, Stempeln Kommen/Gehen/Pause
- Authentifizierung: Passwort (Argon2id) + TOTP, Sitzungen, CSRF-Schutz
- REST-API v1 (JSON), OpenAPI-Datei, Audit-Hash-Kette
- systemd-Unit mit Notify/Watchdog und Sandbox, Betrieb hinter SeDat mit PROXY v2
- Tests: Unit, Integration, Fuzzing der Parser (`cargo fuzz`), `cargo deny`, `cargo audit`, `clippy -D warnings`

### Phase 2 — Web-Oberfläche und Berichte (0.2.x) · 4–5 Wochen
- PWA (Offline-Cache, installierbar), ausgeliefert durch Seda, mehrsprachig über `web/i18n.js` ([I18N.md](I18N.md))
- Zeiterfassung (Timer, Wochen-Timesheet, Kalender), Projekte, Kunden
- Berichte: Zusammenfassung, Detail, Woche; Export CSV, PDF (serverseitig, ohne Fremdbibliothek), JSON
- Stundensätze, abrechenbar/nicht abrechenbar, Budgets und Schätzungen
- E-Mail über M-Con: Einladung, Passwort-Reset, Erinnerung „Timer läuft noch“, Wochenbericht
- ALTCHA-Schutz für Login nach Fehlversuchen und für Selbstregistrierung

### Phase 3 — Team, Freigaben, Abwesenheiten, Recht (0.3.x) · 4–6 Wochen
- Rollen: Inhaber, Admin, Manager (Team/Projekt), Mitarbeiter, Buchhaltung (nur lesen), Kiosk
- Timesheet-Einreichung und Freigabe, Sperren abgelaufener Perioden
- Abwesenheiten: Urlaub, Krankenstand, Zeitausgleich, Feiertage (AT je Bundesland)
- Arbeitszeitmodelle (Soll-Stunden, Gleitzeit, Überstunden, Zeitkonten)
- AZG-/ARG-Regelprüfung mit Warnungen (Pausen, Ruhezeit, Höchstgrenzen)
- Korrekturworkflow mit Begründung und Gegenzeichnung

### Phase 4 — Mobile Apps und Kiosk (0.4.x) · 6–8 Wochen
- Android (Kotlin, Jetpack Compose) und iOS (Swift, SwiftUI)
- Geräte-Registrierung mit Hardware-Schlüssel, signierte Stempel, Offline-Warteschlange
- Biometrische Entsperrung, Push-freie Synchronisation (Polling/Background-Fetch) als Standard
- Kiosk-Modus (Tablet): PIN, NFC-Tag, QR-Code; Gerätezertifikat (mTLS) über secure-acme-dns/interne CA
- Ortsstempel beim Kommen/Gehen (Opt-in je Mandant, standardmäßig aus); kein Geofencing, kein laufendes Tracking

### Phase 5 — Integrationen und Ausbau (0.5.x) · 4 Wochen
- Webhooks (signiert, Muster M-Con webhook v2), API-Tokens mit Scopes
- MCP-Server (Werkzeuge: Zeiten abfragen, Timer starten/stoppen, Berichte) mit Benutzerrechten
- Import aus Clockify (CSV/API-Export), Export für Lohnverrechnung (BMD, CSV)
- OIDC-Login (optional), Mandanten-Selbstregistrierung mit ALTCHA (optional)
- Rechnungen/Ausgaben (optional, nach Bedarf)

### Phase 6 — Härtung und 1.0 (0.9.x → 1.0.0) · 3–4 Wochen
- Externer Penetrationstest, Behebung, Remediation-Dokument (Muster: SECURITY_REMEDIATION_x.y.z.md)
- Last- und Dauertests, Restore-Drill, Upgrade/Downgrade-Tests
- Barrierefreiheit (WCAG 2.2 AA), Freigabe der 20 Sprachentwürfe durch Muttersprachler ([I18N.md](I18N.md))
- Release 1.0.0 mit stabiler API v1

## 5. Arbeitsweise

- **Branches:** `main` ist immer releasefähig; Arbeit in Feature-Branches, Merge per Pull Request mit CI grün.
- **Commits:** Conventional Commits (`feat:`, `fix:`, `docs:`, `security:`, `BREAKING CHANGE:`).
- **Definition of Done:** Tests grün, Doku aktualisiert, CHANGELOG-Eintrag, Security-Report ohne neue Befunde, Abhängigkeitsregister aktuell.
- **Reviews:** Jede sicherheitsrelevante Änderung (Auth, Krypto, Rechte, Parser) bekommt ein zweites Review und, wo möglich, einen Fuzz-Test.

## 6. Risiken

| Risiko | Wirkung | Gegenmaßnahme |
|--------|---------|---------------|
| Rechtslage (AZG, Betriebsrat, DSGVO) falsch umgesetzt | Hoch | Juristische Prüfung in Phase 0 und 3, Regeln konfigurierbar |
| Mobile-Plattform-Vorgaben (App Store, Hintergrundbetrieb) | Mittel | Früh Prototyp, PWA als Fallback |
| Mandantenübergreifender Datenabfluss | Hoch | Row-Level-Security in PostgreSQL zusätzlich zur Prüfung im Code, Fremdzugriffstests je Endpunkt |
| Gemeinsamer Host kmbhelp mit SeDat, Seda, Webseiten | Mittel | eigener Systembenutzer, systemd-Sandbox, Ressourcenlimits, PostgreSQL nur per Unix-Socket |
| Abhängigkeit wird unsicher oder unmaintained | Mittel | Register, wöchentliche Prüfung, Austauschplan je Abhängigkeit |
| Datenverlust | Hoch | WAL, stündliches Online-Backup, verschlüsselte Offsite-Kopie, Restore-Drill monatlich |
| Ein-Personen-Projekt (Bus-Faktor) | Hoch | Vollständige Doku, reproduzierbarer Build, ADRs |

## 7. Lieferobjekte je Release

`VERSION`, `CHANGELOG.md`, signierte Release-Artefakte (Binary, SHA-256-Summen,
SBOM im CycloneDX- oder SPDX-Format), Security-Report, aktualisierte Doku.

## 8. Offene Entscheidungen

Entschieden am 2026-12-19 durch Wolfgang Preier:

- ~~Sprache Server~~ → **Rust** ([ADR-0001](adr/0001-sprache-und-laufzeit.md))
- ~~Mobile~~ → **Android und iOS getrennt**, nativ, keine gemeinsame Codebasis ([MOBILE.md](MOBILE.md))
- ~~Lizenzen~~ → **alle mit Apache-2.0 kompatiblen Lizenzen sind erlaubt** ([DEPENDENCIES.md](DEPENDENCIES.md))
- ~~Kryptografie-Provider~~ → **`ring`** ([DEPENDENCIES.md](DEPENDENCIES.md#4-register-server-geplant))
- ~~Konfigurationsformat~~ → **TOML** ([ADR-0003](adr/0003-konfigurationsformat.md))
- ~~Mandantenfähigkeit~~ → **ja, mehrere Organisationen je Installation** ([ADR-0006](adr/0006-mandantenfaehigkeit.md))
- ~~Datenbank~~ → **PostgreSQL lokal** ([ADR-0002](adr/0002-datenbank.md))
- ~~GPS~~ → **Ortsstempel beim Kommen/Gehen, Opt-in je Mandant**, kein Geofencing ([MOBILE.md](MOBILE.md))
- ~~Zielhost~~ → **Debian 13 `kmbhelp`**: statische Webseiten über Seda, Dienste nativ oder hinter SeDat ([DEPLOY_KMBHELP.md](DEPLOY_KMBHELP.md))

Noch offen:

1. **Hostname** der Anwendung (z. B. `zeit.ppc.at`) und DNS-Eintrag.
