<!--
Copyright 2026 Ing. Wolfgang Preier
SPDX-License-Identifier: Apache-2.0
-->
# PPC-Stechuhr — Host `kmbhelp` vorbereiten und betreiben

**Deutsch** · [English](en/DEPLOY_KMBHELP.md)

Hostspezifisches Runbook für **kmbhelp** (Debian 13, intern `192.168.36.55`,
öffentlich `185.44.54.99`). Auf dem Host laufen bereits SeDat (Ports 80/443/8080,
Metrics 9090/9091) und Seda-Sites (`127.0.0.1:8001`, `127.0.0.1:8002`), siehe
[SeDat DEPLOY_KMBHELP.md](https://github.com/WPreier/sedat/blob/main/docs/DEPLOY_KMBHELP.md).

Allgemeiner Betrieb: [OPERATIONS.md](OPERATIONS.md). Keine Secrets und keine
Host-Konfiguration in Git.

## Zielbild auf dem Host

| Rolle | Pfad / Port |
|-------|-------------|
| Quellbaum | `/opt/ppc-stechuhr` |
| Binaries | `/usr/local/bin/stechuhrd`, `/usr/local/bin/stechuhr-ctl` |
| Konfiguration | `/etc/stechuhr/stechuhr.toml`, `/etc/stechuhr/secrets.toml` |
| Zustand | `/var/lib/stechuhr` |
| Backups | `/var/backups/stechuhr`, vor jedem Update (nur root): `/var/backups/stechuhr-install` |
| Admin-Socket | `/run/stechuhr/admin.sock` |
| API (hinter SeDat) | `127.0.0.1:8720` |
| Admin/Metriken | `127.0.0.1:8721` |
| Öffentlicher Name | `zeit.ppc.at` (A-Eintrag auf `185.44.54.99` gesetzt) |
| Web-Oberfläche | neue Seda-Site `127.0.0.1:8004` (8003 ist bereits eine Seda-Site) |
| Datenbank | PostgreSQL lokal, nur Unix-Socket `/run/postgresql`, DB `stechuhr` |
| Systembenutzer | `stechuhr` (ohne Shell, ohne Login) |

## Teil A — Vorbereitung (kann sofort erledigt werden)

Alle Befehle als root auf kmbhelp. Jeder Schritt ist wiederholbar und ändert
nichts an SeDat oder den bestehenden Seda-Sites.

### A1. Ports und Bestand prüfen

```bash
ss -lntp | grep -E ':(8004|8720|8721)\b' || echo "Ports frei"
systemctl is-active postgresql 2>/dev/null || echo "PostgreSQL nicht installiert"
df -h / /var
```

Sind 8004, 8720 oder 8721 belegt, bitte melden; dann werden andere Ports gewählt.

### A2. PostgreSQL installieren

```bash
apt update
apt install -y postgresql
pg_lsclusters            # Debian 13: Version 17, Cluster "main"
```

**`listen_addresses` nicht ändern.** Auf kmbhelp nutzen andere Dienste (Datenbanken
`kmbhelp`, `seal`, ein pnpm-Dienst) PostgreSQL über `localhost:5432`. Die Stechuhr braucht
kein TCP: Sie verbindet sich nur über den Unix-Socket, und ihre Rollen werden in
`pg_hba.conf` für TCP ausdrücklich abgewiesen (A4).

Falls `10-nur-socket.conf` angelegt wurde, wieder entfernen:

```bash
rm -f /etc/postgresql/17/main/conf.d/10-nur-socket.conf
systemctl restart postgresql
ss -lnt | grep 5432      # muss wieder 127.0.0.1:5432 zeigen
```

### A3. Systembenutzer und Verzeichnisse

```bash
useradd --system --home-dir /var/lib/stechuhr --no-create-home \
        --shell /usr/sbin/nologin stechuhr
install -d -m 0750 -o root     -g stechuhr /etc/stechuhr
install -d -m 0700 -o stechuhr -g stechuhr /var/lib/stechuhr
install -d -m 0700 -o stechuhr -g stechuhr /var/backups/stechuhr
git clone https://github.com/WPreier/ppc-stechuhr /opt/ppc-stechuhr
```

### A4. Datenbank, Rollen und Peer-Zuordnung

Zwei getrennte Rollen ohne gegenseitige Mitgliedschaft: `stechuhr_owner` für
Migrationen (nur root darf sich so anmelden), `stechuhr_app` für den Dienst
(nur Systembenutzer `stechuhr`). Kein Passwort, kein TCP.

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

Peer-Zuordnung (Systembenutzer → DB-Rolle):

```bash
PGV=$(pg_lsclusters -h | awk 'NR==1{print $1}')
cat >> /etc/postgresql/$PGV/main/pg_ident.conf <<'EOF'
stechuhr   stechuhr   stechuhr_app
stechuhr   root       stechuhr_owner
EOF
```

In `/etc/postgresql/$PGV/main/pg_hba.conf` **ganz oben** (vor allen bestehenden
`local`- und `host`-Zeilen) einfügen. Die erste passende Zeile gewinnt: Socket mit
Peer-Zuordnung erlaubt, jede TCP-Verbindung dieser Rollen abgewiesen.

```text
local   stechuhr   stechuhr_app,stechuhr_owner   peer map=stechuhr
local   all        stechuhr_app,stechuhr_owner   reject
host    all        stechuhr_app,stechuhr_owner   0.0.0.0/0   reject
host    all        stechuhr_app,stechuhr_owner   ::/0        reject
```

Test TCP-Sperre (muss mit `pg_hba.conf rejects connection` scheitern):

```bash
psql -h 127.0.0.1 -d stechuhr -U stechuhr_app -c 'select 1'
```

```bash
systemctl reload postgresql
# Test: beide Anmeldungen müssen gehen, die vertauschte muss scheitern
psql -d stechuhr -U stechuhr_owner -c 'select current_user'
sudo -u stechuhr psql -d stechuhr -U stechuhr_app -c 'select current_user'
sudo -u stechuhr psql -d stechuhr -U stechuhr_owner -c 'select 1' && echo "FEHLER: darf nicht gehen"
```

### A5. Hostname festlegen

Bitte den gewünschten Namen nennen (Vorschlag `zeit.ppc.at`) und einen A-Eintrag
auf `185.44.54.99` setzen. Das Zertifikat holt SeDat wie bei den anderen Domains.

### A6. Rückmeldung

**Stand 2026-12-19:** A1 bis A5 erledigt. PostgreSQL 17 (Cluster `main`) war bereits
installiert und wird von anderen Diensten per TCP genutzt; `listen_addresses` bleibt unverändert
(`10-nur-socket.conf` entfernt), die Stechuhr-Rollen werden für TCP per `pg_hba.conf` abgewiesen. Peer-Tests aus A4
bestanden (Owner nur für root, App nur für `stechuhr`, Vertauschung abgelehnt).
Port 8003 ist von Seda belegt, die Web-Oberfläche bekommt 8004. Hostname `zeit.ppc.at`.
Deploy-Zugang: Weg B1 (Remote Control mit Wolfgangs SSH-Zugang).

Ursprüngliche Anleitung:

Ausgabe von A1, `pg_lsclusters` und den drei Tests aus A4 reicht als Bestätigung.

## Teil B — Zugriff für Deployments

**Es werden keine privaten SSH-Schlüssel weitergegeben.** Die Cloud-Umgebung,
in der Claude arbeitet, erreicht kmbhelp ohnehin nicht (Netzwerk-Allowlist).
Zwei Wege:

1. **Empfohlen:** Claude bereitet Release und Befehle vor; die Ausführung läuft
   über eine Remote-Control-Sitzung auf Wolfgangs Rechner mit dem dort
   vorhandenen SSH-Zugang oder Wolfgang führt Teil C selbst aus.
2. **Optional, eigener Deploy-Benutzer** statt root, Schlüssel auf Wolfgangs Rechner erzeugt:

   ```bash
   # auf dem eigenen Rechner
   ssh-keygen -t ed25519 -C stechuhr-deploy -f ~/.ssh/stechuhr_deploy
   ```

   ```bash
   # auf kmbhelp
   bash -euo pipefail <<'SETUP'
   PUBKEY='ssh-ed25519 AAAA… stechuhr-deploy'   # Inhalt von stechuhr_deploy.pub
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

   Der Deploy-Benutzer darf als root nur [`stechuhr-install`](../deploy/stechuhr-install)
   aufrufen. Das Skript spielt immer den Stand von `origin/main` ein; wer auf `main` pushen darf,
   bestimmt also, was als root gebaut wird. Es aktualisiert sich nicht selbst: Änderungen am
   Skript übernimmt root mit dem Block oben.

   ```bash
   # auf dem eigenen Rechner
   ssh -i ~/.ssh/stechuhr_deploy stechuhr-deploy@kmbhelp sudo stechuhr-install           # installieren/aktualisieren
   ssh -i ~/.ssh/stechuhr_deploy stechuhr-deploy@kmbhelp sudo stechuhr-install status
   ssh -i ~/.ssh/stechuhr_deploy stechuhr-deploy@kmbhelp sudo stechuhr-install logs
   ```

## Teil C — Installation und Update (ab 0.1.0)

`stechuhr-install` (Teil B) erledigt Erstinstallation und Update in einem Lauf. Die Handbefehle:

Erstinstallation (einmalig):

```bash
cd /opt/ppc-stechuhr && git pull --ff-only origin main
install -m 0640 -o root -g stechuhr configs/stechuhr.toml.example /etc/stechuhr/stechuhr.toml
umask 077
printf 'admin_token = "%s"\ndata_key = "%s"\n' "$(head -c 32 /dev/urandom | base64)" \
  "$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n')" > /etc/stechuhr/secrets.toml
chown root:stechuhr /etc/stechuhr/secrets.toml && chmod 0640 /etc/stechuhr/secrets.toml
# data_key getrennt vom Datenbank-Backup sichern (z. B. Passwort-Manager):
# ohne ihn müssen alle Personen TOTP neu einrichten.
install -m 0644 deploy/stechuhr.service /etc/systemd/system/
systemctl daemon-reload
```

Jedes Update:

```bash
cd /opt/ppc-stechuhr
source /root/.cargo/env
git fetch origin && git checkout main && git pull --ff-only origin main
cat VERSION
cargo test --workspace --locked          # startet einen privaten Test-Cluster (PostgreSQL 17)
cargo build --release --locked
./target/release/stechuhrd --config /etc/stechuhr/stechuhr.toml \
                          --secrets /etc/stechuhr/secrets.toml --validate
install -d -m 0700 -o root -g root /var/backups/stechuhr-install
sudo -u postgres pg_dump -Fc stechuhr > /var/backups/stechuhr-install/pre-$(cat VERSION)-$(date +%F-%H%M).dump
./target/release/stechuhr-ctl migrate                    # als root → Rolle stechuhr_owner
install -m 0755 target/release/stechuhrd target/release/stechuhr-ctl /usr/local/bin/
stechuhr-ctl status
systemctl enable stechuhr && systemctl restart stechuhr
curl -fsS http://127.0.0.1:8721/readyz && curl -fsS http://127.0.0.1:8721/version
journalctl -u stechuhr -n 30 --no-pager
```

`stechuhr-ctl backup` folgt später; bis dahin sichert `pg_dump` vor jedem Update.

**Update von 0.1.x auf 0.2.0:** vor dem Neustart `data_key` in `secrets.toml` ergänzen, sonst
startet der Dienst nicht (`--validate` meldet es):

```bash
printf 'data_key = "%s"\n' "$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n')" >> /etc/stechuhr/secrets.toml
```

Ersten Mandanten und erste Person anlegen (als root, Passwort wird verdeckt abgefragt):

```bash
ORG=$(stechuhr-ctl org create --name "Penguin Power Communication")
stechuhr-ctl user add --org "$ORG" --email wolfgang@example.at --name "Wolfgang Preier" --role owner
stechuhr-ctl audit verify --org "$ORG"
```

Hilfe bei gesperrten Konten oder verlorenem Telefon: `stechuhr-ctl user set-password --email …`
(hebt die Sperre auf) und `stechuhr-ctl user reset-mfa --email …`. Beide beenden alle Sessions der Person.

SeDat-Routen (in `/etc/sedat/sedat.toml` ergänzen, danach `sedat --validate`
und Reload): siehe [INTEGRATIONS.md](INTEGRATIONS.md#1-sedat-edge).

## Teil D — Später in Phase 1

- WAL-Archivierung für Point-in-Time-Recovery aktivieren (betrifft den ganzen Cluster, eigener Wartungsschritt).
- Backup-Timer (`stechuhr-backup.timer`) und Offsite-Ziel festlegen.
- Seda-Site `8004` für die Web-Oberfläche anlegen (vorher `ss -lntp | grep 8004` prüfen).
