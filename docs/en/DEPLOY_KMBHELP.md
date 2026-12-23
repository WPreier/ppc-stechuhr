<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# PPC-Stechuhr — preparing and operating the host `kmbhelp`

[Deutsch](../DEPLOY_KMBHELP.md) · **English**

Host-specific runbook for **kmbhelp** (Debian 13, internal `192.168.36.55`,
public `185.44.54.99`). The host already runs SeDat (ports 80/443/8080,
metrics 9090/9091) and Seda sites (`127.0.0.1:8001`, `127.0.0.1:8002`), see
[SeDat DEPLOY_KMBHELP.md](https://github.com/WPreier/sedat/blob/main/docs/DEPLOY_KMBHELP.md).

General operation: [OPERATIONS.md](OPERATIONS.md). No secrets and no
host configuration in Git.

## Target picture on the host

| Role | Path / port |
|------|-------------|
| Source tree | `/opt/ppc-stechuhr` |
| Binaries | `/usr/local/bin/stechuhrd`, `/usr/local/bin/stechuhr-ctl` |
| Configuration | `/etc/stechuhr/stechuhr.toml`, `/etc/stechuhr/secrets.toml` |
| State | `/var/lib/stechuhr` |
| Backups | `/var/backups/stechuhr`, before every update (root only): `/var/backups/stechuhr-install` |
| Admin socket | `/run/stechuhr/admin.sock` |
| API (behind SeDat) | `127.0.0.1:8720` |
| Admin/metrics | `127.0.0.1:8721` |
| Public name | `zeit.ppc.at` (A record set to `185.44.54.99`) |
| Web interface | new Seda site `127.0.0.1:8004` (8003 is already a Seda site) |
| Database | PostgreSQL local, Unix socket `/run/postgresql` only, DB `stechuhr` |
| System user | `stechuhr` (no shell, no login) |

## Part A — preparation (can be done right away)

All commands as root on kmbhelp. Every step can be repeated and changes
nothing about SeDat or the existing Seda sites.

### A1. Check ports and existing software

```bash
ss -lntp | grep -E ':(8004|8720|8721)\b' || echo "ports free"
systemctl is-active postgresql 2>/dev/null || echo "PostgreSQL not installed"
df -h / /var
```

If 8004, 8720 or 8721 is in use, please report it; other ports will then be chosen.

### A2. Install PostgreSQL

```bash
apt update
apt install -y postgresql
pg_lsclusters            # Debian 13: version 17, cluster "main"
```

**Do not change `listen_addresses`.** On kmbhelp other services (databases
`kmbhelp`, `seal`, a pnpm service) use PostgreSQL through `localhost:5432`. The time clock
does not need TCP: it only connects through the Unix socket, and its roles are explicitly
rejected for TCP in `pg_hba.conf` (A4).

If `10-nur-socket.conf` was created, remove it again:

```bash
rm -f /etc/postgresql/17/main/conf.d/10-nur-socket.conf
systemctl restart postgresql
ss -lnt | grep 5432      # must show 127.0.0.1:5432 again
```

### A3. System user and directories

```bash
useradd --system --home-dir /var/lib/stechuhr --no-create-home \
        --shell /usr/sbin/nologin stechuhr
install -d -m 0750 -o root     -g stechuhr /etc/stechuhr
install -d -m 0700 -o stechuhr -g stechuhr /var/lib/stechuhr
install -d -m 0700 -o stechuhr -g stechuhr /var/backups/stechuhr
git clone https://github.com/WPreier/ppc-stechuhr /opt/ppc-stechuhr
```

### A4. Database, roles and peer mapping

Two separate roles without mutual membership: `stechuhr_owner` for
migrations (only root may sign in as this role), `stechuhr_app` for the service
(only the system user `stechuhr`). No password, no TCP.

```bash
sudo -u postgres psql -v ON_ERROR_STOP=1 <<'SQL'
CREATE ROLE stechuhr_owner LOGIN;
CREATE ROLE stechuhr_app   LOGIN;
CREATE DATABASE stechuhr OWNER stechuhr_owner
       ENCODING 'UTF8' TEMPLATE template0
       LC_COLLATE 'C.UTF-8' LC_CTYPE 'C.UTF-8';
REVOKE ALL ON DATABASE stechuhr FROM PUBLIC;
GRANT CONNECT ON DATABASE stechuhr TO stechuhr_app;
\c stechuhr
ALTER SCHEMA public OWNER TO stechuhr_owner;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO stechuhr_app;
SQL
```

Peer mapping (system user → DB role):

```bash
PGV=$(pg_lsclusters -h | awk 'NR==1{print $1}')
cat >> /etc/postgresql/$PGV/main/pg_ident.conf <<'EOF'
stechuhr   stechuhr   stechuhr_app
stechuhr   root       stechuhr_owner
EOF
```

Insert **at the very top** of `/etc/postgresql/$PGV/main/pg_hba.conf` (before all existing
`local` and `host` lines). The first matching line wins: socket with
peer mapping allowed, every TCP connection of these roles rejected.

```text
local   stechuhr   stechuhr_app,stechuhr_owner   peer map=stechuhr
local   all        stechuhr_app,stechuhr_owner   reject
host    all        stechuhr_app,stechuhr_owner   0.0.0.0/0   reject
host    all        stechuhr_app,stechuhr_owner   ::/0        reject
```

Test the TCP block (must fail with `pg_hba.conf rejects connection`):

```bash
psql -h 127.0.0.1 -d stechuhr -U stechuhr_app -c 'select 1'
```

```bash
systemctl reload postgresql
# Test: both sign-ins must work, the swapped one must fail
psql -d stechuhr -U stechuhr_owner -c 'select current_user'
sudo -u stechuhr psql -d stechuhr -U stechuhr_app -c 'select current_user'
sudo -u stechuhr psql -d stechuhr -U stechuhr_owner -c 'select 1' && echo "ERROR: must not work"
```

### A5. Choose the host name

Please state the desired name (proposal `zeit.ppc.at`) and set an A record
to `185.44.54.99`. SeDat obtains the certificate as for the other domains.

### A6. Feedback

**As of 2026-12-19:** A1 to A5 done. PostgreSQL 17 (cluster `main`) was already
installed and is used by other services over TCP; `listen_addresses` stays unchanged
(`10-nur-socket.conf` removed), the time clock roles are rejected for TCP by `pg_hba.conf`. Peer tests from A4
passed (owner only for root, app only for `stechuhr`, swapped roles rejected).
Port 8003 is used by Seda, the web interface gets 8004. Host name `zeit.ppc.at`.
Deployment access: way B1 (Remote Control with Wolfgang's SSH access).

Original instruction:

The output of A1, `pg_lsclusters` and the three tests from A4 is sufficient as confirmation.

## Part B — access for deployments

**No private SSH keys are passed on.** The cloud environment
in which Claude works cannot reach kmbhelp anyway (network allowlist).
Two ways:

1. **Recommended:** Claude prepares the release and commands; they are executed
   in a Remote Control session on Wolfgang's computer with the SSH access
   available there, or Wolfgang carries out part C himself.
2. **Optional, own deployment user** instead of root, key created on Wolfgang's computer:

   ```bash
   # on your own computer
   ssh-keygen -t ed25519 -C stechuhr-deploy -f ~/.ssh/stechuhr_deploy
   ```

   ```bash
   # on kmbhelp
   bash -euo pipefail <<'SETUP'
   PUBKEY='ssh-ed25519 AAAA… stechuhr-deploy'   # content of stechuhr_deploy.pub
   id stechuhr-deploy >/dev/null 2>&1 || useradd --create-home --shell /bin/bash stechuhr-deploy
   install -d -m 0700 -o stechuhr-deploy -g stechuhr-deploy /home/stechuhr-deploy/.ssh
   printf 'restrict %s\n' "$PUBKEY" > /home/stechuhr-deploy/.ssh/authorized_keys
   chown stechuhr-deploy: /home/stechuhr-deploy/.ssh/authorized_keys
   chmod 0600 /home/stechuhr-deploy/.ssh/authorized_keys
   cd /opt/ppc-stechuhr
   git fetch origin main
   git show origin/main:deploy/stechuhr-install | install -m 0755 /dev/stdin /usr/local/sbin/stechuhr-install
   RULE='stechuhr-deploy ALL=(root) NOPASSWD: /usr/local/sbin/stechuhr-install'
   echo "$RULE" | visudo -cf -
   echo "$RULE" | install -m 0440 /dev/stdin /etc/sudoers.d/stechuhr-deploy
   SETUP
   ```

   As root, the deployment user may only call [`stechuhr-install`](../../deploy/stechuhr-install).
   The script always installs the state of `origin/main`, so whoever may push to `main` decides
   what is built as root. It does not update itself: root applies changes to the script with the
   block above.

   ```bash
   # on your own computer
   ssh -i ~/.ssh/stechuhr_deploy stechuhr-deploy@kmbhelp sudo stechuhr-install           # install/update
   ssh -i ~/.ssh/stechuhr_deploy stechuhr-deploy@kmbhelp sudo stechuhr-install status
   ssh -i ~/.ssh/stechuhr_deploy stechuhr-deploy@kmbhelp sudo stechuhr-install logs
   ```

## Part C — installation and update (from 0.1.0)

`stechuhr-install` (part B) handles first installation and updates in one run. The manual commands:

First installation (once; for a configuration with English comments use
`configs/stechuhr.en.toml.example`):

```bash
cd /opt/ppc-stechuhr && git pull --ff-only origin main
install -m 0640 -o root -g stechuhr configs/stechuhr.toml.example /etc/stechuhr/stechuhr.toml
umask 077
printf 'admin_token = "%s"\ndata_key = "%s"\n' "$(head -c 32 /dev/urandom | base64)" \
  "$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n')" > /etc/stechuhr/secrets.toml
chown root:stechuhr /etc/stechuhr/secrets.toml && chmod 0640 /etc/stechuhr/secrets.toml
# Back up data_key separately from the database backup (e.g. password manager):
# without it everyone has to set up TOTP again.
install -m 0644 deploy/stechuhr.service /etc/systemd/system/
systemctl daemon-reload
```

Every update:

```bash
cd /opt/ppc-stechuhr
source /root/.cargo/env
git fetch origin && git checkout main && git pull --ff-only origin main
cat VERSION
cargo test --workspace --locked          # starts a private test cluster (PostgreSQL 17)
cargo build --release --locked
./target/release/stechuhrd --config /etc/stechuhr/stechuhr.toml \
                          --secrets /etc/stechuhr/secrets.toml --validate
install -d -m 0700 -o root -g root /var/backups/stechuhr-install
sudo -u postgres pg_dump -Fc stechuhr > /var/backups/stechuhr-install/pre-$(cat VERSION)-$(date +%F-%H%M).dump
./target/release/stechuhr-ctl migrate                    # as root → role stechuhr_owner
install -m 0755 target/release/stechuhrd target/release/stechuhr-ctl /usr/local/bin/
stechuhr-ctl status
systemctl enable stechuhr && systemctl restart stechuhr
curl -fsS http://127.0.0.1:8721/readyz && curl -fsS http://127.0.0.1:8721/version
journalctl -u stechuhr -n 30 --no-pager
```

`stechuhr-ctl backup` follows later; until then `pg_dump` makes a backup before every update.

**Update from 0.1.x to 0.2.0:** add `data_key` to `secrets.toml` before the restart, otherwise
the service does not start (`--validate` reports it):

```bash
printf 'data_key = "%s"\n' "$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n')" >> /etc/stechuhr/secrets.toml
```

Create the first tenant and the first person (as root, the password prompt is hidden):

```bash
ORG=$(stechuhr-ctl org create --name "Penguin Power Communication")
stechuhr-ctl user add --org "$ORG" --email wolfgang@example.at --name "Wolfgang Preier" --role owner
stechuhr-ctl audit verify --org "$ORG"
```

Help with locked accounts or a lost phone: `stechuhr-ctl user set-password --email …`
(removes the lock) and `stechuhr-ctl user reset-mfa --email …`. Both end all sessions of the person.

SeDat routes (add to `/etc/sedat/sedat.toml`, then `sedat --validate`
and reload): see [INTEGRATIONS.md](INTEGRATIONS.md#1-sedat-edge).

## Part D — later in phase 1

- Enable WAL archiving for point-in-time recovery (affects the whole cluster, separate maintenance step).
- Define the backup timer (`stechuhr-backup.timer`) and the off-site target.
- Create the Seda site `8004` for the web interface (check `ss -lntp | grep 8004` first).
