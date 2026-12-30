//! Household cash flow: salaries, monthly allowances, recurring expenses,
//! and recurring savings allocations.
//!
//! Amounts are stored as exact decimal text. `compute_cashflow_summary` converts
//! every figure into the portfolio base currency through the cached FX table
//! and never invents a missing rate.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;

use crate::currency::normalize_currency;
use crate::db_util::{column_exists, parse_decimal, table_exists, timestamp};
use crate::decimal_util::canonical_decimal;
use crate::error::{Error, Result};
use crate::family::{
    get_family_member, list_family_members, resolve_owner_id, FamilyMember, MEMBER_KIND_JOINT,
    MEMBER_KIND_PERSON,
};
use crate::pricing::{CachePolicy, CachingPricingService, NoopProvider};
use crate::settings::get_base_currency;
use crate::storage::atomically;

const CASHFLOW_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS member_incomes (
    member_id INTEGER PRIMARY KEY REFERENCES family_members(id),
    monthly_gross TEXT NOT NULL,
    monthly_net TEXT NOT NULL,
    salary_months INTEGER NOT NULL DEFAULT 12 CHECK (salary_months IN (12, 13)),
    annual_bonus_gross TEXT NOT NULL DEFAULT '0',
    annual_bonus_net TEXT NOT NULL DEFAULT '0',
    currency TEXT NOT NULL DEFAULT 'CHF',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS recurring_expenses (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    category TEXT NOT NULL CHECK (category IN (
        'housing', 'health', 'taxes', 'groceries', 'mobility',
        'utilities', 'subscriptions', 'leisure', 'other'
    )),
    amount TEXT NOT NULL,
    currency TEXT NOT NULL DEFAULT 'CHF',
    frequency TEXT NOT NULL CHECK (frequency IN ('monthly', 'quarterly', 'yearly')),
    owner_id INTEGER NOT NULL REFERENCES family_members(id),
    notes TEXT,
    updated_at TEXT NOT NULL
);
";

const CATEGORIES_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS cashflow_categories (
    slug TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('expense', 'saving', 'tax')),
    name TEXT NOT NULL,
    color TEXT NOT NULL,
    is_default INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
";

const SAVINGS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS recurring_savings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    category TEXT NOT NULL,
    amount TEXT NOT NULL,
    currency TEXT NOT NULL DEFAULT 'CHF',
    frequency TEXT NOT NULL CHECK (frequency IN ('monthly', 'quarterly', 'yearly')),
    owner_id INTEGER NOT NULL REFERENCES family_members(id),
    notes TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS recurring_saving_splits (
    saving_id INTEGER NOT NULL REFERENCES recurring_savings(id) ON DELETE CASCADE,
    member_id INTEGER NOT NULL REFERENCES family_members(id),
    amount TEXT NOT NULL,
    PRIMARY KEY (saving_id, member_id)
);
";

const TAXES_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS recurring_taxes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    category TEXT NOT NULL,
    amount TEXT NOT NULL,
    currency TEXT NOT NULL DEFAULT 'CHF',
    frequency TEXT NOT NULL CHECK (frequency IN ('monthly', 'quarterly', 'yearly')),
    owner_id INTEGER NOT NULL REFERENCES family_members(id),
    notes TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS recurring_tax_splits (
    tax_id INTEGER NOT NULL REFERENCES recurring_taxes(id) ON DELETE CASCADE,
    member_id INTEGER NOT NULL REFERENCES family_members(id),
    amount TEXT NOT NULL,
    PRIMARY KEY (tax_id, member_id)
);
";

const CATEGORIES_TAX_SCHEMA: &str = "
CREATE TABLE cashflow_categories_tax (
    slug TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('expense', 'saving', 'tax')),
    name TEXT NOT NULL,
    color TEXT NOT NULL,
    is_default INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
";

const EXPENSES_UNCONSTRAINED_SCHEMA: &str = "
CREATE TABLE recurring_expenses_unconstrained (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    category TEXT NOT NULL,
    amount TEXT NOT NULL,
    currency TEXT NOT NULL DEFAULT 'CHF',
    frequency TEXT NOT NULL CHECK (frequency IN ('monthly', 'quarterly', 'yearly')),
    owner_id INTEGER NOT NULL REFERENCES family_members(id),
    notes TEXT,
    updated_at TEXT NOT NULL
);
";

const MAX_NAME_CHARS: usize = 64;
const MAX_NOTES_CHARS: usize = 240;
const MAX_SLUG_CHARS: usize = 48;

/// Housing expense.
pub const CATEGORY_HOUSING: &str = "housing";
/// Health expense.
pub const CATEGORY_HEALTH: &str = "health";
/// Tax expense.
pub const CATEGORY_TAXES: &str = "taxes";
/// Grocery expense.
pub const CATEGORY_GROCERIES: &str = "groceries";
/// Mobility expense.
pub const CATEGORY_MOBILITY: &str = "mobility";
/// Utility expense.
pub const CATEGORY_UTILITIES: &str = "utilities";
/// Subscription expense.
pub const CATEGORY_SUBSCRIPTIONS: &str = "subscriptions";
/// Leisure expense.
pub const CATEGORY_LEISURE: &str = "leisure";
/// Other recurring expense.
pub const CATEGORY_OTHER: &str = "other";
/// ETF and investment savings.
pub const CATEGORY_ETF: &str = "etf_investments";
/// Cash reserve savings.
pub const CATEGORY_CASH_RESERVES: &str = "cash_reserves";
/// Pillar 3a savings.
pub const CATEGORY_PILLAR_3A: &str = "pillar_3a";
/// Pillar 2 savings.
pub const CATEGORY_PILLAR_2: &str = "pillar_2";
/// Other savings.
pub const CATEGORY_OTHER_SAVING: &str = "other_saving";

/// Expense category kind.
pub const KIND_EXPENSE: &str = "expense";
/// Saving category kind.
pub const KIND_SAVING: &str = "saving";
/// Tax category kind.
pub const KIND_TAX: &str = "tax";

/// Charged every month.
pub const FREQUENCY_MONTHLY: &str = "monthly";
/// Charged every three months.
pub const FREQUENCY_QUARTERLY: &str = "quarterly";
/// Charged once a year.
pub const FREQUENCY_YEARLY: &str = "yearly";

const DEFAULT_CATEGORIES: &[(&str, &str, &str, &str, i64)] = &[
    (CATEGORY_HOUSING, KIND_EXPENSE, "Wohnen", "#64748b", 10),
    (CATEGORY_HEALTH, KIND_EXPENSE, "Gesundheit", "#0d9488", 20),
    (CATEGORY_TAXES, KIND_TAX, "Steuern", "#6366f1", 10),
    (
        CATEGORY_GROCERIES,
        KIND_EXPENSE,
        "Lebensmittel",
        "#059669",
        40,
    ),
    (CATEGORY_MOBILITY, KIND_EXPENSE, "Mobilität", "#2563eb", 50),
    (
        CATEGORY_UTILITIES,
        KIND_EXPENSE,
        "Nebenkosten",
        "#4f46e5",
        60,
    ),
    (CATEGORY_SUBSCRIPTIONS, KIND_EXPENSE, "Abos", "#7c3aed", 70),
    (CATEGORY_LEISURE, KIND_EXPENSE, "Freizeit", "#0284c7", 80),
    (CATEGORY_OTHER, KIND_EXPENSE, "Übriges", "#475569", 90),
    (CATEGORY_ETF, KIND_SAVING, "ETF / Anlagen", "#10b981", 10),
    (
        CATEGORY_CASH_RESERVES,
        KIND_SAVING,
        "Cash / Rücklagen",
        "#0d9488",
        20,
    ),
    (CATEGORY_PILLAR_3A, KIND_SAVING, "Säule 3a", "#0284c7", 30),
    (CATEGORY_PILLAR_2, KIND_SAVING, "Säule 2", "#4f46e5", 40),
    (CATEGORY_OTHER_SAVING, KIND_SAVING, "Übriges", "#475569", 50),
];

/// Previous warm default colors, remapped only when a default category still
/// stores the original seed value.
const LEGACY_DEFAULT_CATEGORY_COLORS: &[(&str, &str)] = &[
    (CATEGORY_HOUSING, "#6b7c8a"),
    (CATEGORY_HEALTH, "#7a8f7a"),
    (CATEGORY_TAXES, "#8a7a6b"),
    (CATEGORY_GROCERIES, "#6b8a7a"),
    (CATEGORY_MOBILITY, "#7a7a8a"),
    (CATEGORY_UTILITIES, "#8a8470"),
    (CATEGORY_SUBSCRIPTIONS, "#7a6b8a"),
    (CATEGORY_LEISURE, "#6b8a86"),
    (CATEGORY_OTHER, "#7a756c"),
    (CATEGORY_ETF, "#2f8a77"),
    (CATEGORY_CASH_RESERVES, "#6b8a7a"),
    (CATEGORY_PILLAR_3A, "#7a8a6b"),
    (CATEGORY_PILLAR_2, "#6b7a8a"),
    (CATEGORY_OTHER_SAVING, "#7a756c"),
];

/// One stored cash-flow category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashflowCategory {
    pub slug: String,
    pub kind: String,
    pub name: String,
    pub color: String,
    pub is_default: bool,
    pub sort_order: i64,
    pub created_at: String,
}

/// Fields accepted when creating a custom category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashflowCategoryInput {
    pub kind: String,
    pub name: String,
    pub color: String,
}

/// Fields accepted when renaming a custom category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashflowCategoryUpdate {
    pub name: String,
    pub color: String,
}

/// One stored income profile for a non-joint family member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberIncome {
    pub member_id: i64,
    pub monthly_gross: Decimal,
    pub monthly_net: Decimal,
    pub monthly_allowance: Decimal,
    pub salary_months: i64,
    pub annual_bonus_gross: Decimal,
    pub annual_bonus_net: Decimal,
    pub currency: String,
    pub updated_at: String,
}

/// Fields accepted when creating or replacing an income profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberIncomeInput {
    pub monthly_gross: Decimal,
    pub monthly_net: Decimal,
    pub monthly_allowance: Decimal,
    pub salary_months: i64,
    pub annual_bonus_gross: Decimal,
    pub annual_bonus_net: Decimal,
    pub currency: String,
}

/// One stored recurring expense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecurringExpense {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub amount: Decimal,
    pub currency: String,
    pub frequency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub updated_at: String,
}

/// Fields accepted when creating or updating a recurring expense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecurringExpenseInput {
    pub name: String,
    pub category: String,
    pub amount: Decimal,
    pub currency: String,
    pub frequency: String,
    pub owner_id: Option<i64>,
    pub notes: Option<String>,
}

/// One stored recurring savings allocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecurringSaving {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub amount: Decimal,
    pub currency: String,
    pub frequency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub updated_at: String,
    pub splits: Vec<SavingSplit>,
}

/// One person's explicit CHF share of a savings allocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavingSplit {
    pub member_id: i64,
    pub amount: Decimal,
}

/// Fields accepted when creating or updating a savings allocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecurringSavingInput {
    pub name: String,
    pub category: String,
    pub amount: Decimal,
    pub currency: String,
    pub frequency: String,
    pub owner_id: Option<i64>,
    pub notes: Option<String>,
    pub splits: Vec<SavingSplitInput>,
}

/// Split amount accepted from a caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavingSplitInput {
    pub member_id: i64,
    pub amount: Decimal,
}

/// Recurring tax allocation. Same shape as a savings allocation so person
/// splits survive a migration from savings.
pub type RecurringTax = RecurringSaving;
/// Fields accepted when creating or updating a tax allocation.
pub type RecurringTaxInput = RecurringSavingInput;
/// One tax allocation with period, monthly, and annual equivalents.
pub type TaxCashflow = SavingCashflow;

/// Per-person income figures in native currency and in the portfolio base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonCashflow {
    pub member_id: i64,
    pub name: String,
    pub kind: String,
    pub currency: String,
    pub monthly_gross: Decimal,
    pub monthly_net: Decimal,
    pub monthly_allowance: Decimal,
    pub salary_months: i64,
    pub annual_bonus_gross: Decimal,
    pub annual_bonus_net: Decimal,
    pub monthly_gross_base: Option<Decimal>,
    pub monthly_net_base: Option<Decimal>,
    pub monthly_allowance_base: Option<Decimal>,
    pub annual_bonus_gross_base: Option<Decimal>,
    pub annual_bonus_net_base: Option<Decimal>,
    pub annual_gross_base: Option<Decimal>,
    pub annual_net_base: Option<Decimal>,
    pub avg_monthly_net_base: Option<Decimal>,
    pub deduction_rate_pct: Option<Decimal>,
    pub salary_net_monthly: Option<Decimal>,
    pub allowance_monthly: Option<Decimal>,
    pub total_income_monthly: Option<Decimal>,
    pub regular_monthly_income: Option<Decimal>,
    pub thirteenth_salary_base: Option<Decimal>,
    pub thirteenth_salary_gross_base: Option<Decimal>,
    pub year_end_extra_base: Option<Decimal>,
    pub income_share_pct: Option<Decimal>,
    pub expenses_monthly: Option<Decimal>,
    pub expense_rate_pct: Option<Decimal>,
    pub expense_after_tax_pct: Option<Decimal>,
    pub taxes_monthly: Option<Decimal>,
    pub taxes_rate_pct: Option<Decimal>,
    pub savings_monthly: Option<Decimal>,
    pub savings_rate_pct: Option<Decimal>,
    pub savings_after_tax_pct: Option<Decimal>,
    pub free_monthly: Option<Decimal>,
    pub free_rate_pct: Option<Decimal>,
    pub income_after_tax_monthly: Option<Decimal>,
    pub income_annual: Option<Decimal>,
    pub expenses_annual: Option<Decimal>,
    pub taxes_annual: Option<Decimal>,
    pub savings_annual: Option<Decimal>,
    pub free_annual: Option<Decimal>,
    pub income_after_tax_annual: Option<Decimal>,
    pub income_share_annual_pct: Option<Decimal>,
    pub expense_rate_annual_pct: Option<Decimal>,
    pub expense_after_tax_annual_pct: Option<Decimal>,
    pub taxes_rate_annual_pct: Option<Decimal>,
    pub savings_rate_annual_pct: Option<Decimal>,
    pub savings_after_tax_annual_pct: Option<Decimal>,
    pub free_rate_annual_pct: Option<Decimal>,
    pub missing_fx: bool,
    pub has_income: bool,
}

/// One expense with period, monthly, and annual equivalents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpenseCashflow {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub amount: Decimal,
    pub currency: String,
    pub frequency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub monthly_native: Decimal,
    pub annual_native: Decimal,
    pub amount_base: Option<Decimal>,
    pub monthly_base: Option<Decimal>,
    pub annual_base: Option<Decimal>,
    pub missing_fx: bool,
}

