<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Architektur

## 1. Komponenten

| Komponente | Art | Aufgabe | Port (Standard) |
|------------|-----|---------|-----------------|
| `stechuhrd` | Go-Daemon | API, MCP, Regeln, Jobs, Persistenz | `127.0.0.1:8720` (öffentliche API hinter SeDat), `127.0.0.1:8721` (Admin) |
| `stechuhr-ctl` | Go-CLI | Admin-Aufgaben: Benutzer, Backup, Restore, Migration, Health | – |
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
│ Linux-Host (Debian 13)                                           │
│                                                                  │
│  SeDat ──PROXY v2──► stechuhrd :8720  ──HMAC v2──► M-Con :8687   │
│    │                    │  └── SQLite /var/lib/stechuhr/db       │
│    └──PROXY v2──► Seda :9080 (PWA + /stechuhr-Doku)              │
│                                                                  │
│  stechuhrd Admin :8721 (nur Loopback / WireGuard)                │
│  Backup-Timer ─► /var/backups/stechuhr ─► verschlüsselt offsite  │
└──────────────────────────────────────────────────────────────────┘
          ▲ DNS-01 / Zertifikate
   secure-acme-dns (separater Host, Port 53 öffentlich, API intern)
```

## 3. Bausteinsicht `stechuhrd`

```text
cmd/stechuhrd          main, Flags, Signale, sd_notify
cmd/stechuhr-ctl       CLI
internal/config        Schema, Validierung (fail-closed, Zeilennummer), Reload
internal/httpapi       Router (net/http ServeMux), Middleware: Request-ID, Limits, Auth, CSRF
internal/proxyproto    PROXY v1/v2-Parser (eigen, gefuzzt) – nur von erlaubten Peers
internal/auth          Passwort (Argon2id), TOTP, WebAuthn/Passkeys, Sitzungen, API-Tokens
internal/rbac          Rollen, Rechte, Mandantengrenzen
internal/domain        Organisation, Benutzer, Projekt, Zeiteintrag, Abwesenheit, Freigabe
internal/rules         AZG/ARG-Prüfungen, Arbeitszeitmodelle, Zeitkonten, Feiertage
internal/store         SQLite-Zugriff, Migrationen, Schreib-Worker, Backup-API
internal/audit         Hash-Kette, Export, Verifikation
internal/report        Aggregation, CSV/JSON/PDF-Erzeugung
internal/mcon          M-Con-Client (HMAC v2) + Webhook-Empfänger (webhook v2)
internal/altcha        ALTCHA-Verifikation (kompatibel zu tannbru)
internal/acmehook      Empfänger für secure-acme-dns-Webhook (X-Signature-256)
internal/mcp           MCP-Server (Streamable HTTP), Werkzeuge mit Benutzerrechten
internal/sync          Offline-Sync-Protokoll für Apps (signierte Ereignisse)
internal/jobs          Zeitgesteuerte Aufgaben (Erinnerungen, Berichte, Backups)
internal/metrics       Prometheus-Textformat ohne Fremdbibliothek
internal/sdnotify      systemd Notify/Watchdog
web/                   PWA (HTML, CSS, JS-Module), eingebettet für Entwicklung
```

## 4. Datenhaltung

- **SQLite** im WAL-Modus, `synchronous=FULL`, `foreign_keys=ON`, ein Schreib-Worker, viele Leser.
- Migrationen nummeriert (`0001_init.sql` …), Tabelle `schema_migrations`, nur vorwärts; vor jeder Migration automatisches Backup.
- Zeitstempel als UTC-Integer (Unix-Millisekunden) plus IANA-Zeitzone des Erfassungsorts.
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

- **Konfiguration:** YAML wie M-Con (Bibliothek `yaml.v3`) oder TOML wie SeDat — Entscheidung in [ADR-0003](adr/0003-konfigurationsformat.md). Secrets getrennt in `secrets.yaml` (Modus 0600).
- **Logging:** strukturiert (`log/slog`, JSON), nie Passwörter/Tokens/Secrets; personenbezogene Daten nur pseudonymisiert.
- **Metriken:** `/metrics` (Admin-Port, Bearer-Token).
- **Health:** `/healthz` (lebt), `/readyz` (DB beschreibbar, Migrationen aktuell), `/version`.
- **Zeit:** Server synchronisiert per `systemd-timesyncd`/chrony; Abweichung > 2 s → Warnung in `/readyz`.
- **Internationalisierung:** Texte in JSON-Katalogen, Server liefert Fehlercodes, keine Fließtexte.
