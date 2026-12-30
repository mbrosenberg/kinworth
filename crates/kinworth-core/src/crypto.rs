//! Crypto coins held inside crypto wallet accounts.
//!
//! A wallet is an `accounts` row with `kind = 'crypto'`. It carries the wallet
//! name, owner, and institution. Each coin links to its wallet through
//! `crypto_holdings.account_id`, and a wallet holds a symbol at most once.
//! Quantity and optional average buy price are stored as exact decimal text.
//! Live prices are cached separately under `CRYPTO:SYMBOL` in `market_prices`.
//!
//! `crypto_holdings` keeps its older `wallet_label`, `owner_id`, and
//! `institution` columns. The table is unique on `(wallet_label, symbol,
//! owner_id)`. `wallet_label` stores the wallet's account key and `owner_id`
//! the wallet's owner, so that rule is the same as one row per wallet and
//! symbol. Owner and institution are copied from the wallet on every write.
//! They are read back only for a coin whose wallet account is missing.

use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;

use crate::accounts::{
    account_id, create_account, get_ledger_account, insert_account, list_ledger_accounts,
    normalize_account_name, normalize_institution, AccountInput, LedgerAccount, NewAccount,
    CASH_ACCOUNT_BROKER, CATEGORY_FREE_ASSETS, CRYPTO_ACCOUNT_KIND,
};
use crate::currency::{normalize_crypto_symbol, normalize_currency};
use crate::db_util::{column_exists, parse_decimal, table_exists, timestamp};
use crate::decimal_util::canonical_decimal;
use crate::error::{Error, Result};
use crate::settings::DEFAULT_BASE_CURRENCY;
use crate::storage::atomically;

const CRYPTO_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS crypto_holdings (
    id INTEGER PRIMARY KEY,
    symbol TEXT NOT NULL,
    name TEXT NOT NULL,
    quantity TEXT NOT NULL,
    avg_buy_price TEXT,
    cost_currency TEXT,
    wallet_label TEXT NOT NULL,
    coingecko_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (wallet_label, symbol)
);
";

/// `crypto_holdings` with one row per wallet, symbol, and owner.
///
/// Columns match the table after every migration this build knows. The
/// rebuild adds any other column it finds before it copies the rows.
const CRYPTO_OWNER_SCOPED_SCHEMA: &str = "
CREATE TABLE crypto_holdings_owner_scoped (
    id INTEGER PRIMARY KEY,
    symbol TEXT NOT NULL,
    name TEXT NOT NULL,
    quantity TEXT NOT NULL,
    avg_buy_price TEXT,
    cost_currency TEXT,
    wallet_label TEXT NOT NULL,
    coingecko_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    owner_id INTEGER REFERENCES family_members(id),
    institution TEXT,
    account_id INTEGER,
    UNIQUE (wallet_label, symbol, owner_id)
);
";

/// Wallet name used when a caller names neither a wallet account nor a wallet.
pub const DEFAULT_CRYPTO_WALLET: &str = "Crypto";

/// Cost currency assumed when an average buy price comes without one.
const DEFAULT_COST_CURRENCY: &str = DEFAULT_BASE_CURRENCY;

/// One stored coin with the wallet that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoHolding {
    pub id: i64,
    pub symbol: String,
    pub name: String,
    pub quantity: Decimal,
    pub avg_buy_price: Option<Decimal>,
    pub cost_currency: Option<String>,
    /// Stored key of the crypto wallet account that holds this coin.
    pub account_key: String,
    /// Display name of that wallet.
    pub wallet_label: String,
    pub coingecko_id: Option<String>,
    /// Owner of the wallet.
    pub owner_id: Option<i64>,
    /// Institution of the wallet.
    pub institution: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Fields accepted when creating or updating a coin.
///
/// `account_key` names the wallet. Without it, `wallet_label`, `owner_id`, and
/// `institution` describe the wallet, and that wallet is created when no
/// crypto wallet matches. An average buy price without a cost currency is a
/// CHF cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoHoldingInput {
    pub symbol: String,
    pub name: Option<String>,
    pub quantity: Decimal,
    pub avg_buy_price: Option<Decimal>,
    pub cost_currency: Option<String>,
    /// Stored key of the crypto wallet account that holds the coin.
    pub account_key: Option<String>,
    /// Wallet display name. Read only when `account_key` is empty.
    pub wallet_label: Option<String>,
    pub coingecko_id: Option<String>,
    /// Wallet owner. Read only when `account_key` is empty.
    pub owner_id: Option<i64>,
    /// Wallet institution. Read only when `account_key` is empty.
    pub institution: Option<String>,
}

/// Create the crypto table used by schema version 6.
pub fn ensure_crypto_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(CRYPTO_SCHEMA)?;
    Ok(())
}

/// Add the optional institution column used by schema version 11.
pub fn ensure_crypto_institution(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "crypto_holdings")? {
        return Ok(());
    }
    if !column_exists(conn, "crypto_holdings", "institution")? {
        conn.execute_batch("ALTER TABLE crypto_holdings ADD COLUMN institution TEXT;")?;
    }
    Ok(())
}

