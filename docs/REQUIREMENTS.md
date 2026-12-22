<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Anforderungen

**Deutsch** · [English](en/REQUIREMENTS.md)

Priorität: **M** = Muss (1.0), **S** = Soll, **K** = Kann. Spalte „Phase“ verweist auf [PLAN.md](PLAN.md).
Vorlage ist der Funktionsumfang von [Clockify](https://clockify.me/feature-list);
Abweichungen sind bewusst und begründet.

## 1. Funktionale Anforderungen — Clockify-Vergleich

### 1.1 Zeiterfassung

| ID | Anforderung | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-ZE-01 | Timer starten/stoppen mit Beschreibung, Projekt, Tätigkeit, Tags | ja | M | 1 |
| F-ZE-02 | Manuelle Einträge (Start/Ende oder Dauer) | ja | M | 1 |
| F-ZE-03 | Wochen-Timesheet (Raster Projekt × Tag) | ja | M | 2 |
| F-ZE-04 | Kalenderansicht mit Drag & Drop | ja | S | 2 |
| F-ZE-05 | Stempeln Kommen/Gehen/Pause (Arbeitszeit, getrennt von Projektzeit) | teilweise | M | 1 |
| F-ZE-06 | Erinnerung bei vergessenem Timer / fehlenden Stunden | ja | M | 2 |
| F-ZE-07 | Leerlauferkennung (Idle) im Desktop-/Web-Client | ja | K | 5 |
| F-ZE-08 | Pomodoro/Fokus-Timer | ja | K | 5 |
| F-ZE-09 | Favoriten und „Weiter mit letztem Eintrag“ | ja | S | 2 |
| F-ZE-10 | Pflichtfelder je Organisation (Projekt, Tätigkeit, Beschreibung) | ja | M | 2 |
| F-ZE-11 | Rundung (nur in Berichten, Rohdaten bleiben unverändert) | ja | S | 2 |
| F-ZE-12 | Offline-Erfassung mit späterer Synchronisation | ja (Apps) | M | 4 |

### 1.2 Projekte und Stammdaten

| ID | Anforderung | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-PR-01 | Kunden, Projekte, Tätigkeiten (Tasks), Tags | ja | M | 1 |
| F-PR-02 | Projektmitglieder und -manager, öffentlich/privat | ja | M | 3 |
| F-PR-03 | Stundensätze je Organisation/Projekt/Mitglied/Tätigkeit, Kostensätze | ja | M | 2 |
| F-PR-04 | Budgets und Schätzungen (Stunden, Betrag), Warnschwellen | ja | S | 2 |
| F-PR-05 | Projektvorlagen, Archivieren statt Löschen | ja | S | 2 |
| F-PR-06 | Eigene Felder (Custom Fields) | ja | S | 3 |

### 1.3 Berichte

| ID | Anforderung | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-BE-01 | Zusammenfassung, Detail, Woche, gruppiert nach beliebigen Dimensionen | ja | M | 2 |
| F-BE-02 | Export CSV, PDF, JSON; Excel als CSV-UTF-8 | ja | M | 2 |
| F-BE-03 | Gespeicherte und geteilte Berichte (Link mit Ablauf) | ja | S | 2 |
| F-BE-04 | Geplante Berichte per E-Mail (M-Con) | ja | S | 2 |
| F-BE-05 | Dashboard (Team, Projekte, Abrechenbar) | ja | M | 2 |
| F-BE-06 | Arbeitszeitnachweis je Mitarbeiter (AZG-konform, unterschreibbar) | nein | M | 3 |
| F-BE-07 | Export für Lohnverrechnung (BMD-kompatibles CSV) | nein | S | 5 |

### 1.4 Team und Verwaltung

| ID | Anforderung | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-TM-01 | Benutzer einladen (E-Mail via M-Con), deaktivieren, Gruppen | ja | M | 2 |
| F-TM-02 | Rollen und Rechte (RBAC), siehe [SECURITY.md](SECURITY.md) | ja | M | 3 |
| F-TM-03 | Timesheet einreichen, freigeben, zurückweisen | ja | M | 3 |
| F-TM-04 | Perioden sperren (Lock), Korrektur nur mit Begründung | ja | M | 3 |
| F-TM-05 | Abwesenheiten: Urlaub, Krankenstand, ZA, Sonderurlaub, Anträge, Kontingente | ja | M | 3 |
| F-TM-06 | Feiertagskalender Österreich je Bundesland, erweiterbar | ja | M | 3 |
| F-TM-07 | Arbeitszeitmodelle, Soll/Ist, Gleitzeit, Überstunden, Zeitkonten | teilweise | M | 3 |
| F-TM-08 | Planung/Schichten (Scheduling) | ja | K | 5 |
| F-TM-09 | Kiosk-Terminal (PIN, NFC, QR) | ja | M | 4 |
| F-TM-10 | Ausgaben und Rechnungen | ja | K | 5 |
| F-TM-11 | Mehrere Organisationen (Mandanten) je Installation, strikt getrennt | ja | M | 1 |

### 1.5 Schnittstellen

| ID | Anforderung | Clockify | Prio | Phase |
|----|-------------|----------|------|-------|
| F-IF-01 | REST-API v1 mit OpenAPI-Spezifikation | ja | M | 1 |
| F-IF-02 | API-Tokens mit Scopes und Ablaufdatum | ja | M | 2 |
| F-IF-03 | Signierte Webhooks (Eintrag erstellt/geändert, Freigabe, Abwesenheit) | ja | S | 5 |
| F-IF-04 | MCP-Server (Model Context Protocol) | nein | S | 5 |
| F-IF-05 | Import aus Clockify | – | S | 5 |
| F-IF-06 | iCal-Feed für Abwesenheiten (Token-geschützt) | teilweise | K | 5 |

## 2. Bewusste Abweichungen von Clockify

| Clockify | PPC-Stechuhr | Begründung |
|----------|--------------|------------|
| Screenshots, App-/URL-Tracking | **nicht vorgesehen** | DSGVO-Datensparsamkeit, Betriebsrat |
| GPS-Tracking dauerhaft, Geofencing | nur Ortsstempel beim Kommen/Gehen, Opt-in je Mandant, Standard aus | Zweckbindung, Betriebsvereinbarung |
| Cloud-SaaS | selbst gehostet | Souveränität |
| Löschen von Einträgen | Storno mit Begründung, Hash-Kette | Nachweisbarkeit (EuGH C‑55/18) |

## 3. Nicht-funktionale Anforderungen

| ID | Anforderung | Zielwert |
|----|-------------|----------|
| NF-01 | Plattform Server | Linux; Zielhost Debian 13 `kmbhelp` (x86_64), PostgreSQL aus Debian-Paketen |
| NF-02 | Auslieferung | ein statisch gelinktes Binary + systemd-Unit, kein Container-Zwang |
| NF-03 | Verfügbarkeit | 99,9 % pro Monat bei Einzelserver; RPO ≤ 1 h, RTO ≤ 1 h |
| NF-04 | Antwortzeit | p95 < 150 ms für API-Lesezugriffe bei 200 Benutzern |
| NF-05 | Ressourcen | < 128 MiB RAM im Leerlauf, Start < 1 s |
| NF-06 | Abhängigkeiten | nur nach [DEPENDENCIES.md](DEPENDENCIES.md); Ziel ≤ 20 direkte Crates, jede im Register begründet |
| NF-07 | Lizenz | Apache-2.0; Abhängigkeiten nur mit erlaubten Lizenzen |
| NF-08 | Sicherheit | OWASP ASVS 4.0 Level 2, Mobile: OWASP MASVS L2 |
| NF-09 | Datenschutz | DSGVO, Löschkonzept, Auskunft/Export je Person |
| NF-10 | Barrierefreiheit | WCAG 2.2 AA |
| NF-11 | Sprache | de-AT (Standard) und en vollständig; 20 weitere EU-Sprachen vorbereitet ([I18N.md](I18N.md)) |
| NF-12 | Zeit | Speicherung UTC + IANA-Zeitzone; korrekte Sommerzeit-Übergänge |
| NF-13 | Nachvollziehbarkeit | jeder Schreibzugriff im Audit-Log mit Hash-Kette |
| NF-14 | Reproduzierbarer Build | gleicher Commit → bitgleiches Binary (`-trimpath`, fixierte Toolchain) |
