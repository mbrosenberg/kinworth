//! Saving goals and the pension details of each person.
//!
//! These are plans, not wealth. Nothing in this module changes a total.

use std::collections::HashSet;

use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;

use crate::db_util::{table_exists, timestamp};
use crate::decimal_util::canonical_decimal;
use crate::error::{Error, Result};
use crate::family::{get_family_member, resolve_owner_id, MEMBER_KIND_PERSON};

/// First year whose gap in pillar 3a may be paid later.
pub const PILLAR3A_FIRST_GAP_YEAR: i32 = 2025;
const YEAR_MAX: i32 = 2100;
const BIRTH_YEAR_MIN: i32 = 1900;
const MAX_NAME_CHARS: usize = 64;

const PLANNING_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS saving_goals (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    target_chf TEXT NOT NULL,
    monthly_chf TEXT NOT NULL,
    due_month TEXT,
    account_id INTEGER UNIQUE REFERENCES accounts(id) ON DELETE SET NULL,
    saved_chf TEXT NOT NULL,
    owner_id INTEGER NOT NULL REFERENCES family_members(id),
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS pension_plans (
    member_id INTEGER PRIMARY KEY REFERENCES family_members(id) ON DELETE CASCADE,
    birth_year INTEGER,
    ahv_monthly_chf TEXT,
    fund_monthly_chf TEXT,
    buy_in_chf TEXT,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS pillar3a_payments (
    member_id INTEGER NOT NULL REFERENCES family_members(id) ON DELETE CASCADE,
    year INTEGER NOT NULL,
    amount_chf TEXT NOT NULL,
    PRIMARY KEY (member_id, year)
);
";

/// Something a household saves for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavingGoal {
    pub id: i64,
    pub name: String,
    pub target_chf: Decimal,
    pub monthly_chf: Decimal,
    /// First day of the month in which the money is needed.
    pub due_month: Option<NaiveDate>,
    /// Label of the account that holds the money.
    pub account_label: Option<String>,
    /// Amount already saved. It counts only without an account.
    pub saved_chf: Decimal,
    pub owner_id: i64,
    pub updated_at: String,
}

/// Fields accepted when creating or updating a goal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavingGoalInput {
    pub name: String,
    pub target_chf: Decimal,
    pub monthly_chf: Decimal,
    pub due_month: Option<NaiveDate>,
    pub account_label: Option<String>,
    pub saved_chf: Decimal,
    pub owner_id: Option<i64>,
}

/// What one person can read in the pension certificate and the AHV forecast.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PensionPlan {
    pub birth_year: Option<i32>,
    /// Monthly AHV pension at 65.
    pub ahv_monthly_chf: Option<Decimal>,
    /// Monthly pension of the pension fund at 65.
    pub fund_monthly_chf: Option<Decimal>,
    /// Highest purchase the pension fund still accepts.
    pub buy_in_chf: Option<Decimal>,
    /// Payments into pillar 3a by year, oldest first.
    pub pillar3a_payments: Vec<(i32, Decimal)>,
}

/// Create the planning tables used by schema version 26.
pub fn ensure_planning_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(PLANNING_SCHEMA)?;
    Ok(())
}

/// Every goal in the order it was added.
pub fn list_saving_goals(conn: &Connection) -> Result<Vec<SavingGoal>> {
    select_goals(conn, None)
}

/// Load one goal by id.
pub fn get_saving_goal(conn: &Connection, id: i64) -> Result<SavingGoal> {
    select_goals(conn, Some(id))?
        .pop()
        .ok_or(Error::UnknownGoal(id))
}

/// Add a goal.
pub fn create_saving_goal(conn: &Connection, input: SavingGoalInput) -> Result<SavingGoal> {
    let goal = prepare_goal(conn, input, None)?;
    conn.execute(
        "INSERT INTO saving_goals (
            name, target_chf, monthly_chf, due_month, account_id, saved_chf, owner_id, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            goal.name,
            canonical_decimal(goal.target_chf),
            canonical_decimal(goal.monthly_chf),
            goal.due_month,
            goal.account_id,
            canonical_decimal(goal.saved_chf),
            goal.owner_id,
            timestamp(),
        ],
    )?;
    get_saving_goal(conn, conn.last_insert_rowid())
}

