use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use chrono::NaiveDate;
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use rust_decimal::Decimal;

use crate::broker::{SkippedRow, StatementParser};
use crate::cash::{self, set_account_cash};
use crate::db_util::{column_exists, parse_date, table_exists, text_column, timestamp};
use crate::decimal_util::canonical_decimal;
use crate::encryption::{restrict_db_permissions, MasterKey};
use crate::error::{Error, Result};
use crate::hash::{
    content_hash, hash_parts, is_current_hash, HashParts, RowHashes, CONTENT_HASH_PREFIX,
};
use crate::model::{NormalizedTransaction, TransactionKind};
use crate::positions::{compute_positions, known_cost_basis, Fill, Position};
use crate::summary::{summarize, PortfolioSummary, SummaryInput};

const LEDGER_SCHEMA: &str = "
CREATE TABLE accounts (
    id INTEGER PRIMARY KEY,
    label TEXT NOT NULL UNIQUE,
    broker TEXT NOT NULL,
    created_at TEXT NOT NULL,
    cash_balance_chf TEXT NOT NULL DEFAULT '0',
    cash_balance_updated_at TEXT
);

CREATE TABLE securities (
    isin TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    as_of TEXT NOT NULL
);

CREATE TABLE transactions (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id),
    content_hash TEXT NOT NULL UNIQUE,
    trade_date TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('Buy', 'Sell', 'Dividend', 'Fx', 'Interest')),
    currency TEXT NOT NULL,
    price TEXT NOT NULL,
    shares TEXT,
    amount TEXT NOT NULL,
    taxes TEXT,
    fees TEXT,
    isin TEXT REFERENCES securities(isin),
    value TEXT NOT NULL,
    value_currency TEXT NOT NULL,
    security_name TEXT NOT NULL,
    raw_type TEXT NOT NULL,
    source_name TEXT,
    imported_at TEXT NOT NULL
);

CREATE INDEX idx_transactions_account_date
    ON transactions(account_id, trade_date, id);

CREATE INDEX idx_transactions_isin
    ON transactions(isin);

CREATE TABLE positions (
    account_id INTEGER NOT NULL REFERENCES accounts(id),
    isin TEXT NOT NULL REFERENCES securities(isin),
    shares TEXT NOT NULL,
    cost_basis_chf TEXT NOT NULL,
    realized_pnl_chf TEXT NOT NULL,
    dividends_chf TEXT NOT NULL,
    figures_incomplete INTEGER NOT NULL CHECK (figures_incomplete IN (0, 1)),
    PRIMARY KEY (account_id, isin)
);

CREATE TABLE security_prices (
    isin TEXT PRIMARY KEY REFERENCES securities(isin),
    price_chf TEXT NOT NULL,
    as_of TEXT NOT NULL,
    source TEXT NOT NULL
);
";

/// Schema version 27: `security_profiles` holds the asset class and the yearly costs of
/// a security, `allocation_targets` the target of the household.
/// Schema version 26: `saving_goals`, `pension_plans`, and `pillar3a_payments` hold
/// plans. Existing rows are never changed.
/// Schema version 25: `pillar2_annual_entries.created_at` keeps the day a value was
/// first entered.
/// Schema version 24: `users.role` also accepts `viewer`. Every user is kept.
/// Schema version 21: tax is a first-class cash-flow kind. Existing `Steuern`
/// categories and their entries move in place. Existing ledger rows are never deleted.
/// Schema version 20: `users` and `app_settings` for multi-user login, roles,
/// and runtime automation. Existing ledger rows are never deleted.
/// Schema version 19: cash-flow categories, savings allocations, and monthly
/// allowances. Existing income and expense rows are never deleted.
/// Schema version 18: `historical_security_series` records the Yahoo listing
/// that supplied each cached daily close series. Existing rows are never deleted.
/// Schema version 17: `pillar2_annual_entries` stores one CHF certificate
/// value per Pillar 2 account and calendar year. Existing rows are never deleted.
/// Schema version 16: `historical_security_prices` and `historical_fx_rates`
/// cache daily closes and CHF rates. Existing rows are never deleted.
/// Schema version 15: `accounts.category` stores only the pillar, and crypto
/// wallets are `accounts` rows linked from `crypto_holdings.account_id`.
/// Version 14: first-class `institutions` linked from accounts.
/// Version 13: snapshot rows store pillar amounts, monthly check-in flags, and source.
/// Version 12: `net_worth_snapshots.owner_id` stores household and per-person history.
/// Version 11: per-person accounts, display names, categories, and institutions.
/// Version 10: `isin_aliases` maps a retired ISIN onto its successor.
/// Version 9: `member_incomes` and `recurring_expenses` for household cash flow.
/// Version 8: family members, owner assignment, and `manual_items`.
/// Version 7: `net_worth_snapshots` stores daily portfolio totals.
/// Version 6: named cash accounts (`accounts.kind`) and `crypto_holdings`.
/// Version 5: `market_prices` includes currency in the unique key, and
/// `instrument_listings` stores the chosen OpenFIGI or user listing per ISIN.
/// Version 4 added multi-currency prices, FX rates, and portfolio settings.
/// Version 3 added the desktop CHF `security_prices` cache.
const MARKET_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS market_prices (
    isin TEXT NOT NULL,
    as_of_date TEXT NOT NULL,
    price TEXT NOT NULL,
    currency TEXT NOT NULL,
    source TEXT NOT NULL,
    fetched_at TEXT NOT NULL,
    PRIMARY KEY (isin, as_of_date, currency, source)
);

CREATE INDEX IF NOT EXISTS idx_market_prices_isin_date
    ON market_prices(isin, as_of_date);

CREATE TABLE IF NOT EXISTS fx_rates (
    base_currency TEXT NOT NULL,
    quote_currency TEXT NOT NULL,
    as_of_date TEXT NOT NULL,
    rate TEXT NOT NULL,
    source TEXT NOT NULL,
    fetched_at TEXT NOT NULL,
    PRIMARY KEY (base_currency, quote_currency, as_of_date, source)
);

CREATE INDEX IF NOT EXISTS idx_fx_rates_pair_date
    ON fx_rates(base_currency, quote_currency, as_of_date);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

const SCHEMA_VERSION: i64 = 27;
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Result of writing one parsed file into the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOutcome {
    pub account_label: String,
    pub broker_id: String,
    pub source_name: Option<String>,
    pub parsed: usize,
    pub inserted: usize,
    pub duplicates_skipped: usize,
    /// Rows the parser left out because the ledger does not model their kind.
    pub skipped_rows: Vec<SkippedRow>,
}

/// A transaction row as stored in SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTransaction {
    pub id: i64,
    pub account_label: String,
    pub trade_date: NaiveDate,
    pub kind: TransactionKind,
    pub currency: String,
    pub price: Decimal,
    pub shares: Option<Decimal>,
    pub amount: Decimal,
    pub taxes: Option<Decimal>,
    pub fees: Option<Decimal>,
    pub isin: Option<String>,
    pub value: Decimal,
    pub value_currency: String,
    pub security_name: String,
    pub raw_type: String,
    pub content_hash: String,
}

impl StoredTransaction {
    pub fn to_fill(&self) -> Fill {
        Fill {
            id: self.id,
            trade_date: self.trade_date,
            kind: self.kind,
            isin: self.isin.clone(),
            shares: self.shares,
            value: self.value,
            value_currency: self.value_currency.clone(),
        }
    }
}

/// A derived position joined with its security name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPosition {
    pub account_label: String,
    pub isin: String,
    pub security_name: String,
    pub shares: Decimal,
    pub cost_basis_chf: Decimal,
    pub realized_pnl_chf: Decimal,
    pub dividends_chf: Decimal,
    pub figures_incomplete: bool,
}

impl StoredPosition {
    /// The CHF cost basis, or `None` when a fill without a CHF value left it partial.
    pub fn known_cost_basis_chf(&self) -> Option<Decimal> {
        known_cost_basis(self.cost_basis_chf, self.figures_incomplete)
    }
}

/// Manual CHF cash balance for one account.
///
/// The depot CSV omits deposits and withdrawals, so this value is entered
/// by hand and is not derived from `Fx` or other transactions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashBalance {
    pub account_label: String,
    pub amount_chf: Decimal,
    pub updated_at: Option<String>,
}

/// Open or create a ledger file and apply the schema.
///
/// This path is for an unencrypted SQLite file. An encrypted SQLCipher file
/// needs [`open_path_with_key`].
pub fn open_path(path: &Path) -> Result<Connection> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    if path.exists() && std::fs::metadata(path)?.len() > 0 && !is_plaintext_sqlite(path)? {
        return Err(Error::Encryption(
            "ledger is encrypted; unlock it with the household password".to_string(),
        ));
    }
    let conn = Connection::open(path)?;
    init(&conn)?;
    Ok(conn)
}

