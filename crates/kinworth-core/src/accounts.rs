//! Bank accounts, depots, and crypto wallets stored in one `accounts` table.
//!
//! Two independent columns describe an account. `kind` says what the account
//! holds: `cash` (bank account), `broker` (depot), or `crypto` (wallet).
//! `category` is the pension pillar: `free_assets`, `pillar3a`, or `pillar2`.
//! Bank accounts and depots accept every pillar. Crypto wallets always stay in
//! `free_assets`.
//!
//! Broker accounts keep stable ledger keys. The built-in keys remain `Freies`
//! and `3a`. Custom accounts use a unique stored label. Display name,
//! institution, pillar, and owner are editable without rewriting imported
//! transaction hashes.

use rusqlite::{params, Connection, OptionalExtension};

use crate::db_util::{add_column_if_missing, column_exists, table_exists, timestamp};
use crate::error::{Error, Result};

/// Broker id stored for a hand-maintained account: a bank account or a crypto wallet.
pub const CASH_ACCOUNT_BROKER: &str = "manual";
/// `accounts.kind` value for a bank account.
pub const CASH_ACCOUNT_KIND: &str = "cash";
/// `accounts.kind` value for a depot that receives broker statements.
pub const BROKER_ACCOUNT_KIND: &str = "broker";
/// `accounts.kind` value for a crypto wallet.
pub const CRYPTO_ACCOUNT_KIND: &str = "crypto";
/// Default broker id for a user-created investment account.
pub const DEFAULT_BROKER_ID: &str = "depot_csv";
/// Pillar stored in `accounts.category` for freely available assets.
pub const CATEGORY_FREE_ASSETS: &str = "free_assets";
/// Pillar stored in `accounts.category` for Pillar 3a.
pub const CATEGORY_PILLAR3A: &str = "pillar3a";
/// Pillar stored in `accounts.category` for Pillar 2. Manual items use the same id.
pub const CATEGORY_PILLAR2: &str = crate::manual::CATEGORY_PILLAR2;

/// Category written on bank accounts before schema version 15, when the column
/// mixed account kind and pillar. It is read as `free_assets`.
const LEGACY_CATEGORY_CASH: &str = "cash";

const MAX_NAME_CHARS: usize = 64;
const MAX_INSTITUTION_CHARS: usize = 64;

/// One ledger account: a bank account, a depot, or a crypto wallet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerAccount {
    pub label: String,
    pub kind: String,
    pub broker: String,
    pub owner_id: Option<i64>,
    pub display_name: String,
    pub category: String,
    pub institution: Option<String>,
    pub institution_id: Option<i64>,
}

/// Fields accepted when creating a bank account, a depot, or a crypto wallet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountInput {
    pub name: String,
    pub kind: String,
    pub category: Option<String>,
    pub owner_id: Option<i64>,
    pub institution: Option<String>,
}

/// Fields accepted when editing an existing account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountUpdate {
    pub display_name: Option<String>,
    pub category: Option<String>,
    pub owner_id: Option<i64>,
    pub institution: Option<String>,
}

/// Add `accounts.kind` and mark existing rows as broker accounts.
pub fn ensure_account_kind(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "accounts")? {
        return Ok(());
    }
    if !column_exists(conn, "accounts", "kind")? {
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN kind TEXT NOT NULL DEFAULT 'broker';")?;
    }
    conn.execute(
        "UPDATE accounts SET kind = 'broker' WHERE kind IS NULL OR kind = ''",
        [],
    )?;
    Ok(())
}

/// Add display name, category, and institution columns used by schema version 11.
pub fn ensure_account_metadata(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "accounts")? {
        return Ok(());
    }
    ensure_account_kind(conn)?;
    add_column_if_missing(conn, "accounts", "display_name", "TEXT")?;
    add_column_if_missing(conn, "accounts", "category", "TEXT")?;
    add_column_if_missing(conn, "accounts", "institution", "TEXT")?;
    conn.execute(
        "UPDATE accounts SET display_name = label
         WHERE display_name IS NULL OR display_name = ''",
        [],
    )?;
    conn.execute(
        "UPDATE accounts SET category = ?1 WHERE label = 'Freies' AND (category IS NULL OR category = '')",
        params![CATEGORY_FREE_ASSETS],
    )?;
    conn.execute(
        "UPDATE accounts SET category = ?1 WHERE label = '3a' AND (category IS NULL OR category = '')",
        params![CATEGORY_PILLAR3A],
    )?;
    conn.execute(
        "UPDATE accounts SET category = ?1 WHERE category IS NULL OR category = ''",
        params![CATEGORY_FREE_ASSETS],
    )?;
    Ok(())
}

