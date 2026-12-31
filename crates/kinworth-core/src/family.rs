//! Configurable family members and ownership of accounts and holdings.
//!
//! Default members are the generic labels `Person A`, `Person B`, and `Joint`.
//! Users can rename those rows or add more people. Built-in names are never
//! replaced with personal names by the ledger itself.

use rusqlite::{params, Connection, OptionalExtension};

use crate::db_util::{add_column_if_missing, column_exists, table_exists, timestamp};
use crate::error::{Error, Result};

const FAMILY_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS family_members (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL CHECK (kind IN ('person', 'joint')),
    sort_order INTEGER NOT NULL,
    created_at TEXT NOT NULL
);
";

/// Default stored name for the first person.
pub const DEFAULT_PERSON_A: &str = "Person A";
/// Default stored name for the second person.
pub const DEFAULT_PERSON_B: &str = "Person B";
/// Default stored name for jointly owned items.
pub const DEFAULT_JOINT: &str = "Joint";
/// `family_members.kind` for a person.
pub const MEMBER_KIND_PERSON: &str = "person";
/// `family_members.kind` for the joint owner.
pub const MEMBER_KIND_JOINT: &str = "joint";

const MAX_NAME_CHARS: usize = 64;

/// One family member or the joint owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyMember {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub sort_order: i64,
    pub created_at: String,
}

/// Create family tables, seed the default members, and attach owner columns.
pub fn ensure_family_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(FAMILY_SCHEMA)?;
    seed_default_members(conn)?;
    ensure_owner_column(conn, "accounts")?;
    if table_exists(conn, "crypto_holdings")? {
        ensure_owner_column(conn, "crypto_holdings")?;
    }
    let joint = joint_member_id(conn)?;
    if column_exists(conn, "accounts", "owner_id")? {
        conn.execute(
            "UPDATE accounts SET owner_id = ?1 WHERE owner_id IS NULL",
            params![joint],
        )?;
    }
    if table_exists(conn, "crypto_holdings")? && column_exists(conn, "crypto_holdings", "owner_id")?
    {
        conn.execute(
            "UPDATE crypto_holdings SET owner_id = ?1 WHERE owner_id IS NULL",
            params![joint],
        )?;
    }
    Ok(())
}

/// Members in display order.
pub fn list_family_members(conn: &Connection) -> Result<Vec<FamilyMember>> {
    if !table_exists(conn, "family_members")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT id, name, kind, sort_order, created_at
         FROM family_members
         ORDER BY sort_order, id",
    )?;
    let rows = stmt.query_map([], map_member)?;
    let mut members = Vec::new();
    for row in rows {
        members.push(row?);
    }
    Ok(members)
}

/// Load one member by id.
pub fn get_family_member(conn: &Connection, id: i64) -> Result<FamilyMember> {
    conn.query_row(
        "SELECT id, name, kind, sort_order, created_at FROM family_members WHERE id = ?1",
        params![id],
        map_member,
    )
    .optional()?
    .ok_or(Error::UnknownMember(id))
}