/// Open or create a SQLCipher ledger with a raw 256-bit master key.
pub fn open_path_with_key(path: &Path, key: &MasterKey) -> Result<Connection> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let conn = Connection::open(path)?;
    apply_key(&conn, key)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    keep_copy_before_upgrade(&conn, path)?;
    init(&conn)?;
    restrict_db_permissions(path)?;
    Ok(conn)
}

/// Open another connection to a ledger that is open already, only to copy it.
///
/// It neither creates nor upgrades anything. The ledger is in WAL mode, so
/// [`copy_ledger`] sees one state of it here while other connections go on.
/// `key` is missing for a ledger without encryption.
pub fn open_path_to_copy(path: &Path, key: Option<&MasterKey>) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    if let Some(key) = key {
        apply_key(&conn, key)?;
    }
    conn.busy_timeout(BUSY_TIMEOUT)?;
    Ok(conn)
}

/// Write a consistent copy of an open ledger to the new file `dest`.
///
/// SQLCipher encrypts the copy with the key of the open ledger.
pub fn copy_ledger(conn: &Connection, dest: &Path) -> Result<()> {
    conn.execute_batch(&format!("VACUUM INTO {}", sql_quote_path(dest)?))?;
    crate::encryption::restrict_permissions(dest)?;
    sync_file(dest)
}

/// Copy kept from before the last schema upgrade, next to the ledger.
pub fn pre_upgrade_path(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.before-upgrade", path.display()))
}

/// Keep a copy of a ledger that this build is about to upgrade.
///
/// An older build cannot open an upgraded ledger, so this copy is the way back.
/// It replaces the copy of the previous upgrade once it is complete.
fn keep_copy_before_upgrade(conn: &Connection, path: &Path) -> Result<()> {
    if !is_older_schema(conn)? {
        return Ok(());
    }
    let copy = pre_upgrade_path(path);
    let partial = PathBuf::from(format!("{}.partial", copy.display()));
    if partial.exists() {
        std::fs::remove_file(&partial)?;
    }
    copy_ledger(conn, &partial)?;
    std::fs::rename(&partial, &copy)?;
    Ok(())
}

/// Open an in-memory ledger. Tests and callers that do not want a file use this.
pub fn open_in_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    init(&conn)?;
    Ok(conn)
}

/// True when `path` starts with the standard SQLite header.
pub fn is_plaintext_sqlite(path: &Path) -> Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    if std::fs::metadata(path)?.len() == 0 {
        return Ok(true);
    }
    let mut header = [0u8; 16];
    let mut file = std::fs::File::open(path)?;
    use std::io::Read;
    let read = file.read(&mut header)?;
    Ok(read >= 16 && header == *b"SQLite format 3\0")
}

/// Apply the SQLCipher raw key. This must run before any other statement.
pub fn apply_key(conn: &Connection, key: &MasterKey) -> Result<()> {
    let pragma = format!("PRAGMA key = \"x'{}'\";", key.to_hex().as_str());
    conn.execute_batch(&pragma)?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| {
        row.get::<_, i64>(0)
    })
    .map_err(|_| Error::Encryption("SQLCipher rejected the master key".to_string()))?;
    Ok(())
}

/// Temporary encrypted copy written beside the ledger during migration.
pub fn encrypting_tmp_path(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.encrypting.tmp", path.display()))
}

/// Plaintext safety copies left beside the ledger after a failed migration.
pub fn plaintext_backup_paths(path: &Path) -> Result<Vec<PathBuf>> {
    let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return backup_paths_in(Path::new("."), path);
    };
    backup_paths_in(parent, path)
}

fn backup_paths_in(dir: &Path, path: &Path) -> Result<Vec<PathBuf>> {
    let prefix = format!(
        "{}.pre-encryption-",
        path.file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| Error::Encryption("database path is not valid UTF-8".to_string()))?
    );
    let mut backups = Vec::new();
    if !dir.exists() {
        return Ok(backups);
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with(&prefix) && name.ends_with(".bak") {
            backups.push(entry.path());
        }
    }
    backups.sort();
    Ok(backups)
}

/// Build and verify an encrypted copy at `<path>.encrypting.tmp`.
///
/// The plaintext ledger stays at `path`. A mode-`0600` safety copy is kept
/// until [`commit_encrypted_copy`] verifies the swapped database.
pub fn prepare_encrypted_copy(path: &Path, key: &MasterKey) -> Result<PathBuf> {
    if !path.exists() {
        return Err(Error::Encryption(
            "no plaintext ledger is present to encrypt".to_string(),
        ));
    }
    if !is_plaintext_sqlite(path)? {
        return Err(Error::Encryption("ledger is already encrypted".to_string()));
    }

    {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
            row.get::<_, i64>(0)
        });
    }

    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let backup = PathBuf::from(format!("{}.pre-encryption-{stamp}.bak", path.display()));
    std::fs::copy(path, &backup)?;
    restrict_permissions_for_backup(&backup)?;
    sync_file(&backup)?;

    let user_version: i64 = {
        let conn = Connection::open(path)?;
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))?
    };

    let tmp = encrypting_tmp_path(path);
    if tmp.exists() {
        std::fs::remove_file(&tmp)?;
    }

    let export = (|| -> Result<()> {
        let conn = Connection::open(path)?;
        let tmp_sql = sql_quote_path(&tmp)?;
        let attach = format!(
            "ATTACH DATABASE {tmp_sql} AS encrypted KEY \"x'{}'\";",
            key.to_hex().as_str()
        );
        conn.execute_batch(&attach)?;
        conn.query_row("SELECT sqlcipher_export('encrypted')", [], |_| Ok(()))?;
        conn.execute_batch(&format!("PRAGMA encrypted.user_version = {user_version};"))?;
        conn.execute_batch("DETACH DATABASE encrypted;")?;
        restrict_permissions_for_backup(&tmp)?;
        verify_encrypted_file(&tmp, key, user_version)?;
        sync_file(&tmp)?;
        Ok(())
    })();
    if let Err(err) = export {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(tmp)
}

/// Replace `path` with the verified encrypted copy and delete plaintext backups.
///
/// The safety copy is removed only after the swapped file passes
/// `PRAGMA integrity_check`. If the swap cannot be verified, the backup stays.
pub fn commit_encrypted_copy(path: &Path, key: &MasterKey) -> Result<()> {
    let tmp = encrypting_tmp_path(path);
    if !tmp.exists() {
        return Err(Error::Encryption(
            "encrypted copy is missing before the database swap".to_string(),
        ));
    }
    let user_version = {
        let backups = plaintext_backup_paths(path)?;
        let source = backups.last().map(PathBuf::as_path).unwrap_or(path);
        let conn = Connection::open(source)?;
        conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?
    };
    verify_encrypted_file(&tmp, key, user_version)?;

    std::fs::rename(&tmp, path)?;
    remove_wal_sidecars(path)?;
    restrict_db_permissions(path)?;
    sync_file(path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        sync_file(parent)?;
    }

    if let Err(err) = verify_encrypted_file(path, key, user_version) {
        restore_plaintext_backup(path)?;
        return Err(err);
    }
    remove_plaintext_backups(path)?;
    Ok(())
}

/// Drop an unfinished encrypted copy. Plaintext backups stay in place.
pub fn abort_encrypted_copy(path: &Path) -> Result<()> {
    let tmp = encrypting_tmp_path(path);
    if tmp.exists() {
        std::fs::remove_file(tmp)?;
    }
    Ok(())
}

/// Finish a migration that wrote the key file but crashed before the swap.
///
/// Also deletes leftover plaintext backups once the ledger is encrypted.
pub fn finish_interrupted_encryption(path: &Path, key: &MasterKey) -> Result<()> {
    let nonempty_plaintext =
        path.exists() && std::fs::metadata(path)?.len() > 0 && is_plaintext_sqlite(path)?;
    if nonempty_plaintext {
        let tmp = encrypting_tmp_path(path);
        let tmp_ready =
            tmp.exists() && verify_encrypted_file(&tmp, key, schema_version(path)?).is_ok();
        if !tmp_ready {
            prepare_encrypted_copy(path, key)?;
        }
        commit_encrypted_copy(path, key)?;
    } else if path.exists() && !is_plaintext_sqlite(path)? {
        abort_encrypted_copy(path)?;
        remove_plaintext_backups(path)?;
    }
    Ok(())
}

fn schema_version(path: &Path) -> Result<i64> {
    let conn = Connection::open(path)?;
    Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

fn verify_encrypted_file(path: &Path, key: &MasterKey, user_version: i64) -> Result<()> {
    let encrypted = Connection::open(path)?;
    apply_key(&encrypted, key)?;
    let exported_version: i64 = encrypted.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if exported_version != user_version {
        return Err(Error::Encryption(
            "encrypted copy lost the schema version".to_string(),
        ));
    }
    let integrity: String = encrypted.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(Error::Encryption(format!(
            "encrypted copy failed integrity_check: {integrity}"
        )));
    }
    drop(encrypted);
    if is_plaintext_sqlite(path)? {
        return Err(Error::Encryption(
            "encrypted copy is still readable as plaintext SQLite".to_string(),
        ));
    }
    Ok(())
}