/// Widen the uniqueness rule from `(wallet_label, symbol)` to
/// `(wallet_label, symbol, owner_id)`.
///
/// SQLite cannot drop a table constraint in place, so the table is rebuilt
/// inside one transaction. Every row keeps its id and all of its columns. A
/// column this build does not declare, added by a later migration, is
/// carried over with its declared type and its values. The call does nothing
/// once the wider rule is present, and it waits until the `owner_id` and
/// `institution` columns exist.
pub fn ensure_crypto_owner_uniqueness(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "crypto_holdings")?
        || !column_exists(conn, "crypto_holdings", "owner_id")?
        || !column_exists(conn, "crypto_holdings", "institution")?
    {
        return Ok(());
    }
    if !has_legacy_uniqueness(conn)? {
        return Ok(());
    }
    let existing = declared_columns(conn, "crypto_holdings")?;
    atomically(conn, |tx| {
        tx.execute_batch(CRYPTO_OWNER_SCOPED_SCHEMA)?;
        let declared = declared_columns(tx, "crypto_holdings_owner_scoped")?;
        for (name, decl_type) in &existing {
            if !declared.iter().any(|(known, _)| known == name) {
                tx.execute_batch(&format!(
                    "ALTER TABLE crypto_holdings_owner_scoped ADD COLUMN {} {decl_type};",
                    quote_identifier(name)
                ))?;
            }
        }
        let columns = existing
            .iter()
            .map(|(name, _)| quote_identifier(name))
            .collect::<Vec<_>>()
            .join(", ");
        tx.execute_batch(&format!(
            "INSERT INTO crypto_holdings_owner_scoped ({columns})
         SELECT {columns} FROM crypto_holdings;
         DROP TABLE crypto_holdings;
         ALTER TABLE crypto_holdings_owner_scoped RENAME TO crypto_holdings;"
        ))?;
        Ok(())
    })
}

/// Column names of `table` with their declared types, in table order.
fn declared_columns(conn: &Connection, table: &str) -> Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", quote_identifier(table)))?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?))
    })?;
    let mut columns = Vec::new();
    for row in rows {
        columns.push(row?);
    }
    Ok(columns)
}

fn quote_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// True while a unique index covers exactly `wallet_label` and `symbol`.
fn has_legacy_uniqueness(conn: &Connection) -> Result<bool> {
    let mut stmt = conn.prepare("PRAGMA index_list(crypto_holdings)")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(1)?, row.get::<_, i64>(2)?))
    })?;
    let mut unique_indexes = Vec::new();
    for row in rows {
        let (name, unique) = row?;
        if unique != 0 {
            unique_indexes.push(name);
        }
    }
    drop(stmt);
    for name in unique_indexes {
        let escaped = name.replace('\'', "''");
        let mut stmt = conn.prepare(&format!("PRAGMA index_info('{escaped}')"))?;
        let rows = stmt.query_map([], |row| row.get::<_, Option<String>>(2))?;
        let mut columns = Vec::new();
        for row in rows {
            columns.push(row?.unwrap_or_default());
        }
        columns.sort();
        if columns == ["symbol", "wallet_label"] {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Link every coin to a crypto wallet account, as schema version 15 requires.
///
/// Before version 15 a wallet was free text on each coin, together with an
/// owner and an institution. Coins that share all three become one wallet
/// account, so no owner or institution is lost. A coin that already has a
/// wallet account is left unchanged, which makes the step safe to repeat.
pub fn ensure_crypto_wallets(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "crypto_holdings")? || !table_exists(conn, "accounts")? {
        return Ok(());
    }
    if !column_exists(conn, "crypto_holdings", "account_id")? {
        conn.execute_batch("ALTER TABLE crypto_holdings ADD COLUMN account_id INTEGER;")?;
    }
    let unlinked = unlinked_holdings(conn)?;
    if unlinked.is_empty() {
        return Ok(());
    }
    let joint = crate::family::joint_member_id(conn).ok();
    let mut wallets: Vec<(LegacyWalletKey, i64, String)> = Vec::new();
    for holding in unlinked {
        let key = LegacyWalletKey {
            name: normalize_account_name(&holding.wallet_label)
                .unwrap_or_else(|_| DEFAULT_CRYPTO_WALLET.to_string()),
            owner_id: holding.owner_id.or(joint),
            institution: normalize_institution(holding.institution.as_deref()).unwrap_or(None),
        };
        let known = wallets
            .iter()
            .find(|(existing, _, _)| *existing == key)
            .map(|(_, id, label)| (*id, label.clone()));
        let (wallet_id, wallet_key) = match known {
            Some(found) => found,
            None => {
                let found = match existing_wallet(conn, &key, &holding.wallet_label)? {
                    Some(found) => found,
                    None => create_legacy_wallet(conn, &key, &holding.wallet_label)?,
                };
                wallets.push((key, found.0, found.1.clone()));
                found
            }
        };
        conn.execute(
            "UPDATE crypto_holdings SET account_id = ?1, wallet_label = ?2 WHERE id = ?3",
            params![wallet_id, wallet_key, holding.id],
        )?;
    }
    Ok(())
}

/// A crypto wallet account that already stands for this legacy wallet: its key
/// is the coin's `wallet_label`, and name, owner, and institution match.
fn existing_wallet(
    conn: &Connection,
    key: &LegacyWalletKey,
    legacy_label: &str,
) -> Result<Option<(i64, String)>> {
    let Ok(account) = get_ledger_account(conn, legacy_label) else {
        return Ok(None);
    };
    if account.kind != CRYPTO_ACCOUNT_KIND
        || account.display_name != key.name
        || account.owner_id != key.owner_id
        || account.institution != key.institution
    {
        return Ok(None);
    }
    Ok(account_id(conn, &account.label)?.map(|id| (id, account.label)))
}

fn create_legacy_wallet(
    conn: &Connection,
    key: &LegacyWalletKey,
    legacy_label: &str,
) -> Result<(i64, String)> {
    let label = unused_wallet_key(conn, &key.name, legacy_label)?;
    let (institution_id, institution) =
        crate::institutions::resolve_institution(conn, key.institution.as_deref())?;
    insert_account(
        conn,
        NewAccount {
            label: &label,
            broker: CASH_ACCOUNT_BROKER,
            kind: CRYPTO_ACCOUNT_KIND,
            display_name: &key.name,
            category: CATEGORY_FREE_ASSETS,
            institution: institution.as_deref(),
            institution_id,
            owner_id: key.owner_id,
        },
    )?;
    let id = account_id(conn, &label)?.ok_or_else(|| Error::UnknownAccount(label.clone()))?;
    Ok((id, label))
}

/// Coins ordered by wallet name, then symbol.
pub fn list_crypto_holdings(conn: &Connection) -> Result<Vec<CryptoHolding>> {
    if !table_exists(conn, "crypto_holdings")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "{HOLDING_SELECT} ORDER BY wallet_name, a.id, h.symbol, h.id"
    ))?;
    let rows = stmt.query_map([], map_holding)?;
    let mut holdings = Vec::new();
    for row in rows {
        holdings.push(holding_from_row(row?)?);
    }
    Ok(holdings)
}

