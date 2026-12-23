<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Changelog

Alle relevanten Änderungen an der PPC-Stechuhr werden hier dokumentiert.

Das Format folgt [Keep a Changelog](https://keepachangelog.com/de/1.1.0/),
die Versionierung [Semantic Versioning](https://semver.org/lang/de/) (siehe [docs/VERSIONING.md](docs/VERSIONING.md)).

## [Unreleased]

## [0.2.4] - 2026-12-23

### Added

- Web-Oberfläche als PWA unter `web/` ([docs/WEB.md](docs/WEB.md)), ohne Fremdbibliotheken: Anmeldung mit zweitem Faktor, Kommen/Pause/Gehen mit Tagesstreifen, Timer, Zeiteinträge je Woche (nachtragen, ändern, stornieren, fortsetzen), Zeiten anderer mit Begründung korrigieren, Projekte mit Tätigkeiten, Kunden, Tags, Mitglieder, Einladungslinks, Passwort und TOTP-Einrichtung mit QR-Code. Für Handy und Desktop, hell und dunkel. Noch nicht auf kmbhelp ausgeliefert.
- 78 Oberflächentexte in allen 22 Sprachen (20 davon als Entwurf).
- Service Worker für den Start ohne Netz; Daten von Personen werden nicht zwischengespeichert.
- `scripts/web-dev.mjs`: Entwicklungsserver mit den Sicherheits-Headern des Betriebs.

### Changed

- `scripts/bump-version.sh` und `scripts/check-version.sh` pflegen und prüfen auch die Version in `web/sw.js`.

## [0.2.3] - 2026-12-23

### Added

- Zeiteinträge nachtragen (`POST /time-entries`), ändern (`PATCH /time-entries/{id}`) und stornieren (`POST /time-entries/{id}/void`). Stornieren und Änderungen an Einträgen anderer Personen brauchen eine Begründung; Überschneidungen und Zeiten in der Zukunft werden abgewiesen. `include_voided=true` zeigt stornierte Einträge.
- Neue Berechtigung `CorrectTeam` (Inhaber, Admin, Manager) für Korrekturen an Einträgen anderer.
- Kunden, Tätigkeiten und Tags anlegen, ändern und archivieren; Projekte ändern, archivieren und Kunden zuordnen; Tags an Timern und Zeiteinträgen.
- Mitglieder: Rolle und Status ändern, einladen, Einladung widerrufen und annehmen, mit neuem oder bestehendem Konto. Die einladende Person gibt das Token bis zum E-Mail-Versand über M-Con selbst weiter ([docs/SECURITY.md](docs/SECURITY.md)).
- Audit-Kette enthält bei Änderungen den alten und neuen Wert je Feld.
- Schema 0003: `invitation`, Kontext-Variable `stechuhr.invite_token`. Beim Update ist `stechuhr-ctl migrate` nötig (`stechuhr-install` erledigt das).
- Zwölf neue Fehlertexte in allen 22 Sprachen (20 davon als Entwurf).

### Changed

- `client_time` beim Stempeln verlangt vollständiges RFC 3339 mit Sekunden und Zeitzone; Werte wie `now` oder `infinity` werden abgewiesen.
- Zeiteinträge in Antworten enthalten zusätzlich `tag_ids`, `voided_at` und `void_reason`, Projekte `client_id` und `archived`.

## [0.2.2] - 2026-12-23

### Added

- `deploy/stechuhr-install`: Erstinstallation und Update auf dem Host in einem Lauf (Tests, Build, Prüfung der Konfiguration, Datenbanksicherung, Migration, Neustart, Bereitschaftsprüfung), dazu `status` und `logs`. Das Konto `stechuhr-deploy` darf als root nur dieses Skript aufrufen ([docs/DEPLOY_KMBHELP.md](docs/DEPLOY_KMBHELP.md), Teil B).

## [0.2.1] - 2026-12-22

### Added

- Mehrsprachigkeit ([docs/I18N.md](docs/I18N.md)): Kataloge für 22 Sprachen unter `i18n/`. Deutsch und Englisch vollständig; Katalanisch, Tschechisch, Dänisch, Spanisch, Estnisch, Finnisch, Französisch, Galicisch, Kroatisch, Ungarisch, Italienisch, Litauisch, Lettisch, Niederländisch, Polnisch, Portugiesisch, Rumänisch, Slowakisch, Slowenisch und Schwedisch als Entwurf, noch nicht von Muttersprachlern geprüft.
- API: Fehlertexte nach `Accept-Language` mit `Content-Language` und `Vary`; `GET /api/v1/languages`, `GET /api/v1/i18n/{code}`; `PATCH /api/v1/me` ändert die eigene Sprache (auditiert).
- `stechuhrd` und `stechuhr-ctl` mit `--lang de|en` und `STECHUHR_LANG`: Hilfe, Ausgaben, Konfigurationsfehler und Protokoll; `--resetconfig` schreibt die Vorlage in der gewählten Sprache.
- `web/i18n.js`: Sprachwahl, Mehrzahl, Zahlen- und Datumsformat und Auswahlliste für die künftige Web-Oberfläche, ohne Fremdbibliotheken.
- Englische Fassung der Dokumentation unter `docs/en/`, `README.en.md`, `SECURITY.en.md` und der Konfigurationsvorlagen; Verlinkung in beide Richtungen, von der CI geprüft.

### Changed

- `stechuhr-ctl` folgt der Systemsprache (`LC_ALL`, `LC_MESSAGES`, `LANG`): auf englisch eingestellten Systemen erscheinen Ausgaben jetzt auf Englisch. `stechuhrd` bleibt ohne Angabe bei Deutsch.
- Einige Fehlertexte (`title`) sind neu formuliert; `code` ist unverändert.
- `scripts/bump-version.sh` aktualisiert auch die Version in den README-Dateien.

## [0.2.0] - 2026-12-19

### Added

- Anmeldung per E-Mail und Passwort (`POST /api/v1/auth/login`): Argon2id (64 MiB, t=3, RFC 9106), gleiche Antwort und Laufzeit für unbekannte Konten, Sperre nach Fehlversuchen (verdoppelnd, höchstens 24 h), Ratenbegrenzung je Client-IP.
- Sessions für Browser (Cookie `__Host-stechuhr_session`, `HttpOnly`, `Secure`, `SameSite=Strict`, CSRF-Token) und Mobile Apps (Bearer-Token); nur SHA-256 der Tokens gespeichert, Leerlauf- und absolute Ablaufzeit, Abmelden.
- Zweiter Faktor TOTP (RFC 6238, eigene Implementierung, Replay-Schutz); Secret verschlüsselt mit ChaCha20-Poly1305 und neuem `data_key` in `secrets.toml`.
- Passwort ändern (beendet alle anderen Sessions), `GET /api/v1/me`.
- Rollen und Berechtigungen je Mandant (`rbac.rs`), Prüfung bei jedem Mandanten-Endpunkt; fremde Mandanten antworten mit 404.
- Stempeln `in`/`out`/`break_start`/`break_end` mit Zustandsprüfung, optionalem Ortsstempel (nur wenn der Mandant ihn erlaubt), Stempel-Liste.
- Timer starten/stoppen, laufender Timer, Zeiteinträge, Projekte anlegen/auflisten, Mitgliederliste.
- Audit-Hash-Kette je Mandant und für Anmeldungen; `stechuhr-ctl audit verify`.
- `stechuhr-ctl org create`, `user add`, `user set-password`, `user reset-mfa`.
- Schema 0002: `user_credential`, `user_session`, Kontext-Variablen `stechuhr.user_id`, `stechuhr.login_email`, `stechuhr.session_token`, `stechuhr.audit_system`.
- `[auth]`-Abschnitt in der Konfiguration (Ablaufzeiten, Sperre, Ratenlimit, TOTP-Aussteller).

### Changed

- `secrets.toml` braucht zusätzlich `data_key` (64 Hex-Zeichen); ohne ihn startet der Dienst nicht.
- Neue Abhängigkeit `argon2` (RustCrypto, MIT/Apache-2.0) mit `blake2`, `base64ct`, `cpufeatures`, `zeroize`; `uuid` mit Feature `serde`.

## [0.1.0] - 2026-12-19

### Added

- Rust-Workspace mit `stechuhrd` (Daemon), `stechuhr-ctl` (Verwaltung) und `stechuhr-server` (Bibliothek).
- TOML-Konfiguration Schema 1 mit fail-closed Validierung, `--validate`, `--resetconfig`, Reload per SIGHUP; Secrets-Datei mit Rechteprüfung.
- Eigener PROXY-v1/v2-Parser, Peer-Allowlist, HTTP/1.1-Server mit Limits, Timeouts, Sicherheits-Headern und Request-ID.
- Endpunkte `/api/v1/version`, `/healthz`, `/readyz`, `/version`, `/metrics` (Bearer).
- PostgreSQL über Unix-Socket, eingebettete Migrationen mit Prüfsummen, `stechuhr-ctl migrate|status`.
- Schema 0001 mit Mandantentrennung per Row-Level-Security, unveränderlichen Stempeln und Audit-Tabelle.
- systemd-Unit (notify, Watchdog, Sandbox), sysusers/tmpfiles, `deny.toml`, CI mit PostgreSQL 17, Clippy, Format, cargo-deny.
- `docs/STATUS.md`.

## [0.0.7] - 2026-12-19

### Fixed

- Runbook kmbhelp: PostgreSQL-TCP nicht global abschalten (andere Dienste nutzen `localhost:5432`); stattdessen weisen `pg_hba.conf`-Zeilen TCP für die Stechuhr-Rollen ab.

## [0.0.6] - 2026-12-19

### Changed

- kmbhelp vorbereitet (PostgreSQL-Rollen, Peer-Auth, Benutzer, Verzeichnisse); Stand im Runbook vermerkt.
- Web-Oberfläche auf Seda-Port 8004, weil 8003 auf kmbhelp belegt ist; Hostname `zeit.ppc.at`.
- Runbook A2: Prüfung auf andere PostgreSQL-Nutzer vor dem Abschalten von TCP.

## [0.0.5] - 2026-12-19

### Changed

- GPS entschieden: Ortsstempel nur beim Kommen/Gehen, Opt-in je Mandant, kein Geofencing, kein Tracking.

## [0.0.4] - 2026-12-19

### Added

- Runbook `docs/DEPLOY_KMBHELP.md`: Vorbereitung des Zielhosts kmbhelp (PostgreSQL, Rollen mit Peer-Auth, Systembenutzer, Verzeichnisse) und Deploy-Zugang ohne Weitergabe privater Schlüssel.
- ADR-0006 Mandantenfähigkeit mit Row-Level-Security.

### Changed

- Datenbank **PostgreSQL** lokal über Unix-Socket statt SQLite (ADR-0002 angenommen); Backup mit `pg_dump` und WAL-Archiv; Migrationen über `stechuhr-ctl migrate` mit eigener Eigentümer-Rolle.
- Konfiguration **TOML** angenommen (ADR-0003).
- Mehrere Mandanten je Installation ab Phase 1 (F-TM-11 Muss).
- IDs als UUIDv7 statt ULID (nativer PostgreSQL-Typ `uuid`).
- Zielhost Debian 13 `kmbhelp`; Web-Oberfläche als neue Seda-Site `127.0.0.1:8003`.

## [0.0.3] - 2026-12-19

### Changed

- Krypto-Provider `ring` festgelegt; `aws-lc-rs`/`aws-lc-sys` werden per `deny.toml` ausgeschlossen.

## [0.0.2] - 2026-12-19

### Changed

- Server-Sprache **Rust** statt Go (ADR-0001 angenommen); Architektur als Cargo-Workspace, Abhängigkeitsregister auf geprüfte Crates aus SeDat/Seda umgestellt, `cargo deny`/`cargo audit`/`cargo fuzz` in Sicherheitsprozess und CI-Plan.
- Lizenzrichtlinie: alle mit Apache-2.0 kompatiblen Lizenzen erlaubt (ASF-Kategorie A), MPL-2.0 mit Auflage.
- Mobile: Android und iOS getrennt geführt, ohne gemeinsame Codebasis; gemeinsam sind nur API-, Sync- und Signaturverträge mit Testvektoren.
- Konfiguration TOML wie SeDat/Seda vorgeschlagen (ADR-0003), SQLite über `rusqlite` (ADR-0002).

## [0.0.1] - 2026-12-19

### Added

- Projektplan mit Phasen 0–6 und Clockify-Vergleich (`docs/PLAN.md`, `docs/REQUIREMENTS.md`).
- Systemdokumentation: Architektur, Datenmodell, API-Entwurf inkl. MCP, Mobile/Kiosk, Betrieb.
- Sicherheitskonzept, Bedrohungsmodell (STRIDE), Recht und Datenschutz (AZG, DSGVO).
- Schnittstellenbeschreibung zu SeDat 0.3.1, Seda 0.2.11, M-Con 0.2.8, tannbru 0.1.0.7, secure-acme-dns 0.0.10.
- Abhängigkeitsrichtlinie mit Lizenz-Allowlist und Register.
- Versionierung: `VERSION`, `scripts/bump-version.sh`, CI-Prüfung der Versions-Konsistenz.
- Architekturentscheidungen ADR-0001 bis ADR-0005.