fn restore_plaintext_backup(path: &Path) -> Result<()> {
    let backups = plaintext_backup_paths(path)?;
    let Some(backup) = backups.last() else {
        return Err(Error::Encryption(
            "encrypted swap failed and no plaintext backup is available".to_string(),
        ));
    };
    std::fs::copy(backup, path)?;
    restrict_db_permissions(path)?;
    Ok(())
}

fn remove_plaintext_backups(path: &Path) -> Result<()> {
    for backup in plaintext_backup_paths(path)? {
        std::fs::remove_file(backup)?;
    }
    Ok(())
}

fn sync_file(path: &Path) -> Result<()> {
    let file = std::fs::File::open(path)?;
    file.sync_all()?;
    Ok(())
}

fn restrict_permissions_for_backup(path: &Path) -> Result<()> {
    crate::encryption::restrict_permissions(path)
}

fn sql_quote_path(path: &Path) -> Result<String> {
    let raw = path
        .to_str()
        .ok_or_else(|| Error::Encryption("database path is not valid UTF-8".to_string()))?;
    if raw.contains('\0') {
        return Err(Error::Encryption("database path is invalid".to_string()));
    }
    Ok(format!("'{}'", raw.replace('\'', "''")))
}

fn remove_wal_sidecars(path: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{suffix}", path.display()));
        if sidecar.exists() {
            std::fs::remove_file(sidecar)?;
        }
    }
    Ok(())
}

fn init(conn: &Connection) -> Result<()> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    enable_wal(conn)?;
    // The cache holds decrypted pages. SQLite's default of 2 MB is smaller than
    // the price history, so every read would decrypt it again. This is 16 MB.
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA cache_size = -16000;")?;
    if is_older_schema(conn)? {
        // One transaction, so a crash leaves the old ledger and not half of the
        // new one, and the next start can copy and upgrade it again.
        return atomically(conn, |conn| {
            migrate(conn)?;
            apply_in_place_upgrades(conn)
        });
    }
    migrate(conn)?;
    apply_in_place_upgrades(conn)
}

/// True for a ledger that an earlier schema version wrote.
fn is_older_schema(conn: &Connection) -> Result<bool> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok((1..SCHEMA_VERSION).contains(&version))
}

/// Run several writes as one. Unlike a transaction this also works while a
/// caller already holds one.
pub(crate) fn atomically<T>(
    conn: &Connection,
    body: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    conn.execute_batch("SAVEPOINT atomically;")?;
    let result = body(conn).and_then(|value| {
        conn.execute_batch("RELEASE atomically;")?;
        Ok(value)
    });
    if result.is_err() {
        // The first error says more than a failed rollback.
        let _ = conn.execute_batch("ROLLBACK TO atomically; RELEASE atomically;");
    }
    result
}

/// Switch a file-backed ledger to write-ahead logging.
///
/// With a WAL, readers on one connection do not block a writer on another.
/// The server relies on that: a market refresh writes through its own
/// connection while requests keep reading. The mode is stored in the file, so
/// this is a no-op on later opens. An in-memory database keeps its own
/// journal mode and reports it here without an error.
fn enable_wal(conn: &Connection) -> Result<()> {
    conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
        row.get::<_, String>(0)
    })?;
    Ok(())
}

/// Upgrades that detect their own work and are not tied to a schema version.
///
/// Each step checks the stored shape or data and does nothing when it is
/// already current, so it is safe on every open. They run after `migrate`,
/// once every table and column exists, and never remove a row.
fn apply_in_place_upgrades(conn: &Connection) -> Result<()> {
    crate::crypto::ensure_crypto_owner_uniqueness(conn)?;
    rehash_transactions(conn)?;
    Ok(())
}

/// Bring stored duplicate-detection hashes up to the current scheme.
///
/// Older hashes covered the security's display name and told an empty tax or
/// fee apart from zero. Without this step, re-importing a statement into an
/// existing ledger would match no stored hash and insert every trade again.
///
/// Rows are rehashed from their stored fields, oldest first. When two stored
/// rows now describe the same trade, the older one takes the hash and the
/// later one keeps a distinct value derived from it, so both rows stay and a
/// further import of that trade is still skipped.
fn rehash_transactions(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "transactions")? || !table_exists(conn, "accounts")? {
        return Ok(());
    }
    let pattern = format!("{CONTENT_HASH_PREFIX}%");
    let stale: i64 = conn.query_row(
        "SELECT COUNT(*) FROM transactions WHERE content_hash NOT LIKE ?1",
        params![pattern],
        |row| row.get(0),
    )?;
    if stale == 0 {
        return Ok(());
    }

    atomically(conn, |tx| {
        let mut taken: HashSet<String> = HashSet::new();
        let mut numbers = RowHashes::default();
        let mut updates: Vec<(i64, String)> = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT t.id, t.content_hash, a.broker, a.label, t.trade_date, t.kind, t.currency,
                    t.price, t.shares, t.amount, t.taxes, t.fees, t.isin, t.value,
                    t.value_currency
             FROM transactions t
             JOIN accounts a ON a.id = t.account_id
             ORDER BY t.id",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                let stored: String = row.get(1)?;
                if is_current_hash(&stored) {
                    taken.insert(stored);
                    continue;
                }
                let broker: String = row.get(2)?;
                let label: String = row.get(3)?;
                let trade_date: String = row.get(4)?;
                let kind: String = row.get(5)?;
                let currency: String = row.get(6)?;
                let price: String = row.get(7)?;
                let shares: Option<String> = row.get(8)?;
                let amount: String = row.get(9)?;
                let taxes: Option<String> = row.get(10)?;
                let fees: Option<String> = row.get(11)?;
                let isin: Option<String> = row.get(12)?;
                let value: String = row.get(13)?;
                let value_currency: String = row.get(14)?;
                let hash = hash_parts(&HashParts {
                    broker_id: &broker,
                    account_label: &label,
                    trade_date: &trade_date,
                    kind: &kind,
                    currency: &currency,
                    price: &price,
                    shares: shares.as_deref(),
                    amount: &amount,
                    taxes: taxes.as_deref(),
                    fees: fees.as_deref(),
                    isin: isin.as_deref(),
                    value: &value,
                    value_currency: &value_currency,
                });
                let mut unique = numbers.number(hash.clone());
                while !taken.insert(unique.clone()) {
                    unique = numbers.number(hash.clone());
                }
                updates.push((id, unique));
            }
        }
        for (id, hash) in updates {
            tx.execute(
                "UPDATE transactions SET content_hash = ?1 WHERE id = ?2",
                params![hash, id],
            )?;
        }
        Ok(())
    })
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    match version {
        0 => {
            conn.execute_batch(LEDGER_SCHEMA)?;
            conn.execute_batch(MARKET_SCHEMA)?;
        }
        1 => {
            conn.execute_batch(
                "ALTER TABLE accounts ADD COLUMN cash_balance_chf TEXT NOT NULL DEFAULT '0';
                 ALTER TABLE accounts ADD COLUMN cash_balance_updated_at TEXT;",
            )?;
            ensure_price_table(conn)?;
            conn.execute_batch(MARKET_SCHEMA)?;
        }
        2 | 3 => {
            // Version 2 is the ledger before either price cache.
            // Version 3 is the desktop release: it has `security_prices` only.
            ensure_price_table(conn)?;
            conn.execute_batch(MARKET_SCHEMA)?;
        }
        4 => migrate_market_prices_v5(conn)?,
        5..=SCHEMA_VERSION => {}
        other => return Err(Error::UnsupportedSchema(other)),
    }
    // Every step checks what is already there, so an up-to-date ledger passes
    // through them unchanged.
    cash::ensure_account_cash(conn)?;
    crate::listings::ensure_listings_table(conn)?;
    ensure_v6(conn)?;
    ensure_v7(conn)?;
    ensure_v8(conn)?;
    ensure_v9(conn)?;
    ensure_v10(conn)?;
    ensure_v11(conn)?;
    ensure_v12(conn)?;
    ensure_v13(conn)?;
    ensure_v14(conn)?;
    ensure_v15(conn)?;
    ensure_v16(conn)?;
    ensure_v17(conn)?;
    ensure_v18(conn)?;
    ensure_v19(conn)?;
    ensure_v20(conn)?;
    ensure_v21(conn)?;
    ensure_v22(conn)?;
    if version < 23 {
        crate::historical_market::forget_pound_history(conn)?;
    }
    ensure_v24(conn)?;
    ensure_v25(conn)?;
    ensure_v26(conn)?;
    ensure_v27(conn)?;
    set_schema_version(conn)
}