/// Insert a coin into a crypto wallet. A wallet holds each symbol once.
pub fn create_crypto_holding(
    conn: &Connection,
    input: CryptoHoldingInput,
) -> Result<CryptoHolding> {
    let prepared = prepare_input(&input)?;
    let wallet = match wallet_key(&input) {
        Some(key) => wallet_by_key(conn, key)?,
        None => find_or_create_wallet(
            conn,
            wallet_name(&input).unwrap_or(DEFAULT_CRYPTO_WALLET),
            input.owner_id,
            input.institution.as_deref(),
        )?,
    };
    if holding_id_for(conn, wallet.id, &prepared.symbol)?.is_some() {
        return Err(Error::DuplicateCrypto {
            wallet: wallet.display_name,
            symbol: prepared.symbol,
        });
    }
    let now = timestamp();
    conn.execute(
        "INSERT INTO crypto_holdings (
            symbol, name, quantity, avg_buy_price, cost_currency, wallet_label,
            coingecko_id, owner_id, institution, account_id, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
        params![
            prepared.symbol,
            prepared.name,
            canonical_decimal(prepared.quantity),
            prepared.avg_buy_price.map(canonical_decimal),
            prepared.cost_currency,
            wallet.key,
            prepared.coingecko_id,
            wallet.owner_id,
            wallet.institution,
            wallet.id,
            now,
        ],
    )?;
    get_crypto_holding(conn, conn.last_insert_rowid())
}

/// Replace the editable fields of an existing coin.
///
/// `account_key` moves the coin into that wallet. Without it the coin stays
/// where it is, unless `wallet_label`, `owner_id`, or `institution` describe a
/// different wallet. Then the coin moves into the wallet that matches, which
/// is created when it is missing.
pub fn update_crypto_holding(
    conn: &Connection,
    id: i64,
    input: CryptoHoldingInput,
) -> Result<CryptoHolding> {
    let existing = get_crypto_holding(conn, id)?;
    let prepared = prepare_input(&input)?;
    let wallet = match wallet_key(&input) {
        Some(key) => wallet_by_key(conn, key)?,
        None => {
            let current = wallet_by_key(conn, &existing.account_key)?;
            let name = wallet_name(&input).unwrap_or(&current.display_name);
            let owner_id = input.owner_id.or(current.owner_id);
            let institution = normalize_institution(input.institution.as_deref())?;
            let same_wallet = name == current.display_name
                && owner_id == current.owner_id
                && institution
                    .as_ref()
                    .is_none_or(|wanted| current.institution.as_ref() == Some(wanted));
            if same_wallet {
                current
            } else {
                find_or_create_wallet(
                    conn,
                    name,
                    owner_id,
                    institution.as_deref().or(current.institution.as_deref()),
                )?
            }
        }
    };
    if let Some(other) = holding_id_for(conn, wallet.id, &prepared.symbol)? {
        if other != existing.id {
            return Err(Error::DuplicateCrypto {
                wallet: wallet.display_name,
                symbol: prepared.symbol,
            });
        }
    }
    conn.execute(
        "UPDATE crypto_holdings
         SET symbol = ?1, name = ?2, quantity = ?3, avg_buy_price = ?4, cost_currency = ?5,
             wallet_label = ?6, coingecko_id = ?7, owner_id = ?8, institution = ?9,
             account_id = ?10, updated_at = ?11
         WHERE id = ?12",
        params![
            prepared.symbol,
            prepared.name,
            canonical_decimal(prepared.quantity),
            prepared.avg_buy_price.map(canonical_decimal),
            prepared.cost_currency,
            wallet.key,
            prepared.coingecko_id,
            wallet.owner_id,
            wallet.institution,
            wallet.id,
            timestamp(),
            id,
        ],
    )?;
    get_crypto_holding(conn, id)
}

/// Hand one coin to another owner.
///
/// The wallet owns its coins, so the coin moves into the wallet with the same
/// name and institution that belongs to `owner_id`. That wallet is created
/// when it is missing. Fails with [`Error::DuplicateCrypto`] when it already
/// holds the symbol.
pub(crate) fn move_holding_to_owner(conn: &Connection, id: i64, owner_id: i64) -> Result<()> {
    crate::family::get_family_member(conn, owner_id)?;
    let holding = get_crypto_holding(conn, id)?;
    let current = wallet_by_key(conn, &holding.account_key)?;
    if current.owner_id == Some(owner_id) {
        return Ok(());
    }
    let target = find_or_create_wallet(
        conn,
        &current.display_name,
        Some(owner_id),
        current.institution.as_deref(),
    )?;
    if holding_id_for(conn, target.id, &holding.symbol)?.is_some() {
        return Err(Error::DuplicateCrypto {
            wallet: target.display_name,
            symbol: holding.symbol,
        });
    }
    conn.execute(
        "UPDATE crypto_holdings
         SET wallet_label = ?1, owner_id = ?2, institution = ?3, account_id = ?4, updated_at = ?5
         WHERE id = ?6",
        params![
            target.key,
            target.owner_id,
            target.institution,
            target.id,
            timestamp(),
            id
        ],
    )?;
    Ok(())
}

/// Remove one coin. Its wallet stays.
pub fn delete_crypto_holding(conn: &Connection, id: i64) -> Result<()> {
    let changed = conn.execute("DELETE FROM crypto_holdings WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(Error::UnknownCrypto(id));
    }
    Ok(())
}

/// Load one coin by id.
pub fn get_crypto_holding(conn: &Connection, id: i64) -> Result<CryptoHolding> {
    let row = conn
        .query_row(
            &format!("{HOLDING_SELECT} WHERE h.id = ?1"),
            params![id],
            map_holding,
        )
        .optional()?;
    match row {
        Some(row) => holding_from_row(row),
        None => Err(Error::UnknownCrypto(id)),
    }
}

