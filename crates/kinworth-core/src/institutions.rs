//! First-class institutions that group bank accounts, depots, and crypto wallets.
//!
//! Schema version 14 stores institutions in their own table and links each
//! account through `accounts.institution_id`. The older `accounts.institution`
//! text column stays in sync so existing readers keep working.

use rusqlite::{params, Connection, OptionalExtension};

use crate::accounts::normalize_institution;
use crate::db_util::{add_column_if_missing, column_exists, table_exists, timestamp};
use crate::error::{Error, Result};

const INSTITUTIONS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS institutions (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    sort_order INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
";

/// One stored bank, broker, or pension institution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Institution {
    pub id: i64,
    pub name: String,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

/// Counts of rows that a delete would permanently remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteImpact {
    pub kind: String,
    pub name: String,
    pub account_count: i64,
    pub transaction_count: i64,
    pub position_count: i64,
    pub cash_balance_count: i64,
    pub import_batch_count: i64,
    /// Coins removed together with their crypto wallet.
    pub crypto_holding_count: i64,
    /// Annual Pillar 2 certificate values removed with the account.
    pub pillar2_entry_count: i64,
}

/// Create the institutions table, link accounts, and backfill from stored names.
pub fn ensure_institutions_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(INSTITUTIONS_SCHEMA)?;
    if table_exists(conn, "accounts")? {
        add_column_if_missing(conn, "accounts", "institution_id", "INTEGER")?;
        backfill_from_accounts(conn)?;
        sync_account_institution_names(conn)?;
    }
    Ok(())
}

/// Institutions in display order.
pub fn list_institutions(conn: &Connection) -> Result<Vec<Institution>> {
    if !table_exists(conn, "institutions")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT id, name, sort_order, created_at, updated_at
         FROM institutions
         ORDER BY sort_order, id",
    )?;
    let rows = stmt.query_map([], map_institution)?;
    let mut institutions = Vec::new();
    for row in rows {
        institutions.push(row?);
    }
    Ok(institutions)
}

/// Load one institution by id.
pub fn get_institution(conn: &Connection, id: i64) -> Result<Institution> {
    conn.query_row(
        "SELECT id, name, sort_order, created_at, updated_at
         FROM institutions WHERE id = ?1",
        params![id],
        map_institution,
    )
    .optional()?
    .ok_or(Error::UnknownInstitution(id))
}

/// Create an empty institution.
pub fn create_institution(conn: &Connection, name: &str) -> Result<Institution> {
    let name = require_institution_name(name)?;
    if institution_id_by_name(conn, &name)?.is_some() {
        return Err(Error::DuplicateInstitution(name));
    }
    let now = timestamp();
    let sort_order = next_sort_order(conn)?;
    conn.execute(
        "INSERT INTO institutions (name, sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?3)",
        params![name, sort_order, now],
    )?;
    get_institution(conn, conn.last_insert_rowid())
}

/// Rename an institution and keep linked account names in sync.
pub fn rename_institution(conn: &Connection, id: i64, name: &str) -> Result<Institution> {
    let existing = get_institution(conn, id)?;
    let name = require_institution_name(name)?;
    if let Some(other) = institution_id_by_name(conn, &name)? {
        if other != id {
            return Err(Error::DuplicateInstitution(name));
        }
    }
    let now = timestamp();
    conn.execute(
        "UPDATE institutions SET name = ?1, updated_at = ?2 WHERE id = ?3",
        params![name, now, id],
    )?;
    if column_exists(conn, "accounts", "institution")? {
        conn.execute(
            "UPDATE accounts SET institution = ?1 WHERE institution_id = ?2",
            params![name, id],
        )?;
        conn.execute(
            "UPDATE accounts SET institution = ?1, institution_id = ?2
             WHERE institution_id IS NULL AND institution = ?3",
            params![name, id, existing.name],
        )?;
    }
    if table_exists(conn, "crypto_holdings")?
        && column_exists(conn, "crypto_holdings", "institution")?
    {
        conn.execute(
            "UPDATE crypto_holdings SET institution = ?1 WHERE institution = ?2",
            params![name, existing.name],
        )?;
    }
    if table_exists(conn, "manual_items")? && column_exists(conn, "manual_items", "institution")? {
        conn.execute(
            "UPDATE manual_items SET institution = ?1 WHERE institution = ?2",
            params![name, existing.name],
        )?;
    }
    get_institution(conn, id)
}

/// Find an institution by name, creating it when the name is new.
pub fn find_or_create_institution(conn: &Connection, name: &str) -> Result<Institution> {
    let name = require_institution_name(name)?;
    if let Some(id) = institution_id_by_name(conn, &name)? {
        return get_institution(conn, id);
    }
    create_institution(conn, &name)
}

