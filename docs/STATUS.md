<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Status

**Deutsch** · [English](en/STATUS.md)

Version siehe [`VERSION`](../VERSION). Phase 1 (Kern-Server) läuft; Plan: [PLAN.md](PLAN.md).

## Umgesetzt (0.1.0 bis 0.2.4)

| Bereich | Stand | Tests |
|---------|-------|-------|
| Cargo-Workspace `crates/server`, `crates/stechuhrd`, `crates/stechuhr-ctl` | `unsafe_code = forbid`, Clippy ohne `unwrap`/`expect`/`panic` im Produktionscode | CI |
| Konfiguration TOML, Schema 1 | fail-closed: unbekannte Felder mit Zeilennummer, nur Loopback/private Bind-Adressen, Bereichsprüfungen, Bezeichner-Prüfung | Unit |
| Secrets | eigene Datei, höchstens 0640, ≥ 32 Zeichen, nie in Fehlermeldungen oder Debug-Ausgaben | Unit |
| PROXY-Protokoll v1/v2 | eigener Parser ohne I/O, Modi `auto`/`required`/`off`, Peer-Allowlist | Unit + Zufallseingaben + E2E |
| HTTP-Server (hyper, HTTP/1.1 hinter SeDat) | Header-Timeout, Header-Limit, Request-Timeout, Verbindungslimit, Sicherheits-Header, `x-request-id`, RFC-9457-Fehler | E2E |
| Endpunkte | öffentlich `GET /api/v1/version`; Admin `GET /healthz`, `/readyz`, `/version`, `/metrics` (Bearer) | E2E |
| PostgreSQL | nur Unix-Socket, Pool mit Timeouts, Start nur mit aktuellem Schema (fail-closed) | Integration |
| Migrationen | eingebettet, Prüfsummen (SHA-256), Advisory-Lock, je Migration eine Transaktion; `stechuhr-ctl migrate`/`status` | Integration |
| Schema 0001 | Mandanten, Personen, Mitgliedschaften, Kunden, Projekte, Tätigkeiten, Tags, Zeiteinträge, Stempel, Audit | Integration |
| Mandantentrennung | RLS mit `FORCE` auf allen Mandantentabellen, zusammengesetzte Fremdschlüssel | Integration |
| Unveränderlichkeit | Stempel und Audit per Trigger gegen UPDATE/DELETE/TRUNCATE geschützt, auch für den Eigentümer | Integration |
| Betrieb | systemd-Unit (notify, Watchdog, Sandbox), sysusers, tmpfiles, Reload per SIGHUP (fail-closed) | – |
| Anmeldung (0.2.0) | Argon2id 64 MiB/t=3, Dummy-Hash gegen Konto-Erkennung, Sperre mit Verdopplung, Ratenlimit je IP, Rehash bei neuen Parametern | Unit + E2E |
| Sessions (0.2.0) | Browser-Cookie `__Host-` mit CSRF-Token, App-Bearer-Token, nur Hashes gespeichert, Leerlauf und absolute Ablaufzeit, Abmelden, Passwortwechsel beendet andere Sessions | E2E |
| TOTP (0.2.0) | RFC 6238 eigene Implementierung, Testvektoren aus RFC 4226/6238, Replay-Schutz, Secret mit ChaCha20-Poly1305 verschlüsselt | Unit + E2E |
| Rollen (0.2.0) | feste Matrix Rolle × Berechtigung, Prüfung je Endpunkt, fremde Mandanten → 404 | Unit + E2E |
| API (0.2.0) | `/auth/login`, `/auth/logout`, `/me`, `/me/password`, `/me/totp/*`, `/orgs/{org}/clock`, `/clock/events`, `/timer`, `/timer/start`, `/timer/stop`, `/time-entries`, `/projects`, `/members` | E2E |
| Audit-Kette (0.2.0) | SHA-256-Kette je Mandant und für Anmeldungen, Advisory-Lock gegen Verzweigung, `stechuhr-ctl audit verify` erkennt Manipulation | Unit + E2E |
| Verwaltung (0.2.0) | `stechuhr-ctl org create`, `user add`, `user set-password`, `user reset-mfa` (Passwort nur über stdin) | E2E |
| Mehrsprachigkeit (0.2.1) | 22 Sprachen: Deutsch und Englisch vollständig, 20 als Entwurf; API-Fehler nach `Accept-Language`, `GET /languages`, `GET /i18n/{code}`, `PATCH /me`; Konsole und Protokoll Deutsch/Englisch; `web/i18n.js` für die Oberfläche ([I18N.md](I18N.md)) | Unit + E2E + Node |
| Zeiteinträge (0.2.3) | nachtragen, ändern, stornieren; Zeiten anderer nur mit `CorrectTeam` und Begründung; keine Überschneidungen (auch bei parallelen Anfragen); Audit mit altem und neuem Wert | E2E |
| Stammdaten (0.2.3) | Kunden, Projekte, Tätigkeiten, Tags: anlegen, ändern, archivieren; Tags an Zeiteinträgen | E2E |
| Mitglieder (0.2.3) | Rolle und Status ändern, einladen, widerrufen, annehmen (neues oder bestehendes Konto); Schema 0003 | Unit + E2E |
| Web-Oberfläche (0.2.4) | PWA ohne Fremdbibliotheken: Anmeldung mit zweitem Faktor, Stempeln, Timer, Zeiteinträge, Stammdaten, Mitglieder, Einladungen, Einstellungen; noch nicht ausgeliefert ([WEB.md](WEB.md)) | Node; Abläufe im Browser per Skript geprüft, nicht in der CI |

## Offen in Phase 1

- MFA-Pflicht je Rolle (Inhaber, Admin, Manager, Buchhaltung), Wiederherstellungscodes, Passkeys (WebAuthn)
- ALTCHA (tannbru) nach Fehlversuchen, `Origin`-Prüfung zusätzlich zum CSRF-Token
- Einladungen per E-Mail über M-Con versenden (Phase 2); bis dahin gibt die einladende Person das Token weiter
- `Idempotency-Key`, `ETag`/`If-Match`, Paginierung; Zeiten für andere Personen nachtragen
- Mandanten-Einstellungen über die API (z. B. Ortsstempel einschalten); bis dahin per SQL als Eigentümer
- `stechuhr-ctl backup`, Aufräumen abgelaufener Sessions
- OpenAPI-Datei `api/openapi.yaml`
- cargo-fuzz-Ziele, `hardening`-Crate (Landlock, Seccomp)
- Security-Report-Skript
- Sprachentwürfe durch Muttersprachler prüfen lassen
