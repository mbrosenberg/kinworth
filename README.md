<p align="center">
  <img src="apps/web/public/icon.svg" width="96" alt="">
</p>

<h1 align="center">Kinworth</h1>

<p align="center">Your household's net worth, cash flow, and plans, on your own server.</p>

<p align="center">
  <a href="../../actions/workflows/ci.yml"><img src="../../actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="../../actions/workflows/audit.yml"><img src="../../actions/workflows/audit.yml/badge.svg?branch=main" alt="Dependency audit"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-047857" alt="License: Apache 2.0"></a>
  <a href="rust-toolchain.toml"><img src="https://img.shields.io/badge/rust-1.100.1-b45309" alt="Rust 1.100.1"></a>
  <a href="apps/web"><img src="https://img.shields.io/badge/react-19-0284c7" alt="React 19"></a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/wealth-dark.png">
  <img src="docs/images/wealth-light.png" alt="The wealth view: net worth over time, and its split into free investments, pillar 3a, pillar 2, cash, and property">
</picture>

Kinworth is a self-hosted ledger for one household. It runs on a Raspberry Pi or any small server, keeps everything in one encrypted file, and opens in the browser on a phone or a laptop. It is made for Switzerland: amounts are reported in CHF, and the pension pillars and the mortgage rules are built in.

## What it does

- **Wealth.** Bank accounts, depots, crypto, property, and debt in one total. The chart starts on the first day an amount is known, and it says when something is missing.
- **Analysis.** The return of your depots next to the world index, the split into asset classes next to your target, and what funds and trades cost.
- **Cash flow.** Income, taxes, expenses, and savings per person and for the household, with your own categories.
- **Mortgage.** The highest price you can afford under the usual Swiss rules, what is left after the purchase, and from when a desired price is possible with what you save.
- **Planning.** Saving goals tied to an account and whether you are on track, the income after work at 63, 65, and 67 next to what you spend today, gaps in pillar 3a, and a projection over 1 to 20 years.
- **People.** Each account belongs to a person or to the household, and every view can show one person.
- **English and German**, light and dark, desktop and phone.

Kinworth never invents a number. A price or an exchange rate that is not known stays missing, and the screen shows what to fix.

## Your data stays with you

- The ledger is encrypted with AES-256 (SQLCipher). The key is protected by your household password and a recovery key, or it lives in [OpenBao](docs/openbao.md).
- There is no account, no cloud, no telemetry, and no API key.
- The server asks public price services for quotes. They see the ISIN or the coin and your IP address, never an amount or a name. [Prices](docs/prices.md#what-leaves-your-server) lists every service.

## Quick start

You need Docker with the Compose plugin. The first build takes a while on a Raspberry Pi.

```bash
git clone <address of this repository> kinworth
cd kinworth
docker compose up --build --detach
docker compose logs kinworth
```

1. Copy the setup code from the log.
2. Open `http://<address of the server>:8080`, enter the code, and choose a household password.
3. Store the recovery key apart from the password. It is shown only once.
4. Open **Manage** in the profile menu and add your first bank or broker.

> [!IMPORTANT]
> Keep port 8080 off the public internet. Use a VPN or an HTTPS proxy to reach the server from outside, as described under [Remote access](docs/install.md#remote-access).

To install without Docker, see [Installation](docs/install.md).

## What you can bring in

| Source | How |
| --- | --- |
| Investment depots | [CSV template](docs/import.md) with your transactions |
| Bank accounts | Balances by hand, with a date, in any currency |
| Crypto | Quantity by hand, price from public sources |
| Pillar 2 | One value per year from your pension certificate |
| Property, other assets, debt | By hand |
| Net worth of earlier years | CSV with one total per date |

An importer for your broker's export is a good first contribution. [Contributing](CONTRIBUTING.md) explains how.

## Documentation

| Page | Content |
| --- | --- |
| [Installation](docs/install.md) | Docker, Raspberry Pi, upgrade, remote access, troubleshooting |
| [Configuration](docs/configuration.md) | Every setting and its default |
| [Audit log](docs/audit-log.md) | Who signed in and what changed, also for a SIEM |
| [Backup and restore](docs/backup.md) | What to keep, and how to get it back |
| [Notifications](docs/notifications.md) | A message when a backup, a snapshot, or a price update fails |
| [Sign-in](docs/sign-in.md) | Passwords, users, and single sign-on |
| [OpenBao](docs/openbao.md) | Unlock the ledger without a password after a restart |
| [Import](docs/import.md) | File formats and duplicates |
| [Export](docs/export.md) | Your data as CSV files |
| [Prices and history](docs/prices.md) | Where the numbers come from |
| [Database](docs/database.md) | Schema versions and upgrades |
| [Development](docs/development.md) | Architecture, tests, command line, and releases |

## Contributing

Bug reports, translations, and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), and never post real financial data. Please report a vulnerability in private, as described in [SECURITY.md](SECURITY.md). Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md).

## License

[Apache License 2.0](LICENSE). All figures are for information only. They are not financial, tax, or legal advice. Kinworth is not affiliated with any bank, broker, or data provider named here.
