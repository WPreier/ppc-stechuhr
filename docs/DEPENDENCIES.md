<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Abhängigkeitsrichtlinie und Register

**Deutsch** · [English](en/DEPENDENCIES.md)

## 1. Grundsatz

> So wenig Crates wie möglich, jede begründet, geprüft und mit Ausstiegsplan.
> Was mit wenigen Zeilen sicher selbst geht, wird selbst gemacht.

Eine externe Bibliothek oder Software wird nur aufgenommen, wenn **alle** Kriterien erfüllt sind
und die Prüfung in diesem Register dokumentiert ist. Wo SeDat oder Seda eine Crate bereits
geprüft einsetzen, wird dieselbe Crate in derselben Major-Version bevorzugt.

## 2. Prüfkriterien

| # | Kriterium | Mindestanforderung |
|---|-----------|--------------------|
| K1 | **Lizenz** | mit Apache-2.0 kompatibel (Abschnitt 3), auch für alle transitiven Abhängigkeiten |
| K2 | **Notwendigkeit** | Eigenimplementierung wäre unsicherer oder > 500 Zeilen sicherheitskritischer Code |
| K3 | **Wartung** | Release oder Sicherheitsfix in den letzten 12 Monaten, ≥ 2 aktive Maintainer oder Organisation dahinter |
| K4 | **Sicherheit** | keine offenen RustSec-Advisories, `cargo deny`/`cargo audit` sauber, Sicherheitsrichtlinie vorhanden, `unsafe` begründet und begrenzt |
| K5 | **Stabilität** | Version ≥ 1.0 oder nachweislich stabile API; SemVer |
| K6 | **Umfang** | `default-features = false`, nur benötigte Features; geringe transitive Abhängigkeiten |
| K7 | **Herkunft** | nur crates.io (keine Git-Quellen), `Cargo.lock` eingecheckt, Prüfsummen |
| K8 | **Ausstiegsplan** | dokumentiert, wie die Abhängigkeit ersetzt werden kann |

Updates werden nicht automatisch übernommen: Dependabot öffnet PRs, ein Mensch
prüft Changelog und Diff (`cargo vet`-artige Notiz im PR), CI muss grün sein.

## 3. Lizenzen

**Entscheidung Wolfgang Preier (2026-12-19): Alle mit Apache-2.0 kompatiblen Lizenzen sind erlaubt.**

Maßstab für „kompatibel“ ist die Einordnung der Apache Software Foundation
(Kategorie A: darf in Apache-2.0-Produkte eingebunden werden).