fn set_schema_version(conn: &Connection) -> Result<()> {
    conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
    Ok(())
}

fn ensure_v6(conn: &Connection) -> Result<()> {
    crate::accounts::ensure_account_kind(conn)?;
    crate::crypto::ensure_crypto_table(conn)?;
    Ok(())
}

fn ensure_v7(conn: &Connection) -> Result<()> {
    crate::history::ensure_snapshots_table(conn)?;
    Ok(())
}

fn ensure_v8(conn: &Connection) -> Result<()> {
    crate::family::ensure_family_schema(conn)?;
    crate::manual::ensure_manual_table(conn)?;
    crate::history::ensure_snapshot_manual_columns(conn)?;
    Ok(())
}

fn ensure_v9(conn: &Connection) -> Result<()> {
    crate::cashflow::ensure_cashflow_schema(conn)?;
    Ok(())
}

fn ensure_v10(conn: &Connection) -> Result<()> {
    crate::isin_alias::ensure_alias_table(conn)?;
    Ok(())
}

fn ensure_v11(conn: &Connection) -> Result<()> {
    crate::accounts::ensure_account_metadata(conn)?;
    crate::crypto::ensure_crypto_institution(conn)?;
    crate::manual::ensure_manual_institution(conn)?;
    Ok(())
}

fn ensure_v12(conn: &Connection) -> Result<()> {
    crate::history::ensure_snapshot_owner_scope(conn)?;
    Ok(())
}

fn ensure_v13(conn: &Connection) -> Result<()> {
    crate::history::ensure_snapshot_history_columns(conn)?;
    Ok(())
}

fn ensure_v14(conn: &Connection) -> Result<()> {
    crate::institutions::ensure_institutions_schema(conn)?;
    Ok(())
}

/// Both steps only add or relabel rows, and they commit together or not at all.
fn ensure_v15(conn: &Connection) -> Result<()> {
    atomically(conn, |tx| {
        crate::accounts::ensure_account_pillars(tx)?;
        crate::crypto::ensure_crypto_wallets(tx)?;
        Ok(())
    })
}

/// Add the historical quote cache. `CREATE TABLE IF NOT EXISTS` keeps every row.
fn ensure_v16(conn: &Connection) -> Result<()> {
    crate::historical_market::ensure_historical_tables(conn)
}

/// Add annual Pillar 2 certificate values. `CREATE TABLE IF NOT EXISTS` keeps every row.
fn ensure_v17(conn: &Connection) -> Result<()> {
    crate::pillar2::ensure_pillar2_annual_table(conn)
}

/// Record the Yahoo listing that owns each cached history series.
fn ensure_v18(conn: &Connection) -> Result<()> {
    crate::historical_market::ensure_historical_tables(conn)
}

/// Add cash-flow categories, savings allocations, and monthly allowances.
fn ensure_v19(conn: &Connection) -> Result<()> {
    crate::cashflow::ensure_cashflow_v19(conn)
}

/// Add user accounts and runtime application settings.
fn ensure_v20(conn: &Connection) -> Result<()> {
    crate::users::ensure_users_table(conn)?;
    crate::app_settings::ensure_app_settings_table(conn)
}

/// Promote tax to a first-class cash-flow kind and move existing tax rows.
fn ensure_v21(conn: &Connection) -> Result<()> {
    crate::cashflow::ensure_cashflow_v21(conn)
}

/// Add dated account balances. Current balances seed the first entry.
fn ensure_v22(conn: &Connection) -> Result<()> {
    crate::historical_market::ensure_historical_tables(conn)?;
    cash::ensure_cash_history(conn)
}

/// Accept the read-only role.
fn ensure_v24(conn: &Connection) -> Result<()> {
    crate::users::ensure_viewer_role(conn)
}

/// Keep the day each Pillar 2 value was first entered.
fn ensure_v25(conn: &Connection) -> Result<()> {
    crate::pillar2::ensure_pillar2_created_at(conn)
}

/// Add saving goals and pension details.
fn ensure_v26(conn: &Connection) -> Result<()> {
    crate::planning::ensure_planning_tables(conn)
}

/// Add asset classes, fund costs, and the target allocation.
fn ensure_v27(conn: &Connection) -> Result<()> {
    crate::investment_analysis::ensure_analysis_tables(conn)
}

fn migrate_market_prices_v5(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE market_prices_v5 (
            isin TEXT NOT NULL,
            as_of_date TEXT NOT NULL,
            price TEXT NOT NULL,
            currency TEXT NOT NULL,
            source TEXT NOT NULL,
            fetched_at TEXT NOT NULL,
            PRIMARY KEY (isin, as_of_date, currency, source)
        );
        INSERT INTO market_prices_v5 (isin, as_of_date, price, currency, source, fetched_at)
        SELECT isin, as_of_date, price, currency, source, fetched_at FROM market_prices;
        DROP TABLE market_prices;
        ALTER TABLE market_prices_v5 RENAME TO market_prices;
        CREATE INDEX IF NOT EXISTS idx_market_prices_isin_date
            ON market_prices(isin, as_of_date);",
    )?;
    Ok(())
}

fn ensure_price_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS security_prices (
            isin TEXT PRIMARY KEY REFERENCES securities(isin),
            price_chf TEXT NOT NULL,
            as_of TEXT NOT NULL,
            source TEXT NOT NULL
        );",
    )?;
    Ok(())
}

/// Replace the manual CHF cash balance for an existing account.
///
/// This writes the CHF row in `account_cash_balances` and keeps
/// `accounts.cash_balance_chf` equal to that amount.
pub fn set_cash_balance(
    conn: &Connection,
    account_label: &str,
    amount_chf: Decimal,
) -> Result<CashBalance> {
    let stored = set_account_cash(conn, account_label, "CHF", amount_chf)?;
    Ok(CashBalance {
        account_label: stored.account_label,
        amount_chf: stored.amount,
        updated_at: Some(stored.updated_at),
    })
}

/// Read the manual CHF cash balance for an existing account.
pub fn get_cash_balance(conn: &Connection, account_label: &str) -> Result<CashBalance> {
    let label = account_label.trim();
    if label.is_empty() {
        return Err(Error::EmptyAccount);
    }
    let (amount_chf, updated_at) = cash::chf_cash_balance(conn, label)?;
    Ok(CashBalance {
        account_label: label.to_string(),
        amount_chf,
        updated_at,
    })
}

/// Parse `csv_bytes` with `parser` and insert them under `account_label`.
///
/// Rows the parser skipped are returned in [`ImportOutcome::skipped_rows`].
pub fn import_bytes(
    conn: &mut Connection,
    parser: &dyn StatementParser,
    account_label: &str,
    source_name: Option<&str>,
    csv_bytes: &[u8],
) -> Result<ImportOutcome> {
    let statement = parser.parse_statement(csv_bytes)?;
    let mut outcome = import_transactions(
        conn,
        parser,
        account_label,
        source_name,
        &statement.transactions,
    )?;
    outcome.skipped_rows = statement.skipped;
    Ok(outcome)
}

/// Insert already-normalized transactions. Re-importing the same rows is a no-op.
pub fn import_transactions(
    conn: &mut Connection,
    parser: &dyn StatementParser,
    account_label: &str,
    source_name: Option<&str>,
    transactions: &[NormalizedTransaction],
) -> Result<ImportOutcome> {
    let label = account_label.trim();
    if label.is_empty() {
        return Err(Error::EmptyAccount);
    }
    let profile = parser.profile();
    let source = source_name.map(str::trim).filter(|name| !name.is_empty());
    let imported_at = timestamp();

    // Take the write lock up front. A deferred transaction that reads first
    // cannot be retried by the busy handler once another connection has
    // written in between.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let account_id = upsert_account(&tx, label, profile.id)?;
    let mut inserted = 0usize;
    let mut duplicates_skipped = 0usize;
    let mut numbers = RowHashes::default();

    for transaction in transactions {
        if let Some(isin) = &transaction.isin {
            upsert_security(
                &tx,
                isin,
                &transaction.security_name,
                &transaction.trade_date.to_string(),
            )?;
        }
        let hash = numbers.number(content_hash(profile.id, label, transaction));
        let changed = tx.execute(
            "INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                taxes, fees, isin, value, value_currency, security_name, raw_type, source_name,
                imported_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(content_hash) DO NOTHING",
            params![
                account_id,
                hash,
                transaction.trade_date.to_string(),
                transaction.kind.as_str(),
                transaction.currency,
                canonical_decimal(transaction.price),
                transaction.shares.map(canonical_decimal),
                canonical_decimal(transaction.amount),
                transaction.taxes.map(canonical_decimal),
                transaction.fees.map(canonical_decimal),
                transaction.isin.clone(),
                canonical_decimal(transaction.value),
                transaction.value_currency,
                transaction.security_name,
                transaction.raw_type,
                source,
                imported_at,
            ],
        )?;
        if changed == 1 {
            inserted += 1;
        } else {
            duplicates_skipped += 1;
        }
    }

    rebuild_positions(&tx, account_id)?;
    tx.commit()?;

    Ok(ImportOutcome {
        account_label: label.to_string(),
        broker_id: profile.id.to_string(),
        source_name: source.map(str::to_string),
        parsed: transactions.len(),
        inserted,
        duplicates_skipped,
        skipped_rows: Vec::new(),
    })
}