/// One savings allocation with period, monthly, and annual equivalents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavingCashflow {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub amount: Decimal,
    pub currency: String,
    pub frequency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub monthly_native: Decimal,
    pub annual_native: Decimal,
    pub amount_base: Option<Decimal>,
    pub monthly_base: Option<Decimal>,
    pub annual_base: Option<Decimal>,
    pub missing_fx: bool,
    pub splits: Vec<SavingSplitCashflow>,
}

/// One person's converted share of a savings allocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavingSplitCashflow {
    pub member_id: i64,
    pub amount: Decimal,
    pub monthly_native: Decimal,
    pub amount_base: Option<Decimal>,
    pub monthly_base: Option<Decimal>,
}

/// Household totals for one income mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseholdTotals {
    pub monthly_net_income: Option<Decimal>,
    pub monthly_expenses: Option<Decimal>,
    pub monthly_surplus: Option<Decimal>,
    pub savings_rate_pct: Option<Decimal>,
    pub annual_gross_income: Option<Decimal>,
    pub annual_net_income: Option<Decimal>,
    pub annual_expenses: Option<Decimal>,
    pub annual_savings: Option<Decimal>,
}

/// Regular monthly or full-year household cash-flow totals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodTotals {
    pub income: Option<Decimal>,
    pub taxes: Option<Decimal>,
    pub expenses: Option<Decimal>,
    pub savings: Option<Decimal>,
    pub free: Option<Decimal>,
    pub income_after_tax: Option<Decimal>,
    pub taxes_share_pct: Option<Decimal>,
    pub expense_share_pct: Option<Decimal>,
    pub savings_share_pct: Option<Decimal>,
    pub free_share_pct: Option<Decimal>,
    pub expense_after_tax_pct: Option<Decimal>,
    pub savings_after_tax_pct: Option<Decimal>,
    pub thirteenth_salary_base: Option<Decimal>,
    pub annual_bonus_base: Option<Decimal>,
    pub year_end_extra_base: Option<Decimal>,
}

/// One person's monthly or annual cash-flow figures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonPeriodTotals {
    pub member_id: i64,
    pub name: String,
    pub income: Option<Decimal>,
    pub taxes: Option<Decimal>,
    pub expenses: Option<Decimal>,
    pub savings: Option<Decimal>,
    pub free: Option<Decimal>,
    pub income_after_tax: Option<Decimal>,
    pub income_share_pct: Option<Decimal>,
    pub taxes_rate_pct: Option<Decimal>,
    pub expense_rate_pct: Option<Decimal>,
    pub savings_rate_pct: Option<Decimal>,
    pub free_rate_pct: Option<Decimal>,
    pub expense_after_tax_pct: Option<Decimal>,
    pub savings_after_tax_pct: Option<Decimal>,
    pub thirteenth_salary_base: Option<Decimal>,
    pub annual_bonus_base: Option<Decimal>,
    pub year_end_extra_base: Option<Decimal>,
}

/// Category share of monthly expenses or savings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryBreakdown {
    pub category: String,
    pub monthly_base: Option<Decimal>,
    pub share_pct: Option<Decimal>,
}

/// One person's share of joint monthly expenses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitShare {
    pub member_id: i64,
    pub name: String,
    pub amount: Option<Decimal>,
    pub share_pct: Option<Decimal>,
}

/// Joint monthly expenses split equally and by net income.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JointSplit {
    pub monthly_joint_expenses: Option<Decimal>,
    pub equal: Vec<SplitShare>,
    pub proportional: Vec<SplitShare>,
}

/// Full cash-flow summary in the portfolio base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashflowSummary {
    pub base_currency: String,
    pub people: Vec<PersonCashflow>,
    pub expenses: Vec<ExpenseCashflow>,
    pub savings: Vec<SavingCashflow>,
    pub taxes: Vec<TaxCashflow>,
    pub household_base: HouseholdTotals,
    pub household_incl: HouseholdTotals,
    pub household_monthly: PeriodTotals,
    pub household_annual: PeriodTotals,
    pub people_monthly: Vec<PersonPeriodTotals>,
    pub people_annual: Vec<PersonPeriodTotals>,
    pub categories: Vec<CategoryBreakdown>,
    pub expense_category_breakdown: Vec<CategoryBreakdown>,
    pub saving_category_breakdown: Vec<CategoryBreakdown>,
    pub tax_category_breakdown: Vec<CategoryBreakdown>,
    pub expense_categories: Vec<CashflowCategory>,
    pub saving_categories: Vec<CashflowCategory>,
    pub tax_categories: Vec<CashflowCategory>,
    pub joint_split_base: JointSplit,
    pub joint_split_incl: JointSplit,
    pub income_monthly: Option<Decimal>,
    pub allowance_monthly: Option<Decimal>,
    pub expenses_monthly: Option<Decimal>,
    pub taxes_monthly: Option<Decimal>,
    pub savings_monthly: Option<Decimal>,
    pub free_monthly: Option<Decimal>,
    pub income_after_tax_monthly: Option<Decimal>,
    pub taxes_share_pct: Option<Decimal>,
    pub expense_share_pct: Option<Decimal>,
    pub savings_share_pct: Option<Decimal>,
    pub free_share_pct: Option<Decimal>,
    pub expense_after_tax_pct: Option<Decimal>,
    pub savings_after_tax_pct: Option<Decimal>,
    pub thirteenth_salary_base: Option<Decimal>,
    pub annual_bonus_base: Option<Decimal>,
    pub year_end_extra_base: Option<Decimal>,
    pub income_annual: Option<Decimal>,
    pub expenses_annual: Option<Decimal>,
    pub taxes_annual: Option<Decimal>,
    pub savings_annual: Option<Decimal>,
    pub free_annual: Option<Decimal>,
    pub income_after_tax_annual: Option<Decimal>,
    pub missing_fx: bool,
}

/// Create cash-flow tables used by schema version 9.
pub fn ensure_cashflow_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(CASHFLOW_SCHEMA)?;
    Ok(())
}

/// Schema version 19: monthly allowance, unified categories, unconstrained
/// expense categories, and recurring savings. Existing rows stay in place.
pub fn ensure_cashflow_v19(conn: &Connection) -> Result<()> {
    ensure_cashflow_schema(conn)?;
    ensure_monthly_allowance_column(conn)?;
    conn.execute_batch(CATEGORIES_SCHEMA)?;
    rebuild_category_kind_check(conn)?;
    seed_default_categories(conn)?;
    rebuild_recurring_expenses_if_constrained(conn)?;
    conn.execute_batch(SAVINGS_SCHEMA)?;
    Ok(())
}

/// Schema version 21: tax kind, tax tables, and in-place migration of `Steuern`.
pub fn ensure_cashflow_v21(conn: &Connection) -> Result<()> {
    ensure_cashflow_v19(conn)?;
    rebuild_category_kind_check(conn)?;
    conn.execute_batch(TAXES_SCHEMA)?;
    migrate_tax_categories_and_entries(conn)?;
    seed_default_tax_category(conn)?;
    Ok(())
}

/// Income profiles ordered by family member sort order.
pub fn list_member_incomes(conn: &Connection) -> Result<Vec<MemberIncome>> {
    if !table_exists(conn, "member_incomes")? {
        return Ok(Vec::new());
    }
    let allowance_sql = if column_exists(conn, "member_incomes", "monthly_allowance")? {
        "i.monthly_allowance"
    } else {
        "'0'"
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT i.member_id, i.monthly_gross, i.monthly_net, {allowance_sql}, i.salary_months,
                i.annual_bonus_gross, i.annual_bonus_net, i.currency, i.updated_at
         FROM member_incomes i
         JOIN family_members m ON m.id = i.member_id
         ORDER BY m.sort_order, m.id"
    ))?;
    let rows = stmt.query_map([], map_income)?;
    let mut incomes = Vec::new();
    for row in rows {
        incomes.push(income_from_row(row?)?);
    }
    Ok(incomes)
}

/// Load one income profile, if it exists.
pub fn get_member_income(conn: &Connection, member_id: i64) -> Result<Option<MemberIncome>> {
    if !table_exists(conn, "member_incomes")? {
        return Ok(None);
    }
    let allowance_sql = income_allowance_select(conn)?;
    let row = conn
        .query_row(
            &format!(
                "SELECT member_id, monthly_gross, monthly_net, {allowance_sql}, salary_months,
                        annual_bonus_gross, annual_bonus_net, currency, updated_at
                 FROM member_incomes WHERE member_id = ?1"
            ),
            params![member_id],
            map_income,
        )
        .optional()?;
    match row {
        Some(row) => Ok(Some(income_from_row(row)?)),
        None => Ok(None),
    }
}

/// Insert or replace the income profile for one non-joint person.
pub fn upsert_member_income(
    conn: &Connection,
    member_id: i64,
    input: MemberIncomeInput,
) -> Result<MemberIncome> {
    let member = get_family_member(conn, member_id)?;
    if member.kind != MEMBER_KIND_PERSON {
        return Err(Error::JointIncome);
    }
    let prepared = prepare_income(input)?;
    if column_exists(conn, "member_incomes", "monthly_allowance")? {
        conn.execute(
            "INSERT INTO member_incomes (
                member_id, monthly_gross, monthly_net, monthly_allowance, salary_months,
                annual_bonus_gross, annual_bonus_net, currency, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(member_id) DO UPDATE SET
                monthly_gross = excluded.monthly_gross,
                monthly_net = excluded.monthly_net,
                monthly_allowance = excluded.monthly_allowance,
                salary_months = excluded.salary_months,
                annual_bonus_gross = excluded.annual_bonus_gross,
                annual_bonus_net = excluded.annual_bonus_net,
                currency = excluded.currency,
                updated_at = excluded.updated_at",
            params![
                member_id,
                canonical_decimal(prepared.monthly_gross),
                canonical_decimal(prepared.monthly_net),
                canonical_decimal(prepared.monthly_allowance),
                prepared.salary_months,
                canonical_decimal(prepared.annual_bonus_gross),
                canonical_decimal(prepared.annual_bonus_net),
                prepared.currency,
                timestamp(),
            ],
        )?;
    } else {
        conn.execute(
            "INSERT INTO member_incomes (
                member_id, monthly_gross, monthly_net, salary_months,
                annual_bonus_gross, annual_bonus_net, currency, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(member_id) DO UPDATE SET
                monthly_gross = excluded.monthly_gross,
                monthly_net = excluded.monthly_net,
                salary_months = excluded.salary_months,
                annual_bonus_gross = excluded.annual_bonus_gross,
                annual_bonus_net = excluded.annual_bonus_net,
                currency = excluded.currency,
                updated_at = excluded.updated_at",
            params![
                member_id,
                canonical_decimal(prepared.monthly_gross),
                canonical_decimal(prepared.monthly_net),
                prepared.salary_months,
                canonical_decimal(prepared.annual_bonus_gross),
                canonical_decimal(prepared.annual_bonus_net),
                prepared.currency,
                timestamp(),
            ],
        )?;
    }
    get_member_income(conn, member_id)?
        .ok_or_else(|| Error::Data("income profile was not stored".to_string()))
}

/// Recurring expenses ordered by name.
pub fn list_recurring_expenses(conn: &Connection) -> Result<Vec<RecurringExpense>> {
    if !table_exists(conn, "recurring_expenses")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
         FROM recurring_expenses
         ORDER BY name, id",
    )?;
    let rows = stmt.query_map([], map_expense)?;
    let mut expenses = Vec::new();
    for row in rows {
        expenses.push(expense_from_row(row?)?);
    }
    Ok(expenses)
}

/// Load one recurring expense by id.
pub fn get_recurring_expense(conn: &Connection, id: i64) -> Result<RecurringExpense> {
    let row = conn
        .query_row(
            "SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
             FROM recurring_expenses WHERE id = ?1",
            params![id],
            map_expense,
        )
        .optional()?;
    match row {
        Some(row) => expense_from_row(row),
        None => Err(Error::UnknownExpense(id)),
    }
}

/// Insert a recurring expense.
pub fn create_recurring_expense(
    conn: &Connection,
    input: RecurringExpenseInput,
) -> Result<RecurringExpense> {
    let prepared = prepare_expense(conn, input)?;
    conn.execute(
        "INSERT INTO recurring_expenses (
            name, category, amount, currency, frequency, owner_id, notes, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            prepared.name,
            prepared.category,
            canonical_decimal(prepared.amount),
            prepared.currency,
            prepared.frequency,
            prepared.owner_id,
            prepared.notes,
            timestamp(),
        ],
    )?;
    get_recurring_expense(conn, conn.last_insert_rowid())
}

/// Replace the editable fields of an existing expense.
pub fn update_recurring_expense(
    conn: &Connection,
    id: i64,
    input: RecurringExpenseInput,
) -> Result<RecurringExpense> {
    get_recurring_expense(conn, id)?;
    let prepared = prepare_expense(conn, input)?;
    conn.execute(
        "UPDATE recurring_expenses
         SET name = ?1, category = ?2, amount = ?3, currency = ?4, frequency = ?5,
             owner_id = ?6, notes = ?7, updated_at = ?8
         WHERE id = ?9",
        params![
            prepared.name,
            prepared.category,
            canonical_decimal(prepared.amount),
            prepared.currency,
            prepared.frequency,
            prepared.owner_id,
            prepared.notes,
            timestamp(),
            id,
        ],
    )?;
    get_recurring_expense(conn, id)
}

/// Remove one recurring expense.
pub fn delete_recurring_expense(conn: &Connection, id: i64) -> Result<()> {
    let changed = conn.execute("DELETE FROM recurring_expenses WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(Error::UnknownExpense(id));
    }
    Ok(())
}

/// Categories of one kind, defaults first, then custom rows.
pub fn list_cashflow_categories(conn: &Connection, kind: &str) -> Result<Vec<CashflowCategory>> {
    if !table_exists(conn, "cashflow_categories")? {
        return Ok(Vec::new());
    }
    let kind = normalize_kind(kind)?;
    let mut stmt = conn.prepare(
        "SELECT slug, kind, name, color, is_default, sort_order, created_at
         FROM cashflow_categories
         WHERE kind = ?1
         ORDER BY is_default DESC, sort_order, slug",
    )?;
    let rows = stmt.query_map(params![kind], map_category)?;
    let mut categories = Vec::new();
    for row in rows {
        categories.push(row?);
    }
    Ok(categories)
}

/// Load one category by slug.
pub fn get_cashflow_category(conn: &Connection, slug: &str) -> Result<CashflowCategory> {
    let row = conn
        .query_row(
            "SELECT slug, kind, name, color, is_default, sort_order, created_at
             FROM cashflow_categories WHERE slug = ?1",
            params![slug],
            map_category,
        )
        .optional()?;
    row.ok_or_else(|| Error::UnknownCashflowCategory(slug.to_string()))
}

/// Create a custom category and return it.
pub fn create_cashflow_category(
    conn: &Connection,
    input: CashflowCategoryInput,
) -> Result<CashflowCategory> {
    let kind = normalize_kind(&input.kind)?;
    let name = normalize_category_name(&input.name)?;
    let color = normalize_color(&input.color)?;
    let slug = unique_slug(conn, &name)?;
    let sort_order = next_sort_order(conn, &kind)?;
    conn.execute(
        "INSERT INTO cashflow_categories (slug, kind, name, color, is_default, sort_order, created_at)
         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
        params![slug, kind, name, color, sort_order, timestamp()],
    )?;
    get_cashflow_category(conn, &slug)
}