**Erlaubt** (Allowlist für `cargo deny`):
`Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `MIT`, `MIT-0`, `BSD-2-Clause`, `BSD-3-Clause`,
`ISC`, `0BSD`, `Zlib`, `Unicode-3.0`, `Unicode-DFS-2016`, `Unlicense`, `CC0-1.0`, `BSL-1.0`.

**Einzelfallprüfung:** `OpenSSL`/`SSLeay` (Altlizenz mit Werbeklausel, Einordnung als
Apache-2.0-kompatibel nicht eindeutig) — betrifft nur `aws-lc-sys`, siehe Register.

**Erlaubt mit Auflage** (ASF Kategorie B, nur unverändert eingebunden, im Register vermerkt):
`MPL-2.0`.

**Nicht erlaubt** (nicht kompatibel): `GPL-*`, `AGPL-*`, `LGPL-*`, `SSPL`, `BUSL`,
`Commons Clause`, „Elastic License“, `CC-BY-NC-*`, proprietär, ohne Lizenzangabe.

## 4. Register Server (geplant)

Status: **geplant** = noch nicht im Code; die Prüfung K1–K8 wird beim Einbau im PR vervollständigt.
✔ = in SeDat/Seda bereits eingesetzt und dort geprüft.

| Crate | Lizenz | Zweck | SeDat/Seda | Ausstieg |
|-------|--------|-------|------------|----------|
| `tokio` (rt-multi-thread, net, time, sync, signal) | MIT | Async-Laufzeit | ✔ SeDat | – (Plattform-Standard) |
| `hyper` + `hyper-util` + `http` + `http-body-util` + `bytes` | MIT | HTTP/1.1-Server hinter SeDat | ✔ SeDat | Seda-Muster (synchroner Server) |
| `rustls` + `tokio-rustls` | Apache-2.0/MIT/ISC | nur interne mTLS-Endpunkte (Kiosk, Admin) | ✔ SeDat | – |
| Krypto-Provider: **`ring`** (entschieden) | Apache-2.0 + ISC | SHA-256, HMAC, ECDSA-P256-Verify, Ed25519, AES-256-GCM, Zufall; auch als `rustls`-Provider (Feature `ring`) | – (SeDat nutzt aws-lc-rs) | `aws-lc-rs`, falls dessen Lizenzprüfung positiv ausfällt |
| `argon2` 0.6 (RustCrypto) — **im Einsatz seit 0.2.0** | MIT/Apache-2.0 | Passwort-Hashing Argon2id; ohne Default-Features (kein `password-hash`, kein `rand`), nur `alloc` + `zeroize`. Transitiv: `blake2`, `digest`, `base64ct`, `cpufeatures`, `zeroize` (alle RustCrypto, MIT/Apache-2.0). PHC-String-Format selbst implementiert | – | `scrypt` (RustCrypto) |
| `tokio-postgres` + `postgres-types` | MIT/Apache-2.0 | PostgreSQL-Client (Unix-Socket, ohne TLS-Feature) | – | `sqlx` (MIT/Apache-2.0) |
| `deadpool-postgres` | MIT/Apache-2.0 | Verbindungspool | – | eigener kleiner Pool |
| `serde` + `serde_json` | MIT/Apache-2.0 | (De-)Serialisierung | ✔ beide | – |
| `toml` | MIT/Apache-2.0 | Konfiguration | ✔ beide | – |
| `tracing` + `tracing-subscriber` | MIT | strukturiertes Logging | ✔ beide | eigener JSON-Logger |
| `jiff` | MIT/Unlicense | Zeitzonen (IANA, System-tzdb), Kalenderarithmetik, Sommerzeit | ✔ SeDat | eigene tzdb-Auswertung |
| `clap` (derive) | MIT/Apache-2.0 | CLI-Argumente | ✔ beide | `std::env::args` |
| `thiserror` | MIT/Apache-2.0 | Fehlertypen | ✔ beide | manuell |
| `base64`, `hex` | MIT/Apache-2.0 | Kodierung | ✔ SeDat | eigen |
| `arc-swap` | MIT/Apache-2.0 | atomarer Konfigurations-Reload | ✔ SeDat | `RwLock` |
| `nix`, `libc` (unix) | MIT | Privilege-Drop, Sockets | ✔ beide | `libc` direkt |
| `seccompiler` (Linux) | Apache-2.0/BSD-3 | Seccomp-BPF | ✔ SeDat | – (optional) |
| `landlock` (Linux) | MIT/Apache-2.0 | Dateisystem-Sandbox | – | – (optional) |
| WebAuthn-Verifikation | – | Passkeys | – | **Prüfung ausstehend**: `webauthn-rs` (MPL-2.0, Auflage) vs. schlanke Eigenimplementierung nur für ES256/EdDSA mit „none“-Attestierung über den Krypto-Provider |

**Entschieden (Wolfgang Preier, 2026-12-19): Krypto-Provider ist `ring`**, weil die Lizenzlage
eindeutig Apache-2.0-kompatibel ist und der Build kleiner ist. `stechuhrd` terminiert keine
öffentliche TLS-Verbindung und braucht den PQ-Schlüsselaustausch von SeDat nicht.
`aws-lc-rs` und `aws-lc-sys` werden in `deny.toml` verboten, damit kein zweiter Provider
transitiv hereinkommt (`rustls` mit `default-features = false`, Feature `ring`).
Die Prüfung von SeDat/`aws-lc-rs` läuft getrennt und ändert diese Entscheidung nur, wenn sie
einen Grund für einen einheitlichen Provider liefert.

Bewusst **selbst implementiert** (klein, testbar, gefuzzt): PROXY-v1/v2-Parser, Router,
UUIDv7-Erzeugung, TOTP (RFC 6238, seit 0.2.0), Base32/Base64/Hex, PHC-Format für Argon2id, ALTCHA-Verifikation, HMAC-v2-Signaturen für M-Con, Prometheus-Textformat,
sd_notify/Watchdog, minimaler PDF-Generator für Tabellenberichte, CSV.

Nicht verwendet: ORMs, JWT-Bibliotheken, OpenSSL-Bindings (`openssl`, `openssl-sys` in `deny.toml` verboten), `chrono`, MD5/SHA-1/RC4/DES-Crates (Verbotsliste wie Seda).

### Systemsoftware auf dem Host

| Software | Lizenz | Quelle | Wartung |
|----------|--------|--------|---------|
| PostgreSQL (Debian 13: Version 17) | PostgreSQL License (permissiv, Apache-2.0-kompatibel) | Debian-Sicherheitsupdates | Major-Upgrade geplant mit `pg_upgradecluster` |
| systemd, OpenSSH | Debian-Pakete | Debian-Sicherheitsupdates | `unattended-upgrades` für Sicherheitsupdates |

## 5. Register Web-Oberfläche

Keine Laufzeit-Abhängigkeiten: HTML, CSS, JavaScript-Module (ES2022), Web Components.
Kein npm-Abhängigkeitsbaum im Build. Einzige Fremddatei: ALTCHA-Widget
(MIT, aus tannbru `examples/static-form/assets/js/altcha.min.js`, Version gepinnt, SHA-256 im Register).

## 6. Register Mobile

Android und iOS werden getrennt geführt (siehe [MOBILE.md](MOBILE.md)); jede App führt ihr eigenes Register nach denselben Kriterien.

| Plattform | Abhängigkeit | Lizenz |
|-----------|--------------|--------|
| Android | Android SDK, AndroidX (Compose, Room, WorkManager, Biometric) | Apache-2.0 |
| Android | Kotlin-Standardbibliothek, kotlinx.serialization | Apache-2.0 |
| iOS | Apple-SDKs (SwiftUI, CryptoKit, Security, SwiftData/SQLite) | Plattform |

## 7. Werkzeuge (nur Build/CI, nicht im Produkt)

`cargo-deny` (MIT/Apache-2.0), `cargo-audit` (MIT/Apache-2.0), `cargo-fuzz` (MIT/Apache-2.0),
`cargo-cyclonedx` (Apache-2.0) für die SBOM, `clippy`/`rustfmt` (Toolchain).
Werkzeuge werden mit fester Version installiert.

## 8. Prüfprozess

1. Antrag als Pull Request mit ausgefülltem Registereintrag (K1–K8).
2. `scripts/security-report.sh` (ab Phase 1, Muster Seda) erzeugt Abhängigkeits- und Lizenzbericht.
3. Zweitprüfung, dann Merge.
4. Wöchentlicher CI-Lauf: `cargo deny check`, `cargo audit`, Prüfung auf „unmaintained“ (letzte Aktivität > 12 Monate → Warnung).
