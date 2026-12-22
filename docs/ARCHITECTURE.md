<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Architektur

**Deutsch** · [English](en/ARCHITECTURE.md)

## 1. Komponenten

| Komponente | Art | Aufgabe | Port (Standard) |
|------------|-----|---------|-----------------|
| `stechuhrd` | Rust-Daemon | API, MCP, Regeln, Jobs, Persistenz | `127.0.0.1:8720` (öffentliche API hinter SeDat), `127.0.0.1:8721` (Admin) |
| `stechuhr-ctl` | Rust-CLI | Admin-Aufgaben: Benutzer, Backup, Restore, Migration, Health | – |
| Web-UI | statische PWA | Oberfläche, wird von **Seda** aus dem RAM ausgeliefert | via Seda |
| Android-App | Kotlin | Mobile Erfassung, offline | – |
| iOS-App | Swift | Mobile Erfassung, offline | – |
| Kiosk | Android-App im Kiosk-Modus oder PWA | Stempelterminal | – |

Fremdkomponenten aus dem PPC-Ökosystem: SeDat, Seda, M-Con, tannbru/ALTCHA,
secure-acme-dns. Siehe [INTEGRATIONS.md](INTEGRATIONS.md).

## 2. Verteilungssicht

```text
                    Internet
                        │ 443/tcp, 443/udp (h3)
┌───────────────────────▼──────────────────────────────────────────┐
│ Debian 13 Host kmbhelp                                           │
│                                                                  │
│  SeDat ──PROXY v2──► stechuhrd :8720  ──HMAC v2──► M-Con :8687   │
│    │                    │  └── PostgreSQL (Unix-Socket, lokal)   │
│    └──PROXY v2──► Seda :8004 (PWA + /stechuhr-Doku)              │
│                                                                  │
│  stechuhrd Admin :8721 (nur Loopback / WireGuard)                │
│  Backup-Timer ─► /var/backups/stechuhr ─► verschlüsselt offsite  │
└──────────────────────────────────────────────────────────────────┘
          ▲ DNS-01 / Zertifikate
   secure-acme-dns (separater Host, Port 53 öffentlich, API intern)
```

## 3. Bausteinsicht `stechuhrd`

Umgesetzt ist der Stand aus [STATUS.md](STATUS.md); der Rest ist Zielbild.

```text
Cargo-Workspace, `#![forbid(unsafe_code)]` in allen eigenen Crates außer `hardening`:

crates/stechuhrd/       main, Argumente, Signale, sd_notify, Watchdog
crates/stechuhr-ctl/    CLI (Admin-Socket, Backup, Restore, Audit-Prüfung)
crates/core/            Domäne: Organisation, Benutzer, Projekt, Zeiteintrag,
                        Abwesenheit, Freigabe; keine I/O-Abhängigkeiten
  rules                 AZG/ARG-Prüfungen, Arbeitszeitmodelle, Zeitkonten, Feiertage
crates/server/
  config                TOML-Schema, Validierung (fail-closed, Zeilennummer), Reload
  http                  hyper-Service, Router, Middleware: Request-ID, Limits, Auth, CSRF
  i18n                  Sprachkataloge, Sprachwahl, Texte für Konsole und Protokoll
  proxy_protocol        PROXY v1/v2-Parser (eigen, gefuzzt, Testvektoren aus SeDat)
  auth                  Argon2id, TOTP, WebAuthn/Passkeys, Sitzungen, API-Tokens
  rbac                  Rollen, Rechte, Mandantengrenzen
  store                 PostgreSQL (tokio-postgres), Migrationen, Mandanten-Kontext (RLS)
  audit                 Hash-Kette, Export, Verifikation
  report                Aggregation, CSV/JSON/PDF-Erzeugung
  mcon                  M-Con-Client (HMAC v2) + Webhook-Empfänger (webhook v2)
  altcha                ALTCHA-Verifikation (kompatibel zu tannbru)
  acmehook              Empfänger für secure-acme-dns-Webhook (X-Signature-256)
  mcp                   MCP-Server (Streamable HTTP), Werkzeuge mit Benutzerrechten
  sync                  Offline-Sync-Protokoll für Apps (signierte Ereignisse)
  jobs                  Zeitgesteuerte Aufgaben (Erinnerungen, Berichte, Backups)
  metrics               Prometheus-Textformat ohne Fremdbibliothek