/// Rename or recolor a custom category.
pub fn update_cashflow_category(
    conn: &Connection,
    slug: &str,
    input: CashflowCategoryUpdate,
) -> Result<CashflowCategory> {
    let existing = get_cashflow_category(conn, slug)?;
    if existing.is_default {
        return Err(Error::ProtectedCashflowCategory(slug.to_string()));
    }
    let name = normalize_category_name(&input.name)?;
    let color = normalize_color(&input.color)?;
    conn.execute(
        "UPDATE cashflow_categories SET name = ?1, color = ?2 WHERE slug = ?3",
        params![name, color, slug],
    )?;
    get_cashflow_category(conn, slug)
}

/// Delete a custom category and reassign referencing rows.
pub fn delete_cashflow_category(
    conn: &Connection,
    slug: &str,
    reassign_to: Option<&str>,
) -> Result<()> {
    let existing = get_cashflow_category(conn, slug)?;
    if existing.is_default {
        return Err(Error::ProtectedCashflowCategory(slug.to_string()));
    }
    let fallback = if existing.kind == KIND_SAVING {
        CATEGORY_OTHER_SAVING
    } else if existing.kind == KIND_TAX {
        CATEGORY_TAXES
    } else {
        CATEGORY_OTHER
    };
    let target_slug = reassign_to
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback);
    if target_slug == slug {
        return Err(Error::InvalidCashflowCategory(target_slug.to_string()));
    }
    let target = get_cashflow_category(conn, target_slug)?;
    if target.kind != existing.kind {
        return Err(Error::InvalidCashflowCategory(target_slug.to_string()));
    }
    let tx = conn.unchecked_transaction()?;
    if existing.kind == KIND_SAVING {
        tx.execute(
            "UPDATE recurring_savings SET category = ?1 WHERE category = ?2",
            params![target.slug, slug],
        )?;
    } else if existing.kind == KIND_TAX {
        tx.execute(
            "UPDATE recurring_taxes SET category = ?1 WHERE category = ?2",
            params![target.slug, slug],
        )?;
    } else {
        tx.execute(
            "UPDATE recurring_expenses SET category = ?1 WHERE category = ?2",
            params![target.slug, slug],
        )?;
    }
    tx.execute(
        "DELETE FROM cashflow_categories WHERE slug = ?1",
        params![slug],
    )?;
    tx.commit()?;
    Ok(())
}

/// Recurring savings ordered by name.
pub fn list_recurring_savings(conn: &Connection) -> Result<Vec<RecurringSaving>> {
    if !table_exists(conn, "recurring_savings")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
         FROM recurring_savings
         ORDER BY name, id",
    )?;
    let rows = stmt.query_map([], map_saving)?;
    let mut savings = Vec::new();
    for row in rows {
        let mut saving = saving_from_row(row?)?;
        saving.splits = list_saving_splits(conn, saving.id)?;
        savings.push(saving);
    }
    Ok(savings)
}

/// Load one recurring saving by id.
pub fn get_recurring_saving(conn: &Connection, id: i64) -> Result<RecurringSaving> {
    if !table_exists(conn, "recurring_savings")? {
        return Err(Error::UnknownSaving(id));
    }
    let row = conn
        .query_row(
            "SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
             FROM recurring_savings WHERE id = ?1",
            params![id],
            map_saving,
        )
        .optional()?;
    match row {
        Some(row) => {
            let mut saving = saving_from_row(row)?;
            saving.splits = list_saving_splits(conn, saving.id)?;
            Ok(saving)
        }
        None => Err(Error::UnknownSaving(id)),
    }
}

/// Insert a recurring savings allocation.
pub fn create_recurring_saving(
    conn: &Connection,
    input: RecurringSavingInput,
) -> Result<RecurringSaving> {
    let prepared = prepare_saving(conn, input)?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO recurring_savings (
            name, category, amount, currency, frequency, owner_id, notes, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            prepared.name,
            prepared.category,
            canonical_decimal(prepared.amount),
            prepared.currency,
            prepared.frequency,
            prepared.owner_id,
            prepared.notes,
            timestamp(),
        ],
    )?;
    let id = tx.last_insert_rowid();
    replace_saving_splits(&tx, id, &prepared.splits)?;
    tx.commit()?;
    get_recurring_saving(conn, id)
}

/// Replace the editable fields of an existing savings allocation.
pub fn update_recurring_saving(
    conn: &Connection,
    id: i64,
    input: RecurringSavingInput,
) -> Result<RecurringSaving> {
    get_recurring_saving(conn, id)?;
    let prepared = prepare_saving(conn, input)?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE recurring_savings
         SET name = ?1, category = ?2, amount = ?3, currency = ?4, frequency = ?5,
             owner_id = ?6, notes = ?7, updated_at = ?8
         WHERE id = ?9",
        params![
            prepared.name,
            prepared.category,
            canonical_decimal(prepared.amount),
            prepared.currency,
            prepared.frequency,
            prepared.owner_id,
            prepared.notes,
            timestamp(),
            id,
        ],
    )?;
    replace_saving_splits(&tx, id, &prepared.splits)?;
    tx.commit()?;
    get_recurring_saving(conn, id)
}

/// Remove one recurring savings allocation.
pub fn delete_recurring_saving(conn: &Connection, id: i64) -> Result<()> {
    let changed = conn.execute("DELETE FROM recurring_savings WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(Error::UnknownSaving(id));
    }
    Ok(())
}

/// Recurring tax allocations ordered by name.
pub fn list_recurring_taxes(conn: &Connection) -> Result<Vec<RecurringTax>> {
    if !table_exists(conn, "recurring_taxes")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
         FROM recurring_taxes
         ORDER BY name, id",
    )?;
    let rows = stmt.query_map([], map_saving)?;
    let mut taxes = Vec::new();
    for row in rows {
        let mut tax = saving_from_row(row?)?;
        tax.splits = list_tax_splits(conn, tax.id)?;
        taxes.push(tax);
    }
    Ok(taxes)
}

/// Load one recurring tax allocation by id.
pub fn get_recurring_tax(conn: &Connection, id: i64) -> Result<RecurringTax> {
    if !table_exists(conn, "recurring_taxes")? {
        return Err(Error::UnknownTax(id));
    }
    let row = conn
        .query_row(
            "SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
             FROM recurring_taxes WHERE id = ?1",
            params![id],
            map_saving,
        )
        .optional()?;
    match row {
        Some(row) => {
            let mut tax = saving_from_row(row)?;
            tax.splits = list_tax_splits(conn, tax.id)?;
            Ok(tax)
        }
        None => Err(Error::UnknownTax(id)),
    }
}

/// Insert a recurring tax allocation.
pub fn create_recurring_tax(conn: &Connection, input: RecurringTaxInput) -> Result<RecurringTax> {
    let prepared = prepare_tax(conn, input)?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO recurring_taxes (
            name, category, amount, currency, frequency, owner_id, notes, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            prepared.name,
            prepared.category,
            canonical_decimal(prepared.amount),
            prepared.currency,
            prepared.frequency,
            prepared.owner_id,
            prepared.notes,
            timestamp(),
        ],
    )?;
    let id = tx.last_insert_rowid();
    replace_tax_splits(&tx, id, &prepared.splits)?;
    tx.commit()?;
    get_recurring_tax(conn, id)
}

/// Replace the editable fields of an existing tax allocation.
pub fn update_recurring_tax(
    conn: &Connection,
    id: i64,
    input: RecurringTaxInput,
) -> Result<RecurringTax> {
    get_recurring_tax(conn, id)?;
    let prepared = prepare_tax(conn, input)?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE recurring_taxes
         SET name = ?1, category = ?2, amount = ?3, currency = ?4, frequency = ?5,
             owner_id = ?6, notes = ?7, updated_at = ?8
         WHERE id = ?9",
        params![
            prepared.name,
            prepared.category,
            canonical_decimal(prepared.amount),
            prepared.currency,
            prepared.frequency,
            prepared.owner_id,
            prepared.notes,
            timestamp(),
            id,
        ],
    )?;
    replace_tax_splits(&tx, id, &prepared.splits)?;
    tx.commit()?;
    get_recurring_tax(conn, id)
}

/// Remove one recurring tax allocation.
pub fn delete_recurring_tax(conn: &Connection, id: i64) -> Result<()> {
    let changed = conn.execute("DELETE FROM recurring_taxes WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(Error::UnknownTax(id));
    }
    Ok(())
}

/// Convert stored incomes, expenses, and savings into household cash-flow figures.
///
/// Missing FX rates stay missing. The function does not invent a rate.
pub fn compute_cashflow_summary(conn: &Connection) -> Result<CashflowSummary> {
    let base_currency = get_base_currency(conn)?;
    let members = list_family_members(conn)?;
    let incomes = list_member_incomes(conn)?;
    let expenses = list_recurring_expenses(conn)?;
    let savings = list_recurring_savings(conn)?;
    let taxes = list_recurring_taxes(conn)?;
    let expense_categories = list_cashflow_categories(conn, KIND_EXPENSE)?;
    let saving_categories = list_cashflow_categories(conn, KIND_SAVING)?;
    let tax_categories = list_cashflow_categories(conn, KIND_TAX)?;
    let convert =
        |amount: Decimal, currency: &str| convert_to_base(conn, amount, currency, &base_currency);
    summarize_cashflow(
        &members,
        &incomes,
        &expenses,
        &savings,
        &taxes,
        &expense_categories,
        &saving_categories,
        &tax_categories,
        &base_currency,
        convert,
    )
}

/// Pure cash-flow math. `convert` returns `None` when a required FX rate is missing.
#[allow(clippy::too_many_arguments)]
pub fn summarize_cashflow<F>(
    members: &[FamilyMember],
    incomes: &[MemberIncome],
    expenses: &[RecurringExpense],
    savings: &[RecurringSaving],
    taxes: &[RecurringTax],
    expense_categories: &[CashflowCategory],
    saving_categories: &[CashflowCategory],
    tax_categories: &[CashflowCategory],
    base_currency: &str,
    convert: F,
) -> Result<CashflowSummary>
where
    F: Fn(Decimal, &str) -> Result<Option<Decimal>>,
{
    let people_members: Vec<&FamilyMember> = members
        .iter()
        .filter(|member| member.kind == MEMBER_KIND_PERSON)
        .collect();
    let mut people = Vec::new();
    for member in &people_members {
        let stored = incomes.iter().find(|income| income.member_id == member.id);
        people.push(person_metrics(member, stored, &convert)?);
    }

    let mut expense_rows = Vec::new();
    for expense in expenses {
        expense_rows.push(expense_metrics(expense, &convert)?);
    }
    let mut saving_rows = Vec::new();
    for saving in savings {
        saving_rows.push(saving_metrics(saving, &convert)?);
    }
    let mut tax_rows = Vec::new();
    for tax in taxes {
        tax_rows.push(saving_metrics(tax, &convert)?);
    }

    let monthly_expenses = sum_available(expense_rows.iter().map(|row| row.monthly_base));
    let annual_expenses = sum_available(expense_rows.iter().map(|row| row.annual_base));
    let monthly_savings = sum_available(saving_rows.iter().map(|row| row.monthly_base));
    let monthly_taxes = sum_available(tax_rows.iter().map(|row| row.monthly_base));
    let household_base = household_totals(&people, monthly_expenses, annual_expenses, false);
    let household_incl = household_totals(&people, monthly_expenses, annual_expenses, true);
    let expense_category_breakdown = category_breakdown(
        expense_rows
            .iter()
            .map(|row| (row.category.as_str(), row.monthly_base)),
        monthly_expenses,
        expense_categories,
    );
    let saving_category_breakdown = category_breakdown(
        saving_rows
            .iter()
            .map(|row| (row.category.as_str(), row.monthly_base)),
        monthly_savings,
        saving_categories,
    );
    let tax_category_breakdown = category_breakdown(
        tax_rows
            .iter()
            .map(|row| (row.category.as_str(), row.monthly_base)),
        monthly_taxes,
        tax_categories,
    );
    let joint_id = members
        .iter()
        .find(|member| member.kind == MEMBER_KIND_JOINT)
        .map(|member| member.id);
    let joint_monthly = match joint_id {
        Some(id) => sum_available(
            expense_rows
                .iter()
                .filter(|row| row.owner_id == id)
                .map(|row| row.monthly_base),
        ),
        None => Some(Decimal::ZERO),
    };
    let joint_split_base = joint_split(&people, joint_monthly, false);
    let joint_split_incl = joint_split(&people, joint_monthly, true);

    let income_monthly = household_base.monthly_net_income;
    fill_person_breakdown(
        &mut people,
        &expense_rows,
        &saving_rows,
        &tax_rows,
        income_monthly,
    );

    let allowance_monthly =
        sum_available(people.iter().map(|person| person.monthly_allowance_base));
    let thirteenth_salary_base =
        sum_available(people.iter().map(|person| person.thirteenth_salary_base));
    let annual_bonus_base = sum_available(people.iter().map(|person| person.annual_bonus_net_base));
    let year_end_extra_base = add_opt(thirteenth_salary_base, annual_bonus_base);
    let income_annual = add_opt(twelve_months(income_monthly), year_end_extra_base);
    let expenses_annual = twelve_months(monthly_expenses);
    let savings_annual = twelve_months(monthly_savings);
    let taxes_annual = twelve_months(monthly_taxes);
    fill_person_annual_shares(&mut people, income_annual);

    let household_monthly = period_totals(
        income_monthly,
        monthly_taxes,
        monthly_expenses,
        monthly_savings,
        thirteenth_salary_base,
        annual_bonus_base,
        year_end_extra_base,
    );
    let household_annual = period_totals(
        income_annual,
        taxes_annual,
        expenses_annual,
        savings_annual,
        thirteenth_salary_base,
        annual_bonus_base,
        year_end_extra_base,
    );
    let people_monthly = person_period_totals(&people, false);
    let people_annual = person_period_totals(&people, true);
    let free_monthly = household_monthly.free;
    let income_after_tax_monthly = household_monthly.income_after_tax;
    let taxes_share_pct = household_monthly.taxes_share_pct;
    let expense_share_pct = household_monthly.expense_share_pct;
    let savings_share_pct = household_monthly.savings_share_pct;
    let free_share_pct = household_monthly.free_share_pct;
    let expense_after_tax_pct = household_monthly.expense_after_tax_pct;
    let savings_after_tax_pct = household_monthly.savings_after_tax_pct;
    let free_annual = household_annual.free;
    let income_after_tax_annual = household_annual.income_after_tax;
    let missing_fx = people.iter().any(|person| person.missing_fx)
        || expense_rows.iter().any(|expense| expense.missing_fx)
        || saving_rows.iter().any(|saving| saving.missing_fx)
        || tax_rows.iter().any(|tax| tax.missing_fx);

    Ok(CashflowSummary {
        base_currency: base_currency.to_string(),
        people,
        expenses: expense_rows,
        savings: saving_rows,
        taxes: tax_rows,
        household_base,
        household_incl,
        household_monthly,
        household_annual,
        people_monthly,
        people_annual,
        categories: expense_category_breakdown.clone(),
        expense_category_breakdown,
        saving_category_breakdown,
        tax_category_breakdown,
        expense_categories: expense_categories.to_vec(),
        saving_categories: saving_categories.to_vec(),
        tax_categories: tax_categories.to_vec(),
        joint_split_base,
        joint_split_incl,
        income_monthly,
        allowance_monthly,
        expenses_monthly: monthly_expenses,
        taxes_monthly: monthly_taxes,
        savings_monthly: monthly_savings,
        free_monthly,
        income_after_tax_monthly,
        taxes_share_pct,
        expense_share_pct,
        savings_share_pct,
        free_share_pct,
        expense_after_tax_pct,
        savings_after_tax_pct,
        thirteenth_salary_base,
        annual_bonus_base,
        year_end_extra_base,
        income_annual,
        expenses_annual,
        taxes_annual,
        savings_annual,
        free_annual,
        income_after_tax_annual,
        missing_fx,
    })
}

