<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Status

Version siehe [`VERSION`](../VERSION). Phase 1 (Kern-Server) läuft; Plan: [PLAN.md](PLAN.md).

## Umgesetzt (0.1.0)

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

## Offen in Phase 1

- Authentifizierung (Argon2id, TOTP, Sitzungen, CSRF), RBAC
- REST-API für Kunden, Projekte, Tätigkeiten, Tags, Zeiteinträge, Timer, Stempel
- Audit-Hash-Kette im Dienst (Berechnung, `stechuhr-ctl audit verify`)
- `stechuhr-ctl backup`, Mandanten anlegen (`stechuhr-ctl org create`)
- OpenAPI-Datei `api/openapi.yaml`
- cargo-fuzz-Ziele, `hardening`-Crate (Landlock, Seccomp)
- Security-Report-Skript
