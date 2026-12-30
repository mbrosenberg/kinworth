//! Cash-flow views used by the HTTP server.

use kinworth_core::{
    canonical_decimal, compute_cashflow_summary, create_cashflow_category,
    create_recurring_expense, create_recurring_saving, create_recurring_tax,
    delete_cashflow_category, delete_recurring_expense, delete_recurring_saving,
    delete_recurring_tax, list_family_members, list_member_incomes, update_cashflow_category,
    update_recurring_expense, update_recurring_saving, update_recurring_tax, upsert_member_income,
    CashflowCategory, CashflowCategoryInput, CashflowCategoryUpdate, CashflowSummary,
    CategoryBreakdown, Connection, ExpenseCashflow, HouseholdTotals, JointSplit, MemberIncome,
    MemberIncomeInput, PeriodTotals, PersonCashflow, PersonPeriodTotals, RecurringExpenseInput,
    RecurringSavingInput, SavingCashflow, SavingSplitCashflow, SavingSplitInput, SplitShare,
    TaxCashflow,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::ledger::{parse_amount, CommandError};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemberIncomeInputView {
    pub monthly_gross: String,
    pub monthly_net: String,
    pub monthly_allowance: Option<String>,
    pub salary_months: i64,
    pub annual_bonus_gross: Option<String>,
    pub annual_bonus_net: Option<String>,
    pub currency: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemberIncomeView {
    pub member_id: i64,
    pub monthly_gross: String,
    pub monthly_net: String,
    pub monthly_allowance: String,
    pub salary_months: i64,
    pub annual_bonus_gross: String,
    pub annual_bonus_net: String,
    pub currency: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecurringExpenseInputView {
    pub name: String,
    pub category: String,
    pub amount: String,
    pub currency: String,
    pub frequency: String,
    pub owner_id: Option<i64>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecurringExpenseView {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub amount: String,
    pub currency: String,
    pub frequency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub monthly_native: String,
    pub annual_native: String,
    pub amount_base: Option<String>,
    pub monthly_base: Option<String>,
    pub annual_base: Option<String>,
    pub missing_fx: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavingSplitInputView {
    pub member_id: i64,
    pub amount: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecurringSavingInputView {
    pub name: String,
    pub category: String,
    pub amount: String,
    pub currency: String,
    pub frequency: String,
    pub owner_id: Option<i64>,
    pub notes: Option<String>,
    pub splits: Option<Vec<SavingSplitInputView>>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavingSplitView {
    pub member_id: i64,
    pub amount: String,
    pub monthly_native: String,
    pub amount_base: Option<String>,
    pub monthly_base: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecurringSavingView {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub amount: String,
    pub currency: String,
    pub frequency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub monthly_native: String,
    pub annual_native: String,
    pub amount_base: Option<String>,
    pub monthly_base: Option<String>,
    pub annual_base: Option<String>,
    pub missing_fx: bool,
    pub splits: Vec<SavingSplitView>,
}

/// Recurring tax allocation. Same JSON shape as a savings allocation.
pub type RecurringTaxView = RecurringSavingView;
/// Fields accepted when creating or updating a tax allocation.
pub type RecurringTaxInputView = RecurringSavingInputView;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CashflowCategoryInputView {
    pub kind: String,
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CashflowCategoryUpdateView {
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CashflowCategoryView {
    pub slug: String,
    pub kind: String,
    pub name: String,
    pub color: String,
    pub is_default: bool,
    pub sort_order: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PersonCashflowView {
    pub member_id: i64,
    pub name: String,
    pub kind: String,
    pub currency: String,
    pub monthly_gross: String,
    pub monthly_net: String,
    pub monthly_allowance: String,
    pub salary_months: i64,
    pub annual_bonus_gross: String,
    pub annual_bonus_net: String,
    pub monthly_gross_base: Option<String>,
    pub monthly_net_base: Option<String>,
    pub monthly_allowance_base: Option<String>,
    pub annual_bonus_gross_base: Option<String>,
    pub annual_bonus_net_base: Option<String>,
    pub annual_gross_base: Option<String>,
    pub annual_net_base: Option<String>,
    pub avg_monthly_net_base: Option<String>,
    pub deduction_rate_pct: Option<String>,
    pub salary_net_monthly: Option<String>,
    pub allowance_monthly: Option<String>,
    pub total_income_monthly: Option<String>,
    pub regular_monthly_income: Option<String>,
    pub thirteenth_salary_base: Option<String>,
    pub thirteenth_salary_gross_base: Option<String>,
    pub year_end_extra_base: Option<String>,
    pub income_share_pct: Option<String>,
    pub expenses_monthly: Option<String>,
    pub expense_rate_pct: Option<String>,
    pub expense_after_tax_pct: Option<String>,
    pub taxes_monthly: Option<String>,
    pub taxes_rate_pct: Option<String>,
    pub savings_monthly: Option<String>,
    pub savings_rate_pct: Option<String>,
    pub savings_after_tax_pct: Option<String>,
    pub free_monthly: Option<String>,
    pub free_rate_pct: Option<String>,
    pub income_after_tax_monthly: Option<String>,
    pub income_annual: Option<String>,
    pub expenses_annual: Option<String>,
    pub taxes_annual: Option<String>,
    pub savings_annual: Option<String>,
    pub free_annual: Option<String>,
    pub income_after_tax_annual: Option<String>,
    pub income_share_annual_pct: Option<String>,
    pub expense_rate_annual_pct: Option<String>,
    pub expense_after_tax_annual_pct: Option<String>,
    pub taxes_rate_annual_pct: Option<String>,
    pub savings_rate_annual_pct: Option<String>,
    pub savings_after_tax_annual_pct: Option<String>,
    pub free_rate_annual_pct: Option<String>,
    pub missing_fx: bool,
    pub has_income: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HouseholdTotalsView {
    pub monthly_net_income: Option<String>,
    pub monthly_expenses: Option<String>,
    pub monthly_surplus: Option<String>,
    pub savings_rate_pct: Option<String>,
    pub annual_gross_income: Option<String>,
    pub annual_net_income: Option<String>,
    pub annual_expenses: Option<String>,
    pub annual_savings: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PeriodTotalsView {
    pub income: Option<String>,
    pub taxes: Option<String>,
    pub expenses: Option<String>,
    pub savings: Option<String>,
    pub free: Option<String>,
    pub income_after_tax: Option<String>,
    pub taxes_share_pct: Option<String>,
    pub expense_share_pct: Option<String>,
    pub savings_share_pct: Option<String>,
    pub free_share_pct: Option<String>,
    pub expense_after_tax_pct: Option<String>,
    pub savings_after_tax_pct: Option<String>,
    pub thirteenth_salary_base: Option<String>,
    pub annual_bonus_base: Option<String>,
    pub year_end_extra_base: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PersonPeriodTotalsView {
    pub member_id: i64,
    pub name: String,
    pub income: Option<String>,
    pub taxes: Option<String>,
    pub expenses: Option<String>,
    pub savings: Option<String>,
    pub free: Option<String>,
    pub income_after_tax: Option<String>,
    pub income_share_pct: Option<String>,
    pub taxes_rate_pct: Option<String>,
    pub expense_rate_pct: Option<String>,
    pub savings_rate_pct: Option<String>,
    pub free_rate_pct: Option<String>,
    pub expense_after_tax_pct: Option<String>,
    pub savings_after_tax_pct: Option<String>,
    pub thirteenth_salary_base: Option<String>,
    pub annual_bonus_base: Option<String>,
    pub year_end_extra_base: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CategoryBreakdownView {
    pub category: String,
    pub monthly_base: Option<String>,
    pub share_pct: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SplitShareView {
    pub member_id: i64,
    pub name: String,
    pub amount: Option<String>,
    pub share_pct: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct JointSplitView {
    pub monthly_joint_expenses: Option<String>,
    pub equal: Vec<SplitShareView>,
    pub proportional: Vec<SplitShareView>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CashflowView {
    pub base_currency: String,
    pub members: Vec<crate::FamilyMemberView>,
    pub incomes: Vec<MemberIncomeView>,
    pub expenses: Vec<RecurringExpenseView>,
    pub savings: Vec<RecurringSavingView>,
    pub taxes: Vec<RecurringTaxView>,
    pub people: Vec<PersonCashflowView>,
    pub household_base: HouseholdTotalsView,
    pub household_incl: HouseholdTotalsView,
    pub household_monthly: PeriodTotalsView,
    pub household_annual: PeriodTotalsView,
    pub people_monthly: Vec<PersonPeriodTotalsView>,
    pub people_annual: Vec<PersonPeriodTotalsView>,
    pub categories: Vec<CategoryBreakdownView>,
    pub expense_categories: Vec<CashflowCategoryView>,
    pub saving_categories: Vec<CashflowCategoryView>,
    pub tax_categories: Vec<CashflowCategoryView>,
    pub expense_category_breakdown: Vec<CategoryBreakdownView>,
    pub saving_category_breakdown: Vec<CategoryBreakdownView>,
    pub tax_category_breakdown: Vec<CategoryBreakdownView>,
    pub joint_split_base: JointSplitView,
    pub joint_split_incl: JointSplitView,
    pub income_monthly: Option<String>,
    pub allowance_monthly: Option<String>,
    pub expenses_monthly: Option<String>,
    pub taxes_monthly: Option<String>,
    pub savings_monthly: Option<String>,
    pub free_monthly: Option<String>,
    pub income_after_tax_monthly: Option<String>,
    pub taxes_share_pct: Option<String>,
    pub expense_share_pct: Option<String>,
    pub savings_share_pct: Option<String>,
    pub free_share_pct: Option<String>,
    pub expense_after_tax_pct: Option<String>,
    pub savings_after_tax_pct: Option<String>,
    pub thirteenth_salary_base: Option<String>,
    pub annual_bonus_base: Option<String>,
    pub year_end_extra_base: Option<String>,
    pub income_annual: Option<String>,
    pub expenses_annual: Option<String>,
    pub taxes_annual: Option<String>,
    pub savings_annual: Option<String>,
    pub free_annual: Option<String>,
    pub income_after_tax_annual: Option<String>,
    pub missing_fx: bool,
}

pub fn load_cashflow_view(conn: &Connection) -> Result<CashflowView, CommandError> {
    let summary = compute_cashflow_summary(conn).map_err(CommandError::from_ledger)?;
    let incomes = list_member_incomes(conn).map_err(CommandError::from_ledger)?;
    let members = list_family_members(conn).map_err(CommandError::from_ledger)?;
    Ok(cashflow_view(summary, incomes, members))
}

pub fn upsert_member_income_view(
    conn: &Connection,
    member_id: i64,
    input: MemberIncomeInputView,
) -> Result<MemberIncomeView, CommandError> {
    upsert_member_income(conn, member_id, parse_income_input(input)?)
        .map(income_view)
        .map_err(CommandError::from_ledger)
}

pub fn create_recurring_expense_view(
    conn: &Connection,
    input: RecurringExpenseInputView,
) -> Result<RecurringExpenseView, CommandError> {
    let created = create_recurring_expense(conn, parse_expense_input(input)?)
        .map_err(CommandError::from_ledger)?;
    expense_view_from_summary(conn, created.id)
}

pub fn update_recurring_expense_view(
    conn: &Connection,
    id: i64,
    input: RecurringExpenseInputView,
) -> Result<RecurringExpenseView, CommandError> {
    update_recurring_expense(conn, id, parse_expense_input(input)?)
        .map_err(CommandError::from_ledger)?;
    expense_view_from_summary(conn, id)
}

pub fn delete_recurring_expense_view(conn: &Connection, id: i64) -> Result<(), CommandError> {
    delete_recurring_expense(conn, id).map_err(CommandError::from_ledger)
}

pub fn create_cashflow_category_view(
    conn: &Connection,
    input: CashflowCategoryInputView,
) -> Result<CashflowCategoryView, CommandError> {
    create_cashflow_category(
        conn,
        CashflowCategoryInput {
            kind: input.kind,
            name: input.name,
            color: input.color,
        },
    )
    .map(category_meta_view)
    .map_err(CommandError::from_ledger)
}

pub fn update_cashflow_category_view(
    conn: &Connection,
    slug: &str,
    input: CashflowCategoryUpdateView,
) -> Result<CashflowCategoryView, CommandError> {
    update_cashflow_category(
        conn,
        slug,
        CashflowCategoryUpdate {
            name: input.name,
            color: input.color,
        },
    )
    .map(category_meta_view)
    .map_err(CommandError::from_ledger)
}

pub fn delete_cashflow_category_view(
    conn: &Connection,
    slug: &str,
    reassign_to: Option<&str>,
) -> Result<(), CommandError> {
    delete_cashflow_category(conn, slug, reassign_to).map_err(CommandError::from_ledger)
}

pub fn create_recurring_saving_view(
    conn: &Connection,
    input: RecurringSavingInputView,
) -> Result<RecurringSavingView, CommandError> {
    let created = create_recurring_saving(conn, parse_saving_input(input)?)
        .map_err(CommandError::from_ledger)?;
    saving_view_from_summary(conn, created.id)
}

pub fn update_recurring_saving_view(
    conn: &Connection,
    id: i64,
    input: RecurringSavingInputView,
) -> Result<RecurringSavingView, CommandError> {
    update_recurring_saving(conn, id, parse_saving_input(input)?)
        .map_err(CommandError::from_ledger)?;
    saving_view_from_summary(conn, id)
}

pub fn delete_recurring_saving_view(conn: &Connection, id: i64) -> Result<(), CommandError> {
    delete_recurring_saving(conn, id).map_err(CommandError::from_ledger)
}

pub fn create_recurring_tax_view(
    conn: &Connection,
    input: RecurringTaxInputView,
) -> Result<RecurringTaxView, CommandError> {
    let created = create_recurring_tax(conn, parse_saving_input(input)?)
        .map_err(CommandError::from_ledger)?;
    tax_view_from_summary(conn, created.id)
}

pub fn update_recurring_tax_view(
    conn: &Connection,
    id: i64,
    input: RecurringTaxInputView,
) -> Result<RecurringTaxView, CommandError> {
    update_recurring_tax(conn, id, parse_saving_input(input)?)
        .map_err(CommandError::from_ledger)?;
    tax_view_from_summary(conn, id)
}

pub fn delete_recurring_tax_view(conn: &Connection, id: i64) -> Result<(), CommandError> {
    delete_recurring_tax(conn, id).map_err(CommandError::from_ledger)
}

fn expense_view_from_summary(
    conn: &Connection,
    id: i64,
) -> Result<RecurringExpenseView, CommandError> {
    let summary = compute_cashflow_summary(conn).map_err(CommandError::from_ledger)?;
    summary
        .expenses
        .into_iter()
        .find(|row| row.id == id)
        .map(expense_view)
        .ok_or_else(|| CommandError::from_ledger(kinworth_core::Error::UnknownExpense(id)))
}

fn saving_view_from_summary(
    conn: &Connection,
    id: i64,
) -> Result<RecurringSavingView, CommandError> {
    let summary = compute_cashflow_summary(conn).map_err(CommandError::from_ledger)?;
    summary
        .savings
        .into_iter()
        .find(|row| row.id == id)
        .map(saving_view)
        .ok_or_else(|| CommandError::from_ledger(kinworth_core::Error::UnknownSaving(id)))
}

fn tax_view_from_summary(conn: &Connection, id: i64) -> Result<RecurringTaxView, CommandError> {
    let summary = compute_cashflow_summary(conn).map_err(CommandError::from_ledger)?;
    summary
        .taxes
        .into_iter()
        .find(|row| row.id == id)
        .map(saving_view)
        .ok_or_else(|| CommandError::from_ledger(kinworth_core::Error::UnknownTax(id)))
}

fn parse_income_input(input: MemberIncomeInputView) -> Result<MemberIncomeInput, CommandError> {
    Ok(MemberIncomeInput {
        monthly_gross: parse_amount(&input.monthly_gross)?,
        monthly_net: parse_amount(&input.monthly_net)?,
        monthly_allowance: parse_optional_amount(input.monthly_allowance.as_deref())?,
        salary_months: input.salary_months,
        annual_bonus_gross: parse_optional_amount(input.annual_bonus_gross.as_deref())?,
        annual_bonus_net: parse_optional_amount(input.annual_bonus_net.as_deref())?,
        currency: input.currency.unwrap_or_else(|| "CHF".to_string()),
    })
}

fn parse_expense_input(
    input: RecurringExpenseInputView,
) -> Result<RecurringExpenseInput, CommandError> {
    Ok(RecurringExpenseInput {
        name: input.name,
        category: input.category,
        amount: parse_amount(&input.amount)?,
        currency: input.currency,
        frequency: input.frequency,
        owner_id: input.owner_id,
        notes: input.notes,
    })
}

fn parse_saving_input(
    input: RecurringSavingInputView,
) -> Result<RecurringSavingInput, CommandError> {
    let mut splits = Vec::new();
    for split in input.splits.unwrap_or_default() {
        splits.push(SavingSplitInput {
            member_id: split.member_id,
            amount: parse_amount(&split.amount)?,
        });
    }
    Ok(RecurringSavingInput {
        name: input.name,
        category: input.category,
        amount: parse_amount(&input.amount)?,
        currency: input.currency,
        frequency: input.frequency,
        owner_id: input.owner_id,
        notes: input.notes,
        splits,
    })
}

fn parse_optional_amount(raw: Option<&str>) -> Result<Decimal, CommandError> {
    match raw.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => parse_amount(value),
        None => Ok(Decimal::ZERO),
    }
}

fn cashflow_view(
    summary: CashflowSummary,
    incomes: Vec<MemberIncome>,
    members: Vec<kinworth_core::FamilyMember>,
) -> CashflowView {
    CashflowView {
        base_currency: summary.base_currency,
        members: members
            .into_iter()
            .map(|member| crate::FamilyMemberView {
                id: member.id,
                name: member.name,
                kind: member.kind,
                sort_order: member.sort_order,
            })
            .collect(),
        incomes: incomes.into_iter().map(income_view).collect(),
        expenses: summary.expenses.into_iter().map(expense_view).collect(),
        savings: summary.savings.into_iter().map(saving_view).collect(),
        taxes: summary.taxes.into_iter().map(saving_view).collect(),
        people: summary.people.into_iter().map(person_view).collect(),
        household_base: household_view(summary.household_base),
        household_incl: household_view(summary.household_incl),
        household_monthly: period_view(summary.household_monthly),
        household_annual: period_view(summary.household_annual),
        people_monthly: summary
            .people_monthly
            .into_iter()
            .map(person_period_view)
            .collect(),
        people_annual: summary
            .people_annual
            .into_iter()
            .map(person_period_view)
            .collect(),
        categories: summary.categories.into_iter().map(category_view).collect(),
        expense_categories: summary
            .expense_categories
            .into_iter()
            .map(category_meta_view)
            .collect(),
        saving_categories: summary
            .saving_categories
            .into_iter()
            .map(category_meta_view)
            .collect(),
        tax_categories: summary
            .tax_categories
            .into_iter()
            .map(category_meta_view)
            .collect(),
        expense_category_breakdown: summary
            .expense_category_breakdown
            .into_iter()
            .map(category_view)
            .collect(),
        saving_category_breakdown: summary
            .saving_category_breakdown
            .into_iter()
            .map(category_view)
            .collect(),
        tax_category_breakdown: summary
            .tax_category_breakdown
            .into_iter()
            .map(category_view)
            .collect(),
        joint_split_base: split_view(summary.joint_split_base),
        joint_split_incl: split_view(summary.joint_split_incl),
        income_monthly: summary.income_monthly.map(canonical_decimal),
        allowance_monthly: summary.allowance_monthly.map(canonical_decimal),
        expenses_monthly: summary.expenses_monthly.map(canonical_decimal),
        taxes_monthly: summary.taxes_monthly.map(canonical_decimal),
        savings_monthly: summary.savings_monthly.map(canonical_decimal),
        free_monthly: summary.free_monthly.map(canonical_decimal),
        income_after_tax_monthly: summary.income_after_tax_monthly.map(canonical_decimal),
        taxes_share_pct: summary.taxes_share_pct.map(canonical_decimal),
        expense_share_pct: summary.expense_share_pct.map(canonical_decimal),
        savings_share_pct: summary.savings_share_pct.map(canonical_decimal),
        free_share_pct: summary.free_share_pct.map(canonical_decimal),
        expense_after_tax_pct: summary.expense_after_tax_pct.map(canonical_decimal),
        savings_after_tax_pct: summary.savings_after_tax_pct.map(canonical_decimal),
        thirteenth_salary_base: summary.thirteenth_salary_base.map(canonical_decimal),
        annual_bonus_base: summary.annual_bonus_base.map(canonical_decimal),
        year_end_extra_base: summary.year_end_extra_base.map(canonical_decimal),
        income_annual: summary.income_annual.map(canonical_decimal),
        expenses_annual: summary.expenses_annual.map(canonical_decimal),
        taxes_annual: summary.taxes_annual.map(canonical_decimal),
        savings_annual: summary.savings_annual.map(canonical_decimal),
        free_annual: summary.free_annual.map(canonical_decimal),
        income_after_tax_annual: summary.income_after_tax_annual.map(canonical_decimal),
        missing_fx: summary.missing_fx,
    }
}

fn income_view(income: MemberIncome) -> MemberIncomeView {
    MemberIncomeView {
        member_id: income.member_id,
        monthly_gross: canonical_decimal(income.monthly_gross),
        monthly_net: canonical_decimal(income.monthly_net),
        monthly_allowance: canonical_decimal(income.monthly_allowance),
        salary_months: income.salary_months,
        annual_bonus_gross: canonical_decimal(income.annual_bonus_gross),
        annual_bonus_net: canonical_decimal(income.annual_bonus_net),
        currency: income.currency,
        updated_at: income.updated_at,
    }
}

fn expense_view(expense: ExpenseCashflow) -> RecurringExpenseView {
    RecurringExpenseView {
        id: expense.id,
        name: expense.name,
        category: expense.category,
        amount: canonical_decimal(expense.amount),
        currency: expense.currency,
        frequency: expense.frequency,
        owner_id: expense.owner_id,
        notes: expense.notes,
        monthly_native: canonical_decimal(expense.monthly_native),
        annual_native: canonical_decimal(expense.annual_native),
        amount_base: expense.amount_base.map(canonical_decimal),
        monthly_base: expense.monthly_base.map(canonical_decimal),
        annual_base: expense.annual_base.map(canonical_decimal),
        missing_fx: expense.missing_fx,
    }
}

fn saving_view(saving: SavingCashflow) -> RecurringSavingView {
    tax_or_saving_view(saving)
}

fn tax_or_saving_view(saving: TaxCashflow) -> RecurringSavingView {
    RecurringSavingView {
        id: saving.id,
        name: saving.name,
        category: saving.category,
        amount: canonical_decimal(saving.amount),
        currency: saving.currency,
        frequency: saving.frequency,
        owner_id: saving.owner_id,
        notes: saving.notes,
        monthly_native: canonical_decimal(saving.monthly_native),
        annual_native: canonical_decimal(saving.annual_native),
        amount_base: saving.amount_base.map(canonical_decimal),
        monthly_base: saving.monthly_base.map(canonical_decimal),
        annual_base: saving.annual_base.map(canonical_decimal),
        missing_fx: saving.missing_fx,
        splits: saving.splits.into_iter().map(saving_split_view).collect(),
    }
}

fn saving_split_view(split: SavingSplitCashflow) -> SavingSplitView {
    SavingSplitView {
        member_id: split.member_id,
        amount: canonical_decimal(split.amount),
        monthly_native: canonical_decimal(split.monthly_native),
        amount_base: split.amount_base.map(canonical_decimal),
        monthly_base: split.monthly_base.map(canonical_decimal),
    }
}

fn category_meta_view(category: CashflowCategory) -> CashflowCategoryView {
    CashflowCategoryView {
        slug: category.slug,
        kind: category.kind,
        name: category.name,
        color: category.color,
        is_default: category.is_default,
        sort_order: category.sort_order,
        created_at: category.created_at,
    }
}

fn person_view(person: PersonCashflow) -> PersonCashflowView {
    PersonCashflowView {
        member_id: person.member_id,
        name: person.name,
        kind: person.kind,
        currency: person.currency,
        monthly_gross: canonical_decimal(person.monthly_gross),
        monthly_net: canonical_decimal(person.monthly_net),
        monthly_allowance: canonical_decimal(person.monthly_allowance),
        salary_months: person.salary_months,
        annual_bonus_gross: canonical_decimal(person.annual_bonus_gross),
        annual_bonus_net: canonical_decimal(person.annual_bonus_net),
        monthly_gross_base: person.monthly_gross_base.map(canonical_decimal),
        monthly_net_base: person.monthly_net_base.map(canonical_decimal),
        monthly_allowance_base: person.monthly_allowance_base.map(canonical_decimal),
        annual_bonus_gross_base: person.annual_bonus_gross_base.map(canonical_decimal),
        annual_bonus_net_base: person.annual_bonus_net_base.map(canonical_decimal),
        annual_gross_base: person.annual_gross_base.map(canonical_decimal),
        annual_net_base: person.annual_net_base.map(canonical_decimal),
        avg_monthly_net_base: person.avg_monthly_net_base.map(canonical_decimal),
        deduction_rate_pct: person.deduction_rate_pct.map(canonical_decimal),
        salary_net_monthly: person.salary_net_monthly.map(canonical_decimal),
        allowance_monthly: person.allowance_monthly.map(canonical_decimal),
        total_income_monthly: person.total_income_monthly.map(canonical_decimal),
        regular_monthly_income: person.regular_monthly_income.map(canonical_decimal),
        thirteenth_salary_base: person.thirteenth_salary_base.map(canonical_decimal),
        thirteenth_salary_gross_base: person.thirteenth_salary_gross_base.map(canonical_decimal),
        year_end_extra_base: person.year_end_extra_base.map(canonical_decimal),
        income_share_pct: person.income_share_pct.map(canonical_decimal),
        expenses_monthly: person.expenses_monthly.map(canonical_decimal),
        expense_rate_pct: person.expense_rate_pct.map(canonical_decimal),
        expense_after_tax_pct: person.expense_after_tax_pct.map(canonical_decimal),
        taxes_monthly: person.taxes_monthly.map(canonical_decimal),
        taxes_rate_pct: person.taxes_rate_pct.map(canonical_decimal),
        savings_monthly: person.savings_monthly.map(canonical_decimal),
        savings_rate_pct: person.savings_rate_pct.map(canonical_decimal),
        savings_after_tax_pct: person.savings_after_tax_pct.map(canonical_decimal),
        free_monthly: person.free_monthly.map(canonical_decimal),
        free_rate_pct: person.free_rate_pct.map(canonical_decimal),
        income_after_tax_monthly: person.income_after_tax_monthly.map(canonical_decimal),
        income_annual: person.income_annual.map(canonical_decimal),
        expenses_annual: person.expenses_annual.map(canonical_decimal),
        taxes_annual: person.taxes_annual.map(canonical_decimal),
        savings_annual: person.savings_annual.map(canonical_decimal),
        free_annual: person.free_annual.map(canonical_decimal),
        income_after_tax_annual: person.income_after_tax_annual.map(canonical_decimal),
        income_share_annual_pct: person.income_share_annual_pct.map(canonical_decimal),
        expense_rate_annual_pct: person.expense_rate_annual_pct.map(canonical_decimal),
        expense_after_tax_annual_pct: person.expense_after_tax_annual_pct.map(canonical_decimal),
        taxes_rate_annual_pct: person.taxes_rate_annual_pct.map(canonical_decimal),
        savings_rate_annual_pct: person.savings_rate_annual_pct.map(canonical_decimal),
        savings_after_tax_annual_pct: person.savings_after_tax_annual_pct.map(canonical_decimal),
        free_rate_annual_pct: person.free_rate_annual_pct.map(canonical_decimal),
        missing_fx: person.missing_fx,
        has_income: person.has_income,
    }
}

fn period_view(totals: PeriodTotals) -> PeriodTotalsView {
    PeriodTotalsView {
        income: totals.income.map(canonical_decimal),
        taxes: totals.taxes.map(canonical_decimal),
        expenses: totals.expenses.map(canonical_decimal),
        savings: totals.savings.map(canonical_decimal),
        free: totals.free.map(canonical_decimal),
        income_after_tax: totals.income_after_tax.map(canonical_decimal),
        taxes_share_pct: totals.taxes_share_pct.map(canonical_decimal),
        expense_share_pct: totals.expense_share_pct.map(canonical_decimal),
        savings_share_pct: totals.savings_share_pct.map(canonical_decimal),
        free_share_pct: totals.free_share_pct.map(canonical_decimal),
        expense_after_tax_pct: totals.expense_after_tax_pct.map(canonical_decimal),
        savings_after_tax_pct: totals.savings_after_tax_pct.map(canonical_decimal),
        thirteenth_salary_base: totals.thirteenth_salary_base.map(canonical_decimal),
        annual_bonus_base: totals.annual_bonus_base.map(canonical_decimal),
        year_end_extra_base: totals.year_end_extra_base.map(canonical_decimal),
    }
}

fn person_period_view(row: PersonPeriodTotals) -> PersonPeriodTotalsView {
    PersonPeriodTotalsView {
        member_id: row.member_id,
        name: row.name,
        income: row.income.map(canonical_decimal),
        taxes: row.taxes.map(canonical_decimal),
        expenses: row.expenses.map(canonical_decimal),
        savings: row.savings.map(canonical_decimal),
        free: row.free.map(canonical_decimal),
        income_after_tax: row.income_after_tax.map(canonical_decimal),
        income_share_pct: row.income_share_pct.map(canonical_decimal),
        taxes_rate_pct: row.taxes_rate_pct.map(canonical_decimal),
        expense_rate_pct: row.expense_rate_pct.map(canonical_decimal),
        savings_rate_pct: row.savings_rate_pct.map(canonical_decimal),
        free_rate_pct: row.free_rate_pct.map(canonical_decimal),
        expense_after_tax_pct: row.expense_after_tax_pct.map(canonical_decimal),
        savings_after_tax_pct: row.savings_after_tax_pct.map(canonical_decimal),
        thirteenth_salary_base: row.thirteenth_salary_base.map(canonical_decimal),
        annual_bonus_base: row.annual_bonus_base.map(canonical_decimal),
        year_end_extra_base: row.year_end_extra_base.map(canonical_decimal),
    }
}

fn household_view(totals: HouseholdTotals) -> HouseholdTotalsView {
    HouseholdTotalsView {
        monthly_net_income: totals.monthly_net_income.map(canonical_decimal),
        monthly_expenses: totals.monthly_expenses.map(canonical_decimal),
        monthly_surplus: totals.monthly_surplus.map(canonical_decimal),
        savings_rate_pct: totals.savings_rate_pct.map(canonical_decimal),
        annual_gross_income: totals.annual_gross_income.map(canonical_decimal),
        annual_net_income: totals.annual_net_income.map(canonical_decimal),
        annual_expenses: totals.annual_expenses.map(canonical_decimal),
        annual_savings: totals.annual_savings.map(canonical_decimal),
    }
}

fn category_view(row: CategoryBreakdown) -> CategoryBreakdownView {
    CategoryBreakdownView {
        category: row.category,
        monthly_base: row.monthly_base.map(canonical_decimal),
        share_pct: row.share_pct.map(canonical_decimal),
    }
}

fn split_view(split: JointSplit) -> JointSplitView {
    JointSplitView {
        monthly_joint_expenses: split.monthly_joint_expenses.map(canonical_decimal),
        equal: split.equal.into_iter().map(share_view).collect(),
        proportional: split.proportional.into_iter().map(share_view).collect(),
    }
}

fn share_view(share: SplitShare) -> SplitShareView {
    SplitShareView {
        member_id: share.member_id,
        name: share.name,
        amount: share.amount.map(canonical_decimal),
        share_pct: share.share_pct.map(canonical_decimal),
    }
}
