//! Manually entered long-term assets and liabilities.
//!
//! Amounts are stored as exact positive decimal text. Liabilities subtract from
//! net worth after conversion into the portfolio base currency.

use std::str::FromStr;

use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;

use crate::currency::normalize_currency;
use crate::db_util::{column_exists, table_exists, timestamp};
use crate::decimal_util::canonical_decimal;
use crate::error::{Error, Result};
use crate::family::resolve_owner_id;

const MANUAL_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS manual_items (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    category TEXT NOT NULL CHECK (category IN (
        'pillar2', 'real_estate', 'other_asset', 'mortgage', 'debt'
    )),
    is_liability INTEGER NOT NULL CHECK (is_liability IN (0, 1)),
    amount TEXT NOT NULL,
    currency TEXT NOT NULL,
    owner_id INTEGER NOT NULL REFERENCES family_members(id),
    notes TEXT,
    institution TEXT,
    updated_at TEXT NOT NULL
);
";

const MAX_NAME_CHARS: usize = 64;
const MAX_NOTES_CHARS: usize = 240;

/// Pillar 2 pension asset.
pub const CATEGORY_PILLAR2: &str = "pillar2";
/// Real estate asset.
pub const CATEGORY_REAL_ESTATE: &str = "real_estate";
/// Other manually entered asset.
pub const CATEGORY_OTHER_ASSET: &str = "other_asset";
/// Mortgage liability.
pub const CATEGORY_MORTGAGE: &str = "mortgage";
/// Other debt liability.
pub const CATEGORY_DEBT: &str = "debt";

/// One stored manual asset or liability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualItem {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub is_liability: bool,
    pub amount: Decimal,
    pub currency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub institution: Option<String>,
    pub updated_at: String,
}

/// Fields accepted when creating or updating a manual item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualItemInput {
    pub name: String,
    pub category: String,
    pub is_liability: Option<bool>,
    pub amount: Decimal,
    pub currency: String,
    pub owner_id: Option<i64>,
    pub notes: Option<String>,
    pub institution: Option<String>,
}

/// Create the manual items table used by schema version 8.
pub fn ensure_manual_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(MANUAL_SCHEMA)?;
    Ok(())
}

/// Add the optional institution column used by schema version 11.
pub fn ensure_manual_institution(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "manual_items")? {
        return Ok(());
    }
    if !column_exists(conn, "manual_items", "institution")? {
        conn.execute_batch("ALTER TABLE manual_items ADD COLUMN institution TEXT;")?;
    }
    Ok(())
}

/// Items ordered by category, then name.
pub fn list_manual_items(conn: &Connection) -> Result<Vec<ManualItem>> {
    if !table_exists(conn, "manual_items")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT id, name, category, is_liability, amount, currency, owner_id, notes, updated_at, {}
         FROM manual_items
         ORDER BY is_liability, category, name, id",
        if column_exists(conn, "manual_items", "institution")? {
            "institution"
        } else {
            "NULL"
        }
    ))?;
    let rows = stmt.query_map([], map_item)?;
    let mut items = Vec::new();
    for row in rows {
        items.push(item_from_row(row?)?);
    }
    Ok(items)
}

/// Load one item by id.
pub fn get_manual_item(conn: &Connection, id: i64) -> Result<ManualItem> {
    let row = conn
        .query_row(
            &format!(
                "SELECT id, name, category, is_liability, amount, currency, owner_id, notes, updated_at, {}
             FROM manual_items WHERE id = ?1",
                if column_exists(conn, "manual_items", "institution")? {
                    "institution"
                } else {
                    "NULL"
                }
            ),
            params![id],
            map_item,
        )
        .optional()?;
    match row {
        Some(row) => item_from_row(row),
        None => Err(Error::UnknownManual(id)),
    }
}

/// Insert a manual asset or liability.
pub fn create_manual_item(conn: &Connection, input: ManualItemInput) -> Result<ManualItem> {
    let prepared = prepare_input(conn, input)?;
    conn.execute(
        "INSERT INTO manual_items (
            name, category, is_liability, amount, currency, owner_id, notes, institution, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            prepared.name,
            prepared.category,
            if prepared.is_liability { 1i64 } else { 0i64 },
            canonical_decimal(prepared.amount),
            prepared.currency,
            prepared.owner_id,
            prepared.notes,
            prepared.institution,
            timestamp(),
        ],
    )?;
    get_manual_item(conn, conn.last_insert_rowid())
}

/// Replace the editable fields of an existing item.
pub fn update_manual_item(
    conn: &Connection,
    id: i64,
    input: ManualItemInput,
) -> Result<ManualItem> {
    get_manual_item(conn, id)?;
    let prepared = prepare_input(conn, input)?;
    conn.execute(
        "UPDATE manual_items
         SET name = ?1, category = ?2, is_liability = ?3, amount = ?4, currency = ?5,
             owner_id = ?6, notes = ?7, institution = ?8, updated_at = ?9
         WHERE id = ?10",
        params![
            prepared.name,
            prepared.category,
            if prepared.is_liability { 1i64 } else { 0i64 },
            canonical_decimal(prepared.amount),
            prepared.currency,
            prepared.owner_id,
            prepared.notes,
            prepared.institution,
            timestamp(),
            id,
        ],
    )?;
    get_manual_item(conn, id)
}