/// When a statement last brought new transactions.
pub fn last_import_at(conn: &Connection) -> Result<Option<String>> {
    Ok(
        conn.query_row("SELECT MAX(imported_at) FROM transactions", [], |row| {
            row.get(0)
        })?,
    )
}

fn upsert_account(tx: &rusqlite::Transaction<'_>, label: &str, broker: &str) -> Result<i64> {
    let owner_id = crate::family::joint_member_id(tx).ok();
    if owner_id.is_some() {
        tx.execute(
            "INSERT INTO accounts (label, broker, created_at, owner_id) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(label) DO NOTHING",
            params![label, broker, timestamp(), owner_id],
        )?;
    } else {
        tx.execute(
            "INSERT INTO accounts (label, broker, created_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(label) DO NOTHING",
            params![label, broker, timestamp()],
        )?;
    }
    let (id, existing): (i64, String) = tx.query_row(
        "SELECT id, broker FROM accounts WHERE label = ?1",
        params![label],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if existing != broker {
        return Err(Error::BrokerMismatch {
            label: label.to_string(),
            existing,
            incoming: broker.to_string(),
        });
    }
    if column_exists(tx, "accounts", "display_name")? {
        tx.execute(
            "UPDATE accounts
             SET display_name = COALESCE(NULLIF(display_name, ''), label),
                 category = COALESCE(NULLIF(category, ''), ?1)
             WHERE id = ?2",
            params![crate::accounts::default_pillar(label), id],
        )?;
    }
    Ok(id)
}

fn upsert_security(
    tx: &rusqlite::Transaction<'_>,
    isin: &str,
    name: &str,
    as_of: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO securities (isin, name, as_of) VALUES (?1, ?2, ?3)
         ON CONFLICT(isin) DO UPDATE SET
            name = excluded.name,
            as_of = excluded.as_of
         WHERE excluded.as_of > securities.as_of",
        params![isin, name, as_of],
    )?;
    Ok(())
}

/// Rebuild every account's derived positions after an alias change.
pub fn rebuild_all_positions(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("SELECT id FROM accounts ORDER BY id")?;
    let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row?);
    }
    drop(stmt);
    for account_id in ids {
        rebuild_positions(conn, account_id)?;
    }
    Ok(())
}

fn rebuild_positions(conn: &Connection, account_id: i64) -> Result<()> {
    let aliases = crate::isin_alias::alias_map(conn)?;
    let mut fills = load_fills(conn, account_id)?;
    crate::positions::remap_fill_isins(&mut fills, &aliases)?;
    let positions = compute_positions(&fills)?;
    conn.execute(
        "DELETE FROM positions WHERE account_id = ?1",
        params![account_id],
    )?;
    if positions.is_empty() {
        return Ok(());
    }
    let latest = latest_securities(conn, account_id, &aliases)?;
    for position in positions {
        ensure_canonical_security(conn, &position.isin, latest.get(&position.isin))?;
        insert_position(conn, account_id, &position)?;
    }
    Ok(())
}

fn load_fills(conn: &Connection, account_id: i64) -> Result<Vec<Fill>> {
    let mut stmt = conn.prepare(
        "SELECT id, trade_date, kind, isin, shares, value, value_currency
         FROM transactions
         WHERE account_id = ?1
         ORDER BY trade_date, id",
    )?;
    let rows = stmt.query_map(params![account_id], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
        ))
    })?;
    let mut fills = Vec::new();
    for row in rows {
        let (id, trade_date, kind, isin, shares, value, value_currency) = row?;
        fills.push(Fill {
            id,
            trade_date: parse_date(&trade_date)?,
            kind: parse_kind(kind)?,
            isin,
            shares: parse_optional_decimal(shares)?,
            value: parse_required_decimal(value)?,
            value_currency,
        });
    }
    Ok(fills)
}

fn ensure_canonical_security(
    conn: &Connection,
    canonical: &str,
    latest: Option<&NamedOn>,
) -> Result<()> {
    let (name, as_of) = latest.map_or((canonical, "1970-01-01"), |(name, as_of)| {
        (name.as_str(), as_of.as_str())
    });
    conn.execute(
        "INSERT INTO securities (isin, name, as_of) VALUES (?1, ?2, ?3)
         ON CONFLICT(isin) DO UPDATE SET
            name = excluded.name,
            as_of = excluded.as_of
         WHERE excluded.as_of > securities.as_of
            OR securities.name = securities.isin",
        params![canonical, name, as_of],
    )?;
    Ok(())
}

/// Name of a security and the trade date it comes from.
type NamedOn = (String, String);

/// The name in the latest trade of each canonical ISIN in one account.
fn latest_securities(
    conn: &Connection,
    account_id: i64,
    aliases: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, NamedOn>> {
    let mut stmt = conn.prepare(
        "SELECT isin, security_name, trade_date
         FROM transactions
         WHERE account_id = ?1 AND isin IS NOT NULL
         ORDER BY trade_date, id",
    )?;
    let mut rows = stmt.query(params![account_id])?;
    let mut latest = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let isin = crate::isin_alias::resolve_isin(text_column(row, 0)?, aliases)?;
        latest.insert(isin, (row.get(1)?, row.get(2)?));
    }
    Ok(latest)
}

fn insert_position(conn: &Connection, account_id: i64, position: &Position) -> Result<()> {
    conn.execute(
        "INSERT INTO positions (
            account_id, isin, shares, cost_basis_chf, realized_pnl_chf, dividends_chf,
            figures_incomplete
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            account_id,
            position.isin,
            canonical_decimal(position.shares),
            canonical_decimal(position.cost_basis_chf),
            canonical_decimal(position.realized_pnl_chf),
            canonical_decimal(position.dividends_chf),
            if position.figures_incomplete {
                1i64
            } else {
                0i64
            },
        ],
    )?;
    Ok(())
}

pub fn list_transactions(conn: &Connection) -> Result<Vec<StoredTransaction>> {
    let mut stmt = conn.prepare(
        "SELECT t.id, a.label, t.trade_date, t.kind, t.currency, t.price, t.shares, t.amount,
                t.taxes, t.fees, t.isin, t.value, t.value_currency, t.security_name, t.raw_type,
                t.content_hash
         FROM transactions t
         JOIN accounts a ON a.id = t.account_id
         ORDER BY a.id, t.trade_date, t.id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, Option<String>>(8)?,
            row.get::<_, Option<String>>(9)?,
            row.get::<_, Option<String>>(10)?,
            row.get::<_, String>(11)?,
            row.get::<_, String>(12)?,
            row.get::<_, String>(13)?,
            row.get::<_, String>(14)?,
            row.get::<_, String>(15)?,
        ))
    })?;
    let mut transactions = Vec::new();
    for row in rows {
        let (
            id,
            account_label,
            trade_date,
            kind,
            currency,
            price,
            shares,
            amount,
            taxes,
            fees,
            isin,
            value,
            value_currency,
            security_name,
            raw_type,
            content_hash,
        ) = row?;
        transactions.push(StoredTransaction {
            id,
            account_label,
            trade_date: parse_date(&trade_date)?,
            kind: parse_kind(kind)?,
            currency,
            price: parse_required_decimal(price)?,
            shares: parse_optional_decimal(shares)?,
            amount: parse_required_decimal(amount)?,
            taxes: parse_optional_decimal(taxes)?,
            fees: parse_optional_decimal(fees)?,
            isin,
            value: parse_required_decimal(value)?,
            value_currency,
            security_name,
            raw_type,
            content_hash,
        });
    }
    Ok(transactions)
}

pub fn list_positions(conn: &Connection) -> Result<Vec<StoredPosition>> {
    let mut stmt = conn.prepare(
        "SELECT a.label, p.isin, s.name, p.shares, p.cost_basis_chf, p.realized_pnl_chf,
                p.dividends_chf, p.figures_incomplete
         FROM positions p
         JOIN accounts a ON a.id = p.account_id
         JOIN securities s ON s.isin = p.isin
         ORDER BY a.id, p.isin",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, i64>(7)?,
        ))
    })?;
    let mut positions = Vec::new();
    for row in rows {
        let (
            account_label,
            isin,
            security_name,
            shares,
            cost_basis_chf,
            realized_pnl_chf,
            dividends_chf,
            figures_incomplete,
        ) = row?;
        positions.push(StoredPosition {
            account_label,
            isin,
            security_name,
            shares: parse_required_decimal(shares)?,
            cost_basis_chf: parse_required_decimal(cost_basis_chf)?,
            realized_pnl_chf: parse_required_decimal(realized_pnl_chf)?,
            dividends_chf: parse_required_decimal(dividends_chf)?,
            figures_incomplete: figures_incomplete != 0,
        });
    }
    Ok(positions)
}