/// Store a pillar in every `accounts.category`, as schema version 15 requires.
///
/// Bank accounts written before version 15 carry the legacy value `cash`.
/// Those rows move to `free_assets`. No other column changes.
pub fn ensure_account_pillars(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "accounts")? || !column_exists(conn, "accounts", "category")? {
        return Ok(());
    }
    conn.execute(
        "UPDATE accounts SET category = ?1
         WHERE category IS NULL OR category = '' OR category = ?2",
        params![CATEGORY_FREE_ASSETS, LEGACY_CATEGORY_CASH],
    )?;
    Ok(())
}

/// Accounts in creation order.
pub fn list_ledger_accounts(conn: &Connection) -> Result<Vec<LedgerAccount>> {
    let has_owner = column_exists(conn, "accounts", "owner_id")?;
    let has_display = column_exists(conn, "accounts", "display_name")?;
    let has_category = column_exists(conn, "accounts", "category")?;
    let has_institution = column_exists(conn, "accounts", "institution")?;
    let has_institution_id = column_exists(conn, "accounts", "institution_id")?;
    let has_institutions_table = table_exists(conn, "institutions")?;
    let institution_sql = if has_institution_id && has_institutions_table {
        "COALESCE((SELECT institutions.name FROM institutions WHERE institutions.id = accounts.institution_id), accounts.institution)"
    } else if has_institution {
        "institution"
    } else {
        "NULL"
    };
    let institution_id_sql = if has_institution_id {
        "institution_id"
    } else {
        "NULL"
    };
    let sql = format!(
        "SELECT label, kind, broker, {}, {}, {}, {}, {} FROM accounts ORDER BY id",
        if has_owner { "owner_id" } else { "NULL" },
        if has_display { "display_name" } else { "label" },
        if has_category { "category" } else { "NULL" },
        institution_sql,
        institution_id_sql,
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| {
        let label: String = row.get(0)?;
        let kind: String = row.get(1)?;
        let display_name: Option<String> = row.get(4)?;
        let category: Option<String> = row.get(5)?;
        Ok(LedgerAccount {
            display_name: display_name
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| label.clone()),
            category: stored_pillar(category.as_deref(), &kind, &label),
            institution: empty_to_none(row.get(6)?),
            institution_id: row.get(7)?,
            label,
            kind,
            broker: row.get(2)?,
            owner_id: row.get(3)?,
        })
    })?;
    let mut accounts = Vec::new();
    for row in rows {
        accounts.push(row?);
    }
    Ok(accounts)
}

/// Load one account by stored label.
pub fn get_ledger_account(conn: &Connection, label: &str) -> Result<LedgerAccount> {
    let label = label.trim();
    if label.is_empty() {
        return Err(Error::EmptyAccount);
    }
    list_ledger_accounts(conn)?
        .into_iter()
        .find(|account| account.label == label)
        .ok_or_else(|| Error::UnknownAccount(label.to_string()))
}

/// Create a named cash account. The name becomes the stored account key.
pub fn create_cash_account(conn: &Connection, name: &str) -> Result<LedgerAccount> {
    create_account(
        conn,
        AccountInput {
            name: name.to_string(),
            kind: CASH_ACCOUNT_KIND.to_string(),
            category: Some(CATEGORY_FREE_ASSETS.to_string()),
            owner_id: None,
            institution: None,
        },
    )
}

/// Create a bank account, a depot, or a crypto wallet with owner, institution, and pillar.
pub fn create_account(conn: &Connection, input: AccountInput) -> Result<LedgerAccount> {
    let display_name = normalize_account_name(&input.name)?;
    let kind = normalize_kind(&input.kind)?;
    let category = normalize_category(input.category.as_deref(), &kind, &display_name)?;
    let (institution_id, institution) =
        crate::institutions::resolve_institution(conn, input.institution.as_deref())?;
    let owner_id = crate::family::resolve_owner_id(conn, input.owner_id).ok();
    let label = unique_label(conn, &display_name)?;
    let broker = if kind == BROKER_ACCOUNT_KIND {
        DEFAULT_BROKER_ID
    } else {
        CASH_ACCOUNT_BROKER
    };
    insert_account(
        conn,
        NewAccount {
            label: &label,
            broker,
            kind: &kind,
            display_name: &display_name,
            category: &category,
            institution: institution.as_deref(),
            institution_id,
            owner_id,
        },
    )?;
    get_ledger_account(conn, &label)
}