/// Resolve an optional institution name to an id and stored name.
pub fn resolve_institution(
    conn: &Connection,
    name: Option<&str>,
) -> Result<(Option<i64>, Option<String>)> {
    let Some(normalized) = normalize_institution(name)? else {
        return Ok((None, None));
    };
    if !table_exists(conn, "institutions")? {
        return Ok((None, Some(normalized)));
    }
    let institution = find_or_create_institution(conn, &normalized)?;
    Ok((Some(institution.id), Some(institution.name)))
}

/// Preview the rows removed by deleting one account.
pub fn preview_account_delete(conn: &Connection, label: &str) -> Result<DeleteImpact> {
    let account = crate::accounts::get_ledger_account(conn, label)?;
    let account_id = account_id_by_label(conn, &account.label)?;
    impact_for_accounts(conn, "account", &account.display_name, &[account_id])
}

/// Preview the rows removed by deleting one institution and its accounts.
pub fn preview_institution_delete(conn: &Connection, id: i64) -> Result<DeleteImpact> {
    let institution = get_institution(conn, id)?;
    let account_ids = account_ids_for_institution(conn, &institution)?;
    impact_for_accounts(conn, "institution", &institution.name, &account_ids)
}

/// Delete a bank account, a depot, or a crypto wallet together with its dependent rows.
pub fn delete_account(conn: &Connection, label: &str) -> Result<DeleteImpact> {
    let preview = preview_account_delete(conn, label)?;
    let account_id = account_id_by_label(conn, label.trim())?;
    let tx = conn.unchecked_transaction()?;
    delete_account_rows(&tx, account_id)?;
    tx.commit()?;
    Ok(preview)
}

/// Delete an institution and every linked account in one transaction.
pub fn delete_institution(conn: &Connection, id: i64) -> Result<DeleteImpact> {
    let preview = preview_institution_delete(conn, id)?;
    let institution = get_institution(conn, id)?;
    let account_ids = account_ids_for_institution(conn, &institution)?;
    let tx = conn.unchecked_transaction()?;
    for account_id in account_ids {
        delete_account_rows(&tx, account_id)?;
    }
    tx.execute("DELETE FROM institutions WHERE id = ?1", params![id])?;
    tx.commit()?;
    Ok(preview)
}

/// Count leftover dependent rows after deletes. Tests use this to prove cascades.
pub fn orphaned_account_row_count(conn: &Connection) -> Result<i64> {
    let mut total = 0i64;
    for sql in [
        "SELECT COUNT(*) FROM transactions WHERE account_id NOT IN (SELECT id FROM accounts)",
        "SELECT COUNT(*) FROM positions WHERE account_id NOT IN (SELECT id FROM accounts)",
        "SELECT COUNT(*) FROM account_cash_balances WHERE account_id NOT IN (SELECT id FROM accounts)",
        "SELECT COUNT(*) FROM account_cash_history WHERE account_id NOT IN (SELECT id FROM accounts)",
        "SELECT COUNT(*) FROM crypto_holdings WHERE account_id NOT IN (SELECT id FROM accounts)",
        "SELECT COUNT(*) FROM pillar2_annual_entries WHERE account_id NOT IN (SELECT id FROM accounts)",
        "SELECT COUNT(*) FROM accounts WHERE institution_id IS NOT NULL
            AND institution_id NOT IN (SELECT id FROM institutions)",
    ] {
        if sql.contains("account_cash_balances") && !table_exists(conn, "account_cash_balances")? {
            continue;
        }
        if sql.contains("account_cash_history") && !table_exists(conn, "account_cash_history")? {
            continue;
        }
        if sql.contains("crypto_holdings") && !crypto_wallets_linked(conn)? {
            continue;
        }
        if sql.contains("pillar2_annual_entries") && !table_exists(conn, "pillar2_annual_entries")? {
            continue;
        }
        if sql.contains("institution_id") && !column_exists(conn, "accounts", "institution_id")? {
            continue;
        }
        let count: i64 = conn.query_row(sql, [], |row| row.get(0))?;
        total += count;
    }
    Ok(total)
}

fn backfill_from_accounts(conn: &Connection) -> Result<()> {
    if !column_exists(conn, "accounts", "institution")? {
        return Ok(());
    }
    let mut stmt = conn.prepare(
        "SELECT DISTINCT TRIM(institution) FROM accounts
         WHERE institution IS NOT NULL AND TRIM(institution) != ''
         ORDER BY TRIM(institution)",
    )?;
    let names = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for name in names {
        if institution_id_by_name(conn, &name)?.is_none() {
            let now = timestamp();
            let sort_order = next_sort_order(conn)?;
            conn.execute(
                "INSERT INTO institutions (name, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?3)",
                params![name, sort_order, now],
            )?;
        }
    }
    conn.execute(
        "UPDATE accounts
         SET institution_id = (
            SELECT institutions.id FROM institutions
            WHERE institutions.name = TRIM(accounts.institution)
         )
         WHERE institution_id IS NULL
           AND institution IS NOT NULL
           AND TRIM(institution) != ''",
        [],
    )?;
    Ok(())
}

