# Security policy

## Supported versions

Only the latest release receives security fixes.

## Report a vulnerability

Please do not open a public issue. Use **Security → Report a vulnerability** in this repository, which opens a private advisory that only the maintainers can read.

Include the affected version, the steps to reproduce, and the impact you expect. Use made-up data only. You can expect a first answer within seven days. Once a fix is released, the advisory is published and credits you if you want.

## What the project protects

Kinworth runs on a home network for people who trust each other.

- The ledger is encrypted at rest with SQLCipher. The key is wrapped by the household password and a recovery key, or held by OpenBao.
- Only these API routes work without a session: health, setup, sign-in and sign-out, the reset with the recovery key, and the request to unlock with OpenBao.
- A stolen disk or backup without the password must not reveal the ledger.
- A website opened on a device in the same network must not be able to read or change the ledger. The server refuses every change that a page from another address asks for, also one on another subdomain or port of the same host.

## What it does not protect

- **Transport:** the server speaks plain HTTP. Use a VPN such as Tailscale or WireGuard, or put a TLS proxy in front. Never expose port 8080 to the internet.
- **A compromised host:** whoever controls the server while the vault is unlocked can read the ledger.
- **Members against each other:** the person filter is a view, not an access boundary. Everyone who can sign in sees the whole household.

Reports about these known limits are still welcome when you see a practical way to improve them.