/// Monthly equivalent of one billing-period amount.
pub fn monthly_equivalent(amount: Decimal, frequency: &str) -> Result<Decimal> {
    match frequency {
        FREQUENCY_MONTHLY => Ok(amount),
        FREQUENCY_QUARTERLY => amount
            .checked_div(Decimal::from(3))
            .ok_or_else(|| Error::Data("quarterly amount could not be divided".to_string())),
        FREQUENCY_YEARLY => amount
            .checked_div(Decimal::from(12))
            .ok_or_else(|| Error::Data("yearly amount could not be divided".to_string())),
        other => Err(Error::InvalidExpenseFrequency(other.to_string())),
    }
}

/// Annual equivalent of one billing-period amount, without monthly rounding.
pub fn annual_equivalent(amount: Decimal, frequency: &str) -> Result<Decimal> {
    match frequency {
        FREQUENCY_MONTHLY => amount
            .checked_mul(Decimal::from(12))
            .ok_or_else(|| Error::Data("monthly amount could not be multiplied".to_string())),
        FREQUENCY_QUARTERLY => amount
            .checked_mul(Decimal::from(4))
            .ok_or_else(|| Error::Data("quarterly amount could not be multiplied".to_string())),
        FREQUENCY_YEARLY => Ok(amount),
        other => Err(Error::InvalidExpenseFrequency(other.to_string())),
    }
}

fn person_metrics<F>(
    member: &FamilyMember,
    stored: Option<&MemberIncome>,
    convert: &F,
) -> Result<PersonCashflow>
where
    F: Fn(Decimal, &str) -> Result<Option<Decimal>>,
{
    let income = stored.cloned().unwrap_or(MemberIncome {
        member_id: member.id,
        monthly_gross: Decimal::ZERO,
        monthly_net: Decimal::ZERO,
        monthly_allowance: Decimal::ZERO,
        salary_months: 12,
        annual_bonus_gross: Decimal::ZERO,
        annual_bonus_net: Decimal::ZERO,
        currency: "CHF".to_string(),
        updated_at: String::new(),
    });
    let months = Decimal::from(income.salary_months);
    let monthly_gross_base = convert(income.monthly_gross, &income.currency)?;
    let monthly_net_base = convert(income.monthly_net, &income.currency)?;
    let monthly_allowance_base = convert(income.monthly_allowance, &income.currency)?;
    let annual_bonus_gross_base = convert(income.annual_bonus_gross, &income.currency)?;
    let annual_bonus_net_base = convert(income.annual_bonus_net, &income.currency)?;
    let annual_allowance_base = twelve_months(monthly_allowance_base);
    let annual_gross_base = add_opt(
        mul_add(monthly_gross_base, months, annual_bonus_gross_base),
        annual_allowance_base,
    );
    let annual_net_base = add_opt(
        mul_add(monthly_net_base, months, annual_bonus_net_base),
        annual_allowance_base,
    );
    let avg_monthly_net_base =
        annual_net_base.and_then(|value| value.checked_div(Decimal::from(12)));
    let thirteenth_salary_base = thirteenth_salary(monthly_net_base, income.salary_months);
    let thirteenth_salary_gross_base = thirteenth_salary(monthly_gross_base, income.salary_months);
    let year_end_extra_base = add_opt(thirteenth_salary_base, annual_bonus_net_base);
    let regular_monthly_income = add_opt(monthly_net_base, monthly_allowance_base);
    let deduction_rate_pct = match (annual_gross_base, annual_net_base) {
        (Some(gross), Some(net)) if !gross.is_zero() => (gross - net)
            .checked_div(gross)
            .map(|ratio| ratio * Decimal::from(100)),
        _ => None,
    };
    let missing_fx = stored.is_some()
        && (monthly_gross_base.is_none()
            || monthly_net_base.is_none()
            || monthly_allowance_base.is_none()
            || annual_bonus_gross_base.is_none()
            || annual_bonus_net_base.is_none());
    Ok(PersonCashflow {
        member_id: member.id,
        name: member.name.clone(),
        kind: member.kind.clone(),
        currency: income.currency,
        monthly_gross: income.monthly_gross,
        monthly_net: income.monthly_net,
        monthly_allowance: income.monthly_allowance,
        salary_months: income.salary_months,
        annual_bonus_gross: income.annual_bonus_gross,
        annual_bonus_net: income.annual_bonus_net,
        monthly_gross_base,
        monthly_net_base,
        monthly_allowance_base,
        annual_bonus_gross_base,
        annual_bonus_net_base,
        annual_gross_base,
        annual_net_base,
        avg_monthly_net_base,
        deduction_rate_pct,
        salary_net_monthly: monthly_net_base,
        allowance_monthly: monthly_allowance_base,
        total_income_monthly: regular_monthly_income,
        regular_monthly_income,
        thirteenth_salary_base,
        thirteenth_salary_gross_base,
        year_end_extra_base,
        income_share_pct: None,
        expenses_monthly: None,
        expense_rate_pct: None,
        expense_after_tax_pct: None,
        taxes_monthly: None,
        taxes_rate_pct: None,
        savings_monthly: None,
        savings_rate_pct: None,
        savings_after_tax_pct: None,
        free_monthly: None,
        free_rate_pct: None,
        income_after_tax_monthly: None,
        income_annual: None,
        expenses_annual: None,
        taxes_annual: None,
        savings_annual: None,
        free_annual: None,
        income_after_tax_annual: None,
        income_share_annual_pct: None,
        expense_rate_annual_pct: None,
        expense_after_tax_annual_pct: None,
        taxes_rate_annual_pct: None,
        savings_rate_annual_pct: None,
        savings_after_tax_annual_pct: None,
        free_rate_annual_pct: None,
        missing_fx,
        has_income: stored.is_some(),
    })
}

fn fill_person_breakdown(
    people: &mut [PersonCashflow],
    expenses: &[ExpenseCashflow],
    savings: &[SavingCashflow],
    taxes: &[TaxCashflow],
    household_income: Option<Decimal>,
) {
    for person in people.iter_mut() {
        let expenses_monthly = sum_available(
            expenses
                .iter()
                .filter(|row| row.owner_id == person.member_id)
                .map(|row| row.monthly_base),
        );
        let savings_monthly = person_savings_monthly(person.member_id, savings);
        let taxes_monthly = person_allocation_monthly(person.member_id, taxes);
        let total_income = person.total_income_monthly;
        let income_after_tax = match (total_income, taxes_monthly) {
            (Some(income), Some(tax)) => Some(income - tax),
            _ => None,
        };
        let free_monthly = match (
            total_income,
            taxes_monthly,
            expenses_monthly,
            savings_monthly,
        ) {
            (Some(income), Some(tax), Some(expense), Some(saving)) => {
                Some(income - tax - expense - saving)
            }
            _ => None,
        };
        person.income_share_pct = share_of(total_income, household_income);
        person.expenses_monthly = expenses_monthly;
        person.expense_rate_pct = share_of(expenses_monthly, total_income);
        person.expense_after_tax_pct = share_of_after_tax(expenses_monthly, income_after_tax);
        person.taxes_monthly = taxes_monthly;
        person.taxes_rate_pct = share_of(taxes_monthly, total_income);
        person.savings_monthly = savings_monthly;
        person.savings_rate_pct = share_of(savings_monthly, total_income);
        person.savings_after_tax_pct = share_of_after_tax(savings_monthly, income_after_tax);
        person.free_monthly = free_monthly;
        person.free_rate_pct = share_of(free_monthly, total_income);
        person.income_after_tax_monthly = income_after_tax;
        person.income_annual = add_opt(twelve_months(total_income), person.year_end_extra_base);
        person.expenses_annual = twelve_months(expenses_monthly);
        person.taxes_annual = twelve_months(taxes_monthly);
        person.savings_annual = twelve_months(savings_monthly);
        person.income_after_tax_annual = match (person.income_annual, person.taxes_annual) {
            (Some(income), Some(tax)) => Some(income - tax),
            _ => None,
        };
        person.free_annual = match (
            person.income_annual,
            person.taxes_annual,
            person.expenses_annual,
            person.savings_annual,
        ) {
            (Some(income), Some(tax), Some(expense), Some(saving)) => {
                Some(income - tax - expense - saving)
            }
            _ => None,
        };
    }
}

fn fill_person_annual_shares(people: &mut [PersonCashflow], household_income: Option<Decimal>) {
    for person in people.iter_mut() {
        person.income_share_annual_pct = share_of(person.income_annual, household_income);
        person.taxes_rate_annual_pct = share_of(person.taxes_annual, person.income_annual);
        person.expense_rate_annual_pct = share_of(person.expenses_annual, person.income_annual);
        person.savings_rate_annual_pct = share_of(person.savings_annual, person.income_annual);
        person.free_rate_annual_pct = share_of(person.free_annual, person.income_annual);
        person.expense_after_tax_annual_pct =
            share_of_after_tax(person.expenses_annual, person.income_after_tax_annual);
        person.savings_after_tax_annual_pct =
            share_of_after_tax(person.savings_annual, person.income_after_tax_annual);
    }
}

fn person_savings_monthly(member_id: i64, savings: &[SavingCashflow]) -> Option<Decimal> {
    person_allocation_monthly(member_id, savings)
}

fn person_allocation_monthly(member_id: i64, rows: &[SavingCashflow]) -> Option<Decimal> {
    let mut amounts = Vec::new();
    for row in rows {
        if row.splits.is_empty() {
            if row.owner_id == member_id {
                amounts.push(row.monthly_base);
            }
        } else if let Some(split) = row.splits.iter().find(|split| split.member_id == member_id) {
            amounts.push(split.monthly_base);
        }
    }
    if amounts.is_empty() {
        Some(Decimal::ZERO)
    } else {
        sum_available(amounts)
    }
}

fn expense_metrics<F>(expense: &RecurringExpense, convert: &F) -> Result<ExpenseCashflow>
where
    F: Fn(Decimal, &str) -> Result<Option<Decimal>>,
{
    let monthly_native = monthly_equivalent(expense.amount, &expense.frequency)?;
    let annual_native = annual_equivalent(expense.amount, &expense.frequency)?;
    let amount_base = convert(expense.amount, &expense.currency)?;
    let monthly_base = convert(monthly_native, &expense.currency)?;
    let annual_base = convert(annual_native, &expense.currency)?;
    Ok(ExpenseCashflow {
        id: expense.id,
        name: expense.name.clone(),
        category: expense.category.clone(),
        amount: expense.amount,
        currency: expense.currency.clone(),
        frequency: expense.frequency.clone(),
        owner_id: expense.owner_id,
        notes: expense.notes.clone(),
        monthly_native,
        annual_native,
        amount_base,
        monthly_base,
        annual_base,
        missing_fx: amount_base.is_none() || monthly_base.is_none() || annual_base.is_none(),
    })
}

fn saving_metrics<F>(saving: &RecurringSaving, convert: &F) -> Result<SavingCashflow>
where
    F: Fn(Decimal, &str) -> Result<Option<Decimal>>,
{
    let monthly_native = monthly_equivalent(saving.amount, &saving.frequency)?;
    let annual_native = annual_equivalent(saving.amount, &saving.frequency)?;
    let amount_base = convert(saving.amount, &saving.currency)?;
    let monthly_base = convert(monthly_native, &saving.currency)?;
    let annual_base = convert(annual_native, &saving.currency)?;
    let mut splits = Vec::new();
    for split in &saving.splits {
        let split_monthly = monthly_equivalent(split.amount, &saving.frequency)?;
        splits.push(SavingSplitCashflow {
            member_id: split.member_id,
            amount: split.amount,
            monthly_native: split_monthly,
            amount_base: convert(split.amount, &saving.currency)?,
            monthly_base: convert(split_monthly, &saving.currency)?,
        });
    }
    Ok(SavingCashflow {
        id: saving.id,
        name: saving.name.clone(),
        category: saving.category.clone(),
        amount: saving.amount,
        currency: saving.currency.clone(),
        frequency: saving.frequency.clone(),
        owner_id: saving.owner_id,
        notes: saving.notes.clone(),
        monthly_native,
        annual_native,
        amount_base,
        monthly_base,
        annual_base,
        missing_fx: amount_base.is_none() || monthly_base.is_none() || annual_base.is_none(),
        splits,
    })
}

fn household_totals(
    people: &[PersonCashflow],
    monthly_expenses: Option<Decimal>,
    annual_expenses: Option<Decimal>,
    include_extra: bool,
) -> HouseholdTotals {
    // Regular monthly take-home never amortizes the 13th salary or the annual bonus.
    let monthly_salary = sum_available(people.iter().map(|person| person.monthly_net_base));
    let monthly_allowance =
        sum_available(people.iter().map(|person| person.monthly_allowance_base));
    let monthly_net_income = add_opt(monthly_salary, monthly_allowance);
    let annual_gross_income = if include_extra {
        sum_available(people.iter().map(|person| person.annual_gross_base))
    } else {
        add_opt(
            sum_available(
                people
                    .iter()
                    .map(|person| twelve_months(person.monthly_gross_base)),
            ),
            twelve_months(monthly_allowance),
        )
    };
    let annual_salary = if include_extra {
        sum_available(people.iter().map(|person| {
            mul_add(
                person.monthly_net_base,
                Decimal::from(person.salary_months),
                person.annual_bonus_net_base,
            )
        }))
    } else {
        sum_available(
            people
                .iter()
                .map(|person| twelve_months(person.monthly_net_base)),
        )
    };
    let annual_net_income = add_opt(annual_salary, twelve_months(monthly_allowance));
    let monthly_surplus = match (monthly_net_income, monthly_expenses) {
        (Some(income), Some(expenses)) => Some(income - expenses),
        _ => None,
    };
    let savings_rate_pct = share_of(monthly_surplus, monthly_net_income);
    let annual_savings = match (annual_net_income, annual_expenses) {
        (Some(income), Some(expenses)) => Some(income - expenses),
        _ => None,
    };
    HouseholdTotals {
        monthly_net_income,
        monthly_expenses,
        monthly_surplus,
        savings_rate_pct,
        annual_gross_income,
        annual_net_income,
        annual_expenses,
        annual_savings,
    }
}

