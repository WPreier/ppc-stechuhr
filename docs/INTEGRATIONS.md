<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Schnittstellen zu den PPC-Repositories

**Deutsch** · [English](en/INTEGRATIONS.md)

Stand der Gegenstücke bei Erstellung dieses Dokuments:

| Repository | Version | Rolle für die Stechuhr |
|------------|---------|------------------------|
| [sedat](https://github.com/WPreier/sedat) | 0.3.1 | Edge: TLS, ACME, Rate-Limits, IP-Bans, Routing, PROXY v2 |
| [seda](https://github.com/WPreier/seda) | 0.2.11 | Auslieferung der Web-Oberfläche (PWA) und Doku aus dem RAM |
| [M-Con](https://github.com/WPreier/M-Con) | 0.2.8 | E-Mail-Versand (HMAC v2), Zustellstatus per Webhook v2 |
| [tannbru](https://github.com/WPreier/tannbru) | 0.1.0.7 | ALTCHA-Bot-Schutz, Kontakt-/Demo-Anfrageformular |
| [secure-acme-dns](https://github.com/WPreier/secure-acme-dns) | 0.0.10 | Zertifikate für interne Endpunkte (Kiosk-mTLS, Admin, Replikation) |

Jede Schnittstelle bekommt **Contract-Tests** in der Stechuhr-CI, die die
Signatur-/Protokollbeispiele der Gegenstücke als Testvektoren verwenden. Ändert
sich ein Gegenstück inkompatibel, schlägt die CI fehl.

## 1. SeDat (Edge)

```toml
[proxy_protocol]
outbound = "v2"

[[routes.hosts]]
host = "zeit.example.at"

[[routes.hosts.paths]]
prefix = "/api/"
upstream = "http://127.0.0.1:8720"

[[routes.hosts.paths]]
prefix = "/mcp"
upstream = "http://127.0.0.1:8720"

[[routes.hosts.paths]]
prefix = "/"
upstream = "http://127.0.0.1:8004"   # Seda-Site mit PWA (8003 ist auf kmbhelp belegt)
```

- `stechuhrd` akzeptiert Verbindungen nur von `trust.allowed_peers` (Standard `127.0.0.1/32`, `::1/128`) und liest die Client-IP ausschließlich aus PROXY v1/v2 (Parser eigen, gefuzzt; Testvektoren aus `sedat/tests/proxy_protocol.rs`).
- `x-request-id` von SeDat wird übernommen und in Logs/Audit korreliert; ungültige Werte werden ersetzt.
- Body-Limits: `/api/` 1 MiB, `/api/v1/import` 20 MiB (eigene Route).
- Rate-Limits zusätzlich in SeDat für `/api/v1/auth/*`.
- Zertifikate für die öffentliche Domain holt SeDat selbst per ACME DNS-01.

## 2. Seda (Web-Oberfläche)

- PWA-Dateien (HTML, CSS, JS-Module, Icons, `manifest.webmanifest`, Service Worker) werden als eigener `[[sites.site1.roots]]`-Eintrag beim Start/Reload in den RAM geladen.
- Keine Symlinks im Root (Seda-Vorgabe); Deploy per atomarem Verzeichniswechsel + `seda reload`.
- Die Stechuhr-Dokumentation wird nach HTML gebaut und unter `/stechuhr-doku` ausgeliefert (analog `/sedat`, `/seda`).
- Sicherheits-Header (CSP etc.) setzt SeDat bzw. Seda-Konfiguration; die PWA kommt ohne Inline-Skripte aus. Was auszuliefern ist: [WEB.md](WEB.md#6-ausliefern).

## 3. M-Con (E-Mail)

**Ausgehend** `stechuhrd → M-Con POST /v1/messages`:

- Header `X-MCon-Key`, `X-MCon-Timestamp`, `X-MCon-Nonce`, `X-MCon-Signature`, `Idempotency-Key`.
- Kanonische Zeichenkette (ohne abschließendes LF):

  ```text
  mcon-request-v2
  KEY_ID
  POST
  /v1/messages
  TIMESTAMP
  NONCE
  IDEMPOTENCY_KEY
  hex(sha256(body))
  ```

- HMAC-SHA256, Secret ≥ 32 Byte, eigener Client-Key `stechuhr` in M-Con, `from` aus `allowed_from`.
- Idempotency-Key = `stechuhr:<event-type>:<uuid>` → Wiederholungen nach Netzfehlern erzeugen keine Doppel-Mails.
- `mcon.base_url` nur `https://` oder literal Loopback-`http://`, keine Weiterleitungen (wie tannbru).
- Lokale Outbox in PostgreSQL mit Wiederholung (exponentielles Backoff), Status sichtbar im Admin-Bereich.

Verwendung: Einladungen, Passwort-/Passkey-Wiederherstellung, Erinnerungen
(Timer läuft, Stunden fehlen, Freigabe ausständig), Wochen-/Monatsberichte,
Abwesenheitsanträge, täglicher Audit-Anker.

**Eingehend** `M-Con → stechuhrd POST /api/v1/hooks/mcon` (webhook v2):

```text
mcon-webhook-v2
CLIENT
EVENT
EVENT_ID
TIMESTAMP
ENDPOINT
hex(sha256(body))
```

Prüfung: `X-MCon-Signature: sha256=<hex>`, Zeitfenster ± 300 s, `EVENT_ID` dedupliziert.
Events `sent`, `blocked`, `dead` aktualisieren den Zustellstatus (z. B. Einladung nicht zustellbar).

## 4. tannbru / ALTCHA (Bot-Schutz)

- Öffentliche Formulare (Demo-/Kontaktanfrage auf der Produktseite) laufen direkt über **tannbru-contact** (`/api/contact`), keine Eigenentwicklung.
- Für Login nach Fehlversuchen, Selbstregistrierung und Passwort-Reset implementiert `stechuhrd` die **ALTCHA-Challenge/Verifikation** selbst mit dem geprüften Krypto-Provider (SHA-256-Proof-of-Work + HMAC-Signatur, keine zusätzliche Crate), kompatibel zum ALTCHA-Widget, das tannbru mitliefert. Grund: keine zusätzliche Laufzeitabhängigkeit im Login-Pfad. Testvektoren aus `tannbru/contact/main_test.go`.
- Wie tannbru: Lösung nur einmal gültig, Ablauf (`expires`), getrenntes Secret ≥ 32 Zeichen.
- Alternative (Entscheidung offen): ALTCHA-Verifikation per internem Aufruf an tannbru auslagern.

## 5. secure-acme-dns (interne Zertifikate)

Einsatz dort, wo **nicht** SeDat die TLS-Terminierung übernimmt:

- Kiosk-Terminals und Admin-Zugang über internes Netz/WireGuard mit **mTLS** (`admin.zeit.intern`).
- Replikation zum Standby-Server.

Ablauf:

1. Domain in secure-acme-dns anlegen: `POST /api/v1/certs` mit `webhook_url=https://admin.zeit.intern/api/v1/hooks/acme` und eigenem `webhook_secret`.
2. secure-acme-dns sendet nach Erneuerung `POST` mit `X-Acme-Event: cert.renewed` und `X-Signature-256: sha256=<hex>`.
3. `stechuhrd` prüft Signatur (konstante Zeit) und Zeitstempel (`sent_at` ± 300 s), schreibt Zertifikat/Schlüssel atomar nach `/var/lib/stechuhr/tls/` (0600) und lädt den TLS-Listener ohne Neustart neu.
4. Fallback: periodischer Abruf `GET /api/v1/certs/{id}/fullchain.pem` mit Bearer-Token.

Hinweis an secure-acme-dns: Der Webhook überträgt den privaten Schlüssel; der
Empfänger-Endpunkt darf daher nur intern erreichbar sein (WireGuard/LAN, nie über SeDat öffentlich).

## 6. Eigene Schnittstellen der Stechuhr

- REST-API v1: [API.md](API.md)
- Webhooks (ausgehend), Kanonisierung analog M-Con:

  ```text
  stechuhr-webhook-v1
  ORGANIZATION_ID
  EVENT
  EVENT_ID
  TIMESTAMP
  ENDPOINT
  hex(sha256(body))
  ```

- MCP-Server unter `/mcp`: [API.md#mcp](API.md#mcp)
