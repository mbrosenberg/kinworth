# Installation

Kinworth is one server program with the dashboard next to it. It needs little memory and runs well on a Raspberry Pi 4.

## Docker

```bash
git clone <address of this repository> kinworth
cd kinworth
docker compose up --build --detach
```

`docker-compose.yml` publishes port 8080 and keeps the ledger in the volume `kinworth-data`. Recreating the container does not touch the volume. The process runs as user `999:999`, the same numeric owner as before, so an existing volume stays writable. The image has no shell. Change settings in the `environment` section; [Configuration](configuration.md) lists them.

A release also publishes an image for `amd64` and `arm64` to the GitHub container registry of this repository. To use it, replace `build: .` with `image: ghcr.io/<owner>/<repository>:<tag>`.

**Upgrade:** make a [backup](backup.md), then:

```bash
git pull
docker compose up --build --detach
```

With the published image, set the new tag in `docker-compose.yml` instead and run `docker compose pull && docker compose up --detach`.

## Raspberry Pi without Docker

A release contains a program for 64-bit Raspberry Pi OS that needs neither Rust nor Node.js. Clone the repository on the Pi and run the installer from there:

```bash
sudo ./deploy/install-release.sh            # latest release
sudo ./deploy/install-release.sh v1.2.3     # a certain release
```

It checks the download against its checksum, backs up an existing ledger, installs the files, starts the service `kinworth`, and waits until the server answers. For a private repository, sign in first with `sudo gh auth login`, or pass a token. Do not type it into the command itself, because other users of the machine can see that:

```bash
read -rs GITHUB_TOKEN && export GITHUB_TOKEN    # paste the token and press Enter
sudo --preserve-env=GITHUB_TOKEN ./deploy/install-release.sh
unset GITHUB_TOKEN
```

| Path | Content |
| --- | --- |
| `/usr/local/bin/kinworth-server` | Server |
| `/opt/kinworth` | Dashboard, backup script, and installer |
| `/var/lib/kinworth` | Ledger, key file, and backups |
| `/etc/kinworth.env` | Your settings, if you create it |

**Upgrade:** run the same command again. The installer replaces the service file, so keep your own settings in `/etc/kinworth.env`, one `NAME=value` per line. If it holds a secret, protect it with `sudo chmod 600 /etc/kinworth.env`. Restart with `sudo systemctl restart kinworth`.

## Verify a release

Every release is signed by the release workflow of this repository. The signature proves that a file or an image was built there and not changed since. To check it, you need the [GitHub CLI](https://cli.github.com), signed in with `gh auth login`.

```bash
gh release download v1.2.3 --repo <owner>/<repository>
gh attestation verify kinworth-1.2.3-linux-arm64.tar.gz --repo <owner>/<repository>

gh attestation verify oci://ghcr.io/<owner>/<repository>:v1.2.3 --repo <owner>/<repository>
```

A release also contains the list of all Rust and JavaScript packages behind it, `kinworth-1.2.3.spdx.json` (SPDX). The list is signed for the archive and for the image. To check that, add `--predicate-type https://spdx.dev/Document/v2.3` to the commands above.

The installer checks only the checksum, not the signature. Older releases have no signature.

## Build it yourself

You need Node.js 26, a C compiler, Perl, `make`, and `rustup`, which installs the pinned Rust version by itself.

```bash
(cd apps/web && npm ci && npm run build)
cargo build --release -p kinworth-server
./target/release/kinworth-server --db-path ./kinworth.db
```

To run it as a service:

```bash
sudo useradd --system --home /var/lib/kinworth --shell /usr/sbin/nologin kinworth
sudo mkdir -p /var/lib/kinworth /opt/kinworth/static
sudo cp target/release/kinworth-server /usr/local/bin/
sudo cp -R apps/web/dist/. /opt/kinworth/static/
sudo cp deploy/backup-sqlite.sh /opt/kinworth/
sudo cp deploy/kinworth.service /etc/systemd/system/
sudo chown -R kinworth: /var/lib/kinworth
sudo systemctl daemon-reload
sudo systemctl enable --now kinworth
```

## First start

The server writes a setup code to its log. It protects a new server from being claimed by someone else on the network.

```bash
docker compose logs kinworth                   # Docker
journalctl -u kinworth | grep "setup code"     # service
```

Open `http://<address of the server>:8080`, enter the code, and choose a household password with at least 10 characters. The recovery key appears once. Without the password and without the recovery key, nobody can open the ledger, and there is no way around it.

You are now signed in as `admin`. Add the other people under **Settings → Users & roles**.

## After a restart

The key lives in memory only, so the ledger is locked after every restart, and everyone has to sign in again. The first sign-in with a password unlocks it for all. [OpenBao](openbao.md) can do this without a person.

Until then the server fetches no prices, takes no snapshot, writes no backup, and sends no notifications.

## Remote access

The server speaks plain HTTP and is made for a trusted network. Never forward port 8080 from your router.

- **VPN.** Install Tailscale or WireGuard on the server and on your devices, and open the VPN address on port 8080.
- **HTTPS proxy.** Put Caddy, Traefik, or nginx in front. The proxy has to pass on the `Host` header and set `X-Forwarded-Proto: https`. The session cookie is then marked as secure, and single sign-on uses the right address. Over plain HTTP on another port than 80, the header must keep the port. In nginx, write `proxy_set_header Host $http_host;`, because `$host` drops the port. When the proxy runs on the same machine, close the port to everyone else: set `KINWORTH_BIND=127.0.0.1:8080` for the service, or change the port in `docker-compose.yml` to `"127.0.0.1:8080:8080"`. In a container, `KINWORTH_BIND` has to stay as it is.

With Caddy the whole configuration is:

```text
kinworth.example.com {
    reverse_proxy 127.0.0.1:8080
}
```

## Troubleshooting

| What you see | What to do |
| --- | --- |
| The setup code is not in the log | The code is written at every start until the setup is done. Restart the server and read the log again. |
| “Too many failed attempts” | Five wrong passwords block further attempts for up to 15 minutes. |
| The ledger is locked after a restart | This is by design, see [After a restart](#after-a-restart). |
| A position has no price | Open the position and set a ticker or a price by hand. See [Prices](prices.md). |
| The chart says **Total (incomplete)** for a day | An amount is not known for that day. The note under the chart names it. |
| The server does not start | Read the log. Settings are checked at the start, and the message names the wrong one. |
| The sign-in says “The local ledger could not be updated.”, and the log says “unsupported database schema version” | An older server does not open a newer ledger. See [Go back to an earlier version](backup.md#go-back-to-an-earlier-version). |
| “The server refused this request because it comes from another website.” | Open the dashboard under its own address. Behind a proxy, check that it passes on the `Host` header with its port (nginx: `$http_host`, not `$host`), see [Remote access](#remote-access). |
| You need more detail in the log | Set `RUST_LOG=debug` and restart. |

`kinworth-server --healthcheck` asks the running server for its state. Its exit code is 0 when the server answers.