fn category_breakdown<'a, I>(
    rows: I,
    monthly_total: Option<Decimal>,
    categories: &[CashflowCategory],
) -> Vec<CategoryBreakdown>
where
    I: IntoIterator<Item = (&'a str, Option<Decimal>)>,
{
    let mut totals: BTreeMap<String, Option<Decimal>> = BTreeMap::new();
    for (category, monthly_base) in rows {
        let entry = totals
            .entry(category.to_string())
            .or_insert(Some(Decimal::ZERO));
        *entry = match (*entry, monthly_base) {
            (Some(sum), Some(value)) => Some(sum + value),
            (Some(sum), None) => Some(sum),
            (None, Some(value)) => Some(value),
            (None, None) => None,
        };
    }
    let mut breakdown = Vec::new();
    for category in categories {
        let monthly_base = totals.get(&category.slug).copied().flatten();
        let has_amount = monthly_base.map(|value| !value.is_zero()).unwrap_or(false);
        if has_amount || !category.is_default {
            breakdown.push(CategoryBreakdown {
                category: category.slug.clone(),
                monthly_base: monthly_base.or(Some(Decimal::ZERO)),
                share_pct: share_of(monthly_base.or(Some(Decimal::ZERO)), monthly_total),
            });
        }
    }
    for (slug, monthly_base) in &totals {
        if categories.iter().any(|row| row.slug == *slug) {
            continue;
        }
        breakdown.push(CategoryBreakdown {
            category: slug.clone(),
            monthly_base: *monthly_base,
            share_pct: share_of(*monthly_base, monthly_total),
        });
    }
    breakdown.sort_by(|left, right| {
        right
            .monthly_base
            .unwrap_or(Decimal::ZERO)
            .cmp(&left.monthly_base.unwrap_or(Decimal::ZERO))
            .then_with(|| left.category.cmp(&right.category))
    });
    breakdown
}

fn joint_split(
    people: &[PersonCashflow],
    monthly_joint_expenses: Option<Decimal>,
    include_extra: bool,
) -> JointSplit {
    let count = Decimal::from(people.len() as u64);
    let equal_share = if people.is_empty() {
        None
    } else {
        monthly_joint_expenses.and_then(|total| total.checked_div(count))
    };
    let equal_pct = if people.is_empty() {
        None
    } else {
        Decimal::from(100).checked_div(count)
    };
    let equal = people
        .iter()
        .map(|person| SplitShare {
            member_id: person.member_id,
            name: person.name.clone(),
            amount: equal_share,
            share_pct: equal_pct,
        })
        .collect();

    let weights: Vec<Option<Decimal>> = people
        .iter()
        .map(|person| {
            if include_extra {
                person.income_annual.or(person.annual_net_base)
            } else {
                add_opt(person.monthly_net_base, person.monthly_allowance_base)
            }
        })
        .collect();
    let total_weight = sum_available(weights.iter().copied());
    let proportional = people
        .iter()
        .zip(weights.iter())
        .map(|(person, weight)| {
            let share_pct = match (*weight, total_weight) {
                (Some(weight), Some(total)) if !total.is_zero() => weight
                    .checked_div(total)
                    .map(|ratio| ratio * Decimal::from(100)),
                (Some(_), Some(total)) if total.is_zero() => equal_pct,
                _ => None,
            };
            let amount = match (monthly_joint_expenses, share_pct) {
                (Some(total), Some(pct)) => pct
                    .checked_div(Decimal::from(100))
                    .and_then(|ratio| total.checked_mul(ratio)),
                _ => None,
            };
            SplitShare {
                member_id: person.member_id,
                name: person.name.clone(),
                amount,
                share_pct,
            }
        })
        .collect();

    JointSplit {
        monthly_joint_expenses,
        equal,
        proportional,
    }
}

fn convert_to_base(
    conn: &Connection,
    amount: Decimal,
    currency: &str,
    base_currency: &str,
) -> Result<Option<Decimal>> {
    if amount.is_zero() {
        return Ok(Some(Decimal::ZERO));
    }
    let currency = normalize_currency(currency)?;
    let base_currency = normalize_currency(base_currency)?;
    if currency == base_currency {
        return Ok(Some(amount));
    }
    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    match engine.fx_rate(
        conn,
        &currency,
        &base_currency,
        None,
        &CachePolicy::default(),
    ) {
        Ok(rate) => Ok(amount.checked_mul(rate.rate)),
        Err(Error::MissingFx { .. }) => Ok(None),
        Err(err) => Err(err),
    }
}

fn mul_add(monthly: Option<Decimal>, months: Decimal, bonus: Option<Decimal>) -> Option<Decimal> {
    match (monthly, bonus) {
        (Some(monthly), Some(bonus)) => monthly.checked_mul(months).map(|value| value + bonus),
        _ => None,
    }
}

fn add_opt(left: Option<Decimal>, right: Option<Decimal>) -> Option<Decimal> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left + right),
        _ => None,
    }
}

fn twelve_months(monthly: Option<Decimal>) -> Option<Decimal> {
    monthly.and_then(|value| value.checked_mul(Decimal::from(12)))
}

fn thirteenth_salary(monthly: Option<Decimal>, salary_months: i64) -> Option<Decimal> {
    if salary_months == 13 {
        monthly
    } else {
        monthly.map(|_| Decimal::ZERO)
    }
}

fn period_totals(
    income: Option<Decimal>,
    taxes: Option<Decimal>,
    expenses: Option<Decimal>,
    savings: Option<Decimal>,
    thirteenth_salary_base: Option<Decimal>,
    annual_bonus_base: Option<Decimal>,
    year_end_extra_base: Option<Decimal>,
) -> PeriodTotals {
    let income_after_tax = match (income, taxes) {
        (Some(income), Some(taxes)) => Some(income - taxes),
        _ => None,
    };
    let free = match (income, taxes, expenses, savings) {
        (Some(income), Some(taxes), Some(expenses), Some(savings)) => {
            Some(income - taxes - expenses - savings)
        }
        _ => None,
    };
    PeriodTotals {
        income,
        taxes,
        expenses,
        savings,
        free,
        income_after_tax,
        taxes_share_pct: share_of(taxes, income),
        expense_share_pct: share_of(expenses, income),
        savings_share_pct: share_of(savings, income),
        free_share_pct: share_of(free, income),
        expense_after_tax_pct: share_of_after_tax(expenses, income_after_tax),
        savings_after_tax_pct: share_of_after_tax(savings, income_after_tax),
        thirteenth_salary_base,
        annual_bonus_base,
        year_end_extra_base,
    }
}

fn person_period_totals(people: &[PersonCashflow], annual: bool) -> Vec<PersonPeriodTotals> {
    people
        .iter()
        .map(|person| PersonPeriodTotals {
            member_id: person.member_id,
            name: person.name.clone(),
            income: if annual {
                person.income_annual
            } else {
                person.total_income_monthly
            },
            taxes: if annual {
                person.taxes_annual
            } else {
                person.taxes_monthly
            },
            expenses: if annual {
                person.expenses_annual
            } else {
                person.expenses_monthly
            },
            savings: if annual {
                person.savings_annual
            } else {
                person.savings_monthly
            },
            free: if annual {
                person.free_annual
            } else {
                person.free_monthly
            },
            income_after_tax: if annual {
                person.income_after_tax_annual
            } else {
                person.income_after_tax_monthly
            },
            income_share_pct: if annual {
                person.income_share_annual_pct
            } else {
                person.income_share_pct
            },
            taxes_rate_pct: if annual {
                person.taxes_rate_annual_pct
            } else {
                person.taxes_rate_pct
            },
            expense_rate_pct: if annual {
                person.expense_rate_annual_pct
            } else {
                person.expense_rate_pct
            },
            savings_rate_pct: if annual {
                person.savings_rate_annual_pct
            } else {
                person.savings_rate_pct
            },
            free_rate_pct: if annual {
                person.free_rate_annual_pct
            } else {
                person.free_rate_pct
            },
            expense_after_tax_pct: if annual {
                person.expense_after_tax_annual_pct
            } else {
                person.expense_after_tax_pct
            },
            savings_after_tax_pct: if annual {
                person.savings_after_tax_annual_pct
            } else {
                person.savings_after_tax_pct
            },
            thirteenth_salary_base: person.thirteenth_salary_base,
            annual_bonus_base: person.annual_bonus_net_base,
            year_end_extra_base: person.year_end_extra_base,
        })
        .collect()
}

fn share_of(part: Option<Decimal>, whole: Option<Decimal>) -> Option<Decimal> {
    match (part, whole) {
        (Some(part), Some(whole)) if !whole.is_zero() => part
            .checked_div(whole)
            .map(|ratio| ratio * Decimal::from(100)),
        _ => None,
    }
}

fn share_of_after_tax(part: Option<Decimal>, income_after_tax: Option<Decimal>) -> Option<Decimal> {
    match (part, income_after_tax) {
        (Some(part), Some(after_tax)) if after_tax > Decimal::ZERO => part
            .checked_div(after_tax)
            .map(|ratio| ratio * Decimal::from(100)),
        (Some(_), Some(_)) => None,
        _ => None,
    }
}

/// Sum priced amounts and skip missing FX so one gap does not blank the total.
///
/// Returns `None` only when every contributing amount is missing. An empty
/// iterator still sums to zero.
fn sum_available<I>(values: I) -> Option<Decimal>
where
    I: IntoIterator<Item = Option<Decimal>>,
{
    let mut total = Decimal::ZERO;
    let mut valued = 0u64;
    let mut missing = 0u64;
    for value in values {
        match value {
            Some(amount) => {
                total += amount;
                valued += 1;
            }
            None => missing += 1,
        }
    }
    if valued == 0 && missing > 0 {
        None
    } else {
        Some(total)
    }
}

struct PreparedIncome {
    monthly_gross: Decimal,
    monthly_net: Decimal,
    monthly_allowance: Decimal,
    salary_months: i64,
    annual_bonus_gross: Decimal,
    annual_bonus_net: Decimal,
    currency: String,
}

fn prepare_income(input: MemberIncomeInput) -> Result<PreparedIncome> {
    if input.salary_months != 12 && input.salary_months != 13 {
        return Err(Error::InvalidSalaryMonths(input.salary_months));
    }
    for amount in [
        input.monthly_gross,
        input.monthly_net,
        input.monthly_allowance,
        input.annual_bonus_gross,
        input.annual_bonus_net,
    ] {
        if amount.is_sign_negative() {
            return Err(Error::InvalidQuantity);
        }
    }
    Ok(PreparedIncome {
        monthly_gross: input.monthly_gross,
        monthly_net: input.monthly_net,
        monthly_allowance: input.monthly_allowance,
        salary_months: input.salary_months,
        annual_bonus_gross: input.annual_bonus_gross,
        annual_bonus_net: input.annual_bonus_net,
        currency: normalize_currency(&input.currency)?,
    })
}

struct PreparedExpense {
    name: String,
    category: String,
    amount: Decimal,
    currency: String,
    frequency: String,
    owner_id: i64,
    notes: Option<String>,
}

fn prepare_expense(conn: &Connection, input: RecurringExpenseInput) -> Result<PreparedExpense> {
    let name = normalize_entry_name(&input.name)?;
    if input.amount <= Decimal::ZERO {
        return Err(Error::InvalidQuantity);
    }
    Ok(PreparedExpense {
        name,
        category: require_category(conn, &input.category, KIND_EXPENSE)?,
        amount: input.amount,
        currency: normalize_currency(&input.currency)?,
        frequency: normalize_frequency(&input.frequency)?,
        owner_id: resolve_owner_id(conn, input.owner_id)?,
        notes: normalize_notes(input.notes)?,
    })
}

struct PreparedSaving {
    name: String,
    category: String,
    amount: Decimal,
    currency: String,
    frequency: String,
    owner_id: i64,
    notes: Option<String>,
    splits: Vec<SavingSplit>,
}

fn prepare_saving(conn: &Connection, input: RecurringSavingInput) -> Result<PreparedSaving> {
    let name = normalize_entry_name(&input.name)?;
    if input.amount <= Decimal::ZERO {
        return Err(Error::InvalidQuantity);
    }
    let splits = prepare_splits(conn, input.amount, &input.splits)?;
    let owner_id = if splits.is_empty() {
        resolve_person_owner(conn, input.owner_id)?
    } else {
        splits[0].member_id
    };
    Ok(PreparedSaving {
        name,
        category: require_category(conn, &input.category, KIND_SAVING)?,
        amount: input.amount,
        currency: normalize_currency(&input.currency)?,
        frequency: normalize_frequency(&input.frequency)?,
        owner_id,
        notes: normalize_notes(input.notes)?,
        splits,
    })
}

fn prepare_tax(conn: &Connection, input: RecurringTaxInput) -> Result<PreparedSaving> {
    let name = normalize_entry_name(&input.name)?;
    if input.amount <= Decimal::ZERO {
        return Err(Error::InvalidQuantity);
    }
    let splits = prepare_tax_splits(conn, input.amount, &input.splits)?;
    let owner_id = if splits.is_empty() {
        resolve_tax_owner(conn, input.owner_id)?
    } else {
        splits[0].member_id
    };
    Ok(PreparedSaving {
        name,
        category: require_category(conn, &input.category, KIND_TAX)?,
        amount: input.amount,
        currency: normalize_currency(&input.currency)?,
        frequency: normalize_frequency(&input.frequency)?,
        owner_id,
        notes: normalize_notes(input.notes)?,
        splits,
    })
}

fn prepare_tax_splits(
    conn: &Connection,
    amount: Decimal,
    splits: &[SavingSplitInput],
) -> Result<Vec<SavingSplit>> {
    match prepare_splits(conn, amount, splits) {
        Ok(prepared) => Ok(prepared),
        Err(Error::InvalidSavingSplit) => Err(Error::InvalidTaxSplit),
        Err(err) => Err(err),
    }
}

fn resolve_tax_owner(conn: &Connection, owner_id: Option<i64>) -> Result<i64> {
    resolve_owner_id(conn, owner_id).map_err(|_| Error::InvalidTaxOwner)
}

fn prepare_splits(
    conn: &Connection,
    amount: Decimal,
    splits: &[SavingSplitInput],
) -> Result<Vec<SavingSplit>> {
    if splits.is_empty() {
        return Ok(Vec::new());
    }
    let mut prepared = Vec::new();
    let mut seen = BTreeSet::new();
    let mut total = Decimal::ZERO;
    for split in splits {
        if split.amount <= Decimal::ZERO {
            return Err(Error::InvalidSavingSplit);
        }
        let member = get_family_member(conn, split.member_id)?;
        if member.kind != MEMBER_KIND_PERSON {
            return Err(Error::InvalidSavingSplit);
        }
        if !seen.insert(split.member_id) {
            return Err(Error::InvalidSavingSplit);
        }
        total += split.amount;
        prepared.push(SavingSplit {
            member_id: split.member_id,
            amount: split.amount,
        });
    }
    if total != amount {
        return Err(Error::InvalidSavingSplit);
    }
    Ok(prepared)
}

