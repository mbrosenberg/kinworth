# Audit log

Kinworth records who signs in, who changes users or settings, and who downloads a backup or an export. Administrators read the log under **Settings → Audit log**. It is stored in the encrypted ledger, and the server writes every event to its own log as well.

## What is recorded

| Code | Event |
| --- | --- |
| `setup_completed` | First setup. It also signs the administrator in. |
| `sign_in` | Sign-in with a password, the household password, or SSO |
| `sign_in_blocked` | Attempt while the sign-in was blocked after too many wrong passwords |
| `sign_out` | Sign-out |
| `ledger_unlocked`, `ledger_locked` | The ledger was opened or locked. OpenBao does this without a user. If somebody asked for it on the sign-in page, the user is `unknown`. |
| `password_changed` | The household password was changed |
| `password_reset` | An administrator set the password of a user |
| `recovery_key_used` | The recovery key set a new household password. It also signs the administrator in. |
| `user_created`, `user_changed`, `user_deleted` | Users, also when SSO created or changed them |
| `sso_session_ended` | The [check of open sessions](sign-in.md#open-sessions) signed a person out. The reason is `refused` by the provider, `no_group`, or `not_allowed`, because the user in Kinworth is inactive or no longer linked. |
| `sso_provider_saved`, `sso_provider_removed` | The identity provider in the settings |
| `settings_changed` | Automation, automatic backups, notifications, and the switch and the name of SSO |
| `openbao_enabled`, `openbao_disabled` | Change of the key management |
| `backup_created` | A backup was written to the backup folder. Every night the server does this without a user. |
| `backup_downloaded` | An administrator downloaded a backup |
| `data_exported` | Somebody downloaded a CSV file with data from the ledger |
| `statement_imported`, `history_imported` | Import of a file |
| `account_deleted` | An account was deleted, alone or with its institution |

Every entry has the time in UTC, the user, and the result. It also has the address of the connection, unless the server or the identity provider caused it. Some have a target, such as the changed user, and a short detail. `outcome` is `success` or `failure`. Failures are recorded for sign-ins, the setup code, the recovery key, a change of the household password, OpenBao, and backups. Other changes are only recorded when they worked.

- **Changed fields** are named. The role, the sign-in method, and simple settings also show the old and the new value. Secrets and email addresses are never shown.
- **Ordinary entries** in the ledger, such as a balance or an expense, are not recorded.
- **A failed sign-in** shows the username only if a user has it. Otherwise it says `unknown`, because people type passwords into the wrong field by mistake. While the ledger is locked, the server does not know the users, so it always says `unknown`.
- **The reason** of a failed SSO sign-in is one of `unauthorized`, `provider`, `invalid_state`, `invalid_request`, `disabled`, or `vault_locked`. It is also recorded when the visit to the provider could not even start. More about it is in the server log.

## Address

`client` is the address of the connection. Behind a proxy, this is the address of the proxy. `forwarded_for` is the last address in the `X-Forwarded-For` header, which the nearest proxy adds. Trust it only when `client` is your proxy. Anyone who reaches the server directly can send any address in this header.

With Docker, `client` can also be the gateway of the Docker network.

## How long entries are kept

Entries are kept for 365 days, and at most 20,000 of them.

- **One kind of entry** has the same event, result, and user. Only the newest 500 of each kind are kept. So many imports or failed sign-ins cannot push out a role change or a backup. They can push out older entries of their own kind.
- **The same failure more than ten times in a minute** fills the ledger no further. When the minute is over, one more entry says in `skipped` how many were left out. The server log has every one of them, each with its address.

While the ledger is locked, up to 200 events wait in memory. They are stored when somebody unlocks it. A restart before that loses them, and the last `skipped` count, but not their lines in the server log.

Nobody can change or delete entries in the dashboard. Someone with the data folder and the key can. If you need a log that an administrator of the server cannot change, forward it to another machine.

## Forward it to a SIEM

Set `KINWORTH_LOG_FORMAT` to `json`. The server then writes one JSON object per line. Audit events have the `target` `audit`, and they are written at any `RUST_LOG` level.

```json
{"timestamp":"2026-03-01T18:04:27.873408Z","level":"INFO","fields":{"message":"audit event","action":"sign_in","outcome":"failure","actor":"person-a","client":"172.18.0.2","forwarded_for":"203.0.113.9","detail":"method=password, reason=invalid_password"},"target":"audit"}
```

A field without a value is left out. An event without `actor` is something the server did by itself, or that SSO changed. Names from the ledger, such as the one of a deleted account, are only in the ledger, because the server log is not encrypted. It does contain usernames and addresses, so protect the place you send it to.

With Docker, use a collector that reads container logs, such as Vector, Fluent Bit, or Grafana Alloy. Let it parse every line as JSON and keep the ones with the `target` `audit`. This command shows the same events:

```bash
docker compose logs --no-log-prefix --follow kinworth | jq -c 'select(.target == "audit")'
```

Docker keeps container logs without a limit by default. Anyone who can reach the server can cause lines, so set `max-size` and `max-file` for the `json-file` log driver.

As a service, the lines are in the journal: `journalctl -u kinworth -o cat`.

Useful alerts are `sign_in_blocked`, `recovery_key_used`, `backup_downloaded`, `data_exported`, `sso_session_ended`, and `user_changed` with `role=member->admin`.

## API

`GET /api/admin/audit?limit=50` returns the newest entries to an administrator, at most 200 at once. Pass `nextBefore` of the answer as `before` to get the next page.
