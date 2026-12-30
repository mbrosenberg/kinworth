# Backup and restore

A backup has two parts that belong together: the encrypted ledger `kinworth.db` and the key file `kinworth.key.json`. Without the key file, not even the right password opens the ledger. Keep a copy on another device, and store the recovery key somewhere else.

With [OpenBao](openbao.md) the key is not in the backup. Back up OpenBao as well, and read [Restore with OpenBao](#restore-with-openbao).

## Download a backup

Administrators find **Download encrypted backup** under **Settings → Security & vault**. The archive holds the ledger, the key file, and the restore steps. It stays encrypted and opens with the password that was valid at that time.

## Automatic backups

On a server without Docker, the installer puts a script in place that copies the ledger while the server runs:

```bash
sudo -u kinworth /opt/kinworth/backup-sqlite.sh
```

It writes a dated folder to `/var/lib/kinworth/backups` and keeps the latest 14. To run it every night, open `sudo crontab -u kinworth -e` and add:

```cron
15 2 * * * /opt/kinworth/backup-sqlite.sh
```

These copies are on the same disk as the ledger, so copy them to another device too. [Configuration](configuration.md#backup-script) lists the settings.

With Docker, stop the container for a moment and copy the volume:

```bash
docker compose stop
docker compose cp kinworth:/data "./kinworth-backup-$(date +%F)"
docker compose start
```

Use a new folder for every copy. This one holds the whole volume, so with OpenBao it also contains the credentials for OpenBao.

## Restore

1. Stop the server.
2. Delete `kinworth.db-wal` and `kinworth.db-shm` in the data folder. They belong to the ledger you replace.
3. Copy all files of one backup into the data folder. If the backup has a `kinworth.db-wal`, it belongs there too.
4. Make sure the server owns the files.
5. Start the server and sign in with the password from the time of the backup.

As a service:

```bash
sudo systemctl stop kinworth
sudo rm -f /var/lib/kinworth/kinworth.db-wal /var/lib/kinworth/kinworth.db-shm
sudo sh -c 'cp <backup folder>/kinworth.* /var/lib/kinworth/'
sudo sh -c 'chown kinworth: /var/lib/kinworth/kinworth.*'
sudo systemctl start kinworth
```

With Docker the image has no shell. Use a helper container that mounts the same volume:

```bash
docker compose stop
docker run --rm --user root \
  --volumes-from "$(docker compose ps -aq kinworth)" \
  --volume "$PWD/<backup folder>:/backup:ro" \
  debian:bookworm-slim \
  sh -c 'rm -f /data/kinworth.db-wal /data/kinworth.db-shm && cp /backup/kinworth.* /data/ && chown 999:999 /data/kinworth.*'
docker compose start
```

Try a restore once before you need it. A second server on your laptop is enough. [Build it](install.md#build-it-yourself), extract the archive into an empty folder, and start it from the repository:

```bash
./target/release/kinworth-server --bind 127.0.0.1:8090 --db-path <folder>/kinworth.db
```

### Restore with OpenBao

The server needs `kinworth.openbao.json` to know that the key is in OpenBao.

- **The downloaded archive** contains this file without the credentials. Before you start the server, add the one that belongs to `"auth_mode"` to the file: `"secret_id"` for `approle`, or `"token"` for `token`.
- **The backup script** leaves the file out because it holds credentials. Keep a copy of it in a safe place, for example in your password manager, and put it back with the other files.

## Go back to an earlier version

An upgrade can change the ledger file, and an older server refuses a newer ledger. Before such a change the server keeps a copy of the old ledger next to it, named `kinworth.db.before-upgrade`. To go back:

1. Stop the server and install the earlier version.
2. Replace `kinworth.db` with the copy, and delete `kinworth.db-wal` and `kinworth.db-shm`.
3. Start the server. Entries made since the upgrade are lost.

The next upgrade that changes the file replaces the copy.
