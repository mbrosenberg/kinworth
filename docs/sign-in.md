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
| Viewer | See the ledger, and nothing else |

Everyone who can sign in sees the whole household. The person filter is a view and not a permission.

A viewer cannot import, update prices, lock the vault, or change the household password. The server refuses every request that would change something, whatever the browser shows. Do not give a viewer the household password: it opens the ledger as the administrator.

The [audit log](audit-log.md) shows administrators who signed in and who changed a user.

After a restart the ledger is locked. A user with a password can only sign in once somebody has unlocked it with the household password.

## Single sign-on

Kinworth supports OpenID Connect, for example with Pocket ID, Keycloak, Authentik, Authelia, or Dex. Passwords keep working next to it.

1. Open **Settings → SSO / OIDC**. It shows the callback address. Register a client with it at your identity provider. The client has to send its secret in the request body (`client_secret_post`), and ID tokens have to be signed with RS256.
2. Enter the issuer, the client ID, and the client secret.
3. Enter the groups whose members may sign in. Kinworth does not store a provider without groups or a list, because every account at the provider could sign in otherwise.
4. Choose **Test connection**, then **Save**. The button appears on the sign-in card at once.

The provider is stored in the encrypted ledger, and its secret is never shown again. If you change the issuer, the internal issuer, or the client ID, enter the secret again. A changed provider or changed groups sign out everyone who came in through SSO, except for you.

**With groups**, the identity provider decides at every sign-in. Someone in an admin group is an administrator, someone in a member group is a member, someone in a viewer group is a viewer, and everyone else is turned away, even with an existing user. With several groups, the strongest role counts. The last active administrator is never demoted. The provider has to send a `groups` claim with the names of the groups. In Keycloak, add a client scope named `groups` with a group mapper for that.

**With a list**, the allowed email addresses under **More settings** name the people. They become administrators at their first sign-in. An email address only counts when the provider sends `email_verified: true`. To remove a person, take them off the list, and then delete their user. The list only decides who gets a new user, so an existing user can still sign in without being on it. A deleted user who is still on the list comes back at the next sign-in.

### Users

You do not have to create anyone. A user appears at the first sign-in, with the name and the role from the provider. If you want to prepare a user, choose **SSO only** as the login. Kinworth links it to the account at the provider when this person first signs in:

- through the username, if groups decide who may sign in and the user has no email address,
- or through the email address, if the provider has verified it.

A prepared user gets the role that the groups say, whatever you chose. A prepared administrator is only linked by username when the provider's groups make this person an administrator too. To link an existing user with a password, choose **SSO + local** and enter the email address.

Kinworth asks the provider when somebody signs in, and not in between. So a person who leaves a group keeps an open session until it ends. Delete the user in Kinworth to sign them out at once.

If you move to another provider, Kinworth links everyone again at their next sign-in, in the same two ways. Before you move, check that each user with **SSO + local** has the email address that the new provider confirms.

With [OpenBao](openbao.md), the household password does not open a session. Kinworth then refuses to turn single sign-on off while no administrator has a password.

### After a restart

Single sign-on cannot unlock the ledger. After a restart, the button appears once somebody has unlocked the ledger with the household password, or [OpenBao](openbao.md) has done it.

### Set it with the environment

Environment variables win over the settings, which then only show the provider. They fit a server that is set up by a script:

```yaml
KINWORTH_OIDC_ISSUER_URL: "https://idp.example.com"
KINWORTH_OIDC_CLIENT_ID: "kinworth"
KINWORTH_OIDC_CLIENT_SECRET: "<secret>"
KINWORTH_OIDC_ADMIN_GROUPS: "kinworth-admins"
KINWORTH_OIDC_MEMBER_GROUPS: "kinworth-users"
KINWORTH_OIDC_VIEWER_GROUPS: "kinworth-viewers"
```

The server does not start with an incomplete set. If the ledger already existed, turn on **Enable SSO sign-in** under **Settings → SSO / OIDC** as well. [Configuration](configuration.md#single-sign-on) lists all variables.

If the server reaches the provider under another address than the browser, for example inside a Docker network, set the internal issuer as well. Behind an HTTPS proxy, read [Remote access](install.md#remote-access).