pub fn portfolio_summary(conn: &Connection) -> Result<PortfolioSummary> {
    let balances = list_cash_balances(conn)?;
    let labels = balances
        .iter()
        .map(|balance| balance.account_label.clone())
        .collect::<Vec<_>>();
    let mut summary = summarize(&labels, &summary_inputs(conn)?);
    for balance in balances {
        if let Some(account) = summary
            .accounts
            .iter_mut()
            .find(|account| account.label == balance.account_label)
        {
            account.cash_balance_chf = balance.amount_chf;
        }
    }
    Ok(summary)
}

/// The columns of each transaction that the summary adds up, in no order.
fn summary_inputs(conn: &Connection) -> Result<Vec<SummaryInput>> {
    let mut stmt = conn.prepare(
        "SELECT a.label, t.kind, t.value, t.value_currency
         FROM transactions t
         JOIN accounts a ON a.id = t.account_id",
    )?;
    let mut rows = stmt.query([])?;
    let mut inputs = Vec::new();
    while let Some(row) = rows.next()? {
        inputs.push(SummaryInput {
            account_label: row.get(0)?,
            kind: parse_kind(row.get(1)?)?,
            value: parse_required_decimal(row.get(2)?)?,
            value_currency: row.get(3)?,
        });
    }
    Ok(inputs)
}

fn list_cash_balances(conn: &Connection) -> Result<Vec<CashBalance>> {
    let mut stmt = conn.prepare(
        "SELECT label, cash_balance_chf, cash_balance_updated_at
         FROM accounts
         ORDER BY id",
    )?;
    let mapped = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut balances = Vec::new();
    for row in mapped {
        let (account_label, amount, updated_at) = row?;
        balances.push(CashBalance {
            account_label,
            amount_chf: parse_required_decimal(amount)?,
            updated_at,
        });
    }
    Ok(balances)
}

fn parse_required_decimal(value: String) -> Result<Decimal> {
    Decimal::from_str(&value).map_err(|_| Error::Data(format!("invalid stored decimal '{value}'")))
}

fn parse_optional_decimal(value: Option<String>) -> Result<Option<Decimal>> {
    value.map(parse_required_decimal).transpose()
}

