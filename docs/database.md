# Database

The ledger is one SQLite file, encrypted with SQLCipher once the household password is set. Amounts are exact decimal text, never floating point.

A ledger of any earlier version opens in place. The migration runs on open, is safe to repeat, and removes no accounts, balances, transactions, snapshots, or cached prices. A ledger of a newer version is refused.

Before a migration, the server writes a copy of the old ledger to `kinworth.db.before-upgrade`. It stays encrypted with the same key. [Go back to an earlier version](backup.md#go-back-to-an-earlier-version) shows how to use it.

## Schema versions

| Version | Change |
| --- | --- |
| 8 | Adds `family_members`, owner assignment on accounts and crypto holdings, and `manual_items` for Pillar 2, real estate, other assets, mortgages, and other debt. |
| 9 | Adds `member_incomes` and `recurring_expenses`. |
| 10 | Adds `isin_aliases` so a retired fund ISIN can be merged into its successor without rewriting imported transactions. |
| 11 | Adds editable account display names, categories, and an optional institution on accounts, crypto holdings, and manual items, so each person can keep several portfolios at the same bank or broker. |
| 12 | Stores household and per-person net-worth snapshots so the Wealth person filter can show one member's history. |
| 13 | Adds pillar amounts, monthly check-in flags, and a snapshot source on those rows. |
| 14 | Adds a first-class `institutions` table and links each account through `accounts.institution_id`. Existing databases migrate in place: distinct stored institution names become institution rows, and every account, balance, position, transaction, and setting stays intact. A new SQLite file starts with zero institutions and zero accounts. |
| 15 | Stores only the pillar in `accounts.category` and turns each crypto wallet into an `accounts` row of kind `crypto`, linked from `crypto_holdings.account_id`. The migration moves the former bank-account category `cash` to `free_assets`. It groups existing coins by wallet name, owner, and institution, so a wallet name that two people shared becomes one wallet per person. Amounts are exact `Decimal` text. |
| 16 | Adds `historical_security_prices` and `historical_fx_rates` so depot history can replay broker transactions against cached daily closes. |
| 17 | Adds `pillar2_annual_entries` with one CHF value per Pillar 2 account and calendar year. The highest stored year is that account's current value, and cash on the same account is not counted twice. |
| 18 | Adds `historical_security_series` so incremental history refreshes stay on the Yahoo listing that supplied the stored closes. |
| 19 | Adds `monthly_allowance` on `member_incomes`, a unified `cashflow_categories` table for expense and saving categories, and `recurring_savings` with optional per-person splits. Existing schema v16 files, and older ones, migrate in place and keep every stored row. |
| 20 | Adds `users` and `app_settings`. Existing encrypted ledgers migrate in place. After the vault is unlocked, an empty `users` table is seeded with the break-glass administrator `admin`. |
| 21 | Makes tax a first-class cash-flow kind. Existing `Steuern` categories and their entries move in place from savings or expenses, and a default tax category is seeded when none exists. |
| 22 | Adds `account_cash_history` with dated balances per account and currency, and `historical_coverage`, which records how far back each cached series was requested. Each current balance becomes the first entry, dated to the day it was last changed. |
| 23 | Removes the cached daily closes in pounds once. Earlier builds divided all of them by 100, also those quoted in pounds. The next refresh of the depot history fetches them again. |
| 24 | Accepts the role `viewer`. The `users` table is rebuilt for that, and every user is copied unchanged with its password, its SSO link, and its dates. |
| 25 | Adds `created_at` to `pillar2_annual_entries`. It keeps the day a value was first entered, so a later correction does not remove the value from the earlier part of the wealth chart. Existing rows take the day of their last change, the only one the ledger knows. |
| 26 | Adds `saving_goals`, `pension_plans`, and `pillar3a_payments` for the planning page. They hold plans and never change a total. Deleting an account keeps its goal, and the goals of a deleted person move to the joint owner. |
| 27 | Adds `security_profiles` with the asset class and the yearly costs of a security, and `allocation_targets` with the target of the household. They hold no amounts and never change a total. |

## Upgrades that are not tied to a version

Some upgrades run each time a ledger is opened, check the stored shape or data first, and do nothing once the file is current. None of them removes a row.

- The ledger file switches to write-ahead logging.
- The table `audit_log` for the [audit log](audit-log.md) is added with the first event. An older server ignores it.
- `crypto_holdings` is unique per wallet, symbol, and owner, so two family members can hold the same coin in a wallet with the same name. A table with the older rule, one row per wallet and symbol, is rebuilt in place.
- Transaction hashes written by an earlier build are rewritten in the current `v2:` form from the stored fields. Without this, re-importing a statement would insert every trade again. If two stored rows now describe the same trade, both stay.