crates/hardening/       Privilege-Drop, Landlock, Seccomp-BPF (Muster SeDat)
fuzz/                   cargo-fuzz-Ziele (PROXY, HTTP-Header, Sync-Ereignisse, CSV-Import)
i18n/                   Sprachregister und Textkataloge für Server, Web und Apps
web/                    PWA (HTML, CSS, JS-Module), Auslieferung durch Seda
```

## 4. Datenhaltung

- **PostgreSQL** lokal (Debian-Paket), Verbindung nur über Unix-Socket mit Peer-Authentifizierung, kein Passwort, kein TCP.
- Zwei Rollen: `stechuhr_owner` (Eigentümer, nur für Migrationen über `stechuhr-ctl migrate` als root) und `stechuhr_app` (Dienst, nur DML, kein `BYPASSRLS`). Der Dienst startet nicht, wenn Migrationen ausstehen (fail-closed).
- **Mandantentrennung doppelt:** jede Abfrage im Code mit `organization_id` und zusätzlich Row-Level-Security; jede Transaktion setzt `SET LOCAL stechuhr.org_id` ([ADR-0006](adr/0006-mandantenfaehigkeit.md)).
- Migrationen nummeriert (`0001_init.sql` …), Tabelle `schema_migrations`, nur vorwärts, jeweils in einer Transaktion; vor jeder Migration automatisches Backup.
- Zeitstempel als `timestamptz` (UTC) plus IANA-Zeitzone des Erfassungsorts.
- Zeiteinträge werden **nie physisch gelöscht**, sondern storniert (`voided_at`, `void_reason`). Physische Löschung nur über das DSGVO-Löschkonzept nach Ablauf der Aufbewahrungsfrist.
- Datenmodell: [DATA_MODEL.md](DATA_MODEL.md).

## 5. Laufzeitverhalten

### 5.1 Stempeln (Web)
1. Browser → SeDat (TLS) → `stechuhrd` mit PROXY-v2-Header (echte Client-IP).
2. Middleware: Peer-Allowlist prüfen, Request-ID, Größenlimit, Sitzung, CSRF-Token, RBAC.
3. Domain-Logik: Überschneidungen, Regeln (Pausen, Ruhezeit), Ergebnis + Warnungen.
4. Schreib-Worker: Transaktion mit Eintrag + Audit-Glied (Hash der vorherigen Zeile).
5. Antwort 201 mit Warnungen; Ereignis in Webhook-Outbox.

### 5.2 Stempeln (Mobile offline)
1. App erzeugt Ereignis `{device_id, seq, type, client_time, monotonic, payload}` und signiert es mit dem Geräte-Schlüssel (Android Keystore / Secure Enclave, ECDSA P-256).
2. Ereignis landet in lokaler Warteschlange.
3. Bei Netz: `POST /api/v1/sync/events` (Batch, idempotent über `device_id+seq`).
4. Server prüft Signatur, Sequenz, Zeitplausibilität (Abweichung Client-/Serverzeit wird gespeichert und markiert).
5. Konflikte (z. B. bereits manuell erfasster Zeitraum) → Eintrag „zur Klärung“, nie stilles Überschreiben.

## 6. Querschnittsthemen

- **Konfiguration:** TOML wie SeDat/Seda ([ADR-0003](adr/0003-konfigurationsformat.md)), versteckte aktive Kopie, `--validate`, `--resetconfig`. Secrets getrennt in `secrets.toml` (Modus 0640, `root:stechuhr`).
- **Logging:** strukturiert (`tracing`, JSON, nicht-blockierend wie SeDat), nie Passwörter/Tokens/Secrets; personenbezogene Daten nur pseudonymisiert.
- **Metriken:** `/metrics` (Admin-Port, Bearer-Token).
- **Health:** `/healthz` (lebt), `/readyz` (DB beschreibbar, Migrationen aktuell), `/version`.
- **Zeit:** Server synchronisiert per `systemd-timesyncd`/chrony; Abweichung > 2 s → Warnung in `/readyz`.
- **Internationalisierung:** Texte in eingebetteten JSON-Katalogen (`i18n/`), 22 Sprachen; der Server liefert stabile Fehlercodes und dazu den Text nach `Accept-Language` ([I18N.md](I18N.md)).