/// Copy a wallet's owner and institution onto the older per-coin columns.
pub(crate) fn mirror_wallet_metadata(conn: &Connection, wallet_key: &str) -> Result<()> {
    if !table_exists(conn, "crypto_holdings")?
        || !column_exists(conn, "crypto_holdings", "account_id")?
    {
        return Ok(());
    }
    conn.execute(
        "UPDATE crypto_holdings
         SET owner_id = (SELECT owner_id FROM accounts WHERE accounts.id = crypto_holdings.account_id),
             institution = (SELECT institution FROM accounts WHERE accounts.id = crypto_holdings.account_id)
         WHERE account_id = (SELECT id FROM accounts WHERE label = ?1)",
        params![wallet_key],
    )?;
    Ok(())
}

/// Display name for a common ticker, or the ticker itself.
pub fn default_crypto_name(symbol: &str) -> String {
    match symbol {
        "BTC" => "Bitcoin".to_string(),
        "ETH" => "Ethereum".to_string(),
        "SOL" => "Solana".to_string(),
        "ADA" => "Cardano".to_string(),
        "XRP" => "XRP".to_string(),
        "DOT" => "Polkadot".to_string(),
        "AVAX" => "Avalanche".to_string(),
        "LINK" => "Chainlink".to_string(),
        "MATIC" | "POL" => "Polygon".to_string(),
        "DOGE" => "Dogecoin".to_string(),
        other => other.to_string(),
    }
}

/// CoinGecko id for a common ticker.
pub fn default_coingecko_id(symbol: &str) -> Option<&'static str> {
    match symbol {
        "BTC" => Some("bitcoin"),
        "ETH" => Some("ethereum"),
        "SOL" => Some("solana"),
        "ADA" => Some("cardano"),
        "XRP" => Some("ripple"),
        "DOT" => Some("polkadot"),
        "AVAX" => Some("avalanche-2"),
        "LINK" => Some("chainlink"),
        "MATIC" => Some("matic-network"),
        "POL" => Some("polygon-ecosystem-token"),
        "DOGE" => Some("dogecoin"),
        "LTC" => Some("litecoin"),
        "BCH" => Some("bitcoin-cash"),
        "ATOM" => Some("cosmos"),
        "UNI" => Some("uniswap"),
        _ => None,
    }
}

struct PreparedHolding {
    symbol: String,
    name: String,
    quantity: Decimal,
    avg_buy_price: Option<Decimal>,
    cost_currency: Option<String>,
    coingecko_id: Option<String>,
}

fn prepare_input(input: &CryptoHoldingInput) -> Result<PreparedHolding> {
    let symbol = normalize_crypto_symbol(&input.symbol)?;
    if input.quantity <= Decimal::ZERO {
        return Err(Error::InvalidQuantity);
    }
    let name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| default_crypto_name(&symbol));
    if name.chars().count() > 64 || name.chars().any(|ch| ch.is_control()) {
        return Err(Error::InvalidAccountName);
    }
    let (avg_buy_price, cost_currency) = match (input.avg_buy_price, input.cost_currency.as_deref())
    {
        (Some(price), currency) => {
            if price <= Decimal::ZERO {
                return Err(Error::InvalidPrice);
            }
            let currency = normalize_currency(
                currency
                    .map(str::trim)
                    .filter(|code| !code.is_empty())
                    .unwrap_or(DEFAULT_COST_CURRENCY),
            )?;
            (Some(price), Some(currency))
        }
        (None, Some(currency)) if !currency.trim().is_empty() => {
            (None, Some(normalize_currency(currency)?))
        }
        _ => (None, None),
    };
    let coingecko_id = input
        .coingecko_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(|id| id.to_ascii_lowercase())
        .or_else(|| default_coingecko_id(&symbol).map(str::to_string));
    Ok(PreparedHolding {
        symbol,
        name,
        quantity: input.quantity,
        avg_buy_price,
        cost_currency,
        coingecko_id,
    })
}

/// The crypto wallet account a coin is written into.
struct Wallet {
    id: i64,
    key: String,
    display_name: String,
    owner_id: Option<i64>,
    institution: Option<String>,
}

fn wallet_key(input: &CryptoHoldingInput) -> Option<&str> {
    input
        .account_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
}

fn wallet_name(input: &CryptoHoldingInput) -> Option<&str> {
    input
        .wallet_label
        .as_deref()
        .map(str::trim)
        .filter(|label| !label.is_empty())
}

fn wallet_by_key(conn: &Connection, key: &str) -> Result<Wallet> {
    wallet_from_account(conn, get_ledger_account(conn, key)?)
}

fn wallet_from_account(conn: &Connection, account: LedgerAccount) -> Result<Wallet> {
    if account.kind != CRYPTO_ACCOUNT_KIND {
        return Err(Error::InvalidAccountCategory(account.kind));
    }
    let id = account_id(conn, &account.label)?
        .ok_or_else(|| Error::UnknownAccount(account.label.clone()))?;
    Ok(Wallet {
        id,
        key: account.label,
        display_name: account.display_name,
        owner_id: account.owner_id,
        institution: account.institution,
    })
}

/// First crypto wallet with this display name. An owner or institution narrows
/// the match only when the caller supplies one.
fn find_or_create_wallet(
    conn: &Connection,
    name: &str,
    owner_id: Option<i64>,
    institution: Option<&str>,
) -> Result<Wallet> {
    let name = normalize_account_name(name)?;
    let institution = normalize_institution(institution)?;
    if let Some(owner_id) = owner_id {
        crate::family::get_family_member(conn, owner_id)?;
    }
    let existing = list_ledger_accounts(conn)?.into_iter().find(|account| {
        account.kind == CRYPTO_ACCOUNT_KIND
            && account.display_name == name
            && owner_id.is_none_or(|owner_id| account.owner_id == Some(owner_id))
            && institution
                .as_ref()
                .is_none_or(|institution| account.institution.as_ref() == Some(institution))
    });
    let account = match existing {
        Some(account) => account,
        None => create_account(
            conn,
            AccountInput {
                name,
                kind: CRYPTO_ACCOUNT_KIND.to_string(),
                category: None,
                owner_id,
                institution,
            },
        )?,
    };
    wallet_from_account(conn, account)
}

