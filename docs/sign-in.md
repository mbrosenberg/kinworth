# Sign-in

## Household password

The first setup creates a random key that encrypts the ledger. The key is stored in `kinworth.key.json`, wrapped twice: once with the household password and once with the recovery key. Both use Argon2id and AES-256-GCM.

- **Change the password** under **Settings → Security & vault**, or under **Manage → Vault & security**. This wraps the key again, signs out every other session, and also changes the password of `admin`, unless `admin` was given its own.
- **Forgotten password:** choose **Forgot your password?** on the sign-in card and enter the recovery key. You get a new recovery key, and the old one stops working.
- **Lock vault** in the profile menu removes the key from memory and signs everyone out.

An older backup still opens with the password and the recovery key from its time.

## Users

Every person can have a user with a password of their own. Administrators add them under **Settings → Users & roles**.

| Role | May |
| --- | --- |
| Administrator | See and change the ledger, manage users, settings, key management, and backups |
| Member | See and change the ledger |

Everyone who can sign in sees the whole household. The person filter is a view and not a permission.

After a restart the ledger is locked. A user with a password can only sign in once somebody has unlocked it with the household password.

## Single sign-on

Kinworth supports OpenID Connect, for example with Dex, Keycloak, Authentik, or Authelia. Passwords keep working next to it.

1. Register a client at your identity provider with this callback address:

   ```text
   https://<address of kinworth>/api/auth/oidc/callback
   ```

   Without an HTTPS proxy it is `http://<address of the server>:8080/api/auth/oidc/callback`. The client has to send its secret in the request body (`client_secret_post`), and ID tokens have to be signed with RS256.

2. Set the issuer, the client ID, and the client secret.
3. Say who may sign in, with groups or with a list. The server does not start without one of them, because every account at the provider could sign in otherwise.
4. If the ledger already existed, turn on **Enable SSO sign-in** under **Settings → SSO / OIDC**.

```yaml
KINWORTH_OIDC_ISSUER_URL: "https://idp.example.com"
KINWORTH_OIDC_CLIENT_ID: "kinworth"
KINWORTH_OIDC_CLIENT_SECRET: "<secret>"
KINWORTH_OIDC_ADMIN_GROUPS: "kinworth-admins"
KINWORTH_OIDC_MEMBER_GROUPS: "kinworth-users"
```

**With groups**, the identity provider decides at every sign-in. Someone in an admin group is an administrator, someone in a member group is a member, and everyone else is turned away, even with an existing user. Users are created at their first sign-in. The last active administrator is never demoted. The provider has to send a `groups` claim. In Keycloak, add a client scope named `groups` with a group mapper for that.

**With a list**, `KINWORTH_OIDC_ALLOWED_SUBJECTS` or `KINWORTH_OIDC_ALLOWED_EMAILS` names the people. They become administrators at their first sign-in. An email address only counts when the provider sends `email_verified: true`. To remove a person, take them off the list, restart the server, and then disable or delete their user. The list only decides who gets a new user, so an existing user can still sign in without being on it. A deleted user who is still on the list comes back at the next sign-in.

Single sign-on cannot unlock the ledger. After a restart, the button appears once somebody has unlocked the ledger with the household password, or [OpenBao](openbao.md) has done it.

If the server reaches the provider under another address than the browser, for example inside a Docker network, set `KINWORTH_OIDC_INTERNAL_ISSUER_URL` as well. Behind an HTTPS proxy, read [Remote access](install.md#remote-access). [Configuration](configuration.md#single-sign-on) lists all settings.
