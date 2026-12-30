# Notifications

The server can tell you when something needs attention. It sends a short message to [ntfy](https://ntfy.sh) or to a webhook. Administrators set this up under **Settings → Notifications**.

| Message | When |
| --- | --- |
| Backup failed | The last automatic backup or **Back up now** failed. |
| No recent backup | The newest backup is older than 48 hours. |
| Daily snapshot missing | The last scheduled day has no snapshot, because the server was off or locked, or because no value could be recorded. |
| Prices are out of date | Three automatic price updates in a row failed. |

Each problem is reported once, then about once a day while it lasts. When it is solved, you get one more message. A job that is switched off reports nothing.

A price update counts as failed when most prices or all exchange rates are missing. A single security without a price does not count. The dashboard shows it.

The messages are fixed English texts. They hold no amounts, no names, and nothing else from your ledger. The receiver still sees that you use Kinworth, and the IP address of your server.

## ntfy

1. Choose a topic. On a public server such as `ntfy.sh`, everyone who knows the name can read it, so take one that nobody guesses.
2. Subscribe to it in the ntfy app.
3. Open **Settings → Notifications**, choose **ntfy**, and enter the address with the topic, for example `https://ntfy.example.com/kinworth-7f3k9q`.
4. If the topic is protected, enter an access token (`tk_...`) of a user who may write to it.
5. Choose **Send test message**, then **Save**.

Problems arrive with high priority, everything else with the default one.

## Webhook

The server sends a `POST` with JSON to the address. With a token, it adds the header `Authorization: Bearer <token>`.

```json
{
  "app": "kinworth",
  "event": "backup_failed",
  "severity": "warning",
  "title": "Kinworth: backup failed",
  "message": "The last backup failed. The reason is under Settings > Backups.",
  "at": "2024-06-01T00:15:32Z"
}
```

The events are `backup_failed`, `backup_overdue`, `snapshot_missed`, and `prices_failed`, with the severity `warning`. The message about the solution has `_resolved` at the end of the event, and the severity `info`. The test message is `test`.

Any answer with a status from 200 to 299 counts as delivered. The server follows no redirects and waits at most 10 seconds.

## Good to know

- **Locked ledger:** the address and the token are stored in the encrypted ledger. After a restart the server cannot send anything until somebody has unlocked the ledger, or [OpenBao](openbao.md) has done it. The server cannot tell you that it is off or locked. Use a monitor that checks `/api/health` for that.
- **Token:** it is never shown again. If you change the address, enter the token again.
- **Failed delivery:** the server writes it to the log and tries again, after a minute at first and later once an hour. The settings show it too.