fn holding_id_for(conn: &Connection, wallet_id: i64, symbol: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM crypto_holdings WHERE account_id = ?1 AND symbol = ?2",
            params![wallet_id, symbol],
            |row| row.get(0),
        )
        .optional()?)
}

#[derive(PartialEq, Eq)]
struct LegacyWalletKey {
    name: String,
    owner_id: Option<i64>,
    institution: Option<String>,
}

struct UnlinkedHolding {
    id: i64,
    wallet_label: String,
    owner_id: Option<i64>,
    institution: Option<String>,
}

fn unlinked_holdings(conn: &Connection) -> Result<Vec<UnlinkedHolding>> {
    let owner = if column_exists(conn, "crypto_holdings", "owner_id")? {
        "owner_id"
    } else {
        "NULL"
    };
    let institution = if column_exists(conn, "crypto_holdings", "institution")? {
        "institution"
    } else {
        "NULL"
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT id, wallet_label, {owner}, {institution}
         FROM crypto_holdings
         WHERE account_id IS NULL OR account_id NOT IN (SELECT id FROM accounts)
         ORDER BY id"
    ))?;
    let rows = stmt.query_map([], |row| {
        Ok(UnlinkedHolding {
            id: row.get(0)?,
            wallet_label: row.get(1)?,
            owner_id: row.get(2)?,
            institution: row.get(3)?,
        })
    })?;
    let mut holdings = Vec::new();
    for row in rows {
        holdings.push(row?);
    }
    Ok(holdings)
}

/// Account key for a wallet created from legacy coins.
///
/// The key must be free in `accounts`. It must also be absent from every other
/// legacy `wallet_label`, because the table is unique on `(wallet_label, symbol)`
/// and the coins of this wallet are about to carry the key in that column.
fn unused_wallet_key(conn: &Connection, name: &str, legacy_label: &str) -> Result<String> {
    let mut index = 1u32;
    loop {
        let candidate = if index == 1 {
            name.to_string()
        } else {
            format!("{name} ({index})")
        };
        let used_by_account = account_id(conn, &candidate)?.is_some();
        let used_by_other_wallet = candidate != legacy_label
            && conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM crypto_holdings WHERE wallet_label = ?1)",
                params![candidate],
                |row| row.get::<_, bool>(0),
            )?;
        if !used_by_account && !used_by_other_wallet {
            return Ok(candidate);
        }
        index += 1;
    }
}

/// Coins joined with their wallet account. A coin without a wallet account
/// falls back to its own legacy columns.
const HOLDING_SELECT: &str = "
SELECT h.id, h.symbol, h.name, h.quantity, h.avg_buy_price, h.cost_currency,
       COALESCE(a.label, h.wallet_label) AS wallet_key,
       COALESCE(NULLIF(a.display_name, ''), a.label, h.wallet_label) AS wallet_name,
       h.coingecko_id,
       CASE WHEN a.id IS NULL THEN h.owner_id ELSE a.owner_id END,
       h.created_at, h.updated_at,
       CASE WHEN a.id IS NULL THEN h.institution ELSE COALESCE(i.name, a.institution) END
FROM crypto_holdings h
LEFT JOIN accounts a ON a.id = h.account_id
LEFT JOIN institutions i ON i.id = a.institution_id";

struct HoldingRow {
    id: i64,
    symbol: String,
    name: String,
    quantity: String,
    avg_buy_price: Option<String>,
    cost_currency: Option<String>,
    wallet_key: String,
    wallet_name: String,
    coingecko_id: Option<String>,
    owner_id: Option<i64>,
    created_at: String,
    updated_at: String,
    institution: Option<String>,
}

fn map_holding(row: &rusqlite::Row<'_>) -> rusqlite::Result<HoldingRow> {
    Ok(HoldingRow {
        id: row.get(0)?,
        symbol: row.get(1)?,
        name: row.get(2)?,
        quantity: row.get(3)?,
        avg_buy_price: row.get(4)?,
        cost_currency: row.get(5)?,
        wallet_key: row.get(6)?,
        wallet_name: row.get(7)?,
        coingecko_id: row.get(8)?,
        owner_id: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        institution: row.get(12)?,
    })
}

