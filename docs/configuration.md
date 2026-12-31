# Configuration

Every setting is an environment variable, and most also have a flag. `kinworth-server --help` prints those. `RUST_LOG`, the OpenBao settings, and the settings of the backup script are variables only.

- **Docker:** `environment` in `docker-compose.yml`
- **Service:** `/etc/kinworth.env`, one `NAME=value` per line

## Server

| Variable | Default | Meaning |
| --- | --- | --- |
| `KINWORTH_DB_PATH` | `./kinworth.db` | Ledger file. The key file and the OpenBao settings are kept next to it. |
| `KINWORTH_BIND` | `0.0.0.0:8080` | Address and port |
| `KINWORTH_STATIC_DIR` | `apps/web/dist` | Folder with the built dashboard |
| `KINWORTH_SETUP_CODE` | random | Code for the first setup, at least 8 letters or digits. A random code is written to the log. |
| `RUST_LOG` | `info` | Detail of the log, for example `debug`. Audit events are always written. |
| `KINWORTH_LOG_FORMAT` | `text` | `json` writes one JSON object per line, for a log collector. See [Audit log](audit-log.md#forward-it-to-a-siem). |
| `KINWORTH_INSECURE_NO_AUTH` | `false` | Opens an unencrypted ledger without any sign-in. For automated tests only. |

The container image and the service file already set the first three.

## Automation

These variables set the **starting values**. Once the ledger has been opened for the first time, the values under **Settings → Automation** count, and a later change of the variable has no effect.

| Variable | Default | Meaning |
| --- | --- | --- |
| `KINWORTH_REFRESH_INTERVAL_HOURS` | `0` | Hours between two price updates, at most 168. With `0`, prices are only updated right before the daily snapshot. `docker-compose.yml` sets 24. |
| `KINWORTH_SNAPSHOT_ENABLED` | `true` | Store the net worth once a day |
| `KINWORTH_SNAPSHOT_TIME` | `22:30` | Time of the snapshot |
| `KINWORTH_SNAPSHOT_TZ` | `Europe/Zurich` | Time zone of the snapshot and of its date |

To stay fully offline, set the hours to 0 and turn the daily snapshot off.

## Backups

The server reads the folder at every start. The other three are **starting values** as well. Later the values under **Settings → Backups** count. [Backup and restore](backup.md#automatic-backups) explains them.

| Variable | Default | Meaning |
| --- | --- | --- |
| `KINWORTH_BACKUP_DIR` | `backups` next to the ledger | Folder for the automatic backups |
| `KINWORTH_BACKUP_ENABLED` | `true` | Write a backup every day |
| `KINWORTH_BACKUP_TIME` | `02:15` | Time of the backup, in the time zone of the snapshot |
| `KINWORTH_BACKUP_KEEP` | `14` | Number of backups to keep, at most 365 |

[Notifications](notifications.md) have no variables. They are only set in the settings.

## Single sign-on

You can enter the identity provider under **Settings → SSO / OIDC** instead, and then need none of these. [Sign-in](sign-in.md#single-sign-on) explains how they work together. With an issuer in the environment, all of them come from there. They are read at every start, except for the name and the switch in the settings, which are starting values like the ones above.

| Variable | Default | Meaning |
| --- | --- | --- |
| `KINWORTH_OIDC_ISSUER_URL` | unset | Address of the identity provider. Unset leaves it to the settings. |
| `KINWORTH_OIDC_INTERNAL_ISSUER_URL` | issuer | Address the server uses, when it differs from the one the browser uses |
| `KINWORTH_OIDC_CLIENT_ID` | unset | Required with an issuer |
| `KINWORTH_OIDC_CLIENT_SECRET` | unset | Required with an issuer |
| `KINWORTH_OIDC_PROVIDER_NAME` | `SSO` | Name on the button, at most 40 characters |
| `KINWORTH_OIDC_ADMIN_GROUPS` | unset | Groups that become administrators, separated by commas |
| `KINWORTH_OIDC_MEMBER_GROUPS` | unset | Groups that become members |
| `KINWORTH_OIDC_VIEWER_GROUPS` | unset | Groups that become viewers, who can only read |
| `KINWORTH_OIDC_ALLOWED_SUBJECTS` | unset | Allowed `sub` values, when no groups are used |
| `KINWORTH_OIDC_ALLOWED_EMAILS` | unset | Allowed verified email addresses, when no groups are used |
| `KINWORTH_OIDC_SCOPES` | `openid profile email groups` | Requested scopes. Kinworth adds `offline_access` if the provider lists it, except at Keycloak, see [Open sessions](sign-in.md#open-sessions). |

## OpenBao

[OpenBao](openbao.md) explains the setup. A live environment variable wins over the value stored in `kinworth.openbao.json`, so a rotated credential can take effect on restart. `KINWORTH_OPENBAO_*` wins over the matching standard name. An unset or empty prefixed variable falls back to the standard name.

| Variable | Default | Meaning |
| --- | --- | --- |
| `KINWORTH_OPENBAO_ADDR` | unset | Address of OpenBao. Falls back to `OPENBAO_ADDR`. |
| `KINWORTH_OPENBAO_ROLE_ID` | unset | AppRole role ID. Falls back to `OPENBAO_ROLE_ID`. |
| `KINWORTH_OPENBAO_SECRET_ID` | unset | AppRole secret ID. Falls back to `OPENBAO_SECRET_ID`. |
| `KINWORTH_OPENBAO_TOKEN` | unset | Token, instead of an AppRole. Falls back to `OPENBAO_TOKEN`. |
| `KINWORTH_OPENBAO_MOUNT` | `secret` | Mount of the KV version 2 engine |
| `KINWORTH_OPENBAO_SECRET_PATH` | `kinworth/vault-key` | Path of the key |

## Backup script

The script does not read `/etc/kinworth.env`. Set these in front of the command or in the crontab, together with `KINWORTH_DB_PATH` if your ledger is somewhere else.

| Variable | Default | Meaning |
| --- | --- | --- |
| `KINWORTH_BACKUP_DIR` | `/var/lib/kinworth/backups` | Folder for the copies. The server can use the same one. |
| `KINWORTH_BACKUP_KEEP` | `14` | Number of copies of the script to keep |

## Fixed limits

A password has at least 10 characters. Five wrong passwords block further attempts for up to 15 minutes. A session lasts 30 days, or until the server restarts. One through SSO [can end earlier](sign-in.md#open-sessions). An import file may have up to 8 MiB.