/// Rename a custom cash account. Broker accounts keep their stored key.
pub fn rename_cash_account(conn: &Connection, current: &str, name: &str) -> Result<LedgerAccount> {
    let current = current.trim();
    if current.is_empty() {
        return Err(Error::EmptyAccount);
    }
    let next = normalize_account_name(name)?;
    let (id, kind) = require_account(conn, current)?;
    if kind != CASH_ACCOUNT_KIND {
        return Err(Error::ProtectedAccount(current.to_string()));
    }
    if next != current && account_id(conn, &next)?.is_some() {
        return Err(Error::DuplicateAccount(next));
    }
    if column_exists(conn, "accounts", "display_name")? {
        conn.execute(
            "UPDATE accounts SET label = ?1, display_name = ?1 WHERE id = ?2",
            params![next, id],
        )?;
    } else {
        conn.execute(
            "UPDATE accounts SET label = ?1 WHERE id = ?2",
            params![next, id],
        )?;
    }
    get_ledger_account(conn, &next)
}

/// Update display name, institution, pillar, and owner of an existing account.
///
/// Built-in `Freies` and `3a` keys stay stable so imported transaction hashes
/// remain valid. Cash accounts also keep their stored label unless the caller
/// uses [`rename_cash_account`]. A crypto wallet keeps `free_assets`, and its
/// coins follow the wallet's owner and institution.
pub fn update_account(
    conn: &Connection,
    account_label: &str,
    update: AccountUpdate,
) -> Result<LedgerAccount> {
    let existing = get_ledger_account(conn, account_label)?;
    let display_name = match update.display_name.as_deref() {
        Some(name) => normalize_account_name(name)?,
        None => existing.display_name.clone(),
    };
    let category = match update.category.as_deref() {
        Some(category) => normalize_category(Some(category), &existing.kind, &existing.label)?,
        None => existing.category.clone(),
    };
    let (institution_id, institution) = match update.institution.as_deref() {
        Some(value) => crate::institutions::resolve_institution(conn, Some(value))?,
        None => (existing.institution_id, existing.institution.clone()),
    };
    let owner_id = match update.owner_id {
        Some(id) => {
            crate::family::get_family_member(conn, id)?;
            Some(id)
        }
        None => existing.owner_id,
    };
    if column_exists(conn, "accounts", "display_name")? {
        if column_exists(conn, "accounts", "institution_id")? {
            conn.execute(
                "UPDATE accounts
                 SET display_name = ?1, category = ?2, institution = ?3, institution_id = ?4, owner_id = ?5
                 WHERE label = ?6",
                params![
                    display_name,
                    category,
                    institution,
                    institution_id,
                    owner_id,
                    existing.label
                ],
            )?;
        } else {
            conn.execute(
                "UPDATE accounts
                 SET display_name = ?1, category = ?2, institution = ?3, owner_id = ?4
                 WHERE label = ?5",
                params![
                    display_name,
                    category,
                    institution,
                    owner_id,
                    existing.label
                ],
            )?;
        }
    } else if let Some(owner_id) = owner_id {
        crate::family::set_account_owner(conn, &existing.label, owner_id)?;
    }
    if existing.kind == CRYPTO_ACCOUNT_KIND {
        crate::crypto::mirror_wallet_metadata(conn, &existing.label)?;
    }
    get_ledger_account(conn, &existing.label)
}

/// Delete a cash account and its dependent rows.
pub fn delete_cash_account(conn: &Connection, name: &str) -> Result<()> {
    let label = name.trim();
    if label.is_empty() {
        return Err(Error::EmptyAccount);
    }
    let (_id, kind) = require_account(conn, label)?;
    if kind != CASH_ACCOUNT_KIND {
        return Err(Error::InvalidAccountCategory(kind));
    }
    crate::institutions::delete_account(conn, label)?;
    Ok(())
}

/// True when the stored account can receive a broker CSV import.
pub fn account_accepts_import(conn: &Connection, label: &str) -> Result<bool> {
    match get_ledger_account(conn, label) {
        Ok(account) => Ok(account.kind == BROKER_ACCOUNT_KIND),
        Err(Error::UnknownAccount(_)) => Ok(true),
        Err(err) => Err(err),
    }
}