fn holding_from_row(row: HoldingRow) -> Result<CryptoHolding> {
    Ok(CryptoHolding {
        id: row.id,
        symbol: row.symbol,
        name: row.name,
        quantity: parse_decimal(&row.quantity)?,
        avg_buy_price: row
            .avg_buy_price
            .as_deref()
            .map(parse_decimal)
            .transpose()?,
        cost_currency: row.cost_currency,
        account_key: row.wallet_key,
        wallet_label: row.wallet_name,
        coingecko_id: row.coingecko_id,
        owner_id: row.owner_id,
        institution: row.institution.filter(|value| !value.trim().is_empty()),
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;
    use std::str::FromStr;

    fn qty(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    #[test]
    fn stores_quantity_as_exact_decimal_text() {
        let conn = open_in_memory().unwrap();
        let created = create_crypto_holding(
            &conn,
            CryptoHoldingInput {
                symbol: "btc".to_string(),
                name: None,
                quantity: qty("0.01500000"),
                avg_buy_price: Some(qty("42000.50")),
                cost_currency: Some("usd".to_string()),
                account_key: None,
                wallet_label: None,
                coingecko_id: None,
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        assert_eq!(created.symbol, "BTC");
        assert_eq!(created.name, "Bitcoin");
        assert_eq!(created.wallet_label, "Crypto");
        assert_eq!(created.coingecko_id.as_deref(), Some("bitcoin"));
        let raw: String = conn
            .query_row(
                "SELECT quantity FROM crypto_holdings WHERE id = ?1",
                params![created.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, "0.015");
        let updated = update_crypto_holding(
            &conn,
            created.id,
            CryptoHoldingInput {
                symbol: "BTC".to_string(),
                name: Some("Bitcoin".to_string()),
                quantity: qty("0.02"),
                avg_buy_price: None,
                cost_currency: None,
                account_key: None,
                wallet_label: Some("Cold wallet".to_string()),
                coingecko_id: None,
                owner_id: None,
                institution: Some("Bank Alpha".to_string()),
            },
        )
        .unwrap();
        assert_eq!(updated.quantity, qty("0.02"));
        assert!(updated.avg_buy_price.is_none());
        delete_crypto_holding(&conn, created.id).unwrap();
        assert!(list_crypto_holdings(&conn).unwrap().is_empty());
    }

    fn wallet(conn: &Connection, name: &str, owner_id: i64, institution: &str) -> LedgerAccount {
        create_account(
            conn,
            AccountInput {
                name: name.to_string(),
                kind: CRYPTO_ACCOUNT_KIND.to_string(),
                category: None,
                owner_id: Some(owner_id),
                institution: Some(institution.to_string()),
            },
        )
        .unwrap()
    }

    fn coin(symbol: &str, quantity: &str, account_key: Option<&str>) -> CryptoHoldingInput {
        CryptoHoldingInput {
            symbol: symbol.to_string(),
            name: None,
            quantity: qty(quantity),
            avg_buy_price: None,
            cost_currency: None,
            account_key: account_key.map(str::to_string),
            wallet_label: None,
            coingecko_id: None,
            owner_id: None,
            institution: None,
        }
    }

    #[test]
    fn coins_take_name_owner_and_institution_from_their_wallet() {
        let conn = open_in_memory().unwrap();
        let members = crate::family::list_family_members(&conn).unwrap();
        let (person_a, person_b) = (members[0].id, members[1].id);
        let cold = wallet(&conn, "Cold wallet", person_a, "Hardware Vault");
        let btc = create_crypto_holding(&conn, coin("btc", "0.5", Some(&cold.label))).unwrap();
        let eth = create_crypto_holding(&conn, coin("ETH", "4", Some(&cold.label))).unwrap();
        for holding in [&btc, &eth] {
            assert_eq!(holding.account_key, cold.label);
            assert_eq!(holding.wallet_label, "Cold wallet");
            assert_eq!(holding.owner_id, Some(person_a));
            assert_eq!(holding.institution.as_deref(), Some("Hardware Vault"));
        }
        assert!(matches!(
            create_crypto_holding(&conn, coin("BTC", "1", Some(&cold.label))),
            Err(Error::DuplicateCrypto { .. })
        ));

        crate::accounts::update_account(
            &conn,
            &cold.label,
            crate::accounts::AccountUpdate {
                display_name: Some("Travel wallet".to_string()),
                category: None,
                owner_id: Some(person_b),
                institution: Some("Exchange Gamma".to_string()),
            },
        )
        .unwrap();
        let listed = list_crypto_holdings(&conn).unwrap();
        assert_eq!(listed.len(), 2);
        for holding in &listed {
            assert_eq!(holding.account_key, cold.label);
            assert_eq!(holding.wallet_label, "Travel wallet");
            assert_eq!(holding.owner_id, Some(person_b));
            assert_eq!(holding.institution.as_deref(), Some("Exchange Gamma"));
        }
        let mirrored: (i64, String) = conn
            .query_row(
                "SELECT owner_id, institution FROM crypto_holdings WHERE id = ?1",
                params![btc.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(mirrored, (person_b, "Exchange Gamma".to_string()));
    }

    #[test]
    fn two_wallets_hold_the_same_symbol_and_a_coin_can_move_between_them() {
        let conn = open_in_memory().unwrap();
        let members = crate::family::list_family_members(&conn).unwrap();
        let (person_a, person_b) = (members[0].id, members[1].id);
        let first = wallet(&conn, "Spot wallet", person_a, "Exchange Gamma");
        let second = wallet(&conn, "Spot wallet", person_b, "Exchange Gamma");
        assert_ne!(first.label, second.label);
        let mine = create_crypto_holding(&conn, coin("BTC", "1", Some(&first.label))).unwrap();
        let theirs = create_crypto_holding(&conn, coin("BTC", "2", Some(&second.label))).unwrap();
        assert_eq!(mine.owner_id, Some(person_a));
        assert_eq!(theirs.owner_id, Some(person_b));

        let sol = create_crypto_holding(&conn, coin("SOL", "3", Some(&first.label))).unwrap();
        let moved =
            update_crypto_holding(&conn, sol.id, coin("SOL", "3", Some(&second.label))).unwrap();
        assert_eq!(moved.account_key, second.label);
        assert_eq!(moved.owner_id, Some(person_b));
        assert!(matches!(
            update_crypto_holding(&conn, mine.id, coin("BTC", "1", Some(&second.label))),
            Err(Error::DuplicateCrypto { .. })
        ));
    }

    #[test]
    fn a_coin_needs_a_crypto_wallet_account() {
        let conn = open_in_memory().unwrap();
        let bank = crate::accounts::create_cash_account(&conn, "Everyday account").unwrap();
        assert!(matches!(
            create_crypto_holding(&conn, coin("BTC", "1", Some(&bank.label))),
            Err(Error::InvalidAccountCategory(_))
        ));
        assert!(matches!(
            create_crypto_holding(&conn, coin("BTC", "1", Some("Missing wallet"))),
            Err(Error::UnknownAccount(_))
        ));
        assert!(list_crypto_holdings(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_coin_without_a_wallet_key_uses_the_wallet_named_in_the_input() {
        let conn = open_in_memory().unwrap();
        let members = crate::family::list_family_members(&conn).unwrap();
        let person_b = members[1].id;
        let first = create_crypto_holding(&conn, coin("BTC", "1", None)).unwrap();
        let second = create_crypto_holding(&conn, coin("ETH", "2", None)).unwrap();
        assert_eq!(first.wallet_label, DEFAULT_CRYPTO_WALLET);
        assert_eq!(first.account_key, second.account_key);
        let mut named = coin("BTC", "3", None);
        named.wallet_label = Some("Spot wallet".to_string());
        named.owner_id = Some(person_b);
        named.institution = Some("Exchange Gamma".to_string());
        let third = create_crypto_holding(&conn, named).unwrap();
        assert_eq!(third.wallet_label, "Spot wallet");
        assert_eq!(third.owner_id, Some(person_b));
        assert_eq!(third.institution.as_deref(), Some("Exchange Gamma"));
        let wallets = list_ledger_accounts(&conn)
            .unwrap()
            .into_iter()
            .filter(|account| account.kind == CRYPTO_ACCOUNT_KIND)
            .count();
        assert_eq!(wallets, 2);
    }

    #[test]
    fn deleting_a_wallet_removes_its_coins_after_a_preview() {
        let conn = open_in_memory().unwrap();
        let owner = crate::family::list_family_members(&conn).unwrap()[0].id;
        let cold = wallet(&conn, "Cold wallet", owner, "Hardware Vault");
        let other = wallet(&conn, "Spot wallet", owner, "Exchange Gamma");
        create_crypto_holding(&conn, coin("BTC", "0.5", Some(&cold.label))).unwrap();
        create_crypto_holding(&conn, coin("ETH", "4", Some(&cold.label))).unwrap();
        let kept = create_crypto_holding(&conn, coin("BTC", "1", Some(&other.label))).unwrap();

        let preview = crate::institutions::preview_account_delete(&conn, &cold.label).unwrap();
        assert_eq!(preview.account_count, 1);
        assert_eq!(preview.crypto_holding_count, 2);
        assert_eq!(list_crypto_holdings(&conn).unwrap().len(), 3);

        let deleted = crate::institutions::delete_account(&conn, &cold.label).unwrap();
        assert_eq!(deleted.crypto_holding_count, 2);
        let left = list_crypto_holdings(&conn).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, kept.id);
        assert_eq!(
            crate::institutions::orphaned_account_row_count(&conn).unwrap(),
            0
        );

        let institution = crate::institutions::list_institutions(&conn)
            .unwrap()
            .into_iter()
            .find(|row| row.name == "Exchange Gamma")
            .unwrap();
        let impact = crate::institutions::delete_institution(&conn, institution.id).unwrap();
        assert_eq!(impact.account_count, 1);
        assert_eq!(impact.crypto_holding_count, 1);
        assert!(list_crypto_holdings(&conn).unwrap().is_empty());
        assert_eq!(
            crate::institutions::orphaned_account_row_count(&conn).unwrap(),
            0
        );
    }

    fn holding_input(symbol: &str, owner_id: Option<i64>) -> CryptoHoldingInput {
        CryptoHoldingInput {
            symbol: symbol.to_string(),
            name: None,
            quantity: qty("1"),
            avg_buy_price: None,
            cost_currency: None,
            account_key: None,
            wallet_label: None,
            coingecko_id: None,
            owner_id,
            institution: None,
        }
    }

    #[test]
    fn two_people_can_hold_the_same_coin_in_the_default_wallet() {
        let conn = open_in_memory().unwrap();
        let members = crate::family::list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let person_b = members[1].id;

        let first = create_crypto_holding(&conn, holding_input("BTC", Some(person_a))).unwrap();
        let second = create_crypto_holding(&conn, holding_input("BTC", Some(person_b))).unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(first.wallet_label, DEFAULT_CRYPTO_WALLET);
        assert_eq!(second.wallet_label, DEFAULT_CRYPTO_WALLET);
        assert_eq!(first.owner_id, Some(person_a));
        assert_eq!(second.owner_id, Some(person_b));
        // Each person has an own wallet account with the default name.
        assert_ne!(first.account_key, second.account_key);
        assert_eq!(list_crypto_holdings(&conn).unwrap().len(), 2);

        let again = create_crypto_holding(&conn, holding_input("btc", Some(person_a)));
        assert!(matches!(again, Err(Error::DuplicateCrypto { .. })));

        // Handing the coin to the other person means moving it into that person's wallet.
        let take_over =
            update_crypto_holding(&conn, second.id, holding_input("BTC", Some(person_a)));
        assert!(matches!(take_over, Err(Error::DuplicateCrypto { .. })));

        let reassign = crate::family::set_crypto_owner(&conn, second.id, person_a);
        assert!(matches!(reassign, Err(Error::DuplicateCrypto { .. })));

        let same_row = update_crypto_holding(&conn, second.id, holding_input("BTC", None)).unwrap();
        assert_eq!(same_row.owner_id, Some(person_b));
        assert_eq!(same_row.account_key, second.account_key);
        crate::family::set_crypto_owner(&conn, second.id, person_b).unwrap();
        assert_eq!(list_crypto_holdings(&conn).unwrap().len(), 2);

        let moved = create_crypto_holding(&conn, holding_input("ETH", Some(person_b))).unwrap();
        let moved =
            update_crypto_holding(&conn, moved.id, holding_input("ETH", Some(person_a))).unwrap();
        assert_eq!(moved.owner_id, Some(person_a));
        assert_eq!(moved.account_key, first.account_key);

        let sol = create_crypto_holding(&conn, holding_input("SOL", Some(person_a))).unwrap();
        crate::family::set_crypto_owner(&conn, sol.id, person_b).unwrap();
        let sol = get_crypto_holding(&conn, sol.id).unwrap();
        assert_eq!(sol.owner_id, Some(person_b));
        assert_eq!(sol.account_key, second.account_key);
    }

    #[test]
    fn deleting_a_person_moves_their_wallet_to_joint_without_merging_coins() {
        let conn = open_in_memory().unwrap();
        let members = crate::family::list_family_members(&conn).unwrap();
        let person_b = members[1].id;
        let joint = members[2].id;
        crate::accounts::create_account(
            &conn,
            crate::accounts::AccountInput {
                name: "Person B cash".to_string(),
                kind: crate::accounts::CASH_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_FREE_ASSETS.to_string()),
                owner_id: Some(person_b),
                institution: None,
            },
        )
        .unwrap();
        let theirs = create_crypto_holding(&conn, holding_input("ETH", Some(person_b))).unwrap();
        let joint_eth = create_crypto_holding(&conn, holding_input("ETH", Some(joint))).unwrap();
        assert_eq!(joint_eth.owner_id, Some(joint));
        assert_ne!(theirs.account_key, joint_eth.account_key);

        // Joint already holds ETH. The person's wallet moves as a whole, so the two
        // holdings stay apart and keep their own quantity and cost.
        crate::family::delete_family_member(&conn, person_b).unwrap();
        assert_eq!(
            crate::family::account_owner_id(&conn, "Person B cash").unwrap(),
            joint
        );
        let holdings = list_crypto_holdings(&conn).unwrap();
        assert_eq!(holdings.len(), 2);
        assert!(holdings.iter().all(|row| row.owner_id == Some(joint)));
        let moved = holdings.iter().find(|row| row.id == theirs.id).unwrap();
        assert_eq!(moved.account_key, theirs.account_key);
        let mirrored: i64 = conn
            .query_row(
                "SELECT owner_id FROM crypto_holdings WHERE id = ?1",
                params![theirs.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(mirrored, joint);
    }

    #[test]
    fn widening_uniqueness_keeps_every_existing_row() {
        let conn = open_in_memory().unwrap();
        let members = crate::family::list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let person_b = members[1].id;
        conn.execute_batch(
            "DROP TABLE crypto_holdings;
             CREATE TABLE crypto_holdings (
                id INTEGER PRIMARY KEY,
                symbol TEXT NOT NULL,
                name TEXT NOT NULL,
                quantity TEXT NOT NULL,
                avg_buy_price TEXT,
                cost_currency TEXT,
                wallet_label TEXT NOT NULL,
                coingecko_id TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                UNIQUE (wallet_label, symbol)
             );
             ALTER TABLE crypto_holdings ADD COLUMN owner_id INTEGER REFERENCES family_members(id);
             ALTER TABLE crypto_holdings ADD COLUMN institution TEXT;
             ALTER TABLE crypto_holdings ADD COLUMN account_id INTEGER;
             ALTER TABLE crypto_holdings ADD COLUMN \"added later\" TEXT;",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO crypto_holdings (
                id, symbol, name, quantity, avg_buy_price, cost_currency, wallet_label,
                coingecko_id, created_at, updated_at, owner_id, institution
             ) VALUES
                (7, 'BTC', 'Bitcoin', '0.5', '40000', 'USD', 'Crypto', 'bitcoin',
                 '2024-01-01T00:00:00Z', '2024-02-01T00:00:00Z', ?1, 'Sample Exchange'),
                (9, 'ETH', 'Ethereum', '2', NULL, NULL, 'Cold wallet', 'ethereum',
                 '2024-01-02T00:00:00Z', '2024-02-02T00:00:00Z', ?1, NULL)",
            params![person_a],
        )
        .unwrap();
        conn.execute(
            "UPDATE crypto_holdings SET \"added later\" = 'kept' WHERE id = 9",
            [],
        )
        .unwrap();
        assert!(has_legacy_uniqueness(&conn).unwrap());
        let before = list_crypto_holdings(&conn).unwrap();

        ensure_crypto_owner_uniqueness(&conn).unwrap();
        assert!(!has_legacy_uniqueness(&conn).unwrap());
        assert_eq!(list_crypto_holdings(&conn).unwrap(), before);
        ensure_crypto_owner_uniqueness(&conn).unwrap();
        assert_eq!(list_crypto_holdings(&conn).unwrap(), before);
        let leftover: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'crypto_holdings_owner_scoped'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(leftover, 0);
        let carried: Vec<(i64, Option<String>)> = conn
            .prepare("SELECT id, \"added later\" FROM crypto_holdings ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(|row| row.unwrap())
            .collect();
        assert_eq!(
            carried,
            vec![(7, None), (9, Some("kept".to_string()))],
            "a column this build does not declare must survive the rebuild"
        );

        let second = create_crypto_holding(&conn, holding_input("BTC", Some(person_b))).unwrap();
        assert!(second.id > 9);
        let same_owner = conn.execute(
            "INSERT INTO crypto_holdings (
                symbol, name, quantity, wallet_label, created_at, updated_at, owner_id
             ) VALUES ('BTC', 'Bitcoin', '1', 'Crypto', 'now', 'now', ?1)",
            params![person_a],
        );
        assert!(
            same_owner.is_err(),
            "the table itself rejects a second row per owner"
        );
    }

    #[test]
    fn an_average_price_without_a_currency_is_a_chf_cost() {
        let conn = open_in_memory().unwrap();
        let mut input = holding_input("SOL", None);
        input.avg_buy_price = Some(qty("120"));
        let defaulted = create_crypto_holding(&conn, input).unwrap();
        assert_eq!(defaulted.cost_currency.as_deref(), Some("CHF"));

        let mut blank = holding_input("ADA", None);
        blank.avg_buy_price = Some(qty("0.4"));
        blank.cost_currency = Some("  ".to_string());
        let blank = create_crypto_holding(&conn, blank).unwrap();
        assert_eq!(blank.cost_currency.as_deref(), Some("CHF"));

        let mut explicit = holding_input("DOT", None);
        explicit.avg_buy_price = Some(qty("6"));
        explicit.cost_currency = Some("usd".to_string());
        let explicit = create_crypto_holding(&conn, explicit).unwrap();
        assert_eq!(explicit.cost_currency.as_deref(), Some("USD"));
    }
}
