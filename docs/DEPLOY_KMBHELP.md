<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# PPC-Time — preparing and operating the host `kmbhelp`

Host-specific runbook for **kmbhelp.kmbcloud.at** ("kmbhelp" below; Debian 13, internal `192.168.36.55`,
public `185.44.54.99`). The host already runs SeDat (ports 80/443/8080,
metrics 9090/9091) and Seda sites (`127.0.0.1:8001`, `127.0.0.1:8002`), see
[SeDat DEPLOY_KMBHELP.md](https://github.com/WPreier/sedat/blob/main/docs/DEPLOY_KMBHELP.md).

General operation: [OPERATIONS.md](OPERATIONS.md). No secrets and no
host configuration in Git.

## Target picture on the host

| Role | Path / port |
|------|-------------|
| Source tree | `/opt/ppc-time` |
| Binaries | `/usr/local/bin/ppc-timed`, `/usr/local/bin/ppc-time-ctl` |
| Configuration | `/etc/ppc-time/ppc-time.toml`, `/etc/ppc-time/secrets.toml` |
| State | `/var/lib/ppc-time` |
| Backups | `/var/backups/ppc-time`, before every update (root only): `/var/backups/ppc-time-install` |
| Admin socket | `/run/ppc-time/admin.sock` |
| API (behind SeDat) | `127.0.0.1:8720` |
| Admin/metrics | `127.0.0.1:8721` |
| Public name | `time.ppc.at` (A record to `185.44.54.99`) |
| Web interface | new Seda site `127.0.0.1:8006` (8003 and 8004 are in use; SeDat already forwards `time.ppc.at` there, set up on 2026-12-25) |
| Database | PostgreSQL local, Unix socket `/run/postgresql` only, DB `ppc_time` |
| System user | `ppc-time` (no shell, no login) |

## Part A — preparation (can be done right away)

All commands as root on kmbhelp. Every step can be repeated and changes
nothing about SeDat or the existing Seda sites.

### A1. Check ports and existing software

```bash
ss -lntp | grep -E ':(8006|8720|8721)\b' || echo "ports free"
systemctl is-active postgresql 2>/dev/null || echo "PostgreSQL not installed"
df -h / /var
```

If 8006, 8720 or 8721 is in use, please report it; other ports will then be chosen.

### A2. Install PostgreSQL

```bash
apt update
apt install -y postgresql
pg_lsclusters            # Debian 13: version 17, cluster "main"
```

**Do not change `listen_addresses`.** On kmbhelp other services (databases
`kmbhelp`, `seal`, a pnpm service) use PostgreSQL through `localhost:5432`. PPC-Time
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
useradd --system --home-dir /var/lib/ppc-time --no-create-home \
        --shell /usr/sbin/nologin ppc-time
install -d -m 0750 -o root     -g ppc-time /etc/ppc-time
install -d -m 0700 -o ppc-time -g ppc-time /var/lib/ppc-time
install -d -m 0700 -o ppc-time -g ppc-time /var/backups/ppc-time
git clone https://github.com/WPreier/ppc-time /opt/ppc-time
```

**Private repository:** without access, `git clone` and `git fetch` over HTTPS fail. Root on the host then
needs its own **read-only deploy key**; the private key never leaves the host:

```bash
ssh-keygen -t ed25519 -N '' -C kmbhelp-ppc-time -f /root/.ssh/ppc_time_repo
cat /root/.ssh/ppc_time_repo.pub     # GitHub: repository settings, Deploy keys, without write access
cat >> /root/.ssh/config <<'EOF'
Host github-ppc-time
    HostName github.com
    User git
    IdentityFile /root/.ssh/ppc_time_repo
    IdentitiesOnly yes
EOF
# new clone:
git clone github-ppc-time:WPreier/ppc-time.git /opt/ppc-time
# or existing clone (before the conversion in part E: /opt/ppc-stechuhr):
git -C /opt/ppc-time remote set-url origin github-ppc-time:WPreier/ppc-time.git
```

On the first connection compare the host key with
[GitHub's fingerprints](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/githubs-ssh-key-fingerprints).

### A4. Database, roles and peer mapping

Two separate roles without mutual membership: `ppc_time_owner` for
migrations (only root may sign in as this role), `ppc_time_app` for the service
(only the system user `ppc-time`). No password, no TCP.

```bash
sudo -u postgres psql -v ON_ERROR_STOP=1 <<'SQL'
CREATE ROLE ppc_time_owner LOGIN;
CREATE ROLE ppc_time_app   LOGIN;
CREATE DATABASE ppc_time OWNER ppc_time_owner
       ENCODING 'UTF8' TEMPLATE template0
       LC_COLLATE 'C.UTF-8' LC_CTYPE 'C.UTF-8';
REVOKE ALL ON DATABASE ppc_time FROM PUBLIC;
GRANT CONNECT ON DATABASE ppc_time TO ppc_time_app;
\c ppc_time
ALTER SCHEMA public OWNER TO ppc_time_owner;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO ppc_time_app;
SQL
```

Peer mapping (system user → DB role):

```bash
PGV=$(pg_lsclusters -h | awk 'NR==1{print $1}')
cat >> /etc/postgresql/$PGV/main/pg_ident.conf <<'EOF'
ppc_time   ppc-time   ppc_time_app
ppc_time   root       ppc_time_owner
EOF
```

Insert **at the very top** of `/etc/postgresql/$PGV/main/pg_hba.conf` (before all existing
`local` and `host` lines). The first matching line wins: socket with
peer mapping allowed, every TCP connection of these roles rejected.

```text
local   ppc_time   ppc_time_app,ppc_time_owner   peer map=ppc_time
local   all        ppc_time_app,ppc_time_owner   reject
host    all        ppc_time_app,ppc_time_owner   0.0.0.0/0   reject
host    all        ppc_time_app,ppc_time_owner   ::/0        reject
```

Test the TCP block (must fail with `pg_hba.conf rejects connection`):

```bash
psql -h 127.0.0.1 -d ppc_time -U ppc_time_app -c 'select 1'
```

```bash
systemctl reload postgresql
# Test: both sign-ins must work, the swapped one must fail
psql -d ppc_time -U ppc_time_owner -c 'select current_user'
sudo -u ppc-time psql -d ppc_time -U ppc_time_app -c 'select current_user'
sudo -u ppc-time psql -d ppc_time -U ppc_time_owner -c 'select 1' && echo "ERROR: must not work"
```

### A5. Choose the host name

The application is reached at `https://time.ppc.at` (decided on 2026-12-25). The name needs an A record
to `185.44.54.99`. SeDat obtains the certificate as for the other domains.

### A6. Feedback

**As of 2026-12-19:** A1 to A5 done. PostgreSQL 17 (cluster `main`) was already
installed and is used by other services over TCP; `listen_addresses` stays unchanged
(`10-nur-socket.conf` removed), the application roles are rejected for TCP by `pg_hba.conf`. Peer tests from A4
passed (owner only for root, app only for `ppc-time`, swapped roles rejected).
Port 8003 is used by Seda, the web interface was to get 8004 (since 2026-12-25: 8006). Host name then `zeit.ppc.at`,
since 2026-12-25 `time.ppc.at`.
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
   ssh-keygen -t ed25519 -C ppc-time-deploy -f ~/.ssh/ppc_time_deploy
   ```

   ```bash
   # on kmbhelp
   bash -euo pipefail <<'SETUP'
   PUBKEY='ssh-ed25519 AAAA… ppc-time-deploy'   # content of ppc_time_deploy.pub
   id ppc-time-deploy >/dev/null 2>&1 || useradd --create-home --shell /bin/bash ppc-time-deploy
   install -d -m 0700 -o ppc-time-deploy -g ppc-time-deploy /home/ppc-time-deploy/.ssh
   printf 'restrict %s\n' "$PUBKEY" > /home/ppc-time-deploy/.ssh/authorized_keys
   chown ppc-time-deploy: /home/ppc-time-deploy/.ssh/authorized_keys
   chmod 0600 /home/ppc-time-deploy/.ssh/authorized_keys
   cd /opt/ppc-time
   git fetch origin main
   git show origin/main:deploy/ppc-time-install | install -m 0755 /dev/stdin /usr/local/sbin/ppc-time-install
   RULE='ppc-time-deploy ALL=(root) NOPASSWD: /usr/local/sbin/ppc-time-install'
   echo "$RULE" | visudo -cf -
   echo "$RULE" | install -m 0440 /dev/stdin /etc/sudoers.d/ppc-time-deploy
   SETUP
   ```

   As root, the deployment user may only call [`ppc-time-install`](../deploy/ppc-time-install).
   The script always installs the state of `origin/main`, so whoever may push to `main` decides
   what is built as root. It does not update itself: root applies changes to the script with the
   block above.

   ```bash
   # on your own computer
   ssh -i ~/.ssh/ppc_time_deploy ppc-time-deploy@kmbhelp.kmbcloud.at sudo ppc-time-install           # install/update
   ssh -i ~/.ssh/ppc_time_deploy ppc-time-deploy@kmbhelp.kmbcloud.at sudo ppc-time-install status
   ssh -i ~/.ssh/ppc_time_deploy ppc-time-deploy@kmbhelp.kmbcloud.at sudo ppc-time-install logs
   ```

## Part C — installation and update (from 0.1.0)

`ppc-time-install` (part B) handles first installation and updates in one run. The manual commands:

First installation (once):

```bash
cd /opt/ppc-time && git pull --ff-only origin main
install -m 0640 -o root -g ppc-time configs/ppc-time.toml.example /etc/ppc-time/ppc-time.toml
umask 077
printf 'admin_token = "%s"\ndata_key = "%s"\n' "$(head -c 32 /dev/urandom | base64)" \
  "$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n')" > /etc/ppc-time/secrets.toml
chown root:ppc-time /etc/ppc-time/secrets.toml && chmod 0640 /etc/ppc-time/secrets.toml
# Back up data_key separately from the database backup (e.g. password manager):
# without it everyone has to set up TOTP again.
install -m 0644 deploy/ppc-time.service /etc/systemd/system/
systemctl daemon-reload
```

Every update:

```bash
cd /opt/ppc-time
source /root/.cargo/env
git fetch origin && git checkout main && git pull --ff-only origin main
cat VERSION
cargo test --workspace --locked          # starts a private test cluster (PostgreSQL 17)
cargo build --release --locked
./target/release/ppc-timed --config /etc/ppc-time/ppc-time.toml \
                          --secrets /etc/ppc-time/secrets.toml --validate
install -d -m 0700 -o root -g root /var/backups/ppc-time-install
sudo -u postgres pg_dump -Fc ppc_time > /var/backups/ppc-time-install/pre-$(cat VERSION)-$(date +%F-%H%M).dump
./target/release/ppc-time-ctl migrate                    # as root → role ppc_time_owner
install -m 0755 target/release/ppc-timed target/release/ppc-time-ctl /usr/local/bin/
ppc-time-ctl status
systemctl enable ppc-time && systemctl restart ppc-time
curl -fsS http://127.0.0.1:8721/readyz && curl -fsS http://127.0.0.1:8721/version
journalctl -u ppc-time -n 30 --no-pager
```

`ppc-time-ctl backup` follows later; until then `pg_dump` makes a backup before every update.

**Update from 0.1.x to 0.2.0:** add `data_key` to `secrets.toml` before the restart, otherwise
the service does not start (`--validate` reports it):

```bash
printf 'data_key = "%s"\n' "$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n')" >> /etc/ppc-time/secrets.toml
```

Create the first tenant and the first person (as root, the password prompt is hidden):

```bash
ORG=$(ppc-time-ctl org create --name "My organisation")
ppc-time-ctl user add --email wolfgang@example.at --name "Wolfgang Preier" --role owner
ppc-time-ctl audit verify --org "$ORG"
```

Help with locked accounts or a lost phone: `ppc-time-ctl user set-password --email …`
(removes the lock) and `ppc-time-ctl user reset-mfa --email …`. Both end all sessions of the person.

Manage accounts (as root; `--org` is only needed if there are several organisations):

```bash
ppc-time-ctl org list                                   # organisations with their IDs
ppc-time-ctl user list                                  # accounts with role and state
ppc-time-ctl user add --email … --name "…" --role admin
ppc-time-ctl user disable --email …                     # no sign-in, sessions end, times are kept
ppc-time-ctl user enable --email …
```

Accounts are deliberately not deleted, so that the time records stay traceable. `user disable` applies to
all organisations; the status under "Members" in the web interface only to that organisation.

SeDat routes (add to `/etc/sedat/sedat.toml`, then `sedat --validate`
and reload): see [INTEGRATIONS.md](INTEGRATIONS.md#1-sedat-edge).

## Part D — later in phase 1

- Enable WAL archiving for point-in-time recovery (affects the whole cluster, separate maintenance step).
- Define the backup timer (`ppc-time-backup.timer`) and the off-site target.

## Part E — one-time conversion from PPC-Stechuhr (up to 0.2.4)

Version 0.2.5 renamed the product and with it all technical names. An existing installation
is converted once, as root on the host. If the repository is private, set up the deploy key first (part A3):

```bash
cd /opt/ppc-stechuhr && git fetch origin main
git show origin/main:deploy/rename-from-stechuhr > /root/rename-from-stechuhr
bash /root/rename-from-stechuhr
```

| Before | After |
|--------|-------|
| `/opt/ppc-stechuhr`, `/etc/stechuhr`, `/var/lib/stechuhr`, `/var/backups/stechuhr` | `/opt/ppc-time`, `/etc/ppc-time`, `/var/lib/ppc-time`, `/var/backups/ppc-time` |
| `stechuhrd`, `stechuhr-ctl`, `stechuhr-install`, `stechuhr.service` | `ppc-timed`, `ppc-time-ctl`, `ppc-time-install`, `ppc-time.service` |
| accounts `stechuhr`, `stechuhr-deploy` | `ppc-time`, `ppc-time-deploy` (same SSH key) |
| database `stechuhr`, roles `stechuhr_app`, `stechuhr_owner` | `ppc_time`, `ppc_time_app`, `ppc_time_owner` |

- [`rename-from-stechuhr`](../deploy/rename-from-stechuhr) keeps all data, accounts and `data_key`, adjusts
  `pg_hba.conf` and `pg_ident.conf` and then runs `ppc-time-install`. That installs the state of `origin/main`.
- The service is down during tests and build, which takes several minutes. The step can be repeated after an interruption.
- The previous database, configuration and PostgreSQL access files are copied to `/var/backups/ppc-time-rename`
  (root only). The copy includes `secrets.toml`; delete it once everything works.
- Do not run the old `stechuhr-install` any more; it does not know the new names.
- Browser sessions have to sign in again. Authenticator apps keep working and still show the old name.

## Part F — web interface (once)

SeDat forwards `time.ppc.at` to `127.0.0.1:8006` and `/api/` to `127.0.0.1:8720` (set up on 2026-12-25).
[`setup-web`](../deploy/setup-web) adds the Seda site on 8006, as root after part C or E:

```bash
python3 /opt/ppc-time/deploy/setup-web           # only checks
python3 /opt/ppc-time/deploy/setup-web --apply
```

- It copies `web/` to `/var/www/ppc-time`, checks the extended configuration with `seda --validate`, saves the
  previous `/etc/seda/seda.toml` under `/root/seda-ppc-time-*` and restarts Seda. All Seda sites are away for
  a few seconds. If a site does not come back, it restores the previous configuration.
- From then on `ppc-time-install` updates the files, restarts Seda if they changed and checks what Seda serves. An
  older copy of the script does not do that yet: replace it with the block in part B.
- `systemctl reload seda` is not enough on kmbhelp: `/var/lib/seda` belongs to root, Seda runs as `seda` and cannot
  store the active configuration there. It then keeps the old files, and systemd still reports success.

## Part G — email through M-Con (optional, from 0.2.15)

Until this is set up, nothing is sent and everything works as before. Values and files: [INTEGRATIONS.md, section 3](INTEGRATIONS.md#3-m-con-email).
Enter the secrets directly on the server, never in a chat or in Git.

```bash
head -c 32 /dev/urandom | base64      # once for hmac_secret = mcon_secret
head -c 32 /dev/urandom | base64      # once for webhook_secret = mcon_webhook_secret
# M-Con: client ppc-time in mcon.yaml and secrets.yaml, then restart M-Con
# PPC-Time: [mail] in /etc/ppc-time/ppc-time.toml, both secrets in /etc/ppc-time/secrets.toml
ppc-timed --validate
ppc-time-ctl mail test --to you@example.at
systemctl reload ppc-time
journalctl -u ppc-time -n 5 --no-pager
```

Versions before 0.2.15 do not know `[mail]`, `mcon_secret` and `mcon_webhook_secret` and refuse to start with them; remove them when
going back to an older version together with the database backup.