pub(crate) struct NewAccount<'a> {
    pub(crate) label: &'a str,
    pub(crate) broker: &'a str,
    pub(crate) kind: &'a str,
    pub(crate) display_name: &'a str,
    pub(crate) category: &'a str,
    pub(crate) institution: Option<&'a str>,
    pub(crate) institution_id: Option<i64>,
    pub(crate) owner_id: Option<i64>,
}

pub(crate) fn insert_account(conn: &Connection, account: NewAccount<'_>) -> Result<()> {
    let has_owner = column_exists(conn, "accounts", "owner_id")?;
    let has_display = column_exists(conn, "accounts", "display_name")?;
    let has_institution_id = column_exists(conn, "accounts", "institution_id")?;
    if has_owner && has_display && has_institution_id {
        conn.execute(
            "INSERT INTO accounts (
                label, broker, created_at, kind, owner_id, display_name, category, institution, institution_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                account.label,
                account.broker,
                timestamp(),
                account.kind,
                account.owner_id,
                account.display_name,
                account.category,
                account.institution,
                account.institution_id
            ],
        )?;
    } else if has_owner && has_display {
        conn.execute(
            "INSERT INTO accounts (
                label, broker, created_at, kind, owner_id, display_name, category, institution
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                account.label,
                account.broker,
                timestamp(),
                account.kind,
                account.owner_id,
                account.display_name,
                account.category,
                account.institution
            ],
        )?;
    } else if has_owner {
        conn.execute(
            "INSERT INTO accounts (label, broker, created_at, kind, owner_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                account.label,
                account.broker,
                timestamp(),
                account.kind,
                account.owner_id
            ],
        )?;
    } else {
        conn.execute(
            "INSERT INTO accounts (label, broker, created_at, kind)
             VALUES (?1, ?2, ?3, ?4)",
            params![account.label, account.broker, timestamp(), account.kind],
        )?;
    }
    Ok(())
}

fn unique_label(conn: &Connection, name: &str) -> Result<String> {
    if account_id(conn, name)?.is_none() {
        return Ok(name.to_string());
    }
    for index in 2..1000 {
        let candidate = format!("{name} ({index})");
        if candidate.chars().count() > MAX_NAME_CHARS {
            break;
        }
        if account_id(conn, &candidate)?.is_none() {
            return Ok(candidate);
        }
    }
    Err(Error::DuplicateAccount(name.to_string()))
}

pub(crate) fn normalize_account_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(|ch| ch.is_control())
    {
        return Err(Error::InvalidAccountName);
    }
    Ok(name.to_string())
}

fn normalize_kind(raw: &str) -> Result<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        CASH_ACCOUNT_KIND => Ok(CASH_ACCOUNT_KIND.to_string()),
        BROKER_ACCOUNT_KIND | "investment" | "brokerage" => Ok(BROKER_ACCOUNT_KIND.to_string()),
        CRYPTO_ACCOUNT_KIND | "wallet" => Ok(CRYPTO_ACCOUNT_KIND.to_string()),
        other => Err(Error::InvalidAccountCategory(other.to_string())),
    }
}

/// Pillar for a new or edited account. Kind never changes the answer, except
/// that a crypto wallet is always `free_assets`.
fn normalize_category(raw: Option<&str>, kind: &str, label: &str) -> Result<String> {
    if kind == CRYPTO_ACCOUNT_KIND {
        return Ok(CATEGORY_FREE_ASSETS.to_string());
    }
    let Some(category) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(default_pillar(label).to_string());
    };
    parse_pillar(category)
        .map(str::to_string)
        .ok_or_else(|| Error::InvalidAccountCategory(category.to_ascii_lowercase()))
}

/// Pillar of a stored row. A legacy or unreadable value falls back to the default.
fn stored_pillar(raw: Option<&str>, kind: &str, label: &str) -> String {
    if kind == CRYPTO_ACCOUNT_KIND {
        return CATEGORY_FREE_ASSETS.to_string();
    }
    raw.and_then(parse_pillar)
        .unwrap_or_else(|| default_pillar(label))
        .to_string()
}

fn parse_pillar(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        CATEGORY_FREE_ASSETS | "free" | "freies" | "brokerage" | LEGACY_CATEGORY_CASH => {
            Some(CATEGORY_FREE_ASSETS)
        }
        CATEGORY_PILLAR3A | "3a" | "pillar_3a" | "pillar-3a" => Some(CATEGORY_PILLAR3A),
        CATEGORY_PILLAR2 | "2" | "pillar_2" | "pillar-2" => Some(CATEGORY_PILLAR2),
        _ => None,
    }
}

