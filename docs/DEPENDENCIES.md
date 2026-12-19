<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Abhängigkeitsrichtlinie und Register

## 1. Grundsatz

> Was die Standardbibliothek kann, wird mit der Standardbibliothek gemacht.

Eine externe Bibliothek oder Software wird nur aufgenommen, wenn **alle** Kriterien erfüllt sind
und die Prüfung in diesem Register dokumentiert ist.

## 2. Prüfkriterien

| # | Kriterium | Mindestanforderung |
|---|-----------|--------------------|
| K1 | **Lizenz** | in der Allowlist (Abschnitt 3), auch für alle transitiven Abhängigkeiten |
| K2 | **Notwendigkeit** | Eigenimplementierung wäre unsicherer oder > 500 Zeilen sicherheitskritischer Code |
| K3 | **Wartung** | Release oder Sicherheitsfix in den letzten 12 Monaten, ≥ 2 aktive Maintainer oder Organisation dahinter |
| K4 | **Sicherheit** | keine offenen CVEs/GO-Advisories, `govulncheck`/`cargo deny` sauber, Sicherheitsrichtlinie vorhanden |
| K5 | **Stabilität** | Version ≥ 1.0 oder nachweislich stabile API; SemVer |
| K6 | **Umfang** | geringe transitive Abhängigkeiten; kein cgo (statisches Binary) |
| K7 | **Herkunft** | offizielles Repository, Signaturen/Checksummen (`go.sum`, Sum-DB) |
| K8 | **Ausstiegsplan** | dokumentiert, wie die Abhängigkeit ersetzt werden kann |

Updates werden nicht automatisch übernommen: Dependabot/Renovate öffnen PRs,
ein Mensch prüft Changelog und Diff, CI muss grün sein.

## 3. Lizenzen

**Erlaubt** (kompatibel mit Apache-2.0, permissiv):
`Apache-2.0`, `MIT`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unicode-3.0`, `Unlicense`, `0BSD`, `Zlib`.

> BSD-2/BSD-3/ISC sind gegenüber der Seda-Allowlist (`Apache-2.0`, `MIT`,
> `Unicode-3.0`, `Unlicense`) ergänzt, weil die Go-Toolchain selbst, `golang.org/x/*`
> und `modernc.org/sqlite` BSD-3 sind. **Entscheidung durch Wolfgang Preier offen.**

**Nur nach Einzelfallprüfung:** `MPL-2.0` (dateibasiertes Copyleft), `CC-BY-4.0` (nur Doku/Assets).

**Verboten:** `GPL-*`, `AGPL-*`, `LGPL-*` (statisches Linken), `SSPL`, `BUSL`, `Commons Clause`,
„Elastic License“, proprietär, ohne Lizenz.

## 4. Register Server (geplant)

| Komponente | Version (Ziel) | Lizenz | Zweck | K1–K8 | Ausstieg |
|------------|----------------|--------|-------|-------|----------|
| Go-Toolchain + Standardbibliothek | aktuelle stabile (≥ 1.27) | BSD-3-Clause | Sprache, HTTP, TLS, Krypto, JSON, slog | ✔ | – |
| `golang.org/x/crypto` (argon2) | aktuell | BSD-3-Clause | Argon2id-Passwort-Hashing | ✔ (Go-Team) | `scrypt` aus demselben Modul |
| `modernc.org/sqlite` | ≥ 1.64 | BSD-3-Clause | SQLite ohne cgo (bereits in M-Con im Einsatz) | ✔, wird in M-Con geprüft | `ncruces/go-sqlite3` (MIT, Wasm) oder cgo-SQLite |
| `gopkg.in/yaml.v3` bzw. `go.yaml.in/yaml/v3` | v3 | MIT + Apache-2.0 | Konfiguration (wie M-Con/tannbru) | ✔ | TOML-Parser oder JSON aus Stdlib — siehe ADR-0003 |
| `golang.org/x/sys` | aktuell | BSD-3-Clause | Landlock/Seccomp-Syscalls (optional) | ✔ | `syscall` |
| WebAuthn-Verifikation | – | – | Passkeys | **Prüfung ausstehend**: `go-webauthn/webauthn` (BSD-3) vs. schlanke Eigenimplementierung nur für ES256/EdDSA, „none“-Attestierung | – |

**Ziel:** ≤ 5 direkte Module, keine cgo-Abhängigkeit.

Nicht benötigt (bewusst Stdlib): HTTP-Router (`net/http.ServeMux` mit Methoden/Mustern),
Logging (`log/slog`), Metriken (Prometheus-Textformat selbst), UUID/ULID (eigen, `crypto/rand`),
TOTP (RFC 6238 mit `crypto/hmac`), PROXY-Protokoll (eigener, gefuzzter Parser),
ALTCHA (SHA-256 + HMAC), PDF (minimaler eigener Generator für Tabellenberichte), JWT (nicht verwendet).

## 5. Register Web-Oberfläche

Keine Laufzeit-Abhängigkeiten: HTML, CSS, JavaScript-Module (ES2022), Web Components.
Kein npm-Abhängigkeitsbaum im Build. Einzige Fremddatei: ALTCHA-Widget
(MIT, aus tannbru `examples/static-form/assets/js/altcha.min.js`, Version gepinnt, SHA-256 im Register).

## 6. Register Mobile

| Plattform | Abhängigkeit | Lizenz |
|-----------|--------------|--------|
| Android | Android SDK, AndroidX (Compose, Room, WorkManager, Biometric) | Apache-2.0 |
| Android | Kotlin-Standardbibliothek, kotlinx.serialization | Apache-2.0 |
| iOS | Apple-SDKs (SwiftUI, CryptoKit, Security, SwiftData/SQLite) | Plattform |

## 7. Werkzeuge (nur Build/CI, nicht im Produkt)

`govulncheck` (BSD-3), `staticcheck` (MIT), `go-licenses` oder eigenes Skript für Lizenzprüfung,
`cyclonedx-gomod` (Apache-2.0) für SBOM. Werkzeuge werden mit fester Version installiert.

## 8. Prüfprozess

1. Antrag als Pull Request mit ausgefülltem Registereintrag (K1–K8).
2. `scripts/security-report.sh` (ab Phase 1) erzeugt Abhängigkeits- und Lizenzbericht.
3. Zweitprüfung, dann Merge.
4. Wöchentlicher CI-Lauf: `govulncheck`, Lizenzprüfung, Prüfung auf „unmaintained“ (letzte Aktivität > 12 Monate → Warnung).
