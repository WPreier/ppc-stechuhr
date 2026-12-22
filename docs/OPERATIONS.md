<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Betriebskonzept

**Deutsch** · [English](en/OPERATIONS.md)

Ziel: **maximale Betriebssicherheit mit minimalem Betriebsaufwand** auf einem
Linux-Server. Muster: M-Con (`mcon.service`, sysusers, tmpfiles), Seda
(fail-closed Reload), SeDat (Watchdog, cgroup-Limits).

## 1. Installation (Zielbild)

```sh
# Systembenutzer und Verzeichnisse
sudo install -m 0644 deploy/stechuhr.sysusers  /usr/lib/sysusers.d/stechuhr.conf
sudo install -m 0644 deploy/stechuhr.tmpfiles  /usr/lib/tmpfiles.d/stechuhr.conf
sudo systemd-sysusers && sudo systemd-tmpfiles --create

# Binary (Signatur und SHA-256 vorher prüfen)
sudo install -m 0755 stechuhrd stechuhr-ctl /usr/local/bin/

# Konfiguration
sudo install -m 0640 -o root -g stechuhr configs/stechuhr.toml.example /etc/stechuhr/stechuhr.toml
sudo install -m 0640 -o root -g stechuhr configs/secrets.toml.example  /etc/stechuhr/secrets.toml
sudo -u stechuhr stechuhrd --config /etc/stechuhr/stechuhr.toml --secrets /etc/stechuhr/secrets.toml --validate

# Dienst
sudo install -m 0644 deploy/stechuhr.service /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable --now stechuhr
```

Verzeichnisse:

| Pfad | Inhalt | Rechte |
|------|--------|--------|
| `/etc/stechuhr/` | Konfiguration, Secrets | `root:stechuhr 0750` |
| `/var/lib/stechuhr/` | Schlüssel, TLS-Material, Zustand | `stechuhr:stechuhr 0700` |
| `/var/lib/postgresql/` | PostgreSQL-Daten (Debian-Standard) | `postgres:postgres 0700` |
| `/var/backups/stechuhr/` | lokale Backups (verschlüsselt) | `stechuhr:stechuhr 0700` |
| `/run/stechuhr/` | Admin-Socket | `stechuhr:stechuhr 0700` |

## 2. systemd-Unit (Entwurf)

```ini
[Unit]
Description=PPC-Stechuhr
After=network-online.target postgresql.service
Wants=network-online.target
Requires=postgresql.service

[Service]
Type=notify
User=stechuhr
Group=stechuhr
ExecStart=/usr/local/bin/stechuhrd --config /etc/stechuhr/stechuhr.toml --secrets /etc/stechuhr/secrets.toml
ExecReload=/bin/kill -HUP $MAINPID
WatchdogSec=30
Restart=on-failure
RestartSec=2
StateDirectory=stechuhr
RuntimeDirectory=stechuhr
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
PrivateDevices=true
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectControlGroups=true
ProtectClock=true
ProtectHostname=true
RestrictNamespaces=true
RestrictRealtime=true
RestrictSUIDSGID=true
LockPersonality=true
MemoryDenyWriteExecute=true
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6
ReadOnlyPaths=/run/postgresql
SystemCallArchitectures=native
SystemCallFilter=@system-service
SystemCallFilter=~@privileged @resources
CapabilityBoundingSet=
ReadWritePaths=/var/lib/stechuhr /var/backups/stechuhr
UMask=0077
MemoryHigh=384M
MemoryMax=512M
TasksMax=512
LimitNOFILE=8192

[Install]
WantedBy=multi-user.target
```

Prüfung: `systemd-analyze security stechuhr` Ziel-Score ≤ 2,0 („OK“).

## 3. Konfiguration und Reload

- Aktive Konfiguration wird beim Start validiert; Fehler mit Datei und Zeilennummer.
- `SIGHUP` / `stechuhr-ctl reload`: neue Konfiguration wird vollständig geprüft; bei Fehler bleibt die alte aktiv (fail-closed, wie Seda).
- Listen-Adressen ändern sich erst nach Neustart.
- `--validate` prüft und beendet; `--resetconfig` schreibt die eingebettete Standardkonfiguration.