fn sync_account_institution_names(conn: &Connection) -> Result<()> {
    if !column_exists(conn, "accounts", "institution")?
        || !column_exists(conn, "accounts", "institution_id")?
    {
        return Ok(());
    }
    conn.execute(
        "UPDATE accounts
         SET institution = (
            SELECT institutions.name FROM institutions
            WHERE institutions.id = accounts.institution_id
         )
         WHERE institution_id IS NOT NULL",
        [],
    )?;
    Ok(())
}

fn impact_for_accounts(
    conn: &Connection,
    kind: &str,
    name: &str,
    account_ids: &[i64],
) -> Result<DeleteImpact> {
    let mut transaction_count = 0i64;
    let mut position_count = 0i64;
    let mut cash_balance_count = 0i64;
    let mut import_batch_count = 0i64;
    let mut crypto_holding_count = 0i64;
    let crypto_linked = crypto_wallets_linked(conn)?;
    let pillar2_entry_count =
        crate::pillar2::count_pillar2_entries_for_accounts(conn, account_ids)?;
    for account_id in account_ids {
        transaction_count += count_for(
            conn,
            "SELECT COUNT(*) FROM transactions WHERE account_id = ?1",
            *account_id,
        )?;
        position_count += count_for(
            conn,
            "SELECT COUNT(*) FROM positions WHERE account_id = ?1",
            *account_id,
        )?;
        if table_exists(conn, "account_cash_balances")? {
            cash_balance_count += count_for(
                conn,
                "SELECT COUNT(*) FROM account_cash_balances WHERE account_id = ?1",
                *account_id,
            )?;
        }
        import_batch_count += count_for(
            conn,
            "SELECT COUNT(DISTINCT COALESCE(source_name, '')) FROM transactions
             WHERE account_id = ?1 AND source_name IS NOT NULL AND TRIM(source_name) != ''",
            *account_id,
        )?;
        if crypto_linked {
            crypto_holding_count += count_for(
                conn,
                "SELECT COUNT(*) FROM crypto_holdings WHERE account_id = ?1",
                *account_id,
            )?;
        }
    }
    Ok(DeleteImpact {
        kind: kind.to_string(),
        name: name.to_string(),
        account_count: account_ids.len() as i64,
        transaction_count,
        position_count,
        cash_balance_count,
        import_batch_count,
        crypto_holding_count,
        pillar2_entry_count,
    })
}

fn delete_account_rows(conn: &Connection, account_id: i64) -> Result<()> {
    if crypto_wallets_linked(conn)? {
        conn.execute(
            "DELETE FROM crypto_holdings WHERE account_id = ?1",
            params![account_id],
        )?;
    }
    if table_exists(conn, "account_cash_balances")? {
        conn.execute(
            "DELETE FROM account_cash_balances WHERE account_id = ?1",
            params![account_id],
        )?;
    }
    if table_exists(conn, "account_cash_history")? {
        conn.execute(
            "DELETE FROM account_cash_history WHERE account_id = ?1",
            params![account_id],
        )?;
    }
    if table_exists(conn, "pillar2_annual_entries")? {
        conn.execute(
            "DELETE FROM pillar2_annual_entries WHERE account_id = ?1",
            params![account_id],
        )?;
    }
    conn.execute(
        "DELETE FROM positions WHERE account_id = ?1",
        params![account_id],
    )?;
    conn.execute(
        "DELETE FROM transactions WHERE account_id = ?1",
        params![account_id],
    )?;
    conn.execute("DELETE FROM accounts WHERE id = ?1", params![account_id])?;
    Ok(())
}

/// True once schema version 15 has linked coins to crypto wallet accounts.
fn crypto_wallets_linked(conn: &Connection) -> Result<bool> {
    Ok(table_exists(conn, "crypto_holdings")?
        && column_exists(conn, "crypto_holdings", "account_id")?)
}

fn account_ids_for_institution(conn: &Connection, institution: &Institution) -> Result<Vec<i64>> {
    let mut ids = Vec::new();
    if column_exists(conn, "accounts", "institution_id")? {
        let mut stmt = conn.prepare(
            "SELECT id FROM accounts
             WHERE institution_id = ?1
                OR (institution_id IS NULL AND institution = ?2)
             ORDER BY id",
        )?;
        let rows = stmt.query_map(params![institution.id, institution.name], |row| row.get(0))?;
        for row in rows {
            ids.push(row?);
        }
    } else {
        let mut stmt =
            conn.prepare("SELECT id FROM accounts WHERE institution = ?1 ORDER BY id")?;
        let rows = stmt.query_map(params![institution.name], |row| row.get(0))?;
        for row in rows {
            ids.push(row?);
        }
    }
    Ok(ids)
}