/// Replace the fields of a goal.
pub fn update_saving_goal(
    conn: &Connection,
    id: i64,
    input: SavingGoalInput,
) -> Result<SavingGoal> {
    get_saving_goal(conn, id)?;
    let goal = prepare_goal(conn, input, Some(id))?;
    conn.execute(
        "UPDATE saving_goals
         SET name = ?1, target_chf = ?2, monthly_chf = ?3, due_month = ?4, account_id = ?5,
             saved_chf = ?6, owner_id = ?7, updated_at = ?8
         WHERE id = ?9",
        params![
            goal.name,
            canonical_decimal(goal.target_chf),
            canonical_decimal(goal.monthly_chf),
            goal.due_month,
            goal.account_id,
            canonical_decimal(goal.saved_chf),
            goal.owner_id,
            timestamp(),
            id,
        ],
    )?;
    get_saving_goal(conn, id)
}

/// Remove a goal. Its account stays as it is.
pub fn delete_saving_goal(conn: &Connection, id: i64) -> Result<()> {
    if conn.execute("DELETE FROM saving_goals WHERE id = ?1", params![id])? == 0 {
        return Err(Error::UnknownGoal(id));
    }
    Ok(())
}

/// Pension details of one person. Empty when nothing was entered yet.
pub fn get_pension_plan(conn: &Connection, member_id: i64) -> Result<PensionPlan> {
    let row = conn
        .query_row(
            "SELECT birth_year, ahv_monthly_chf, fund_monthly_chf, buy_in_chf
             FROM pension_plans WHERE member_id = ?1",
            params![member_id],
            |row| {
                Ok((
                    row.get::<_, Option<i32>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()?;
    let (birth_year, ahv, fund, buy_in) = row.unwrap_or_default();
    let mut stmt = conn.prepare(
        "SELECT year, amount_chf FROM pillar3a_payments WHERE member_id = ?1 ORDER BY year",
    )?;
    let payments = stmt
        .query_map(params![member_id], |row| {
            Ok((row.get::<_, i32>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(PensionPlan {
        birth_year,
        ahv_monthly_chf: ahv.as_deref().map(stored_amount).transpose()?,
        fund_monthly_chf: fund.as_deref().map(stored_amount).transpose()?,
        buy_in_chf: buy_in.as_deref().map(stored_amount).transpose()?,
        pillar3a_payments: payments
            .into_iter()
            .map(|(year, amount)| Ok((year, stored_amount(&amount)?)))
            .collect::<Result<_>>()?,
    })
}

/// Replace the pension details of one person.
pub fn save_pension_plan(conn: &Connection, member_id: i64, plan: &PensionPlan) -> Result<()> {
    if get_family_member(conn, member_id)?.kind != MEMBER_KIND_PERSON {
        return Err(Error::InvalidPensionPlan);
    }
    validate_plan(plan)?;
    let amount = |value: Option<Decimal>| value.map(canonical_decimal);
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO pension_plans (
            member_id, birth_year, ahv_monthly_chf, fund_monthly_chf, buy_in_chf, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (member_id) DO UPDATE SET
            birth_year = excluded.birth_year,
            ahv_monthly_chf = excluded.ahv_monthly_chf,
            fund_monthly_chf = excluded.fund_monthly_chf,
            buy_in_chf = excluded.buy_in_chf,
            updated_at = excluded.updated_at",
        params![
            member_id,
            plan.birth_year,
            amount(plan.ahv_monthly_chf),
            amount(plan.fund_monthly_chf),
            amount(plan.buy_in_chf),
            timestamp(),
        ],
    )?;
    tx.execute(
        "DELETE FROM pillar3a_payments WHERE member_id = ?1",
        params![member_id],
    )?;
    for (year, paid) in &plan.pillar3a_payments {
        tx.execute(
            "INSERT INTO pillar3a_payments (member_id, year, amount_chf) VALUES (?1, ?2, ?3)",
            params![member_id, year, canonical_decimal(*paid)],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Give the goals of a person who is deleted to somebody else.
pub(crate) fn move_goals(conn: &Connection, from: i64, to: i64) -> Result<()> {
    if table_exists(conn, "saving_goals")? {
        conn.execute(
            "UPDATE saving_goals SET owner_id = ?1 WHERE owner_id = ?2",
            params![to, from],
        )?;
    }
    Ok(())
}

struct PreparedGoal {
    name: String,
    target_chf: Decimal,
    monthly_chf: Decimal,
    due_month: Option<String>,
    account_id: Option<i64>,
    saved_chf: Decimal,
    owner_id: i64,
}

fn prepare_goal(
    conn: &Connection,
    input: SavingGoalInput,
    own_id: Option<i64>,
) -> Result<PreparedGoal> {
    let name = input.name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
        || input.target_chf <= Decimal::ZERO
        || input.monthly_chf.is_sign_negative()
        || input.saved_chf.is_sign_negative()
    {
        return Err(Error::InvalidGoal);
    }
    let account_id = input
        .account_label
        .as_deref()
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(|label| free_account(conn, label, own_id))
        .transpose()?;
    Ok(PreparedGoal {
        name: name.to_string(),
        target_chf: input.target_chf,
        monthly_chf: input.monthly_chf,
        due_month: input.due_month.map(|day| day.format("%Y-%m").to_string()),
        account_id,
        saved_chf: input.saved_chf,
        owner_id: resolve_owner_id(conn, input.owner_id)?,
    })
}

/// The id of an account that no other goal uses, so the same money never counts twice.
fn free_account(conn: &Connection, label: &str, own_id: Option<i64>) -> Result<i64> {
    let id: i64 = conn
        .query_row(
            "SELECT id FROM accounts WHERE label = ?1",
            params![label],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| Error::UnknownAccount(label.to_string()))?;
    let taken: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM saving_goals WHERE account_id = ?1 AND id IS NOT ?2)",
        params![id, own_id],
        |row| row.get(0),
    )?;
    if taken {
        return Err(Error::GoalAccountTaken(label.to_string()));
    }
    Ok(id)
}

fn validate_plan(plan: &PensionPlan) -> Result<()> {
    let mut years = HashSet::new();
    let amounts_valid = [plan.ahv_monthly_chf, plan.fund_monthly_chf, plan.buy_in_chf]
        .into_iter()
        .flatten()
        .chain(plan.pillar3a_payments.iter().map(|(_, amount)| *amount))
        .all(|amount| !amount.is_sign_negative());
    let years_valid = plan.pillar3a_payments.iter().all(|(year, _)| {
        (PILLAR3A_FIRST_GAP_YEAR..=YEAR_MAX).contains(year) && years.insert(*year)
    });
    let birth_valid = plan
        .birth_year
        .is_none_or(|year| (BIRTH_YEAR_MIN..=YEAR_MAX).contains(&year));
    if amounts_valid && years_valid && birth_valid {
        Ok(())
    } else {
        Err(Error::InvalidPensionPlan)
    }
}

fn select_goals(conn: &Connection, id: Option<i64>) -> Result<Vec<SavingGoal>> {
    let mut stmt = conn.prepare(
        "SELECT g.id, g.name, g.target_chf, g.monthly_chf, g.due_month, a.label, g.saved_chf,
                g.owner_id, g.updated_at
         FROM saving_goals g
         LEFT JOIN accounts a ON a.id = g.account_id
         WHERE ?1 IS NULL OR g.id = ?1
         ORDER BY g.id",
    )?;
    let rows = stmt.query_map(params![id], |row| {
        Ok((
            SavingGoal {
                id: row.get(0)?,
                name: row.get(1)?,
                target_chf: Decimal::ZERO,
                monthly_chf: Decimal::ZERO,
                due_month: None,
                account_label: row.get(5)?,
                saved_chf: Decimal::ZERO,
                owner_id: row.get(7)?,
                updated_at: row.get(8)?,
            },
            [
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(6)?,
            ],
            row.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut goals = Vec::new();
    for row in rows {
        let (goal, [target, monthly, saved], due) = row?;
        goals.push(SavingGoal {
            target_chf: stored_amount(&target)?,
            monthly_chf: stored_amount(&monthly)?,
            saved_chf: stored_amount(&saved)?,
            due_month: due.as_deref().map(parse_month).transpose()?,
            ..goal
        });
    }
    Ok(goals)
}

/// First day of a month given as `2029-06`.
pub fn parse_month(raw: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(&format!("{}-01", raw.trim()), "%Y-%m-%d")
        .map_err(|_| Error::InvalidDate(raw.to_string()))
}

fn stored_amount(raw: &str) -> Result<Decimal> {
    raw.parse::<Decimal>()
        .map_err(|_| Error::Data(format!("stored planning amount '{raw}' is not a number")))
}