**Sprache:** Konsole und Protokoll sind Deutsch oder Englisch (`--lang en` oder `STECHUHR_LANG=en`).
Für den Dienst per Drop-in: `systemctl edit stechuhr`, dann `[Service]` und `Environment=STECHUHR_LANG=en`.
`stechuhr-ctl` folgt zusätzlich der Systemsprache. Details: [I18N.md](I18N.md).
Auswertungen des Protokolls sollten sich auf Felder stützen, nicht auf Meldungstexte.

## 4. Backup und Wiederherstellung

| Was | Wie | Wann | Aufbewahrung |
|-----|-----|------|--------------|
| PostgreSQL | `pg_dump -Fc` der DB `stechuhr` (konsistent, ohne Stopp) → AES-256-GCM | stündlich | 48 h lokal |
| PostgreSQL WAL | kontinuierliche WAL-Archivierung für Point-in-Time-Recovery (`archive_command`, später pgBackRest, MIT) | laufend | 7 Tage |
| Tagessicherung | wie oben, offsite (rsync/S3-kompatibel, Schlüssel offline) | täglich | 30 Tage, 12 Monatsstände, 7 Jahresstände |
| Konfiguration | Git (ohne Secrets) + verschlüsselte Secrets-Kopie | bei Änderung | dauerhaft |
| Audit-Anker | signiert per E-Mail (M-Con) an Archivpostfach | täglich | gesetzliche Frist |

- `stechuhr-ctl backup create|list|verify|restore` — `verify` spielt die Sicherung in eine temporäre Datenbank ein und prüft Schema-Version und Audit-Kette.
- **Restore-Drill monatlich** auf Testsystem, Ergebnis im Betriebsprotokoll.
- Ziel: RPO ≤ 1 h, RTO ≤ 1 h.

## 5. Überwachung

- `/healthz`, `/readyz`, `/version` ohne Token (nur Loopback/Admin-Port), `/metrics` mit Bearer-Token.
- Wichtige Metriken: Requests nach Status, Latenz-Histogramm, offene Timer, Sync-Rückstau, DB-Verbindungen und -Latenz, DB-Größe, letzte erfolgreiche Sicherung, M-Con-Outbox, Zeitabweichung.
- Alarme: Backup älter als 2 h, `/readyz` rot, Fehlerrate > 1 %, Zertifikat < 14 Tage gültig, Festplatte > 80 %.
- Logs: journald (JSON), Aufbewahrung nach Datenschutzkonzept.

## 6. Updates, Migration, Rollback

1. Release-Notes und CHANGELOG lesen; Signatur/Checksumme prüfen.
2. `stechuhr-ctl backup create --tag pre-<version>`.
3. Neues Binary installieren, `--validate` mit bestehender Konfiguration.
4. `stechuhr-ctl migrate` als root (DB-Rolle `stechuhr_owner`), jede Migration in einer Transaktion; schlägt eine fehl, bleibt die DB unverändert. Danach `systemctl restart stechuhr`. Der Dienst startet nie mit ausstehenden Migrationen.
5. Rollback: altes Binary + Backup `pre-<version>` zurückspielen (Migrationen sind nur vorwärts).

Patch-Releases sind immer migrationsfrei. Minor-Releases dürfen additive Migrationen enthalten.

## 7. Hochverfügbarkeit (optional, ab Phase 5)

- Warm-Standby: PostgreSQL-Streaming-Replikation auf einen Zweitserver (TLS mit Zertifikaten über secure-acme-dns), manuelles Umschalten über den SeDat-Upstream-Pool.

## 8. Betriebshandbuch-Checklisten

- **Täglich (automatisch):** Backup-Status, Audit-Anker versendet, Zertifikatslaufzeiten.
- **Wöchentlich:** `cargo deny`/`cargo audit`-Lauf in CI, Abhängigkeitsregister prüfen.
- **Monatlich:** Restore-Drill, `systemd-analyze security`, Benutzer-/Rechte-Review.
- **Jährlich:** Penetrationstest, Schlüsselrotation, Löschlauf nach Aufbewahrungsfristen.
