<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Sicherheitskonzept

**Deutsch** · [English](en/SECURITY.md)

Maßstab: **OWASP ASVS 4.0 Level 2** (Server/Web), **OWASP MASVS L2** (Mobile),
Grundsätze aus SeDat/Seda/M-Con: *fail-closed*, kleinste Rechte, kein Vertrauen
in weitergereichte Header, kein Fallback auf schwächere Verfahren.
Bedrohungsanalyse: [THREAT_MODEL.md](THREAT_MODEL.md). Meldung von
Schwachstellen: [../SECURITY.md](../SECURITY.md).

## 1. Grundsätze

1. **Fail-closed:** ungültige Konfiguration, fehlende Secrets, unbekannte Felder → Start verweigert, Reload verworfen, alte Konfiguration bleibt aktiv.
2. **Defense in depth:** SeDat (Edge-Limits, Bans) → `stechuhrd` (eigene Limits, Auth, RBAC) → systemd-Sandbox → Dateirechte.
3. **Kleinste Rechte:** eigener Systembenutzer `stechuhr`, keine Shell, keine Capabilities, Schreibzugriff nur auf `/var/lib/stechuhr`.
4. **Keine Eigenbau-Kryptografie:** nur der geprüfte Krypto-Provider `ring` und `argon2` (RustCrypto). Eigener Code nutzt `#![forbid(unsafe_code)]`.
5. **Kein Vertrauen in Client-Header:** Client-IP nur aus PROXY v2 von erlaubten Peers, `X-Forwarded-For` wird ignoriert (wie Seda/tannbru).

## 2. Zugriffssicherheit (Authentifizierung)

| Verfahren | Einsatz | Umsetzung |
|-----------|---------|-----------|
| **Passkeys / WebAuthn** | bevorzugter Login Web + Apps | FIDO2, `userVerification=required`; Bibliothek nach Prüfung (siehe DEPENDENCIES) oder schlanke Eigenimplementierung der Verifikation (ES256/EdDSA über den Krypto-Provider) |
| Passwort + **TOTP** | Fallback (seit 0.2.0 umgesetzt) | Argon2id (`m=64 MiB, t=3, p=1`, 16-Byte-Salt, RFC 9106), höchstens 4 Berechnungen parallel, Mindestlänge 12 Zeichen, kein Teil der E-Mail-Adresse; Abgleich gegen lokale Liste geleakter Passwörter geplant. TOTP nach RFC 6238 (SHA-1, 6 Stellen, 30 s, ±1 Schritt), Replay-Schutz über den zuletzt benutzten Schritt, Secret mit ChaCha20-Poly1305 und `data_key` verschlüsselt |
| Wiederherstellungscodes | MFA-Verlust | 10 Einmalcodes, gehasht gespeichert |
| **Geräte-Schlüssel** | Mobile Apps | ECDSA P-256 im Android Keystore (StrongBox) / iOS Secure Enclave, Registrierung nur nach Login + Bestätigung |
| Kiosk-PIN + NFC/QR | Terminal | PIN nur am registrierten Kiosk-Gerät gültig; Kiosk selbst authentisiert sich per mTLS-Zertifikat |
| **API-Tokens** | Integrationen, MCP | zufällig 256 Bit, nur Hash (SHA-256) gespeichert, Scopes, Ablauf, Präfix `stu_` für Secret-Scanning |
| OIDC (optional) | Firmen-SSO | Authorization Code + PKCE, nur konfigurierte Issuer |

**MFA-Pflicht** für Rollen Inhaber, Admin, Manager, Buchhaltung.

**Brute-Force-Schutz (0.2.0):** Ratenlimit je Client-IP (Standard 10 Versuche/Minute, auch für
Passwort-Bestätigungen), Konto-Sperre ab 5 Fehlversuchen für 15 min, je weiterem Fehlversuch
doppelt so lang, höchstens 24 h (nur temporär, kein dauerhaftes Aussperren). Unbekannte Konten,
falsches Passwort und Sperre ergeben dieselbe Antwort; für unbekannte Konten wird ein Dummy-Hash
geprüft, damit die Antwortzeit nichts verrät. Jeder Versuch steht in der Audit-Kette.
ALTCHA-Challenge (tannbru) nach 3 Fehlversuchen ist geplant.