fn default_pillar(label: &str) -> &'static str {
    if label == "3a" {
        CATEGORY_PILLAR3A
    } else {
        CATEGORY_FREE_ASSETS
    }
}

pub(crate) fn normalize_institution(raw: Option<&str>) -> Result<Option<String>> {
    let Some(value) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.chars().count() > MAX_INSTITUTION_CHARS || value.chars().any(|ch| ch.is_control()) {
        return Err(Error::InvalidAccountName);
    }
    Ok(Some(value.to_string()))
}

fn require_account(conn: &Connection, label: &str) -> Result<(i64, String)> {
    conn.query_row(
        "SELECT id, kind FROM accounts WHERE label = ?1",
        params![label],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| Error::UnknownAccount(label.to_string()))
}

pub(crate) fn account_id(conn: &Connection, label: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM accounts WHERE label = ?1",
            params![label],
            |row| row.get(0),
        )
        .optional()?)
}

fn empty_to_none(value: Option<String>) -> Option<String> {
    value.and_then(|text| {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cash::{list_account_cash, set_account_cash};
    use crate::family::list_family_members;
    use crate::storage::open_in_memory;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    #[test]
    fn creates_renames_and_deletes_a_named_cash_account() {
        let conn = open_in_memory().unwrap();
        let created = create_cash_account(&conn, "  Joint Savings  ").unwrap();
        assert_eq!(created.label, "Joint Savings");
        set_account_cash(
            &conn,
            "Joint Savings",
            "EUR",
            Decimal::from_str("80").unwrap(),
        )
        .unwrap();
        let renamed = rename_cash_account(&conn, "Joint Savings", "Emergency Fund").unwrap();
        assert_eq!(renamed.label, "Emergency Fund");
        assert_eq!(
            list_account_cash(&conn, Some("Emergency Fund")).unwrap()[0].amount,
            Decimal::from_str("80").unwrap()
        );
        delete_cash_account(&conn, "Emergency Fund").unwrap();
        assert!(list_account_cash(&conn, None).unwrap().is_empty());
        assert!(matches!(
            create_cash_account(&conn, "   "),
            Err(Error::InvalidAccountName)
        ));
    }

    fn account(conn: &Connection, name: &str, kind: &str, category: Option<&str>) -> LedgerAccount {
        create_account(
            conn,
            AccountInput {
                name: name.to_string(),
                kind: kind.to_string(),
                category: category.map(str::to_string),
                owner_id: None,
                institution: Some("Bank Alpha".to_string()),
            },
        )
        .unwrap()
    }

    #[test]
    fn bank_accounts_and_depots_accept_every_pillar() {
        let conn = open_in_memory().unwrap();
        for kind in [CASH_ACCOUNT_KIND, BROKER_ACCOUNT_KIND] {
            for pillar in [CATEGORY_FREE_ASSETS, CATEGORY_PILLAR3A, CATEGORY_PILLAR2] {
                let created = account(&conn, &format!("{kind} {pillar}"), kind, Some(pillar));
                assert_eq!(created.kind, kind);
                assert_eq!(created.category, pillar);
            }
        }
        let unnamed_pillar = account(&conn, "Everyday account", CASH_ACCOUNT_KIND, None);
        assert_eq!(unnamed_pillar.category, CATEGORY_FREE_ASSETS);
        assert!(matches!(
            create_account(
                &conn,
                AccountInput {
                    name: "Unknown pillar".to_string(),
                    kind: CASH_ACCOUNT_KIND.to_string(),
                    category: Some("pillar9".to_string()),
                    owner_id: None,
                    institution: None,
                },
            ),
            Err(Error::InvalidAccountCategory(_))
        ));
    }

    #[test]
    fn editing_moves_a_bank_account_between_pillars_and_keeps_its_cash() {
        let conn = open_in_memory().unwrap();
        let created = account(&conn, "Pension account", CASH_ACCOUNT_KIND, None);
        set_account_cash(
            &conn,
            &created.label,
            "CHF",
            Decimal::from_str("700").unwrap(),
        )
        .unwrap();
        for pillar in [CATEGORY_PILLAR3A, CATEGORY_PILLAR2, CATEGORY_FREE_ASSETS] {
            let updated = update_account(
                &conn,
                &created.label,
                AccountUpdate {
                    display_name: None,
                    category: Some(pillar.to_string()),
                    owner_id: None,
                    institution: None,
                },
            )
            .unwrap();
            assert_eq!(updated.kind, CASH_ACCOUNT_KIND);
            assert_eq!(updated.category, pillar);
        }
        assert_eq!(
            list_account_cash(&conn, Some(&created.label)).unwrap()[0].amount,
            Decimal::from_str("700").unwrap()
        );
    }

    #[test]
    fn the_legacy_cash_category_reads_and_writes_as_free_assets() {
        let conn = open_in_memory().unwrap();
        let created = account(&conn, "Legacy account", CASH_ACCOUNT_KIND, Some("cash"));
        assert_eq!(created.category, CATEGORY_FREE_ASSETS);
        conn.execute(
            "UPDATE accounts SET category = 'cash' WHERE label = ?1",
            params![created.label],
        )
        .unwrap();
        assert_eq!(
            get_ledger_account(&conn, &created.label).unwrap().category,
            CATEGORY_FREE_ASSETS
        );
        ensure_account_pillars(&conn).unwrap();
        let stored: String = conn
            .query_row(
                "SELECT category FROM accounts WHERE label = ?1",
                params![created.label],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, CATEGORY_FREE_ASSETS);
    }

    #[test]
    fn a_crypto_wallet_always_stays_in_free_assets() {
        let conn = open_in_memory().unwrap();
        let wallet = account(
            &conn,
            "Cold wallet",
            CRYPTO_ACCOUNT_KIND,
            Some(CATEGORY_PILLAR3A),
        );
        assert_eq!(wallet.kind, CRYPTO_ACCOUNT_KIND);
        assert_eq!(wallet.broker, CASH_ACCOUNT_BROKER);
        assert_eq!(wallet.category, CATEGORY_FREE_ASSETS);
        let updated = update_account(
            &conn,
            &wallet.label,
            AccountUpdate {
                display_name: Some("Hardware wallet".to_string()),
                category: Some(CATEGORY_PILLAR2.to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        assert_eq!(updated.label, "Cold wallet");
        assert_eq!(updated.display_name, "Hardware wallet");
        assert_eq!(updated.category, CATEGORY_FREE_ASSETS);
    }

    #[test]
    fn creates_per_person_investment_accounts_at_the_same_institution() {
        let conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let person_b = members[1].id;
        let free = create_account(
            &conn,
            AccountInput {
                name: "Person A Free Assets".to_string(),
                kind: BROKER_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_FREE_ASSETS.to_string()),
                owner_id: Some(person_a),
                institution: Some("Broker Beta".to_string()),
            },
        )
        .unwrap();
        let pillar = create_account(
            &conn,
            AccountInput {
                name: "Person A Pillar 3a".to_string(),
                kind: BROKER_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_PILLAR3A.to_string()),
                owner_id: Some(person_a),
                institution: Some("Broker Beta".to_string()),
            },
        )
        .unwrap();
        let other = create_account(
            &conn,
            AccountInput {
                name: "Person B Free Assets".to_string(),
                kind: BROKER_ACCOUNT_KIND.to_string(),
                category: Some("brokerage".to_string()),
                owner_id: Some(person_b),
                institution: Some("Broker Beta".to_string()),
            },
        )
        .unwrap();
        assert_eq!(free.institution.as_deref(), Some("Broker Beta"));
        assert_eq!(pillar.category, CATEGORY_PILLAR3A);
        assert_eq!(other.owner_id, Some(person_b));
        let built_in = create_account(
            &conn,
            AccountInput {
                name: "Freies".to_string(),
                kind: BROKER_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_FREE_ASSETS.to_string()),
                owner_id: Some(person_a),
                institution: None,
            },
        )
        .unwrap();
        let updated = update_account(
            &conn,
            &built_in.label,
            AccountUpdate {
                display_name: Some("Household brokerage".to_string()),
                category: Some(CATEGORY_FREE_ASSETS.to_string()),
                owner_id: Some(person_a),
                institution: Some("Bank Alpha".to_string()),
            },
        )
        .unwrap();
        assert_eq!(updated.label, "Freies");
        assert_eq!(updated.display_name, "Household brokerage");
        assert_eq!(updated.institution.as_deref(), Some("Bank Alpha"));
        assert_eq!(updated.owner_id, Some(person_a));
        assert!(updated.institution_id.is_some());
        crate::institutions::delete_account(&conn, &built_in.label).unwrap();
        crate::institutions::delete_account(&conn, &free.label).unwrap();
        crate::institutions::delete_account(&conn, &pillar.label).unwrap();
        crate::institutions::delete_account(&conn, &other.label).unwrap();
        assert!(list_ledger_accounts(&conn).unwrap().is_empty());
    }
}
