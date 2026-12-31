# Backup and restore

A backup has two parts that belong together: the encrypted ledger `kinworth.db` and the key file `kinworth.key.json`. Without the key file, not even the right password opens the ledger. Keep a copy on another device, and store the recovery key somewhere else.

With [OpenBao](openbao.md) the server needs the key that is stored there. Back up OpenBao as well, and read [Restore with OpenBao](#restore-with-openbao).

## Download a backup

Administrators find **Download encrypted backup** under **Settings → Security & vault**. The archive holds the ledger, the key file, and the restore steps. It stays encrypted and opens with the password that was valid at that time.

## Automatic backups

The server writes a backup every night at 02:15 and keeps the latest 14. This works with and without Docker, and nothing has to be installed. **Settings → Backups** shows the last result and the backups in the folder. There you can download one, write one at once, change the time and the number, or turn the automatic backups off. The time is in the time zone of the daily snapshot.

- **Folder:** `backups` next to the ledger, so `/data/backups` in the container and `/var/lib/kinworth/backups` for the service. `KINWORTH_BACKUP_DIR` sets another one, see [Another folder](#another-folder).
- **Content:** the same archive as the download. The server reads every archive again after writing it. With OpenBao, the credentials are not in it.
- **Space:** every backup is about as large as `kinworth.db`. A ledger of 5 MB therefore takes about 70 MB for 14 backups. While a backup is written, the server also needs room for one more copy next to the ledger.
- **Old backups** are only deleted after a new one was written. The server deletes nothing but its own files, `kinworth-backup-<time in UTC>.tar`.
- **While the ledger is locked**, there is no backup. The server makes up for it right after the unlock, when the newest backup is older than 26 hours.
- **After a failure**, the server tries again every hour until a backup works.
- **Without encryption:** with `KINWORTH_INSECURE_NO_AUTH` the ledger is not encrypted, and neither are its backups. If you encrypt the ledger later, delete the backups from before.

These backups are on the same disk as the ledger, so a broken disk takes both. Copy them to another device too, or use a folder on one. In Docker, you can copy them out while the server runs:

```bash
docker compose cp kinworth:/data/backups ./kinworth-backups
```

Set up [notifications](notifications.md) to hear about a failed backup.

### Another folder

With Docker, mount the folder and name it in `docker-compose.yml`. It has to belong to the user of the container, `sudo chown 999:999 /mnt/disk/kinworth`:

```yaml
    volumes:
      - kinworth-data:/data
      - /mnt/disk/kinworth:/backups
    environment:
      KINWORTH_BACKUP_DIR: /backups
```

As a service, create the folder on the mounted disk. It has to belong to the user of the service:

```bash
sudo mkdir -p /mnt/disk/kinworth
sudo chown kinworth: /mnt/disk/kinworth
```

Set `KINWORTH_BACKUP_DIR=/mnt/disk/kinworth` in `/etc/kinworth.env`. The service may only write to `/var/lib/kinworth`, so allow the folder as well. Run `sudo systemctl edit kinworth` and add:

```ini
[Service]
ReadWritePaths=-/mnt/disk/kinworth
```

Then run `sudo systemctl restart kinworth`. Keep the `-` before the path. With it, the server also starts when the disk is missing, and reports that the backup failed. Without it, the server does not start at all. Once the disk is back, restart the service.

### The backup script

On a server without Docker, the installer also puts a script in place. It copies the ledger without its key, so it works while the ledger is locked. The installer runs it before an upgrade.

```bash
sudo -u kinworth /opt/kinworth/backup-sqlite.sh
```

It writes a dated folder to `/var/lib/kinworth/backups` and keeps the latest 14 of these. If you run it from cron, you can remove that entry or turn the automatic backups off. Both together do no harm. [Configuration](configuration.md#backup-script) lists the settings.

### Copy the whole volume

To keep everything, also the credentials for OpenBao, stop the container for a moment and copy the volume:

```bash
docker compose stop
docker compose cp kinworth:/data "./kinworth-backup-$(date +%F)"
docker compose start
```

Use a new folder for every copy.

## Restore

1. Stop the server.
2. Delete `kinworth.db-wal` and `kinworth.db-shm` in the data folder. They belong to the ledger you replace.
3. Extract the archive if the backup is a `.tar` file, with `tar -xf <archive> -C <backup folder>`. Copy all files of one backup into the data folder. If the backup has a `kinworth.db-wal`, it belongs there too.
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

- **The archive**, downloaded or automatic, contains this file without the credentials. Before you start the server, add the one that belongs to `"auth_mode"` to the file: `"secret_id"` for `approle`, or `"token"` for `token`.
- **The backup script** leaves the file out because it holds credentials. Keep a copy of it in a safe place, for example in your password manager, and put it back with the other files.

If the server had a household password before it used OpenBao, the last one and its recovery key still open every backup. To sign in with it, leave `kinworth.openbao.json` out of what you restore, and delete the one in the data folder before you start the server. Otherwise the server still waits for OpenBao and refuses the password. As a service:

```bash
sudo rm -f /var/lib/kinworth/kinworth.openbao.json
```

With Docker:

```bash
docker run --rm --user root \
  --volumes-from "$(docker compose ps -aq kinworth)" \
  debian:bookworm-slim \
  rm -f /data/kinworth.openbao.json
```

The OpenBao variables in the environment can stay. Without this file they do not switch OpenBao on.

## Go back to an earlier version

An upgrade can change the ledger file, and an older server refuses a newer ledger. Before such a change the server keeps a copy of the old ledger next to it, named `kinworth.db.before-upgrade`. To go back:

1. Stop the server and install the earlier version.
2. Replace `kinworth.db` with the copy, and delete `kinworth.db-wal` and `kinworth.db-shm`.
3. Start the server. Entries made since the upgrade are lost.

The next upgrade that changes the file replaces the copy.