/// Add a person. The joint owner already exists and is not created again.
pub fn create_family_member(conn: &Connection, name: &str) -> Result<FamilyMember> {
    let name = normalize_member_name(name)?;
    if member_id_for_name(conn, &name)?.is_some() {
        return Err(Error::DuplicateMember(name));
    }
    let sort_order: i64 = conn.query_row(
        "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM family_members",
        [],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO family_members (name, kind, sort_order, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![name, MEMBER_KIND_PERSON, sort_order, timestamp()],
    )?;
    get_family_member(conn, conn.last_insert_rowid())
}

/// Rename a family member, including the joint owner.
pub fn rename_family_member(conn: &Connection, id: i64, name: &str) -> Result<FamilyMember> {
    let existing = get_family_member(conn, id)?;
    let name = normalize_member_name(name)?;
    if let Some(other) = member_id_for_name(conn, &name)? {
        if other != existing.id {
            return Err(Error::DuplicateMember(name));
        }
    }
    conn.execute(
        "UPDATE family_members SET name = ?1 WHERE id = ?2",
        params![name, id],
    )?;
    get_family_member(conn, id)
}

/// Delete a person. Owned items move to Joint. Joint itself cannot be deleted.
///
/// A crypto wallet is an account, so it moves to Joint as a whole. Its coins
/// stay in that wallet and are never merged with coins Joint already holds.
pub fn delete_family_member(conn: &Connection, id: i64) -> Result<()> {
    let member = get_family_member(conn, id)?;
    if member.kind == MEMBER_KIND_JOINT {
        return Err(Error::ProtectedMember(member.name));
    }
    let remaining: i64 = conn.query_row(
        "SELECT COUNT(*) FROM family_members WHERE kind = ?1 AND id != ?2",
        params![MEMBER_KIND_PERSON, id],
        |row| row.get(0),
    )?;
    if remaining == 0 {
        return Err(Error::ProtectedMember(member.name));
    }
    let joint = joint_member_id(conn)?;
    let tx = conn.unchecked_transaction()?;
    if column_exists(&tx, "accounts", "owner_id")? {
        tx.execute(
            "UPDATE accounts SET owner_id = ?1 WHERE owner_id = ?2",
            params![joint, id],
        )?;
    }
    if table_exists(&tx, "crypto_holdings")? && column_exists(&tx, "crypto_holdings", "owner_id")? {
        tx.execute(
            "UPDATE crypto_holdings SET owner_id = ?1 WHERE owner_id = ?2",
            params![joint, id],
        )?;
    }
    if table_exists(&tx, "manual_items")? {
        tx.execute(
            "UPDATE manual_items SET owner_id = ?1 WHERE owner_id = ?2",
            params![joint, id],
        )?;
    }
    if table_exists(&tx, "member_incomes")? {
        tx.execute(
            "DELETE FROM member_incomes WHERE member_id = ?1",
            params![id],
        )?;
    }
    if table_exists(&tx, "recurring_expenses")? {
        tx.execute(
            "UPDATE recurring_expenses SET owner_id = ?1 WHERE owner_id = ?2",
            params![joint, id],
        )?;
    }
    if table_exists(&tx, "recurring_savings")? {
        tx.execute(
            "UPDATE recurring_savings SET owner_id = ?1 WHERE owner_id = ?2",
            params![joint, id],
        )?;
    }
    if table_exists(&tx, "recurring_saving_splits")? {
        tx.execute(
            "DELETE FROM recurring_saving_splits WHERE member_id = ?1",
            params![id],
        )?;
    }
    if table_exists(&tx, "recurring_taxes")? {
        tx.execute(
            "UPDATE recurring_taxes SET owner_id = ?1 WHERE owner_id = ?2",
            params![joint, id],
        )?;
    }
    if table_exists(&tx, "recurring_tax_splits")? {
        tx.execute(
            "DELETE FROM recurring_tax_splits WHERE member_id = ?1",
            params![id],
        )?;
    }
    crate::planning::move_goals(&tx, id, joint)?;
    tx.execute("DELETE FROM family_members WHERE id = ?1", params![id])?;
    tx.commit()?;
    Ok(())
}

/// Assign an owner to any account. The coins of a crypto wallet follow the wallet.
pub fn set_account_owner(conn: &Connection, account_label: &str, owner_id: i64) -> Result<()> {
    let label = account_label.trim();
    if label.is_empty() {
        return Err(Error::EmptyAccount);
    }
    require_member(conn, owner_id)?;
    let changed = conn.execute(
        "UPDATE accounts SET owner_id = ?1 WHERE label = ?2",
        params![owner_id, label],
    )?;
    if changed == 0 {
        return Err(Error::UnknownAccount(label.to_string()));
    }
    crate::crypto::mirror_wallet_metadata(conn, label)?;
    Ok(())
}

/// Hand one coin to another owner.
///
/// A crypto wallet owns its coins, so the coin moves into that owner's wallet
/// of the same name. Fails with [`Error::DuplicateCrypto`] when that wallet
/// already holds the coin.
pub fn set_crypto_owner(conn: &Connection, holding_id: i64, owner_id: i64) -> Result<()> {
    crate::crypto::move_holding_to_owner(conn, holding_id, owner_id)
}

/// Joint owner id, used as the default for new rows.
pub fn joint_member_id(conn: &Connection) -> Result<i64> {
    conn.query_row(
        "SELECT id FROM family_members WHERE kind = ?1 ORDER BY id LIMIT 1",
        params![MEMBER_KIND_JOINT],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::Data("joint family member is missing".to_string()))
}

/// Resolve an optional owner, defaulting to Joint.
pub fn resolve_owner_id(conn: &Connection, owner_id: Option<i64>) -> Result<i64> {
    match owner_id {
        Some(id) => {
            require_member(conn, id)?;
            Ok(id)
        }
        None => joint_member_id(conn),
    }
}

/// Owner id stored on an account, or Joint when the column is empty.
pub fn account_owner_id(conn: &Connection, account_label: &str) -> Result<i64> {
    if !column_exists(conn, "accounts", "owner_id")? {
        return joint_member_id(conn);
    }
    let stored: Option<i64> = conn
        .query_row(
            "SELECT owner_id FROM accounts WHERE label = ?1",
            params![account_label],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    match stored {
        Some(id) => Ok(id),
        None => joint_member_id(conn),
    }
}

fn seed_default_members(conn: &Connection) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM family_members", [], |row| row.get(0))?;
    if count > 0 {
        return Ok(());
    }
    let now = timestamp();
    conn.execute(
        "INSERT INTO family_members (name, kind, sort_order, created_at) VALUES
            (?1, ?2, 1, ?5),
            (?3, ?2, 2, ?5),
            (?4, ?6, 3, ?5)",
        params![
            DEFAULT_PERSON_A,
            MEMBER_KIND_PERSON,
            DEFAULT_PERSON_B,
            DEFAULT_JOINT,
            now,
            MEMBER_KIND_JOINT
        ],
    )?;
    Ok(())
}

fn ensure_owner_column(conn: &Connection, table: &str) -> Result<()> {
    if !table_exists(conn, table)? {
        return Ok(());
    }
    add_column_if_missing(
        conn,
        table,
        "owner_id",
        "INTEGER REFERENCES family_members(id)",
    )?;
    Ok(())
}

fn require_member(conn: &Connection, id: i64) -> Result<()> {
    get_family_member(conn, id).map(|_| ())
}

fn normalize_member_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(|ch| ch.is_control())
    {
        return Err(Error::InvalidMemberName);
    }
    Ok(name.to_string())
}