fn require_institution_name(raw: &str) -> Result<String> {
    normalize_institution(Some(raw))?.ok_or(Error::InvalidInstitutionName)
}

fn institution_id_by_name(conn: &Connection, name: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM institutions WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )
        .optional()?)
}

fn account_id_by_label(conn: &Connection, label: &str) -> Result<i64> {
    conn.query_row(
        "SELECT id FROM accounts WHERE label = ?1",
        params![label],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::UnknownAccount(label.to_string()))
}

fn next_sort_order(conn: &Connection) -> Result<i64> {
    let current: Option<i64> =
        conn.query_row("SELECT MAX(sort_order) FROM institutions", [], |row| {
            row.get(0)
        })?;
    Ok(current.unwrap_or(0) + 1)
}

fn count_for(conn: &Connection, sql: &str, account_id: i64) -> Result<i64> {
    Ok(conn.query_row(sql, params![account_id], |row| row.get(0))?)
}

fn map_institution(row: &rusqlite::Row<'_>) -> rusqlite::Result<Institution> {
    Ok(Institution {
        id: row.get(0)?,
        name: row.get(1)?,
        sort_order: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{
        create_account, AccountInput, BROKER_ACCOUNT_KIND, CATEGORY_FREE_ASSETS,
    };
    use crate::cash::set_account_cash;
    use crate::storage::{import_bytes, open_in_memory};
    use crate::DepotCsvParser;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    #[test]
    fn fresh_ledger_starts_without_institutions_or_accounts() {
        let conn = open_in_memory().unwrap();
        assert!(list_institutions(&conn).unwrap().is_empty());
        assert!(crate::accounts::list_ledger_accounts(&conn)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn creates_renames_and_deletes_an_empty_institution() {
        let conn = open_in_memory().unwrap();
        let created = create_institution(&conn, "  Broker Beta  ").unwrap();
        assert_eq!(created.name, "Broker Beta");
        let renamed = rename_institution(&conn, created.id, "Bank Alpha").unwrap();
        assert_eq!(renamed.name, "Bank Alpha");
        let preview = preview_institution_delete(&conn, created.id).unwrap();
        assert_eq!(preview.account_count, 0);
        delete_institution(&conn, created.id).unwrap();
        assert!(list_institutions(&conn).unwrap().is_empty());
    }

    #[test]
    fn deleting_an_institution_cascades_accounts_and_leaves_no_orphans() {
        let mut conn = open_in_memory().unwrap();
        let institution = create_institution(&conn, "Broker Beta").unwrap();
        let depot = create_account(
            &conn,
            AccountInput {
                name: "Household depot".to_string(),
                kind: BROKER_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_FREE_ASSETS.to_string()),
                owner_id: None,
                institution: Some("Broker Beta".to_string()),
            },
        )
        .unwrap();
        let cash = create_account(
            &conn,
            AccountInput {
                name: "Household cash".to_string(),
                kind: crate::accounts::CASH_ACCOUNT_KIND.to_string(),
                category: Some(CATEGORY_FREE_ASSETS.to_string()),
                owner_id: None,
                institution: Some("Broker Beta".to_string()),
            },
        )
        .unwrap();
        set_account_cash(&conn, &cash.label, "CHF", Decimal::from_str("40").unwrap()).unwrap();
        let csv = include_bytes!("../tests/fixtures/synthetic_depot.csv");
        import_bytes(
            &mut conn,
            &DepotCsvParser,
            &depot.label,
            Some("synthetic.csv"),
            csv,
        )
        .unwrap();
        let preview = preview_institution_delete(&conn, institution.id).unwrap();
        assert_eq!(preview.account_count, 2);
        assert!(preview.transaction_count > 0);
        assert!(preview.position_count > 0);
        assert_eq!(preview.cash_balance_count, 1);
        assert_eq!(preview.import_batch_count, 1);
        delete_institution(&conn, institution.id).unwrap();
        assert!(list_institutions(&conn).unwrap().is_empty());
        assert!(crate::accounts::list_ledger_accounts(&conn)
            .unwrap()
            .is_empty());
        assert_eq!(orphaned_account_row_count(&conn).unwrap(), 0);
        let leftover_tx: i64 = conn
            .query_row("SELECT COUNT(*) FROM transactions", [], |row| row.get(0))
            .unwrap();
        let leftover_positions: i64 = conn
            .query_row("SELECT COUNT(*) FROM positions", [], |row| row.get(0))
            .unwrap();
        assert_eq!(leftover_tx, 0);
        assert_eq!(leftover_positions, 0);
    }
}