**Sitzungen (0.2.0):** Browser: Cookie `__Host-stechuhr_session` (`Secure`, `HttpOnly`,
`SameSite=Strict`, `Path=/`), absolut 12 h, Leerlauf 120 min. Mobile Apps: Bearer-Token,
absolut 90 Tage, Leerlauf 30 Tage. Alle Werte in `[auth]` konfigurierbar. Tokens sind 256 Bit
Zufall; gespeichert wird nur SHA-256. Ein Browser-Token wird nicht als Bearer akzeptiert und
umgekehrt. Neues Token bei jedem Login; Passwortwechsel, `set-password` und `reset-mfa`
beenden die anderen bzw. alle Sessions. MFA-Pflicht je Rolle folgt.

**CSRF (0.2.0):** `SameSite=Strict` + Synchronizer-Token (`X-CSRF-Token`, Hash in der Session)
für alle Browser-Anfragen außer `GET`. Zusätzliche `Origin`-Prüfung ist geplant.

## 3. Autorisierung (RBAC)

| Rolle | Rechte (Auszug) |
|-------|-----------------|
| Inhaber | alles, inkl. Organisation löschen, Rollen vergeben |
| Admin | Benutzer, Projekte, Einstellungen, Sperren; keine Inhaber-Rechte |
| Manager | Team-/Projektdaten lesen, Freigaben, Korrekturen mit Begründung |
| Mitarbeiter | eigene Zeiten, eigene Abwesenheitsanträge, öffentliche Projekte |
| Buchhaltung | Berichte und Exporte lesen, keine Änderungen |
| Kiosk | nur Stempel-Ereignisse für Benutzer mit gültiger PIN/Tag |
| API-Token / MCP | Schnittmenge aus Token-Scopes und Rechten des Besitzers |

Umgesetzte Matrix (0.2.3, `crates/server/src/rbac.rs`, durch Tests festgeschrieben):

| Berechtigung | owner | admin | manager | member | accountant | kiosk |
|--------------|:-----:|:-----:|:-------:|:------:|:----------:|:-----:|
| `ClockOwn` eigene Stempel | ✔ | ✔ | ✔ | ✔ | ✔ | – |
| `TrackOwn` eigene Zeiten, Timer, Projekte lesen | ✔ | ✔ | ✔ | ✔ | ✔ | – |
| `ViewTeam` Mitglieder, Zeiten anderer | ✔ | ✔ | ✔ | – | ✔ | – |
| `CorrectTeam` Zeiten anderer mit Begründung ändern oder stornieren | ✔ | ✔ | ✔ | – | – | – |
| `ManageProjects` Kunden, Projekte, Tätigkeiten, Tags | ✔ | ✔ | ✔ | – | – | – |
| `ManageMembers` | ✔ | ✔ | – | – | – | – |
| `ManageOrg` | ✔ | ✔ | – | – | – | – |
| `KioskClock` | ✔ | – | – | – | – | ✔ |

Rollen vergeben: `owner` alle, `admin` alle außer `owner`, sonst niemand. Die eigene Mitgliedschaft
kann niemand ändern, dadurch bleibt je Mandant immer ein Inhaber.

**Einladungen (0.2.3):** 256-Bit-Token, gespeichert nur als SHA-256, 7 Tage und einmal gültig.
Verliert die einladende Person ihre Rechte, verfällt die Einladung. Ein bestehendes Konto tritt nur
angemeldet und mit derselben E-Mail-Adresse bei; ein Passwort wird dabei nie überschrieben.
**Restrisiko bis zum Versand über M-Con:** Das Token steht in der Antwort an die einladende Person.
Die E-Mail-Adresse gilt daher als nicht bestätigt, und wer einladen darf, kann das Konto zu einer
neuen Adresse selbst anlegen oder erkennen, ob es zu einer Adresse schon ein Konto gibt. Mit M-Con
geht das Token nur noch an die eingeladene Adresse.

- Jede Abfrage ist an `organization_id` gebunden (Mandantentrennung im Store, nicht nur im Handler) und wird zusätzlich durch PostgreSQL Row-Level-Security erzwungen; Tests prüfen jeden Endpunkt auf Fremdzugriff (IDOR).
- Datenbankzugriff nur über Unix-Socket mit Peer-Auth; die Betriebsrolle `stechuhr_app` darf kein DDL, kein `TRUNCATE`, kein `DELETE` auf `audit_log` und umgeht RLS nicht.
- Plattform-Admin (über alle Mandanten) nur über `stechuhr-ctl` auf dem Host, nicht über die Web-API.
- IDs nach außen sind UUIDv7 (zufälliger Anteil 74 Bit), keine fortlaufenden Zahlen.
- Rechteänderungen wirken sofort (Sitzungsrotation).

