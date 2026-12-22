<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Bedrohungsmodell (STRIDE)

**Deutsch** · [English](en/THREAT_MODEL.md)

## Schützenswerte Güter

1. Arbeitszeitdaten (rechtlich relevant, Grundlage für Lohn)
2. Personenbezogene Daten (Name, E-Mail, Abwesenheiten inkl. Krankenstand = besonders schutzwürdig im Kontext)
3. Zugangsdaten, Sitzungen, API-Tokens, Geräte-Schlüssel
4. Verfügbarkeit des Stempelns (Arbeitsbeginn ohne Stempel = Nachweisproblem)
5. Abrechnungsdaten (Stundensätze, Kunden)

## Vertrauensgrenzen

```text
[Internet] ─┤TB1├─ SeDat ─┤TB2├─ stechuhrd ─┤TB3├─ PostgreSQL (Unix-Socket)
                                   │
                                   ├─┤TB4├─ M-Con / secure-acme-dns
[Mobile-Gerät] ─┤TB5├─ (offline Warteschlange, Geräte-Schlüssel)
[Kiosk-Tablet] ─┤TB6├─ (physisch zugänglich)
```

## Bedrohungen und Maßnahmen

| ID | STRIDE | Bedrohung | Maßnahme |
|----|--------|-----------|----------|
| T01 | S | Kontoübernahme durch Credential Stuffing | Passkeys, MFA-Pflicht für privilegierte Rollen, Rate-Limits, ALTCHA, Leak-Liste |
| T02 | S | Gefälschte Client-IP über Header | Nur PROXY v2 von Allowlist, Header ignoriert |
| T03 | S | Kollege stempelt für Kollegen („Buddy Punching“) am Kiosk | PIN + NFC/QR, optionale Foto-freie Zwei-Faktor (PIN + persönlicher Tag), Auswertung auffälliger Muster |
| T04 | T | Nachträgliche Manipulation von Zeiten durch Admin/DB-Zugriff | Hash-Kette, täglicher signierter Anker per M-Con, Storno statt Löschen |
| T05 | T | Manipulierte Client-Zeit auf Mobilgerät | Server-Zeit maßgeblich, monotone Uhr + Abweichung gespeichert, Markierung |
| T06 | R | Mitarbeiter bestreitet Stempel | Geräte-Signatur, Audit, unterschreibbarer Arbeitszeitnachweis |
| T07 | I | IDOR: Zugriff auf fremde Organisation/Person | Mandanten-Filter im Store **plus** PostgreSQL Row-Level-Security, App-Rolle ohne `BYPASSRLS`, UUIDv7, automatisierte Fremdzugriffstests |
| T08 | I | Datenabfluss über Berichte/Exporte/geteilte Links | Rechteprüfung beim Export, geteilte Links mit Ablauf und Widerruf, Audit |
| T09 | I | Datenabfluss über MCP/KI-Client | Token-Scopes, nur Lese-Scopes standardmäßig, Protokollierung jeder Werkzeugnutzung, keine Massenexporte über MCP |
| T10 | I | Verlust/Diebstahl Mobilgerät | Schlüssel nicht exportierbar, Gerät serverseitig sperrbar, lokale DB verschlüsselt, Biometrie |
| T11 | D | Überlastung der API | SeDat-Limits/Bans, eigene Limits, Schreib-Worker mit Queue-Grenze |
| T12 | D | Server-Ausfall zu Arbeitsbeginn | Offline-Stempeln in Apps/Kiosk, Watchdog-Neustart, Restore ≤ 1 h |
| T13 | E | Rechteausweitung über Rollenänderung | Nur Inhaber/Admin, MFA-Bestätigung (Step-up), Audit, Sitzungsrotation |
| T14 | E | Ausbruch aus dem Prozess | systemd-Sandbox, kein Root, Seccomp-Filter, keine Capabilities |
| T15 | T | Kompromittierte Abhängigkeit (Supply Chain) | Minimalprinzip, `Cargo.lock`, `cargo deny` (nur crates.io, keine Git-Quellen), `cargo audit`, Register, `cargo vendor` + Review von Updates |
| T16 | S | Gefälschter Webhook (M-Con, secure-acme-dns) | HMAC-Prüfung, Zeitfenster, Deduplizierung, nur von erlaubten Quell-IPs |
| T17 | I | Sensible Daten in Logs | strukturierte Logs mit Feld-Allowlist, Pseudonymisierung |

Das Modell wird bei jeder neuen Schnittstelle und vor jedem Minor-Release überprüft.
