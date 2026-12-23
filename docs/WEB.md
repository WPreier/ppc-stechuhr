<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Web-Oberfläche

**Deutsch** · [English](en/WEB.md)

Statische PWA unter [`web/`](../web/index.html), seit 0.2.4. Sie nutzt nur die REST-API ([API.md](API.md)),
kommt ohne Fremdbibliotheken und ohne Build-Schritt aus und wird im Betrieb von Seda ausgeliefert
([INTEGRATIONS.md](INTEGRATIONS.md#2-seda-web-oberfläche)).

## 1. Umfang

| Seite | Inhalt | Sichtbar für |
|-------|--------|--------------|
| Anmeldung | E-Mail, Passwort, Einmalcode (nur wenn eingerichtet), Sprachauswahl | alle |
| Einladung `#/invite/{token}` | neues Konto anlegen oder mit bestehendem Konto beitreten | wer den Link hat |
| Zeiterfassung | Kommen, Pause, Gehen; Tagesstreifen; Timer; Zeiteinträge je Woche: nachtragen, ändern, stornieren, fortsetzen | alle außer Kiosk |
| – Zeiten anderer | Auswahl der Person; Korrektur mit Begründung | Inhaber, Admin, Manager; Buchhaltung nur lesend |
| Projekte, Kunden, Tags | anlegen, ändern, archivieren; Tätigkeiten je Projekt | Inhaber, Admin, Manager |
| Mitglieder | Rolle und Status; Einladungslink erzeugen, widerrufen | Inhaber, Admin; Manager und Buchhaltung nur lesend |
| Einstellungen | Sprache, Passwort, zweiter Faktor mit QR-Code | alle |

Die Oberfläche blendet nur aus, was eine Rolle nicht darf; geprüft wird immer auf dem Server.

## 2. Regeln

- **Zeiten** erscheinen in der Zeitzone des Profils, nicht in der des Geräts. Laufende Zeiten zählen nach der Uhr des Servers.
- **Arbeitszeit** kommt aus den Stempeln, **Erfasst** aus den Zeiteinträgen. Beide werden getrennt gezeigt und nicht verrechnet.
- **Eingaben sind minutengenau.** Beginnt ein Eintrag in der Minute, in der ein anderer endet, schließt er sekundengenau an.
- **Fortsetzen** stoppt einen laufenden Timer und startet einen neuen mit denselben Angaben; Archiviertes wird dabei weggelassen.
- **Ortsstempel** nur, wenn der Mandant ihn erlaubt **und** die Person „Standort mitsenden“ ankreuzt (Vorgabe: aus). Ohne Freigabe oder Empfang wird ohne Ort gestempelt.
- **Texte** nur über Schlüssel aus `i18n/messages` ([I18N.md](I18N.md)).

## 3. Sicherheit

- Das Sitzungs-Cookie ist `HttpOnly` und für Skripte unsichtbar. Im `localStorage` liegen nur das CSRF-Token (ohne Cookie wertlos), die Sprache, die gewählte Organisation und die Wahl zum Standort.
- Eingaben gelangen nur als Textknoten in die Seite; `innerHTML` und `eval` sind per Test ausgeschlossen, Inline-Skripte und Inline-Stile durch die Content-Security-Policy ([SECURITY.md](SECURITY.md)).
- Der QR-Code für den zweiten Faktor entsteht im Browser (`web/qr.js`); das Secret geht an keinen fremden Dienst.
- Das Einladungs-Token steht im Fragment der Adresse und erscheint so in keinem Server-Protokoll.
- Abgelaufene oder beendete Sitzungen führen zurück zur Anmeldung.

## 4. Ohne Netz

Der Service Worker (`web/sw.js`) hält die Dateien der Oberfläche und die Sprachkataloge vor, die App startet
damit auch ohne Verbindung und meldet das. Antworten mit Daten von Personen werden nie gespeichert.
**Stempeln braucht eine Verbindung**; das Offline-Stempeln kommt mit den Apps (Phase 4). Eine neue Fassung
wird angeboten und erst auf Klick aktiv, damit keine Eingabe verloren geht.

## 5. Entwickeln

```sh
node scripts/web-dev.mjs            # http://localhost:8080, leitet /api/ an 127.0.0.1:8720 weiter
node --test web/*.test.mjs
```

`--api` nennt einen anderen `stechuhrd`, `--sw` schaltet den Service Worker ein. Der Entwicklungsserver setzt
dieselben Sicherheits-Header wie der Betrieb. Neue Dateien gehören in die Liste `FILES` in `web/sw.js`; ein Test prüft das.

## 6. Ausliefern

- Alles unter `web/` außer `*.test.mjs` ausliefern, `/` liefert `index.html`. Keine Umschreibung von Pfaden nötig, die Seiten liegen hinter `#`.
- `/api/` muss unter demselben Hostnamen erreichbar sein, sonst funktionieren Cookie und CSP nicht. HTTPS ist Pflicht.
- Header nach [SECURITY.md](SECURITY.md), Abschnitt 6, dazu `Cache-Control: no-cache`, vor allem für `sw.js`.
- MIME-Typen: `.js` als `text/javascript`, `.webmanifest` als `application/manifest+json`.

## 7. Noch offen

Wochenraster und Kalender, Berichte und Export, Zeiten für andere nachtragen, zweiten Faktor ausschalten
(bis dahin `stechuhr-ctl user reset-mfa`), Mandanten-Einstellungen.