## 4. Integrität der Zeitdaten

- **Audit-Hash-Kette:** jede Schreiboperation erzeugt `audit(seq, ts, actor, action, entity, before_hash, after_hash, prev_hash, hash)` mit `hash = SHA-256(prev_hash ‖ kanonisches JSON)`.
- Täglicher **Anker**: letzter Hash wird signiert (Ed25519, Schlüssel offline erzeugbar) und per M-Con an eine Archiv-Adresse gesendet → nachträgliche Manipulation ist erkennbar.
- `stechuhr-ctl audit verify` prüft die Kette vollständig.
- Mobile Stempel tragen Geräte-Signatur und Client-Zeit; Server-Zeit ist maßgeblich, Abweichung wird gespeichert.

## 5. Transport und Kryptografie

| Strecke | Schutz |
|---------|--------|
| Client → SeDat | TLS 1.3 (1.2 nur mit AEAD), hybrider PQ-KEX `X25519MLKEM768`, HSTS preload, Zertifikat via ACME DNS-01 |
| SeDat → stechuhrd / Seda | Loopback + PROXY v2, Peer-Allowlist; bei getrennten Hosts: mTLS (Zertifikate über secure-acme-dns / interne CA) |
| stechuhrd → M-Con | HMAC v2 (`mcon-request-v2`), Nonce, Idempotency-Key, HTTPS oder literal Loopback |
| M-Con / secure-acme-dns → stechuhrd (Webhooks) | HMAC-SHA256-Signatur, Zeitfenster, Deduplizierung |
| Apps → Server | TLS, optional Public-Key-Pinning (SPKI, mit Backup-Key), signierte Sync-Ereignisse |
| Daten at rest | Dateisystem-Verschlüsselung (LUKS) empfohlen; Backups mit AES-256-GCM über den Krypto-Provider, Schlüssel offline |

Verbotene Verfahren: MD5, SHA-1 (außer HMAC-SHA1 für TOTP-Kompatibilität, siehe ADR), RC4, DES/3DES, RSA < 3072, eigene Zufallsquellen (nur Betriebssystem-CSPRNG über `getrandom`/Krypto-Provider).

## 6. Web-Sicherheit

- Strikte **Content-Security-Policy** (`default-src 'self'; script-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`), keine Inline-Skripte, keine CDNs.
- `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Permissions-Policy` minimal (`geolocation=(self)` für den Ortsstempel, sonst nichts), `Cross-Origin-Opener-Policy: same-origin`.
- Ausgaben werden kontextbezogen escaped (serverseitig nur JSON-API ohne HTML-Erzeugung, clientseitig `textContent`).
- Uploads (Import) nur CSV/JSON, Größenlimit, eigener Parser, kein Formel-Export (CSV-Injection-Schutz: führende `= + - @` werden entschärft).

## 7. Betriebssicherheit des Prozesses

- systemd-Sandbox: `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp`, `PrivateDevices`, `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6`, `SystemCallFilter=@system-service`, `MemoryDenyWriteExecute`, `CapabilityBoundingSet=` (leer), `ReadWritePaths=/var/lib/stechuhr`.
- Optional Landlock-Selbstbeschränkung (wie SeDat).
- Limits: Header 16 KiB, Body 1 MiB (Import 20 MiB, eigener Endpunkt), Timeouts je Phase, max. Verbindungen.
- Panics werden je Request abgefangen, geloggt (ohne Daten) und als 500 beantwortet.

## 8. Secrets

- Getrennte Datei `/etc/stechuhr/secrets.toml` (`root:stechuhr`, `0640`), alternativ systemd `LoadCredential=`.
- Mindestlänge 32 Byte, verschiedene Secrets je Zweck (Start schlägt sonst fehl, Muster tannbru).
- Keine Secrets in Logs, Fehlermeldungen, Metriken, Crash-Dumps.
- Rotation ohne Downtime: zwei gültige Schlüssel-IDs während der Übergangszeit.

## 9. Sicherheitsprozess

- CI: `cargo clippy -D warnings`, `cargo deny` (Lizenzen, Advisories, Quellen, Verbote), `cargo audit`, `cargo fuzz` der Parser, Secret-Scan, Miri für den `hardening`-Crate.
- Pro Release ein Security-Report (`scripts/security-report.sh`, Muster M-Con) im Ordner `reports/`.
- Befunde werden in `docs/SECURITY_REMEDIATION_<version>.md` dokumentiert (Muster SeDat/Seda/M-Con).
- Externer Penetrationstest vor 1.0.0.