fn resolve_person_owner(conn: &Connection, owner_id: Option<i64>) -> Result<i64> {
    let owner_id = resolve_owner_id(conn, owner_id)?;
    let member = get_family_member(conn, owner_id)?;
    if member.kind != MEMBER_KIND_PERSON {
        return Err(Error::InvalidSavingOwner);
    }
    Ok(owner_id)
}

fn require_category(conn: &Connection, raw: &str, kind: &str) -> Result<String> {
    let slug = raw.trim().to_ascii_lowercase();
    if slug.is_empty() {
        return Err(Error::InvalidExpenseCategory(raw.trim().to_string()));
    }
    if !table_exists(conn, "cashflow_categories")? {
        return Ok(slug);
    }
    let found: Option<String> = conn
        .query_row(
            "SELECT slug FROM cashflow_categories WHERE slug = ?1 AND kind = ?2",
            params![slug, kind],
            |row| row.get(0),
        )
        .optional()?;
    found.ok_or_else(|| {
        if kind == KIND_SAVING {
            Error::InvalidSavingCategory(raw.trim().to_string())
        } else if kind == KIND_TAX {
            Error::InvalidTaxCategory(raw.trim().to_string())
        } else {
            Error::InvalidExpenseCategory(raw.trim().to_string())
        }
    })
}

fn normalize_frequency(raw: &str) -> Result<String> {
    let frequency = raw.trim().to_ascii_lowercase();
    match frequency.as_str() {
        FREQUENCY_MONTHLY | FREQUENCY_QUARTERLY | FREQUENCY_YEARLY => Ok(frequency),
        _ => Err(Error::InvalidExpenseFrequency(raw.trim().to_string())),
    }
}

fn normalize_kind(raw: &str) -> Result<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        KIND_EXPENSE => Ok(KIND_EXPENSE.to_string()),
        KIND_SAVING => Ok(KIND_SAVING.to_string()),
        KIND_TAX => Ok(KIND_TAX.to_string()),
        other => Err(Error::InvalidCashflowCategory(other.to_string())),
    }
}

fn normalize_entry_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(|ch| ch.is_control())
    {
        return Err(Error::InvalidExpenseName);
    }
    Ok(name.to_string())
}

fn normalize_category_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(|ch| ch.is_control())
    {
        return Err(Error::InvalidCashflowCategory(raw.trim().to_string()));
    }
    Ok(name.to_string())
}

fn normalize_notes(notes: Option<String>) -> Result<Option<String>> {
    let notes = notes
        .as_deref()
        .map(str::trim)
        .filter(|notes| !notes.is_empty())
        .map(str::to_string);
    if let Some(notes) = &notes {
        if notes.chars().count() > MAX_NOTES_CHARS || notes.chars().any(|ch| ch.is_control()) {
            return Err(Error::InvalidExpenseName);
        }
    }
    Ok(notes)
}

fn normalize_color(raw: &str) -> Result<String> {
    let color = raw.trim();
    let hex = color.strip_prefix('#').unwrap_or(color);
    if hex.len() == 6 && hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Ok(format!("#{}", hex.to_ascii_lowercase()))
    } else {
        Err(Error::InvalidCashflowColor(raw.trim().to_string()))
    }
}

fn unique_slug(conn: &Connection, name: &str) -> Result<String> {
    let base = slugify(name);
    let mut candidate = base.clone();
    let mut suffix = 2;
    while slug_taken(conn, &candidate)? {
        candidate = format!("{base}_{suffix}");
        suffix += 1;
        if candidate.len() > MAX_SLUG_CHARS + 8 {
            return Err(Error::InvalidCashflowCategory(name.to_string()));
        }
    }
    Ok(candidate)
}

fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let slug = slug.trim_matches('_').to_string();
    if slug.is_empty() {
        "category".to_string()
    } else {
        slug.chars().take(MAX_SLUG_CHARS).collect()
    }
}

fn slug_taken(conn: &Connection, slug: &str) -> Result<bool> {
    let found: Option<String> = conn
        .query_row(
            "SELECT slug FROM cashflow_categories WHERE slug = ?1",
            params![slug],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn next_sort_order(conn: &Connection, kind: &str) -> Result<i64> {
    let current: i64 = conn.query_row(
        "SELECT COALESCE(MAX(sort_order), 0) FROM cashflow_categories WHERE kind = ?1",
        params![kind],
        |row| row.get(0),
    )?;
    Ok(current + 10)
}

fn ensure_monthly_allowance_column(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "member_incomes")? {
        return Ok(());
    }
    if !column_exists(conn, "member_incomes", "monthly_allowance")? {
        conn.execute_batch(
            "ALTER TABLE member_incomes ADD COLUMN monthly_allowance TEXT NOT NULL DEFAULT '0';",
        )?;
    }
    Ok(())
}

fn rebuild_category_kind_check(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "cashflow_categories")? {
        return Ok(());
    }
    if category_kind_check_allows_tax(conn)? {
        return Ok(());
    }
    atomically(conn, |tx| {
        tx.execute_batch(CATEGORIES_TAX_SCHEMA)?;
        tx.execute_batch(
            "INSERT INTO cashflow_categories_tax (
            slug, kind, name, color, is_default, sort_order, created_at
         )
         SELECT slug, kind, name, color, is_default, sort_order, created_at
         FROM cashflow_categories;
         DROP TABLE cashflow_categories;
         ALTER TABLE cashflow_categories_tax RENAME TO cashflow_categories;",
        )?;
        Ok(())
    })
}

fn category_kind_check_allows_tax(conn: &Connection) -> Result<bool> {
    let sql: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'cashflow_categories'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(sql
        .map(|sql| sql.to_ascii_lowercase().contains("'tax'"))
        .unwrap_or(false))
}

fn migrate_tax_categories_and_entries(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "cashflow_categories")? || !table_exists(conn, "recurring_taxes")? {
        return Ok(());
    }
    let mut stmt = conn.prepare(
        "SELECT slug, kind FROM cashflow_categories
         WHERE lower(trim(name)) = 'steuern' OR slug = ?1",
    )?;
    let rows = stmt.query_map(params![CATEGORY_TAXES], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut categories = Vec::new();
    for row in rows {
        categories.push(row?);
    }
    drop(stmt);

    atomically(conn, |tx| {
        for (slug, kind) in categories {
            if kind == KIND_SAVING {
                move_savings_to_taxes(tx, &slug)?;
            } else if kind == KIND_EXPENSE {
                move_expenses_to_taxes(tx, &slug)?;
            }
            tx.execute(
                "UPDATE cashflow_categories SET kind = ?1, color = CASE
                WHEN is_default = 1 AND slug = ?2 THEN '#6366f1'
                ELSE color
             END
             WHERE slug = ?3",
                params![KIND_TAX, CATEGORY_TAXES, slug],
            )?;
        }
        move_remaining_tax_category_entries(tx)?;
        Ok(())
    })
}

fn move_savings_to_taxes(conn: &Connection, slug: &str) -> Result<()> {
    if !table_exists(conn, "recurring_savings")? {
        return Ok(());
    }
    let mut stmt = conn.prepare(
        "SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
         FROM recurring_savings WHERE category = ?1",
    )?;
    let rows = stmt.query_map(params![slug], map_saving)?;
    let mut savings = Vec::new();
    for row in rows {
        savings.push(saving_from_row(row?)?);
    }
    drop(stmt);
    for saving in savings {
        let splits = list_saving_splits(conn, saving.id)?;
        insert_migrated_tax(conn, &saving, &splits)?;
        conn.execute(
            "DELETE FROM recurring_saving_splits WHERE saving_id = ?1",
            params![saving.id],
        )?;
        conn.execute(
            "DELETE FROM recurring_savings WHERE id = ?1",
            params![saving.id],
        )?;
    }
    Ok(())
}

fn move_expenses_to_taxes(conn: &Connection, slug: &str) -> Result<()> {
    if !table_exists(conn, "recurring_expenses")? {
        return Ok(());
    }
    let mut stmt = conn.prepare(
        "SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
         FROM recurring_expenses WHERE category = ?1",
    )?;
    let rows = stmt.query_map(params![slug], map_expense)?;
    let mut expenses = Vec::new();
    for row in rows {
        expenses.push(expense_from_row(row?)?);
    }
    drop(stmt);
    for expense in expenses {
        let tax = RecurringSaving {
            id: expense.id,
            name: expense.name,
            category: expense.category,
            amount: expense.amount,
            currency: expense.currency,
            frequency: expense.frequency,
            owner_id: expense.owner_id,
            notes: expense.notes,
            updated_at: expense.updated_at,
            splits: Vec::new(),
        };
        insert_migrated_tax(conn, &tax, &[])?;
        conn.execute(
            "DELETE FROM recurring_expenses WHERE id = ?1",
            params![expense.id],
        )?;
    }
    Ok(())
}

fn move_remaining_tax_category_entries(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("SELECT slug FROM cashflow_categories WHERE kind = ?1")?;
    let rows = stmt.query_map(params![KIND_TAX], |row| row.get::<_, String>(0))?;
    let mut slugs = Vec::new();
    for row in rows {
        slugs.push(row?);
    }
    drop(stmt);
    for slug in slugs {
        move_savings_to_taxes(conn, &slug)?;
        move_expenses_to_taxes(conn, &slug)?;
    }
    Ok(())
}

fn insert_migrated_tax(
    conn: &Connection,
    row: &RecurringSaving,
    splits: &[SavingSplit],
) -> Result<()> {
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM recurring_taxes WHERE id = ?1",
            params![row.id],
            |found| found.get(0),
        )
        .optional()?;
    let tax_id = if existing.is_some() {
        conn.execute(
            "INSERT INTO recurring_taxes (
                name, category, amount, currency, frequency, owner_id, notes, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                row.name,
                row.category,
                canonical_decimal(row.amount),
                row.currency,
                row.frequency,
                row.owner_id,
                row.notes,
                row.updated_at,
            ],
        )?;
        conn.last_insert_rowid()
    } else {
        conn.execute(
            "INSERT INTO recurring_taxes (
                id, name, category, amount, currency, frequency, owner_id, notes, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                row.id,
                row.name,
                row.category,
                canonical_decimal(row.amount),
                row.currency,
                row.frequency,
                row.owner_id,
                row.notes,
                row.updated_at,
            ],
        )?;
        row.id
    };
    replace_tax_splits(conn, tax_id, splits)?;
    Ok(())
}

fn seed_default_tax_category(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "cashflow_categories")? {
        return Ok(());
    }
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM cashflow_categories WHERE kind = ?1",
        params![KIND_TAX],
        |row| row.get(0),
    )?;
    if count > 0 {
        return Ok(());
    }
    conn.execute(
        "INSERT OR IGNORE INTO cashflow_categories
            (slug, kind, name, color, is_default, sort_order, created_at)
         VALUES (?1, ?2, 'Steuern', '#6366f1', 1, 10, ?3)",
        params![CATEGORY_TAXES, KIND_TAX, timestamp()],
    )?;
    Ok(())
}

fn seed_default_categories(conn: &Connection) -> Result<()> {
    let created_at = timestamp();
    for (slug, kind, name, color, sort_order) in DEFAULT_CATEGORIES {
        conn.execute(
            "INSERT OR IGNORE INTO cashflow_categories
                (slug, kind, name, color, is_default, sort_order, created_at)
             VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)",
            params![slug, kind, name, color, sort_order, created_at],
        )?;
    }
    for (slug, legacy_color) in LEGACY_DEFAULT_CATEGORY_COLORS {
        let Some((_, _, _, color, _)) = DEFAULT_CATEGORIES
            .iter()
            .find(|(default_slug, _, _, _, _)| default_slug == slug)
        else {
            continue;
        };
        conn.execute(
            "UPDATE cashflow_categories
             SET color = ?1
             WHERE slug = ?2 AND is_default = 1 AND lower(color) = ?3",
            params![color, slug, legacy_color],
        )?;
    }
    Ok(())
}

fn rebuild_recurring_expenses_if_constrained(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "recurring_expenses")? {
        return Ok(());
    }
    if !expense_category_check_present(conn)? {
        return Ok(());
    }
    atomically(conn, |tx| {
        tx.execute_batch(EXPENSES_UNCONSTRAINED_SCHEMA)?;
        tx.execute_batch(
            "INSERT INTO recurring_expenses_unconstrained (
            id, name, category, amount, currency, frequency, owner_id, notes, updated_at
         )
         SELECT id, name, category, amount, currency, frequency, owner_id, notes, updated_at
         FROM recurring_expenses;
         DROP TABLE recurring_expenses;
         ALTER TABLE recurring_expenses_unconstrained RENAME TO recurring_expenses;",
        )?;
        Ok(())
    })
}

fn expense_category_check_present(conn: &Connection) -> Result<bool> {
    let sql: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'recurring_expenses'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(sql
        .map(|sql| sql.to_ascii_lowercase().contains("check (category in"))
        .unwrap_or(false))
}

fn income_allowance_select(conn: &Connection) -> Result<&'static str> {
    if column_exists(conn, "member_incomes", "monthly_allowance")? {
        Ok("monthly_allowance")
    } else {
        Ok("'0'")
    }
}

fn list_saving_splits(conn: &Connection, saving_id: i64) -> Result<Vec<SavingSplit>> {
    if !table_exists(conn, "recurring_saving_splits")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT member_id, amount FROM recurring_saving_splits
         WHERE saving_id = ?1
         ORDER BY member_id",
    )?;
    let rows = stmt.query_map(params![saving_id], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut splits = Vec::new();
    for row in rows {
        let (member_id, amount) = row?;
        splits.push(SavingSplit {
            member_id,
            amount: parse_decimal(&amount)?,
        });
    }
    Ok(splits)
}

fn list_tax_splits(conn: &Connection, tax_id: i64) -> Result<Vec<SavingSplit>> {
    if !table_exists(conn, "recurring_tax_splits")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT member_id, amount FROM recurring_tax_splits
         WHERE tax_id = ?1
         ORDER BY member_id",
    )?;
    let rows = stmt.query_map(params![tax_id], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut splits = Vec::new();
    for row in rows {
        let (member_id, amount) = row?;
        splits.push(SavingSplit {
            member_id,
            amount: parse_decimal(&amount)?,
        });
    }
    Ok(splits)
}

fn replace_tax_splits(conn: &Connection, tax_id: i64, splits: &[SavingSplit]) -> Result<()> {
    conn.execute(
        "DELETE FROM recurring_tax_splits WHERE tax_id = ?1",
        params![tax_id],
    )?;
    for split in splits {
        conn.execute(
            "INSERT INTO recurring_tax_splits (tax_id, member_id, amount)
             VALUES (?1, ?2, ?3)",
            params![tax_id, split.member_id, canonical_decimal(split.amount)],
        )?;
    }
    Ok(())
}