fn parse_kind(value: String) -> Result<TransactionKind> {
    TransactionKind::from_stored(&value)
        .ok_or_else(|| Error::Data(format!("unknown transaction kind '{value}'")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cash::list_account_cash;
    use crate::pricing::{list_fx_rates, list_market_prices, set_manual_fx_rate, set_manual_price};
    use crate::settings::get_base_currency;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    #[test]
    fn rejects_a_future_schema_version() {
        let conn = Connection::open_in_memory().unwrap();
        let future = SCHEMA_VERSION + 1;
        conn.pragma_update(None, "user_version", future).unwrap();
        let err = init(&conn).unwrap_err();
        assert!(matches!(err, Error::UnsupportedSchema(version) if version == future));
    }

    #[test]
    fn migration_is_idempotent() {
        let conn = open_in_memory().unwrap();
        init(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let settings: i64 = conn
            .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
            .unwrap();
        assert_eq!(settings, 0);
        assert_eq!(get_base_currency(&conn).unwrap(), "CHF");
        let price_table: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'security_prices'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(price_table, 1);
    }

    #[test]
    fn the_summary_equals_adding_up_the_listed_transactions() {
        let mut conn = open_in_memory().unwrap();
        let header = "date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name";
        for (label, rows) in [
            (
                "Second",
                "2024-03-01,Buy,CHF,10,2,20,,,IE00SYNTH001,20.15,CHF,Sample ETF
2024-03-02,Sell,CHF,11,1,11,,,IE00SYNTH001,-10.905,CHF,Sample ETF
2024-03-03,Buy,USD,10,1,10,,,IE00SYNTH001,10,USD,Sample ETF",
            ),
            (
                "First",
                "2024-01-02,Buy,CHF,7,1,7,,,IE00SYNTH002,7.001,CHF,Sample Bond
2024-01-01,Dividend,CHF,1,,1,,,IE00SYNTH002,0.85,CHF,Sample Bond",
            ),
        ] {
            let csv = format!("{header}\n{rows}\n");
            let parser = crate::broker::DepotCsvParser;
            import_bytes(&mut conn, &parser, label, None, csv.as_bytes()).unwrap();
        }
        crate::accounts::create_cash_account(&conn, "Empty").unwrap();

        let listed: Vec<SummaryInput> = list_transactions(&conn)
            .unwrap()
            .into_iter()
            .map(|transaction| SummaryInput {
                account_label: transaction.account_label,
                kind: transaction.kind,
                value: transaction.value,
                value_currency: transaction.value_currency,
            })
            .collect();
        assert_eq!(listed.len(), 5);
        let expected = summarize(&["Second", "First", "Empty"], &listed);
        assert_eq!(portfolio_summary(&conn).unwrap(), expected);
        let bought = &expected.accounts[0].by_kind[&TransactionKind::Buy];
        assert_eq!(bought.count, 2);
        assert_eq!(bought.chf_total.to_string(), "20.15");
    }

    #[test]
    fn migrates_a_price_cache_onto_schema_v2() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE securities (
                isin TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                as_of TEXT NOT NULL
            );
            INSERT INTO securities (isin, name, as_of)
            VALUES ('IE00SYNTH001', 'Sample Equity ETF', '2024-01-01');
            PRAGMA user_version = 2;",
        )
        .unwrap();
        init(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(get_base_currency(&conn).unwrap(), "CHF");
    }

    #[test]
    fn migrates_manual_cash_from_schema_v1() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE accounts (
                id INTEGER PRIMARY KEY,
                label TEXT NOT NULL UNIQUE,
                broker TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            INSERT INTO accounts (label, broker, created_at)
            VALUES ('Sample', 'depot_csv', '2024-01-01T00:00:00Z');
            PRAGMA user_version = 1;",
        )
        .unwrap();
        init(&conn).unwrap();
        let balance = get_cash_balance(&conn, "Sample").unwrap();
        assert_eq!(balance.amount_chf, Decimal::ZERO);
        assert_eq!(balance.updated_at, None);
        let updated =
            set_cash_balance(&conn, "Sample", Decimal::from_str("10.50").unwrap()).unwrap();
        assert_eq!(updated.amount_chf, Decimal::from_str("10.50").unwrap());
        assert!(updated.updated_at.is_some());
        let stored = get_cash_balance(&conn, " Sample ").unwrap();
        assert_eq!(stored.amount_chf, Decimal::from_str("10.5").unwrap());
        let missing = get_cash_balance(&conn, "Missing").unwrap_err();
        assert!(matches!(missing, Error::UnknownAccount(_)));
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(get_base_currency(&conn).unwrap(), "CHF");
        let stored = set_manual_price(
            &conn,
            "IE00SYNTH001",
            "2024-06-01",
            Decimal::from_str("10").unwrap(),
            "CHF",
            None,
        )
        .unwrap();
        assert_eq!(stored.price, Decimal::from_str("10").unwrap());
        assert_eq!(list_market_prices(&conn, None).unwrap().len(), 1);
    }

    #[test]
    fn migrates_market_data_and_settings_from_schema_v2() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(LEDGER_SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO accounts (
                label, broker, created_at, cash_balance_chf, cash_balance_updated_at
             ) VALUES ('Sample', 'depot_csv', '2024-01-01T00:00:00Z', '12.50', '2024-02-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute_batch("PRAGMA user_version = 2;").unwrap();
        init(&conn).unwrap();
        init(&conn).unwrap();

        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let balance = get_cash_balance(&conn, "Sample").unwrap();
        assert_eq!(balance.amount_chf, Decimal::from_str("12.50").unwrap());
        assert_eq!(balance.updated_at.as_deref(), Some("2024-02-01T00:00:00Z"));
        assert_eq!(get_base_currency(&conn).unwrap(), "CHF");
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('base_currency', 'EUR')",
            [],
        )
        .unwrap();
        assert_eq!(get_base_currency(&conn).unwrap(), "CHF");
        set_manual_price(
            &conn,
            "us00synth001",
            "2024-06-01",
            Decimal::from_str("12.00").unwrap(),
            "usd",
            None,
        )
        .unwrap();
        set_manual_price(
            &conn,
            "US00SYNTH001",
            "2024-06-01",
            Decimal::from_str("12.50").unwrap(),
            "USD",
            None,
        )
        .unwrap();
        let prices = list_market_prices(&conn, Some("US00SYNTH001")).unwrap();
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].isin, "US00SYNTH001");
        assert_eq!(prices[0].price, Decimal::from_str("12.5").unwrap());
        assert_eq!(prices[0].currency, "USD");
        let raw: String = conn
            .query_row(
                "SELECT price FROM market_prices WHERE isin = 'US00SYNTH001'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, "12.5");
    }

    #[test]
    fn migrates_market_tables_onto_the_desktop_schema_v3() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE securities (
                isin TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                as_of TEXT NOT NULL
            );
            INSERT INTO securities (isin, name, as_of)
            VALUES ('IE00SYNTH001', 'Sample Equity ETF', '2024-01-01');
            CREATE TABLE security_prices (
                isin TEXT PRIMARY KEY REFERENCES securities(isin),
                price_chf TEXT NOT NULL,
                as_of TEXT NOT NULL,
                source TEXT NOT NULL
            );
            INSERT INTO security_prices (isin, price_chf, as_of, source)
            VALUES ('IE00SYNTH001', '10.5', '2024-06-01', 'cache');
            PRAGMA user_version = 3;",
        )
        .unwrap();
        init(&conn).unwrap();
        init(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let price: String = conn
            .query_row("SELECT price_chf FROM security_prices", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(price, "10.5");
        assert_eq!(get_base_currency(&conn).unwrap(), "CHF");
        set_manual_fx_rate(
            &conn,
            "USD",
            "CHF",
            "2024-06-01",
            Decimal::from_str("0.90").unwrap(),
            None,
        )
        .unwrap();
        let rates = list_fx_rates(&conn).unwrap();
        assert_eq!(rates.len(), 1);
        assert_eq!(rates[0].rate, Decimal::from_str("0.9").unwrap());
    }

    #[test]
    fn migrates_nonzero_chf_cash_into_per_currency_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE accounts (
                id INTEGER PRIMARY KEY,
                label TEXT NOT NULL UNIQUE,
                broker TEXT NOT NULL,
                created_at TEXT NOT NULL,
                cash_balance_chf TEXT NOT NULL DEFAULT '0',
                cash_balance_updated_at TEXT
            );
            INSERT INTO accounts (
                label, broker, created_at, cash_balance_chf, cash_balance_updated_at
            ) VALUES
                ('Sample', 'depot_csv', '2024-01-01T00:00:00Z', '12.50', '2024-06-01T00:00:00Z'),
                ('Empty', 'depot_csv', '2024-01-02T00:00:00Z', '0', NULL);
            PRAGMA user_version = 3;",
        )
        .unwrap();
        init(&conn).unwrap();
        let rows = list_account_cash(&conn, None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].account_label, "Sample");
        assert_eq!(rows[0].currency, "CHF");
        assert_eq!(rows[0].amount, Decimal::from_str("12.5").unwrap());
        assert_eq!(rows[0].updated_at, "2024-06-01T00:00:00Z");
        assert!(list_account_cash(&conn, Some("Empty")).unwrap().is_empty());

        let usd =
            set_account_cash(&conn, "Sample", "usd", Decimal::from_str("40").unwrap()).unwrap();
        assert_eq!(usd.currency, "USD");
        let eur =
            set_account_cash(&conn, "Sample", "EUR", Decimal::from_str("15").unwrap()).unwrap();
        assert_eq!(eur.currency, "EUR");
        let listed = list_account_cash(&conn, Some("Sample")).unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|row| row.currency.as_str())
                .collect::<Vec<_>>(),
            vec!["CHF", "EUR", "USD"]
        );
        set_account_cash(&conn, "Sample", "EUR", Decimal::ZERO).unwrap();
        let after = list_account_cash(&conn, Some("Sample")).unwrap();
        assert_eq!(after.len(), 2);
        assert_eq!(
            get_cash_balance(&conn, "Sample").unwrap().amount_chf,
            Decimal::from_str("12.5").unwrap()
        );
        assert!(matches!(
            set_account_cash(&conn, "Sample", "US", Decimal::ONE),
            Err(Error::InvalidCurrency(_))
        ));
    }

    #[test]
    fn migrates_schema_v4_prices_without_losing_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE market_prices (
                isin TEXT NOT NULL,
                as_of_date TEXT NOT NULL,
                price TEXT NOT NULL,
                currency TEXT NOT NULL,
                source TEXT NOT NULL,
                fetched_at TEXT NOT NULL,
                PRIMARY KEY (isin, as_of_date, source)
            );
            INSERT INTO market_prices (isin, as_of_date, price, currency, source, fetched_at)
            VALUES
                ('IE00SYNTH001', '2024-06-01', '10.5', 'CHF', 'manual', '2024-06-01T08:00:00Z'),
                ('US00SYNTH001', '2024-06-01', '12', 'USD', 'manual', '2024-06-01T08:00:00Z');
            CREATE TABLE fx_rates (
                base_currency TEXT NOT NULL,
                quote_currency TEXT NOT NULL,
                as_of_date TEXT NOT NULL,
                rate TEXT NOT NULL,
                source TEXT NOT NULL,
                fetched_at TEXT NOT NULL,
                PRIMARY KEY (base_currency, quote_currency, as_of_date, source)
            );
            CREATE TABLE settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            PRAGMA user_version = 4;",
        )
        .unwrap();
        init(&conn).unwrap();
        init(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let prices = list_market_prices(&conn, None).unwrap();
        assert_eq!(prices.len(), 2);
        assert_eq!(prices[0].price, Decimal::from_str("10.5").unwrap());
        assert_eq!(prices[1].currency, "USD");
        set_manual_price(
            &conn,
            "IE00SYNTH001",
            "2024-06-01",
            Decimal::from_str("11").unwrap(),
            "EUR",
            None,
        )
        .unwrap();
        let same_day = list_market_prices(&conn, Some("IE00SYNTH001")).unwrap();
        assert_eq!(same_day.len(), 2);
        let listings: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'instrument_listings'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(listings, 1);
    }

    #[test]
    fn schema_v23_forgets_pound_closes_once() {
        let conn = open_in_memory().unwrap();
        let store = "INSERT INTO historical_security_prices VALUES
                ('GB00SYNTH001', '2024-06-03', '1', 'GBP', 'yahoo', '2024-06-04T00:00:00Z'),
                ('CH00SYNTH001', '2024-06-03', '7', 'CHF', 'yahoo', '2024-06-04T00:00:00Z');
             INSERT INTO historical_coverage VALUES
                ('isin:GB00SYNTH001', '2024-06-03'), ('isin:CH00SYNTH001', '2024-06-03');";
        let left = |sql: &str| -> Vec<String> {
            conn.prepare(sql)
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        conn.execute_batch(store).unwrap();
        conn.execute_batch("PRAGMA user_version = 22;").unwrap();
        init(&conn).unwrap();
        assert_eq!(
            left("SELECT isin FROM historical_security_prices"),
            ["CH00SYNTH001"]
        );
        assert_eq!(
            left("SELECT series FROM historical_coverage"),
            ["isin:CH00SYNTH001"]
        );

        // Closes fetched after the upgrade are right and stay.
        conn.execute_batch(
            "DELETE FROM historical_security_prices; DELETE FROM historical_coverage;",
        )
        .unwrap();
        conn.execute_batch(store).unwrap();
        init(&conn).unwrap();
        assert_eq!(left("SELECT isin FROM historical_security_prices").len(), 2);
    }

    #[test]
    fn migrates_schema_v5_to_named_cash_and_crypto() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(LEDGER_SCHEMA).unwrap();
        conn.execute_batch(MARKET_SCHEMA).unwrap();
        crate::listings::ensure_listings_table(&conn).unwrap();
        conn.execute_batch("PRAGMA user_version = 5;").unwrap();
        init(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        let kind: String = conn
            .query_row(
                "SELECT kind FROM accounts WHERE label = 'Joint Savings'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kind, "cash");
        let crypto_table: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'crypto_holdings'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(crypto_table, 1);
    }

    #[test]
    fn migrates_schema_v6_to_net_worth_snapshots() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(LEDGER_SCHEMA).unwrap();
        conn.execute_batch(MARKET_SCHEMA).unwrap();
        crate::listings::ensure_listings_table(&conn).unwrap();
        crate::cash::ensure_account_cash(&conn).unwrap();
        crate::accounts::ensure_account_kind(&conn).unwrap();
        crate::crypto::ensure_crypto_table(&conn).unwrap();
        conn.execute_batch("PRAGMA user_version = 6;").unwrap();
        init(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let snapshots: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'net_worth_snapshots'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(snapshots, 1);
    }

    #[test]
    fn migrates_schema_v7_to_family_and_manual_items() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(LEDGER_SCHEMA).unwrap();
        conn.execute_batch(MARKET_SCHEMA).unwrap();
        crate::listings::ensure_listings_table(&conn).unwrap();
        crate::cash::ensure_account_cash(&conn).unwrap();
        crate::accounts::ensure_account_kind(&conn).unwrap();
        crate::crypto::ensure_crypto_table(&conn).unwrap();
        crate::history::ensure_snapshots_table(&conn).unwrap();
        conn.execute_batch("PRAGMA user_version = 7;").unwrap();
        init(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let members = crate::family::list_family_members(&conn).unwrap();
        assert_eq!(members.len(), 3);
        assert_eq!(members[0].name, "Person A");
        assert_eq!(members[1].name, "Person B");
        assert_eq!(members[2].name, "Joint");
        let manuals: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'manual_items'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(manuals, 1);
    }

    #[test]
    fn migrates_schema_v8_to_cashflow_tables() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(LEDGER_SCHEMA).unwrap();
        conn.execute_batch(MARKET_SCHEMA).unwrap();
        crate::listings::ensure_listings_table(&conn).unwrap();
        crate::cash::ensure_account_cash(&conn).unwrap();
        crate::accounts::ensure_account_kind(&conn).unwrap();
        crate::crypto::ensure_crypto_table(&conn).unwrap();
        crate::history::ensure_snapshots_table(&conn).unwrap();
        crate::family::ensure_family_schema(&conn).unwrap();
        crate::manual::ensure_manual_table(&conn).unwrap();
        crate::history::ensure_snapshot_manual_columns(&conn).unwrap();
        conn.execute_batch("PRAGMA user_version = 8;").unwrap();
        init(&conn).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let incomes: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'member_incomes'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let expenses: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'recurring_expenses'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(incomes, 1);
        assert_eq!(expenses, 1);
    }

    #[test]
    fn migrates_schema_v9_to_isin_aliases_without_losing_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(LEDGER_SCHEMA).unwrap();
        conn.execute_batch(MARKET_SCHEMA).unwrap();
        crate::listings::ensure_listings_table(&conn).unwrap();
        crate::cash::ensure_account_cash(&conn).unwrap();
        crate::accounts::ensure_account_kind(&conn).unwrap();
        crate::crypto::ensure_crypto_table(&conn).unwrap();
        crate::history::ensure_snapshots_table(&conn).unwrap();
        crate::family::ensure_family_schema(&conn).unwrap();
        crate::manual::ensure_manual_table(&conn).unwrap();
        crate::history::ensure_snapshot_manual_columns(&conn).unwrap();
        crate::cashflow::ensure_cashflow_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO accounts (label, broker, created_at, cash_balance_chf, cash_balance_updated_at, kind)
             VALUES ('Sample', 'depot_csv', '2024-01-01T00:00:00Z', '25', '2024-06-01T00:00:00Z', 'broker')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO securities (isin, name, as_of) VALUES ('IE00SYNTH001', 'Sample Equity ETF', '2024-01-15')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                taxes, fees, isin, value, value_currency, security_name, raw_type, source_name, imported_at
             ) VALUES (
                1, 'hash-synth-1', '2024-01-15', 'Buy', 'CHF', '10', '2', '20',
                NULL, NULL, 'IE00SYNTH001', '20', 'CHF', 'Sample Equity ETF', 'Buy', 'synthetic.csv',
                '2024-01-15T00:00:00Z'
             )",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO positions (
                account_id, isin, shares, cost_basis_chf, realized_pnl_chf, dividends_chf, figures_incomplete
             ) VALUES (1, 'IE00SYNTH001', '2', '20', '0', '0', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO market_prices (isin, as_of_date, price, currency, source, fetched_at)
             VALUES ('IE00SYNTH001', '2024-06-01', '12.5', 'CHF', 'manual', '2024-06-01T08:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO fx_rates (base_currency, quote_currency, as_of_date, rate, source, fetched_at)
             VALUES ('USD', 'CHF', '2024-06-01', '0.9', 'manual', '2024-06-01T08:00:00Z')",
            [],
        )
        .unwrap();
        // Version 9 had no dated balances, so the cash row is written directly.
        conn.execute(
            "INSERT INTO account_cash_balances (account_id, currency, amount, updated_at)
             VALUES (1, 'CHF', '25', '2024-06-01T00:00:00Z')
             ON CONFLICT (account_id, currency) DO UPDATE SET amount = excluded.amount",
            [],
        )
        .unwrap();
        // Version 9 stored a wallet as free text on the coin, so the row is written as it was then.
        conn.execute(
            "INSERT INTO crypto_holdings (
                symbol, name, quantity, wallet_label, coingecko_id, owner_id, created_at, updated_at
             ) VALUES ('BTC', 'Sample coin', '1', 'Crypto', 'bitcoin', ?1,
                       '2024-06-01T00:00:00Z', '2024-06-01T00:00:00Z')",
            params![crate::family::joint_member_id(&conn).unwrap()],
        )
        .unwrap();
        crate::manual::create_manual_item(
            &conn,
            crate::manual::ManualItemInput {
                name: "Sample pension".to_string(),
                category: crate::manual::CATEGORY_PILLAR2.to_string(),
                is_liability: None,
                amount: Decimal::from_str("100").unwrap(),
                currency: "CHF".to_string(),
                owner_id: None,
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        let members = crate::family::list_family_members(&conn).unwrap();
        let person = members
            .iter()
            .find(|member| member.kind == crate::family::MEMBER_KIND_PERSON)
            .unwrap();
        crate::cashflow::upsert_member_income(
            &conn,
            person.id,
            crate::cashflow::MemberIncomeInput {
                monthly_gross: Decimal::from_str("1000").unwrap(),
                monthly_net: Decimal::from_str("800").unwrap(),
                salary_months: 12,
                annual_bonus_gross: Decimal::ZERO,
                annual_bonus_net: Decimal::ZERO,
                monthly_allowance: Decimal::ZERO,
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        crate::cashflow::create_recurring_expense(
            &conn,
            crate::cashflow::RecurringExpenseInput {
                name: "Sample rent".to_string(),
                category: crate::cashflow::CATEGORY_HOUSING.to_string(),
                amount: Decimal::from_str("50").unwrap(),
                currency: "CHF".to_string(),
                frequency: crate::cashflow::FREQUENCY_MONTHLY.to_string(),
                owner_id: None,
                notes: None,
            },
        )
        .unwrap();
        conn.execute(
            "INSERT INTO net_worth_snapshots (
                snapshot_date, base_currency, total_net_worth, invested_assets, cash_total,
                crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities
             ) VALUES ('2024-06-01', 'CHF', '125', '25', '25', '0', '5', '2024-06-01T08:00:00Z', '100', '0')",
            [],
        )
        .unwrap();
        conn.execute_batch("PRAGMA user_version = 9;").unwrap();

        init(&conn).unwrap();
        init(&conn).unwrap();

        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(list_transactions(&conn).unwrap().len(), 1);
        assert_eq!(
            list_positions(&conn).unwrap()[0].shares,
            Decimal::from_str("2").unwrap()
        );
        assert_eq!(list_market_prices(&conn, None).unwrap().len(), 1);
        assert_eq!(list_fx_rates(&conn).unwrap().len(), 1);
        assert_eq!(
            crate::cash::list_account_cash(&conn, Some("Sample")).unwrap()[0].amount,
            Decimal::from_str("25").unwrap()
        );
        assert_eq!(crate::crypto::list_crypto_holdings(&conn).unwrap().len(), 1);
        assert_eq!(crate::family::list_family_members(&conn).unwrap().len(), 3);
        assert_eq!(crate::manual::list_manual_items(&conn).unwrap().len(), 1);
        assert_eq!(
            crate::cashflow::list_member_incomes(&conn).unwrap().len(),
            1
        );
        assert_eq!(
            crate::cashflow::list_recurring_expenses(&conn)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            crate::history::list_net_worth_history(&conn).unwrap().len(),
            1
        );

        let aliases: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'isin_aliases'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(aliases, 1);

        crate::isin_alias::upsert_isin_alias(
            &conn,
            "IE00SYNTH001",
            "IE00SYNTH002",
            Some("fund merger"),
        )
        .unwrap();
        let stored = crate::isin_alias::list_isin_aliases(&conn).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].to_isin, "IE00SYNTH002");
        crate::isin_alias::upsert_isin_alias(&conn, "IE00SYNTH002", "IE00SYNTH003", None).unwrap();
        let cycle =
            crate::isin_alias::upsert_isin_alias(&conn, "IE00SYNTH003", "IE00SYNTH001", None)
                .unwrap_err();
        assert!(matches!(cycle, Error::IsinAliasCycle { .. }));
        crate::isin_alias::delete_isin_alias(&conn, "IE00SYNTH002").unwrap();
        crate::isin_alias::delete_isin_alias(&conn, "IE00SYNTH001").unwrap();
        assert!(crate::isin_alias::list_isin_aliases(&conn)
            .unwrap()
            .is_empty());
        assert_eq!(list_transactions(&conn).unwrap().len(), 1);
    }
}