fn member_id_for_name(conn: &Connection, name: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM family_members WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )
        .optional()?)
}

fn map_member(row: &rusqlite::Row<'_>) -> rusqlite::Result<FamilyMember> {
    Ok(FamilyMember {
        id: row.get(0)?,
        name: row.get(1)?,
        kind: row.get(2)?,
        sort_order: row.get(3)?,
        created_at: row.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;

    #[test]
    fn seeds_generic_default_members() {
        let conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        assert_eq!(
            members
                .iter()
                .map(|member| member.name.as_str())
                .collect::<Vec<_>>(),
            vec![DEFAULT_PERSON_A, DEFAULT_PERSON_B, DEFAULT_JOINT]
        );
        assert_eq!(members[2].kind, MEMBER_KIND_JOINT);
    }

    #[test]
    fn rename_add_and_reassign_on_delete() {
        let conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        rename_family_member(&conn, person_a, "Household lead").unwrap();
        let extra = create_family_member(&conn, "Person C").unwrap();
        crate::accounts::create_cash_account(&conn, "Travel Account").unwrap();
        set_account_owner(&conn, "Travel Account", extra.id).unwrap();
        assert_eq!(account_owner_id(&conn, "Travel Account").unwrap(), extra.id);
        delete_family_member(&conn, extra.id).unwrap();
        assert_eq!(
            account_owner_id(&conn, "Travel Account").unwrap(),
            joint_member_id(&conn).unwrap()
        );
        let joint = joint_member_id(&conn).unwrap();
        assert!(matches!(
            delete_family_member(&conn, joint),
            Err(Error::ProtectedMember(_))
        ));
    }

    #[test]
    fn deleting_a_member_reassigns_taxes_and_drops_tax_splits() {
        let conn = open_in_memory().unwrap();
        let members = list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let person_b = members[1].id;
        let joint = joint_member_id(&conn).unwrap();
        crate::cashflow::upsert_member_income(
            &conn,
            person_a,
            crate::cashflow::MemberIncomeInput {
                monthly_gross: rust_decimal::Decimal::from(1000),
                monthly_net: rust_decimal::Decimal::from(800),
                monthly_allowance: rust_decimal::Decimal::ZERO,
                salary_months: 12,
                annual_bonus_gross: rust_decimal::Decimal::ZERO,
                annual_bonus_net: rust_decimal::Decimal::ZERO,
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        let owned = crate::cashflow::create_recurring_tax(
            &conn,
            crate::cashflow::RecurringTaxInput {
                name: "Owned levy".to_string(),
                category: crate::cashflow::CATEGORY_TAXES.to_string(),
                amount: rust_decimal::Decimal::from(120),
                currency: "CHF".to_string(),
                frequency: crate::cashflow::FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
                splits: Vec::new(),
            },
        )
        .unwrap();
        let split = crate::cashflow::create_recurring_tax(
            &conn,
            crate::cashflow::RecurringTaxInput {
                name: "Shared levy".to_string(),
                category: crate::cashflow::CATEGORY_TAXES.to_string(),
                amount: rust_decimal::Decimal::from(200),
                currency: "CHF".to_string(),
                frequency: crate::cashflow::FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_b),
                notes: None,
                splits: vec![
                    crate::cashflow::SavingSplitInput {
                        member_id: person_b,
                        amount: rust_decimal::Decimal::from(120),
                    },
                    crate::cashflow::SavingSplitInput {
                        member_id: person_a,
                        amount: rust_decimal::Decimal::from(80),
                    },
                ],
            },
        )
        .unwrap();

        delete_family_member(&conn, person_a).unwrap();

        assert!(get_family_member(&conn, person_a).is_err());
        assert!(crate::cashflow::get_member_income(&conn, person_a)
            .unwrap()
            .is_none());
        let taxes = crate::cashflow::list_recurring_taxes(&conn).unwrap();
        let owned_after = taxes.iter().find(|row| row.id == owned.id).unwrap();
        assert_eq!(owned_after.owner_id, joint);
        let split_after = taxes.iter().find(|row| row.id == split.id).unwrap();
        assert_eq!(split_after.owner_id, person_b);
        assert_eq!(split_after.splits.len(), 1);
        assert_eq!(split_after.splits[0].member_id, person_b);
        assert_eq!(
            split_after.splits[0].amount,
            rust_decimal::Decimal::from(120)
        );
    }
}