/// Remove one manual item.
pub fn delete_manual_item(conn: &Connection, id: i64) -> Result<()> {
    let changed = conn.execute("DELETE FROM manual_items WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(Error::UnknownManual(id));
    }
    Ok(())
}

/// True when the category is a liability.
pub fn category_is_liability(category: &str) -> bool {
    matches!(category, CATEGORY_MORTGAGE | CATEGORY_DEBT)
}

struct PreparedItem {
    name: String,
    category: String,
    is_liability: bool,
    amount: Decimal,
    currency: String,
    owner_id: i64,
    notes: Option<String>,
    institution: Option<String>,
}

fn prepare_input(conn: &Connection, input: ManualItemInput) -> Result<PreparedItem> {
    let name = input.name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(|ch| ch.is_control())
    {
        return Err(Error::InvalidManualName);
    }
    let category = normalize_category(&input.category)?;
    let expected_liability = category_is_liability(&category);
    if let Some(flag) = input.is_liability {
        if flag != expected_liability {
            return Err(Error::InvalidManualCategory(input.category));
        }
    }
    if input.amount <= Decimal::ZERO {
        return Err(Error::InvalidQuantity);
    }
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|notes| !notes.is_empty())
        .map(str::to_string);
    if let Some(notes) = &notes {
        if notes.chars().count() > MAX_NOTES_CHARS || notes.chars().any(|ch| ch.is_control()) {
            return Err(Error::InvalidManualName);
        }
    }
    Ok(PreparedItem {
        name: name.to_string(),
        category,
        is_liability: expected_liability,
        amount: input.amount,
        currency: normalize_currency(&input.currency)?,
        owner_id: resolve_owner_id(conn, input.owner_id)?,
        notes,
        institution: crate::accounts::normalize_institution(input.institution.as_deref())?,
    })
}

fn normalize_category(raw: &str) -> Result<String> {
    let category = raw.trim().to_ascii_lowercase();
    match category.as_str() {
        CATEGORY_PILLAR2 | CATEGORY_REAL_ESTATE | CATEGORY_OTHER_ASSET | CATEGORY_MORTGAGE
        | CATEGORY_DEBT => Ok(category),
        _ => Err(Error::InvalidManualCategory(raw.trim().to_string())),
    }
}

struct ItemRow {
    id: i64,
    name: String,
    category: String,
    is_liability: i64,
    amount: String,
    currency: String,
    owner_id: i64,
    notes: Option<String>,
    updated_at: String,
    institution: Option<String>,
}

fn map_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<ItemRow> {
    Ok(ItemRow {
        id: row.get(0)?,
        name: row.get(1)?,
        category: row.get(2)?,
        is_liability: row.get(3)?,
        amount: row.get(4)?,
        currency: row.get(5)?,
        owner_id: row.get(6)?,
        notes: row.get(7)?,
        updated_at: row.get(8)?,
        institution: row.get(9)?,
    })
}

fn item_from_row(row: ItemRow) -> Result<ManualItem> {
    Ok(ManualItem {
        id: row.id,
        name: row.name,
        category: row.category,
        is_liability: row.is_liability != 0,
        amount: Decimal::from_str(&row.amount)
            .map_err(|_| Error::Data(format!("invalid stored decimal '{}'", row.amount)))?,
        currency: row.currency,
        owner_id: row.owner_id,
        notes: row.notes.filter(|notes| !notes.is_empty()),
        institution: row.institution.filter(|value| !value.trim().is_empty()),
        updated_at: row.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::{joint_member_id, list_family_members};
    use crate::storage::open_in_memory;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    #[test]
    fn stores_positive_decimal_text_and_marks_mortgage_as_liability() {
        let conn = open_in_memory().unwrap();
        let person = list_family_members(&conn).unwrap()[0].id;
        let pension = create_manual_item(
            &conn,
            ManualItemInput {
                name: "Sample Pension (Pillar 2)".to_string(),
                category: CATEGORY_PILLAR2.to_string(),
                is_liability: None,
                amount: dec("125000.50"),
                currency: "chf".to_string(),
                owner_id: Some(person),
                notes: Some("Synthetic preview amount".to_string()),
                institution: Some("Bank Alpha".to_string()),
            },
        )
        .unwrap();
        assert!(!pension.is_liability);
        assert_eq!(pension.currency, "CHF");
        let raw: String = conn
            .query_row(
                "SELECT amount FROM manual_items WHERE id = ?1",
                params![pension.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, "125000.5");
        let mortgage = create_manual_item(
            &conn,
            ManualItemInput {
                name: "Sample Mortgage".to_string(),
                category: CATEGORY_MORTGAGE.to_string(),
                is_liability: Some(true),
                amount: dec("80000"),
                currency: "CHF".to_string(),
                owner_id: None,
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        assert!(mortgage.is_liability);
        assert_eq!(mortgage.owner_id, joint_member_id(&conn).unwrap());
        let updated = update_manual_item(
            &conn,
            mortgage.id,
            ManualItemInput {
                name: "Sample Mortgage".to_string(),
                category: CATEGORY_MORTGAGE.to_string(),
                is_liability: None,
                amount: dec("79000"),
                currency: "CHF".to_string(),
                owner_id: Some(person),
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        assert_eq!(updated.amount, dec("79000"));
        delete_manual_item(&conn, pension.id).unwrap();
        assert_eq!(list_manual_items(&conn).unwrap().len(), 1);
    }
}
