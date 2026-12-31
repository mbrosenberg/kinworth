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

The provider is stored in the encrypted ledger, and its secret is never shown again. If you change the issuer, the internal issuer, or the client ID, enter the secret again. A changed provider or changed groups sign out everyone who came in through SSO, except for you. Your own session has to pass the new groups at its next check, after up to 15 minutes. At another provider it is not checked and ends after 12 hours.

**With groups**, the identity provider decides at every sign-in and [while a session is open](#open-sessions). Someone in an admin group is an administrator, someone in a member group is a member, someone in a viewer group is a viewer, and everyone else is turned away, even with an existing user. With several groups, the strongest role counts. The last active administrator is never demoted. The provider has to send a `groups` claim with the names of the groups. In Keycloak, add a client scope named `groups` with a group mapper for that.

**With a list**, the allowed email addresses under **More settings** name the people. They become administrators at their first sign-in. An email address only counts when the provider sends `email_verified: true`. To remove a person, take them off the list, and then delete their user. The list only decides who gets a new user, so an existing user can still sign in without being on it. A deleted user who is still on the list comes back at the next sign-in.

### Users

You do not have to create anyone. A user appears at the first sign-in, with the name and the role from the provider. If you want to prepare a user, choose **SSO only** as the login. Kinworth links it to the account at the provider when this person first signs in:

- through the username, if groups decide who may sign in and the user has no email address,
- or through the email address, if the provider has verified it.

A prepared user gets the role that the groups say, whatever you chose. A prepared administrator is only linked by username when the provider's groups make this person an administrator too. To link an existing user with a password, choose **SSO + local** and enter the email address.

If you move to another provider, Kinworth links everyone again at their next sign-in, in the same two ways. Before you move, check that each user with **SSO + local** has the email address that the new provider confirms.

With [OpenBao](openbao.md), the household password does not open a session. While no administrator has a password, Kinworth then refuses to turn single sign-on off. It also refuses new groups that would no longer make you an administrator, because nobody could correct a mistyped group.

### Open sessions

A session lasts up to 30 days. If it ends while you use the dashboard, sign in again as the same user, and you are back on the same page. During that time, Kinworth asks the provider about every open SSO session again, about every 15 minutes. It uses the refresh token from the sign-in, which it only keeps in memory. Sessions that were opened with a password are not checked, not even those of users with **SSO + local**.

| Answer of the provider | What happens |
| --- | --- |
| The person is in none of the groups any more | All SSO sessions of this person end. |
| The person is in another group | The role changes. The last active administrator stays one. |
| The account is disabled or deleted, or the provider has withdrawn the access | The session ends. If it is the person's latest sign-in, all their other SSO sessions end too. |
| No answer, or the client is rejected | The session goes on, but ends after 24 hours without a confirmation. |
| The provider gave no refresh token | The session ends 12 hours after the sign-in. Signing in again is one click. |

With a list of email addresses, it is enough that the provider still accepts the refresh token.

While single sign-on is turned off, Kinworth asks nobody and changes no role. The open sessions then end after 24 hours at the latest, and those without a refresh token after 12.

Kinworth asks for the scope `offline_access` at the sign-in if the provider lists it, except at Keycloak. With it, the check keeps working after the browser session at the provider has ended. The provider may ask for consent once more. If it refuses the scope, Kinworth signs in without it.

Signing out at the provider alone therefore does not end the session in Kinworth: to end it, disable the user or remove them from the groups there, or sign out in Kinworth.

| Provider | What to do |
| --- | --- |
| Pocket ID | Nothing. Leave `offline_access` selected when Pocket ID asks for consent. Without it, the session ends with the one in Pocket ID, which can be after 20 minutes without using it. |
| Keycloak | Nothing. Kinworth never asks for the scope there, because Keycloak would keep an offline session after the sign-out. The session in Kinworth ends with the one in Keycloak, by default after 10 hours at the latest. |
| Authentik | Add the scope mapping `offline_access` to the provider. |
| Authelia | Add the scope `offline_access` and the grant type `refresh_token` to the client. |
| Dex | Nothing, if the connector supports refresh tokens. |

Every sign-in is checked by itself. Dex is different, because it keeps only one refresh token for each person and client. There, a sign-in on a second device replaces the token of the first, and both sessions then depend on the same check: they go on together, and they end together. Kinworth recognizes Dex by the addresses of its endpoints. At every other provider, a refused token always ends its session, even if the person has signed in again on another device since.

Know the limits:

- A removed right takes effect after up to 15 minutes. Delete the user in Kinworth to sign them out at once.
- At Dex, give each Kinworth server a client of its own. A sign-in at one would otherwise end the sessions at the other.
- Kinworth only learns what the provider says. Dex, for example, repeats the groups of the last sign-in with some connectors, or when its own sessions are turned on.
- Kinworth does not withdraw the refresh token at the provider when somebody signs out. It only forgets it.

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
