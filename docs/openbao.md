# OpenBao

After a restart somebody has to unlock the ledger with a password. If you run [OpenBao](https://openbao.org) or HashiCorp Vault, the server can fetch the key from there and unlock itself.

This is a trade: whoever controls the server and its OpenBao credentials can open the ledger. No household password unlocks the ledger in this mode, so **if OpenBao loses the key, you can lose the ledger**. Back up OpenBao.

## Prepare OpenBao

You need the KV engine version 2 and an AppRole whose policy covers one path:

```hcl
path "secret/data/kinworth/vault-key" {
  capabilities = ["create", "update", "read"]
}

# Lets Kinworth remove the key when you switch back to a password.
path "secret/metadata/kinworth/vault-key" {
  capabilities = ["delete"]
}
```

```bash
bao secrets enable -path=secret kv-v2      # unless this path exists already
bao policy write kinworth kinworth.hcl
bao auth enable approle
bao write auth/approle/role/kinworth token_policies=kinworth token_ttl=10m
bao read auth/approle/role/kinworth/role-id
bao write -force auth/approle/role/kinworth/secret-id
```

Use HTTPS for the address unless OpenBao runs on the same machine or in the same Docker network.

## Switch it on

- **New server:** set `KINWORTH_OPENBAO_ADDR`, `KINWORTH_OPENBAO_ROLE_ID`, and `KINWORTH_OPENBAO_SECRET_ID` before the first start. The standard names `OPENBAO_ADDR`, `OPENBAO_ROLE_ID`, and `OPENBAO_SECRET_ID` work as well when the prefixed variables are unset or empty. The setup then offers OpenBao. The password you choose there belongs to the user `admin` and does not unlock the ledger.
- **Existing server:** enter the values under **Settings → Security & vault**, test the connection, and switch. If the address and credentials are already in the environment, the form uses those values. Secret fields stay empty, and the API never returns the secret ID or token. The household password opens no session afterwards. So the switch is refused until an administrator has a password of their own, or SSO is on.

The values are stored in `kinworth.openbao.json` next to the ledger, readable only by the server. This file holds credentials. The downloaded and the automatic backups contain it without them, and the backup script leaves it out. A copy of the whole Docker volume does contain them. [Restore with OpenBao](backup.md#restore-with-openbao) says what to keep.

A `KINWORTH_OPENBAO_*` variable wins over the matching `OPENBAO_*` variable, and a live environment value wins over the value stored in `kinworth.openbao.json`. After an AppRole `secret_id` is rotated, put the new value in the environment and restart the server. The same applies to the address, role ID, and token. `KINWORTH_OPENBAO_MOUNT` and `KINWORTH_OPENBAO_SECRET_PATH` keep their defaults `secret` and `kinworth/vault-key`. If the environment sets the address, the mount, or the secret path, you cannot change that value in the settings.

The secret at this path may hold other fields, such as those of a platform that runs Kinworth. Kinworth only changes `vault_key` and `version` there.

Each server needs its own secret path. If the path already holds the key of another ledger, for example from an earlier installation, Kinworth asks before it replaces that key. Say yes only if no server needs it any more. The replaced key stays in OpenBao as an older version of the secret, as far as the KV engine keeps versions, until you switch back to a password.

If the first setup of a new server fails, Kinworth takes the new key out again. Older versions of the secret stay in OpenBao.

After a switch, the key file `kinworth.key.json` still holds the ledger key, wrapped with the last household password and recovery key. Both open this file and every backup, also the ones from after the switch. Keep both secret. They are also the way back if OpenBao loses the key: [restore](backup.md#restore-with-openbao) without `kinworth.openbao.json`, delete this file from the data folder as well, and sign in with that password. A server that used OpenBao from the start has no such password.

## Switch back

Choose **Switch to a local password** in the same place while the ledger is open. You set a new household password and get a new recovery key. The page shows it once, until you confirm that you stored it. The new password also becomes the password of the user `admin`. Every other session ends, so everyone else has to sign in again.

Kinworth then removes the key from OpenBao with all its versions. If the secret holds other fields, only the latest version loses the key, because the older ones belong to the others as well. The key opens the ledger, so remove these versions in OpenBao with `bao kv destroy`. A key that is not the one of this ledger stays.

## When OpenBao does not answer

The ledger stays locked while OpenBao is sealed or cannot be reached. Unseal it, then choose **Try OpenBao again** on the sign-in card.