fn replace_saving_splits(conn: &Connection, saving_id: i64, splits: &[SavingSplit]) -> Result<()> {
    conn.execute(
        "DELETE FROM recurring_saving_splits WHERE saving_id = ?1",
        params![saving_id],
    )?;
    for split in splits {
        conn.execute(
            "INSERT INTO recurring_saving_splits (saving_id, member_id, amount)
             VALUES (?1, ?2, ?3)",
            params![saving_id, split.member_id, canonical_decimal(split.amount)],
        )?;
    }
    Ok(())
}

struct IncomeRow {
    member_id: i64,
    monthly_gross: String,
    monthly_net: String,
    monthly_allowance: String,
    salary_months: i64,
    annual_bonus_gross: String,
    annual_bonus_net: String,
    currency: String,
    updated_at: String,
}

fn map_income(row: &rusqlite::Row<'_>) -> rusqlite::Result<IncomeRow> {
    Ok(IncomeRow {
        member_id: row.get(0)?,
        monthly_gross: row.get(1)?,
        monthly_net: row.get(2)?,
        monthly_allowance: row.get(3)?,
        salary_months: row.get(4)?,
        annual_bonus_gross: row.get(5)?,
        annual_bonus_net: row.get(6)?,
        currency: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn income_from_row(row: IncomeRow) -> Result<MemberIncome> {
    Ok(MemberIncome {
        member_id: row.member_id,
        monthly_gross: parse_decimal(&row.monthly_gross)?,
        monthly_net: parse_decimal(&row.monthly_net)?,
        monthly_allowance: parse_decimal(&row.monthly_allowance)?,
        salary_months: row.salary_months,
        annual_bonus_gross: parse_decimal(&row.annual_bonus_gross)?,
        annual_bonus_net: parse_decimal(&row.annual_bonus_net)?,
        currency: row.currency,
        updated_at: row.updated_at,
    })
}

struct ExpenseRow {
    id: i64,
    name: String,
    category: String,
    amount: String,
    currency: String,
    frequency: String,
    owner_id: i64,
    notes: Option<String>,
    updated_at: String,
}

fn map_expense(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExpenseRow> {
    Ok(ExpenseRow {
        id: row.get(0)?,
        name: row.get(1)?,
        category: row.get(2)?,
        amount: row.get(3)?,
        currency: row.get(4)?,
        frequency: row.get(5)?,
        owner_id: row.get(6)?,
        notes: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn expense_from_row(row: ExpenseRow) -> Result<RecurringExpense> {
    Ok(RecurringExpense {
        id: row.id,
        name: row.name,
        category: row.category,
        amount: parse_decimal(&row.amount)?,
        currency: row.currency,
        frequency: row.frequency,
        owner_id: row.owner_id,
        notes: row.notes.filter(|notes| !notes.is_empty()),
        updated_at: row.updated_at,
    })
}

fn map_saving(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExpenseRow> {
    map_expense(row)
}

fn saving_from_row(row: ExpenseRow) -> Result<RecurringSaving> {
    Ok(RecurringSaving {
        id: row.id,
        name: row.name,
        category: row.category,
        amount: parse_decimal(&row.amount)?,
        currency: row.currency,
        frequency: row.frequency,
        owner_id: row.owner_id,
        notes: row.notes.filter(|notes| !notes.is_empty()),
        updated_at: row.updated_at,
        splits: Vec::new(),
    })
}

fn map_category(row: &rusqlite::Row<'_>) -> rusqlite::Result<CashflowCategory> {
    Ok(CashflowCategory {
        slug: row.get(0)?,
        kind: row.get(1)?,
        name: row.get(2)?,
        color: row.get(3)?,
        is_default: row.get::<_, i64>(4)? != 0,
        sort_order: row.get(5)?,
        created_at: row.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::{joint_member_id, list_family_members};
    use crate::pricing::set_manual_fx_rate;
    use crate::storage::open_in_memory;
    use std::str::FromStr;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    fn sample_income(conn: &Connection) -> (i64, i64) {
        let members = list_family_members(conn).unwrap();
        (members[0].id, members[1].id)
    }

    fn income_input(net: &str, months: i64, bonus: &str) -> MemberIncomeInput {
        MemberIncomeInput {
            monthly_gross: dec(net),
            monthly_net: dec(net),
            monthly_allowance: Decimal::ZERO,
            salary_months: months,
            annual_bonus_gross: dec(bonus),
            annual_bonus_net: dec(bonus),
            currency: "CHF".to_string(),
        }
    }

    #[test]
    fn stores_income_and_normalizes_thirteenth_salary() {
        let conn = open_in_memory().unwrap();
        let (person_a, _) = sample_income(&conn);
        let saved = upsert_member_income(
            &conn,
            person_a,
            MemberIncomeInput {
                monthly_gross: dec("8500.00"),
                monthly_net: dec("6800"),
                monthly_allowance: dec("150"),
                salary_months: 13,
                annual_bonus_gross: dec("4000"),
                annual_bonus_net: dec("3200"),
                currency: "chf".to_string(),
            },
        )
        .unwrap();
        assert_eq!(saved.currency, "CHF");
        assert_eq!(saved.salary_months, 13);
        assert_eq!(saved.monthly_allowance, dec("150"));
        let raw: String = conn
            .query_row(
                "SELECT monthly_gross FROM member_incomes WHERE member_id = ?1",
                params![person_a],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, "8500");
        let joint = joint_member_id(&conn).unwrap();
        assert!(matches!(
            upsert_member_income(&conn, joint, income_input("1", 12, "0")),
            Err(Error::JointIncome)
        ));
    }

    #[test]
    fn computes_household_totals_split_and_fx() {
        let conn = open_in_memory().unwrap();
        let (person_a, person_b) = sample_income(&conn);
        let joint = joint_member_id(&conn).unwrap();
        upsert_member_income(
            &conn,
            person_a,
            MemberIncomeInput {
                monthly_gross: dec("8000"),
                monthly_net: dec("6000"),
                monthly_allowance: Decimal::ZERO,
                salary_months: 13,
                annual_bonus_gross: dec("2000"),
                annual_bonus_net: dec("1500"),
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        upsert_member_income(
            &conn,
            person_b,
            MemberIncomeInput {
                monthly_gross: dec("5000"),
                monthly_net: dec("4000"),
                monthly_allowance: Decimal::ZERO,
                salary_months: 12,
                annual_bonus_gross: Decimal::ZERO,
                annual_bonus_net: Decimal::ZERO,
                currency: "EUR".to_string(),
            },
        )
        .unwrap();
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Rent".to_string(),
                category: CATEGORY_HOUSING.to_string(),
                amount: dec("2400"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(joint),
                notes: None,
            },
        )
        .unwrap();
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Transit Pass".to_string(),
                category: CATEGORY_MOBILITY.to_string(),
                amount: dec("1200"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_YEARLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
            },
        )
        .unwrap();
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Health Insurance".to_string(),
                category: CATEGORY_HEALTH.to_string(),
                amount: dec("900"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_QUARTERLY.to_string(),
                owner_id: Some(person_b),
                notes: None,
            },
        )
        .unwrap();

        let missing = compute_cashflow_summary(&conn).unwrap();
        assert!(missing.missing_fx);
        assert!(missing.people[1].monthly_net_base.is_none());

        set_manual_fx_rate(&conn, "EUR", "CHF", "2024-06-01", dec("0.95"), None).unwrap();
        let summary = compute_cashflow_summary(&conn).unwrap();
        assert!(!summary.missing_fx);
        let person_a_row = &summary.people[0];
        assert_eq!(person_a_row.annual_gross_base, Some(dec("106000")));
        assert_eq!(person_a_row.annual_net_base, Some(dec("79500")));
        assert_eq!(person_a_row.avg_monthly_net_base, Some(dec("6625")));
        assert_eq!(
            person_a_row.deduction_rate_pct.unwrap().round_dp(4),
            dec("25")
        );
        assert_eq!(summary.people[1].monthly_net_base, Some(dec("3800")));
        let health = summary
            .expenses
            .iter()
            .find(|row| row.name == "Health Insurance")
            .unwrap();
        assert_eq!(health.monthly_native, dec("300"));
        let transit = summary
            .expenses
            .iter()
            .find(|row| row.name == "Transit Pass")
            .unwrap();
        assert_eq!(transit.monthly_native, dec("100"));
        assert_eq!(summary.household_base.monthly_net_income, Some(dec("9800")));
        assert_eq!(summary.household_base.monthly_expenses, Some(dec("2800")));
        assert_eq!(summary.household_base.monthly_surplus, Some(dec("7000")));
        assert_eq!(
            summary.household_base.annual_gross_income,
            Some(dec("153000"))
        );
        assert_eq!(
            summary.household_base.annual_net_income,
            Some(dec("117600"))
        );
        assert_eq!(
            summary.household_incl.annual_gross_income,
            Some(dec("163000"))
        );
        assert_eq!(
            summary.household_incl.annual_net_income,
            Some(dec("125100"))
        );
        assert_eq!(summary.household_incl.monthly_net_income, Some(dec("9800")));
        assert_eq!(
            summary.joint_split_base.monthly_joint_expenses,
            Some(dec("2400"))
        );
        assert_eq!(summary.joint_split_base.equal[0].amount, Some(dec("1200")));
        let proportional_a = summary.joint_split_base.proportional[0].amount.unwrap();
        assert_eq!(
            proportional_a.round_dp(4),
            (dec("2400") * dec("6000") / dec("9800")).round_dp(4)
        );
        assert_eq!(summary.base_currency, "CHF");
        assert_eq!(summary.people[1].monthly_net_base, Some(dec("3800")));
        assert_eq!(summary.people[0].expenses_monthly, Some(dec("100")));
        assert_eq!(summary.income_monthly, Some(dec("9800")));
        assert_eq!(summary.free_monthly, Some(dec("7000")));
        assert_eq!(summary.people[0].salary_net_monthly, Some(dec("6000")));
        assert_eq!(summary.people[0].total_income_monthly, Some(dec("6000")));
        assert_eq!(summary.year_end_extra_base, Some(dec("7500")));
        assert_eq!(summary.income_annual, Some(dec("125100")));
    }

    #[test]
    fn omits_deduction_rate_when_gross_is_zero() {
        let members = vec![FamilyMember {
            id: 1,
            name: "Person A".to_string(),
            kind: MEMBER_KIND_PERSON.to_string(),
            sort_order: 1,
            created_at: "2024-01-01T00:00:00Z".to_string(),
        }];
        let summary = summarize_cashflow(
            &members,
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            "CHF",
            |amount, _| Ok(Some(amount)),
        )
        .unwrap();
        assert_eq!(summary.people[0].deduction_rate_pct, None);
        assert_eq!(summary.household_base.savings_rate_pct, None);
    }

    #[test]
    fn basis_mode_uses_twelve_monthly_salaries_without_bonus_or_thirteenth() {
        let conn = open_in_memory().unwrap();
        let (person_a, _) = sample_income(&conn);
        upsert_member_income(
            &conn,
            person_a,
            MemberIncomeInput {
                monthly_gross: dec("8000"),
                monthly_net: dec("6000"),
                monthly_allowance: Decimal::ZERO,
                salary_months: 13,
                annual_bonus_gross: dec("2000"),
                annual_bonus_net: dec("1500"),
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        let summary = compute_cashflow_summary(&conn).unwrap();
        assert_eq!(
            summary.household_base.annual_gross_income,
            Some(dec("96000"))
        );
        assert_eq!(summary.household_base.annual_net_income, Some(dec("72000")));
        assert_eq!(
            summary.household_incl.annual_gross_income,
            Some(dec("106000"))
        );
        assert_eq!(summary.household_incl.annual_net_income, Some(dec("79500")));
    }

    #[test]
    fn annual_native_follows_the_billing_frequency() {
        assert_eq!(
            annual_equivalent(dec("100"), FREQUENCY_QUARTERLY).unwrap(),
            dec("400")
        );
        assert_eq!(
            annual_equivalent(dec("100"), FREQUENCY_YEARLY).unwrap(),
            dec("100")
        );
        assert_eq!(
            annual_equivalent(dec("100"), FREQUENCY_MONTHLY).unwrap(),
            dec("1200")
        );
        assert_eq!(
            annual_equivalent(dec("0.01"), FREQUENCY_QUARTERLY).unwrap(),
            dec("0.04")
        );
        let monthly = monthly_equivalent(dec("0.01"), FREQUENCY_QUARTERLY).unwrap();
        assert_ne!(monthly * Decimal::from(12), dec("0.04"));
    }

    #[test]
    fn missing_fx_keeps_partial_household_totals() {
        let conn = open_in_memory().unwrap();
        let (person_a, person_b) = sample_income(&conn);
        upsert_member_income(
            &conn,
            person_a,
            MemberIncomeInput {
                monthly_gross: dec("8000"),
                monthly_net: dec("6000"),
                monthly_allowance: Decimal::ZERO,
                salary_months: 12,
                annual_bonus_gross: Decimal::ZERO,
                annual_bonus_net: Decimal::ZERO,
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        upsert_member_income(
            &conn,
            person_b,
            MemberIncomeInput {
                monthly_gross: dec("5000"),
                monthly_net: dec("4000"),
                monthly_allowance: Decimal::ZERO,
                salary_months: 12,
                annual_bonus_gross: Decimal::ZERO,
                annual_bonus_net: Decimal::ZERO,
                currency: "EUR".to_string(),
            },
        )
        .unwrap();
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Rent".to_string(),
                category: CATEGORY_HOUSING.to_string(),
                amount: dec("2000"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
            },
        )
        .unwrap();
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Foreign levy".to_string(),
                category: CATEGORY_OTHER.to_string(),
                amount: dec("100"),
                currency: "EUR".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_b),
                notes: None,
            },
        )
        .unwrap();
        let summary = compute_cashflow_summary(&conn).unwrap();
        assert!(summary.missing_fx);
        assert_eq!(summary.household_base.monthly_net_income, Some(dec("6000")));
        assert_eq!(summary.household_base.monthly_expenses, Some(dec("2000")));
        assert_eq!(summary.household_base.monthly_surplus, Some(dec("4000")));
        assert_eq!(
            summary.household_base.annual_gross_income,
            Some(dec("96000"))
        );
        let housing = summary
            .categories
            .iter()
            .find(|row| row.category == CATEGORY_HOUSING)
            .unwrap();
        assert_eq!(housing.monthly_base, Some(dec("2000")));
    }

    #[test]
    fn monthly_allowance_counts_twelve_times_a_year() {
        let conn = open_in_memory().unwrap();
        let (person_a, person_b) = sample_income(&conn);
        upsert_member_income(
            &conn,
            person_a,
            MemberIncomeInput {
                monthly_gross: dec("8000"),
                monthly_net: dec("6000"),
                monthly_allowance: dec("200"),
                salary_months: 13,
                annual_bonus_gross: Decimal::ZERO,
                annual_bonus_net: Decimal::ZERO,
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        upsert_member_income(
            &conn,
            person_b,
            MemberIncomeInput {
                monthly_gross: dec("4000"),
                monthly_net: dec("3000"),
                monthly_allowance: dec("100"),
                salary_months: 12,
                annual_bonus_gross: Decimal::ZERO,
                annual_bonus_net: Decimal::ZERO,
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        let summary = compute_cashflow_summary(&conn).unwrap();
        assert_eq!(summary.allowance_monthly, Some(dec("300")));
        assert_eq!(summary.household_base.monthly_net_income, Some(dec("9300")));
        assert_eq!(
            summary.household_base.annual_net_income,
            Some(dec("111600"))
        );
        // 13th salary stays on the inclusive total; allowance is still 12x.
        assert_eq!(
            summary.household_incl.annual_net_income,
            Some(dec("117600"))
        );
        assert_eq!(summary.people[0].allowance_monthly, Some(dec("200")));
        assert_eq!(summary.income_monthly, Some(dec("9300")));
        assert_eq!(
            summary.people[0].income_share_pct.unwrap().round_dp(4),
            (dec("6200") / dec("9300") * dec("100")).round_dp(4)
        );
    }

    #[test]
    fn thirteenth_salary_stays_out_of_monthly_cashflow() {
        let conn = open_in_memory().unwrap();
        let (person_a, person_b) = sample_income(&conn);
        upsert_member_income(
            &conn,
            person_a,
            MemberIncomeInput {
                monthly_gross: dec("8000"),
                monthly_net: dec("6000"),
                monthly_allowance: dec("200"),
                salary_months: 13,
                annual_bonus_gross: dec("2000"),
                annual_bonus_net: dec("1500"),
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        upsert_member_income(
            &conn,
            person_b,
            MemberIncomeInput {
                monthly_gross: dec("4000"),
                monthly_net: dec("3000"),
                monthly_allowance: dec("100"),
                salary_months: 12,
                annual_bonus_gross: Decimal::ZERO,
                annual_bonus_net: Decimal::ZERO,
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Rent".to_string(),
                category: CATEGORY_HOUSING.to_string(),
                amount: dec("2000"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
            },
        )
        .unwrap();
        create_recurring_saving(
            &conn,
            RecurringSavingInput {
                name: "Reserve".to_string(),
                category: CATEGORY_CASH_RESERVES.to_string(),
                amount: dec("400"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
                splits: Vec::new(),
            },
        )
        .unwrap();

        let summary = compute_cashflow_summary(&conn).unwrap();
        let person_a_row = &summary.people[0];
        assert_eq!(person_a_row.regular_monthly_income, Some(dec("6200")));
        assert_eq!(person_a_row.total_income_monthly, Some(dec("6200")));
        assert_eq!(person_a_row.salary_net_monthly, Some(dec("6000")));
        assert_eq!(person_a_row.thirteenth_salary_base, Some(dec("6000")));
        assert_eq!(person_a_row.annual_bonus_net_base, Some(dec("1500")));
        assert_eq!(person_a_row.year_end_extra_base, Some(dec("7500")));
        assert_eq!(person_a_row.free_monthly, Some(dec("3800")));
        assert_eq!(summary.income_monthly, Some(dec("9300")));
        assert_eq!(summary.household_monthly.income, Some(dec("9300")));
        assert_eq!(summary.household_monthly.free, Some(dec("6900")));
        assert_eq!(summary.free_monthly, Some(dec("6900")));
        assert_eq!(summary.thirteenth_salary_base, Some(dec("6000")));
        assert_eq!(summary.annual_bonus_base, Some(dec("1500")));
        assert_eq!(summary.year_end_extra_base, Some(dec("7500")));
        assert_eq!(summary.income_annual, Some(dec("119100")));
        assert_eq!(summary.household_annual.income, Some(dec("119100")));
        assert_eq!(summary.expenses_annual, Some(dec("24000")));
        assert_eq!(summary.savings_annual, Some(dec("4800")));
        assert_eq!(summary.free_annual, Some(dec("90300")));
        assert_eq!(person_a_row.income_annual, Some(dec("81900")));
        assert_eq!(summary.people_monthly[0].income, Some(dec("6200")));
        assert_eq!(summary.people_annual[0].income, Some(dec("81900")));
        // Mortgage affordability still uses contractual annual gross, including the 13th salary.
        assert_eq!(person_a_row.annual_gross_base, Some(dec("108400")));
        assert_eq!(
            summary.household_incl.annual_gross_income,
            Some(dec("157600"))
        );
    }

    #[test]
    fn custom_categories_round_trip_and_reassign_on_delete() {
        let conn = open_in_memory().unwrap();
        let (person_a, _) = sample_income(&conn);
        let created = create_cashflow_category(
            &conn,
            CashflowCategoryInput {
                kind: KIND_EXPENSE.to_string(),
                name: "Pets".to_string(),
                color: "#6b8a86".to_string(),
            },
        )
        .unwrap();
        assert_eq!(created.slug, "pets");
        assert!(!created.is_default);
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Vet".to_string(),
                category: created.slug.clone(),
                amount: dec("80"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
            },
        )
        .unwrap();
        let renamed = update_cashflow_category(
            &conn,
            &created.slug,
            CashflowCategoryUpdate {
                name: "Animals".to_string(),
                color: "7a8f7a".to_string(),
            },
        )
        .unwrap();
        assert_eq!(renamed.name, "Animals");
        assert_eq!(renamed.color, "#7a8f7a");
        delete_cashflow_category(&conn, &created.slug, None).unwrap();
        let expense = list_recurring_expenses(&conn).unwrap();
        assert_eq!(expense[0].category, CATEGORY_OTHER);
        assert!(matches!(
            update_cashflow_category(
                &conn,
                CATEGORY_HOUSING,
                CashflowCategoryUpdate {
                    name: "Home".to_string(),
                    color: "#6b7c8a".to_string(),
                },
            ),
            Err(Error::ProtectedCashflowCategory(_))
        ));
    }

    #[test]
    fn savings_splits_roll_into_person_totals() {
        let conn = open_in_memory().unwrap();
        let (person_a, person_b) = sample_income(&conn);
        upsert_member_income(&conn, person_a, income_input("6000", 12, "0")).unwrap();
        upsert_member_income(&conn, person_b, income_input("4000", 12, "0")).unwrap();
        let saved = create_recurring_saving(
            &conn,
            RecurringSavingInput {
                name: "Holiday fund".to_string(),
                category: CATEGORY_CASH_RESERVES.to_string(),
                amount: dec("600"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
                splits: vec![
                    SavingSplitInput {
                        member_id: person_a,
                        amount: dec("300"),
                    },
                    SavingSplitInput {
                        member_id: person_b,
                        amount: dec("300"),
                    },
                ],
            },
        )
        .unwrap();
        assert_eq!(saved.splits.len(), 2);
        let summary = compute_cashflow_summary(&conn).unwrap();
        assert_eq!(summary.savings_monthly, Some(dec("600")));
        assert_eq!(summary.people[0].savings_monthly, Some(dec("300")));
        assert_eq!(summary.people[1].savings_monthly, Some(dec("300")));
        assert_eq!(summary.free_monthly, Some(dec("9400")));
        update_recurring_saving(
            &conn,
            saved.id,
            RecurringSavingInput {
                name: "Holiday fund".to_string(),
                category: CATEGORY_ETF.to_string(),
                amount: dec("400"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: Some("ETF plan".to_string()),
                splits: Vec::new(),
            },
        )
        .unwrap();
        delete_recurring_saving(&conn, saved.id).unwrap();
        assert!(list_recurring_savings(&conn).unwrap().is_empty());
    }

    #[test]
    fn saving_categories_round_trip_and_reassign_on_delete() {
        let conn = open_in_memory().unwrap();
        let (person_a, _) = sample_income(&conn);
        let created = create_cashflow_category(
            &conn,
            CashflowCategoryInput {
                kind: KIND_SAVING.to_string(),
                name: "Travel pot".to_string(),
                color: "#6b8a86".to_string(),
            },
        )
        .unwrap();
        assert_eq!(created.kind, KIND_SAVING);
        create_recurring_saving(
            &conn,
            RecurringSavingInput {
                name: "Summer trip".to_string(),
                category: created.slug.clone(),
                amount: dec("150"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
                splits: Vec::new(),
            },
        )
        .unwrap();
        delete_cashflow_category(&conn, &created.slug, None).unwrap();
        let savings = list_recurring_savings(&conn).unwrap();
        assert_eq!(savings[0].category, CATEGORY_OTHER_SAVING);
    }

    #[test]
    fn remaps_legacy_default_category_colors() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "UPDATE cashflow_categories SET color = '#6b7c8a' WHERE slug = ?1",
            params![CATEGORY_HOUSING],
        )
        .unwrap();
        conn.execute(
            "UPDATE cashflow_categories SET color = '#123456' WHERE slug = ?1",
            params![CATEGORY_HEALTH],
        )
        .unwrap();
        seed_default_categories(&conn).unwrap();
        let categories = list_cashflow_categories(&conn, KIND_EXPENSE).unwrap();
        let housing = categories
            .iter()
            .find(|row| row.slug == CATEGORY_HOUSING)
            .unwrap();
        let health = categories
            .iter()
            .find(|row| row.slug == CATEGORY_HEALTH)
            .unwrap();
        assert_eq!(housing.color, "#64748b");
        assert_eq!(health.color, "#123456");
    }

    #[test]
    fn tax_crud_and_month_year_after_tax_shares() {
        let conn = open_in_memory().unwrap();
        let (person_a, person_b) = sample_income(&conn);
        upsert_member_income(&conn, person_a, income_input("6000", 13, "1500")).unwrap();
        upsert_member_income(&conn, person_b, income_input("4000", 12, "0")).unwrap();
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Rent".to_string(),
                category: CATEGORY_HOUSING.to_string(),
                amount: dec("2000"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
            },
        )
        .unwrap();
        create_recurring_saving(
            &conn,
            RecurringSavingInput {
                name: "Reserve".to_string(),
                category: CATEGORY_CASH_RESERVES.to_string(),
                amount: dec("500"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
                splits: Vec::new(),
            },
        )
        .unwrap();
        let created = create_recurring_tax(
            &conn,
            RecurringTaxInput {
                name: "Income tax".to_string(),
                category: CATEGORY_TAXES.to_string(),
                amount: dec("1000"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: Some("monthly".to_string()),
                splits: vec![
                    SavingSplitInput {
                        member_id: person_a,
                        amount: dec("700"),
                    },
                    SavingSplitInput {
                        member_id: person_b,
                        amount: dec("300"),
                    },
                ],
            },
        )
        .unwrap();
        assert_eq!(created.splits.len(), 2);
        let summary = compute_cashflow_summary(&conn).unwrap();
        assert_eq!(summary.income_monthly, Some(dec("10000")));
        assert_eq!(summary.taxes_monthly, Some(dec("1000")));
        assert_eq!(summary.expenses_monthly, Some(dec("2000")));
        assert_eq!(summary.savings_monthly, Some(dec("500")));
        assert_eq!(summary.income_after_tax_monthly, Some(dec("9000")));
        assert_eq!(summary.free_monthly, Some(dec("6500")));
        assert_eq!(summary.taxes_share_pct.unwrap().round_dp(4), dec("10"));
        assert_eq!(summary.expense_share_pct.unwrap().round_dp(4), dec("20"));
        assert_eq!(summary.savings_share_pct.unwrap().round_dp(4), dec("5"));
        assert_eq!(summary.free_share_pct.unwrap().round_dp(4), dec("65"));
        assert_eq!(
            summary.expense_after_tax_pct.unwrap().round_dp(4),
            (dec("2000") / dec("9000") * dec("100")).round_dp(4)
        );
        assert_eq!(
            summary.savings_after_tax_pct.unwrap().round_dp(4),
            (dec("500") / dec("9000") * dec("100")).round_dp(4)
        );
        assert_eq!(summary.people[0].taxes_monthly, Some(dec("700")));
        assert_eq!(summary.people[1].taxes_monthly, Some(dec("300")));
        assert_eq!(
            summary.people[0].taxes_rate_pct.unwrap().round_dp(4),
            (dec("700") / dec("6000") * dec("100")).round_dp(4)
        );
        assert_eq!(summary.income_annual, Some(dec("127500")));
        assert_eq!(summary.taxes_annual, Some(dec("12000")));
        assert_eq!(summary.income_after_tax_annual, Some(dec("115500")));
        assert_eq!(summary.free_annual, Some(dec("85500")));
        assert_eq!(summary.household_monthly.income, Some(dec("10000")));
        assert_eq!(summary.household_annual.taxes, Some(dec("12000")));
        update_recurring_tax(
            &conn,
            created.id,
            RecurringTaxInput {
                name: "Income tax".to_string(),
                category: CATEGORY_TAXES.to_string(),
                amount: dec("800"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_b),
                notes: None,
                splits: Vec::new(),
            },
        )
        .unwrap();
        delete_recurring_tax(&conn, created.id).unwrap();
        assert!(list_recurring_taxes(&conn).unwrap().is_empty());
    }

    #[test]
    fn after_tax_shares_are_empty_when_income_after_tax_is_not_positive() {
        let conn = open_in_memory().unwrap();
        let (person_a, _) = sample_income(&conn);
        upsert_member_income(&conn, person_a, income_input("1000", 12, "0")).unwrap();
        create_recurring_tax(
            &conn,
            RecurringTaxInput {
                name: "Income tax".to_string(),
                category: CATEGORY_TAXES.to_string(),
                amount: dec("1000"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
                splits: Vec::new(),
            },
        )
        .unwrap();
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Rent".to_string(),
                category: CATEGORY_HOUSING.to_string(),
                amount: dec("200"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
            },
        )
        .unwrap();
        let summary = compute_cashflow_summary(&conn).unwrap();
        assert_eq!(summary.income_after_tax_monthly, Some(dec("0")));
        assert_eq!(summary.expense_after_tax_pct, None);
        assert_eq!(summary.savings_after_tax_pct, None);
        create_recurring_tax(
            &conn,
            RecurringTaxInput {
                name: "Extra levy".to_string(),
                category: CATEGORY_TAXES.to_string(),
                amount: dec("200"),
                currency: "CHF".to_string(),
                frequency: FREQUENCY_MONTHLY.to_string(),
                owner_id: Some(person_a),
                notes: None,
                splits: Vec::new(),
            },
        )
        .unwrap();
        let over = compute_cashflow_summary(&conn).unwrap();
        assert_eq!(over.income_after_tax_monthly, Some(dec("-200")));
        assert_eq!(over.expense_after_tax_pct, None);
        assert_eq!(over.savings_after_tax_pct, None);
    }

    #[test]
    fn fresh_ledger_seeds_a_default_tax_category() {
        let conn = open_in_memory().unwrap();
        let taxes = list_cashflow_categories(&conn, KIND_TAX).unwrap();
        assert_eq!(taxes.len(), 1);
        assert_eq!(taxes[0].slug, CATEGORY_TAXES);
        assert_eq!(taxes[0].name, "Steuern");
        assert!(list_cashflow_categories(&conn, KIND_EXPENSE)
            .unwrap()
            .iter()
            .all(|row| row.slug != CATEGORY_TAXES));
    }
}
