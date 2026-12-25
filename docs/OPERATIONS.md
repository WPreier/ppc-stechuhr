<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# Operations concept

Goal: **maximum operational reliability with minimal operating effort** on one
Linux server. Patterns: M-Con (`mcon.service`, sysusers, tmpfiles), Seda
(fail-closed reload), SeDat (watchdog, cgroup limits).

## 1. Installation (target picture)

```sh
# System user and directories
sudo install -m 0644 deploy/ppc-time.sysusers  /usr/lib/sysusers.d/ppc-time.conf
sudo install -m 0644 deploy/ppc-time.tmpfiles  /usr/lib/tmpfiles.d/ppc-time.conf
sudo systemd-sysusers && sudo systemd-tmpfiles --create

# Binary (check signature and SHA-256 first)
sudo install -m 0755 ppc-timed ppc-time-ctl /usr/local/bin/

# Configuration
sudo install -m 0640 -o root -g ppc-time configs/ppc-time.toml.example /etc/ppc-time/ppc-time.toml
sudo install -m 0640 -o root -g ppc-time configs/secrets.toml.example  /etc/ppc-time/secrets.toml
sudo -u ppc-time ppc-timed --config /etc/ppc-time/ppc-time.toml --secrets /etc/ppc-time/secrets.toml --validate

# Service
sudo install -m 0644 deploy/ppc-time.service /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable --now ppc-time
```

Directories:

| Path | Content | Rights |
|------|---------|--------|
| `/etc/ppc-time/` | configuration, secrets | `root:ppc-time 0750` |
| `/var/lib/ppc-time/` | keys, TLS material, state | `ppc-time:ppc-time 0700` |
| `/var/lib/postgresql/` | PostgreSQL data (Debian default) | `postgres:postgres 0700` |
| `/var/backups/ppc-time/` | local backups (encrypted) | `ppc-time:ppc-time 0700` |
| `/run/ppc-time/` | admin socket | `ppc-time:ppc-time 0700` |

## 2. systemd unit (draft)

```ini
[Unit]
Description=PPC-Time
After=network-online.target postgresql.service
Wants=network-online.target
Requires=postgresql.service

[Service]
Type=notify
User=ppc-time
Group=ppc-time
ExecStart=/usr/local/bin/ppc-timed --config /etc/ppc-time/ppc-time.toml --secrets /etc/ppc-time/secrets.toml
ExecReload=/bin/kill -HUP $MAINPID
WatchdogSec=30
Restart=on-failure
RestartSec=2
StateDirectory=ppc-time
RuntimeDirectory=ppc-time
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
ReadWritePaths=/var/lib/ppc-time /var/backups/ppc-time
UMask=0077
MemoryHigh=384M
MemoryMax=512M
TasksMax=512
LimitNOFILE=8192

[Install]
WantedBy=multi-user.target
```

Check: `systemd-analyze security ppc-time`, target score ≤ 2.0 ("OK").

## 3. Configuration and reload

- The active configuration is validated at start; errors with file and line number.
- `SIGHUP` / `ppc-time-ctl reload`: the new configuration is checked completely; on error the old one stays active (fail-closed, like Seda).
- Listen addresses only change after a restart.
- `--validate` checks and exits; `--resetconfig` writes the embedded default configuration.

**Language:** console and log are in German or English (`--lang en` or `PPC_TIME_LANG=en`).
For the service, use a drop-in: `systemctl edit ppc-time`, then `[Service]` and `Environment=PPC_TIME_LANG=en`.
`ppc-time-ctl` also follows the system language. Details: [I18N.md](I18N.md).
Log evaluations should rely on fields, not on message texts.

## 4. Backup and restore

| What | How | When | Retention |
|------|-----|------|-----------|
| PostgreSQL | `pg_dump -Fc` of the DB `ppc_time` (consistent, without stopping) → AES-256-GCM | hourly | 48 h locally |
| PostgreSQL WAL | continuous WAL archiving for point-in-time recovery (`archive_command`, later pgBackRest, MIT) | continuous | 7 days |
| Daily backup | as above, off-site (rsync/S3-compatible, key offline) | daily | 30 days, 12 monthly, 7 yearly copies |
| Configuration | Git (without secrets) + encrypted copy of the secrets | on change | permanent |
| Audit anchor | signed by email (M-Con) to the archive mailbox | daily | statutory period |

- `ppc-time-ctl backup create|list|verify|restore` — `verify` restores the backup into a temporary database and checks schema version and audit chain.
- **Monthly restore drill** on a test system, result in the operations log.
- Goal: RPO ≤ 1 h, RTO ≤ 1 h.

## 5. Monitoring

- `/healthz`, `/readyz`, `/version` without a token (loopback/admin port only), `/metrics` with a bearer token.
- Important metrics: requests by status, latency histogram, open timers, sync backlog, DB connections and latency, DB size, last successful backup, M-Con outbox, time deviation.
- Emails: `ppc_time_mails_total{result="accepted|retry|failed"}`; a growing `retry` means that M-Con is not reachable or refuses the signature. The reason is in the log and in `mail_outbox.last_error`. Test: `ppc-time-ctl mail test --to …`.
- Alerts: backup older than 2 h, `/readyz` red, error rate > 1 %, certificate valid < 14 days, disk > 80 %.
- Logs: journald (JSON), retention according to the data protection concept.

## 6. Updates, migration, rollback

1. Read the release notes and CHANGELOG; check signature/checksum.
2. `ppc-time-ctl backup create --tag pre-<version>`.
3. Install the new binary, `--validate` with the existing configuration.
4. `ppc-time-ctl migrate` as root (DB role `ppc_time_owner`), each migration in one transaction; if one fails, the DB stays unchanged. Then `systemctl restart ppc-time`. The service never starts with pending migrations.
5. Rollback: restore the old binary + backup `pre-<version>` (migrations are forward only).

Patch releases never contain migrations. Minor releases may contain additive migrations.

## 7. High availability (optional, from phase 5)

- Warm standby: PostgreSQL streaming replication to a second server (TLS with certificates via secure-acme-dns), manual switch through the SeDat upstream pool.

## 8. Operations checklists

- **Daily (automatic):** backup status, audit anchor sent, certificate lifetimes.
- **Weekly:** `cargo deny`/`cargo audit` run in CI, check the dependency register.
- **Monthly:** restore drill, `systemd-analyze security`, user/rights review.
- **Yearly:** penetration test, key rotation, deletion run after retention periods.
