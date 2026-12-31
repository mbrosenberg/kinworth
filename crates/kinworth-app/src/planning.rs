//! JSON views for saving goals and pension details.

use kinworth_core::{
    canonical_decimal, create_saving_goal, delete_saving_goal, get_pension_plan,
    list_family_members, list_saving_goals, parse_month, save_pension_plan, update_saving_goal,
    Connection, PensionPlan, SavingGoal, SavingGoalInput, MEMBER_KIND_PERSON,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::ledger::{parse_amount, CommandError};

/// Everything the planning page needs besides wealth and cash flow.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlanningView {
    pub goals: Vec<SavingGoalView>,
    /// One entry per person, also for a person without any details yet.
    pub people: Vec<PensionPlanView>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavingGoalView {
    pub id: i64,
    pub name: String,
    pub target_chf: String,
    pub monthly_chf: String,
    /// Month in which the money is needed, as `2029-06`.
    pub due_month: Option<String>,
    pub account_key: Option<String>,
    pub saved_chf: String,
    pub owner_id: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavingGoalInputView {
    pub name: String,
    pub target_chf: String,
    pub monthly_chf: String,
    pub due_month: Option<String>,
    pub account_key: Option<String>,
    pub saved_chf: String,
    pub owner_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PensionPlanView {
    pub member_id: i64,
    pub birth_year: Option<i32>,
    pub ahv_monthly_chf: Option<String>,
    pub fund_monthly_chf: Option<String>,
    pub buy_in_chf: Option<String>,
    pub pillar3a_payments: Vec<Pillar3aPaymentView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Pillar3aPaymentView {
    pub year: i32,
    pub amount_chf: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PensionPlanInputView {
    pub birth_year: Option<i32>,
    pub ahv_monthly_chf: Option<String>,
    pub fund_monthly_chf: Option<String>,
    pub buy_in_chf: Option<String>,
    pub pillar3a_payments: Vec<Pillar3aPaymentView>,
}

pub fn load_planning_view(conn: &Connection) -> Result<PlanningView, CommandError> {
    let goals = list_saving_goals(conn)?;
    let people = list_family_members(conn)?
        .into_iter()
        .filter(|member| member.kind == MEMBER_KIND_PERSON)
        .map(|member| pension_view(conn, member.id))
        .collect::<Result<_, _>>()?;
    Ok(PlanningView {
        goals: goals.into_iter().map(goal_view).collect(),
        people,
    })
}

pub fn create_saving_goal_view(
    conn: &Connection,
    input: SavingGoalInputView,
) -> Result<SavingGoalView, CommandError> {
    Ok(goal_view(create_saving_goal(conn, goal_input(input)?)?))
}

pub fn update_saving_goal_view(
    conn: &Connection,
    id: i64,
    input: SavingGoalInputView,
) -> Result<SavingGoalView, CommandError> {
    Ok(goal_view(update_saving_goal(conn, id, goal_input(input)?)?))
}

pub fn delete_saving_goal_view(conn: &Connection, id: i64) -> Result<(), CommandError> {
    Ok(delete_saving_goal(conn, id)?)
}

pub fn save_pension_plan_view(
    conn: &Connection,
    member_id: i64,
    input: PensionPlanInputView,
) -> Result<PensionPlanView, CommandError> {
    let plan = PensionPlan {
        birth_year: input.birth_year,
        ahv_monthly_chf: optional_amount(input.ahv_monthly_chf)?,
        fund_monthly_chf: optional_amount(input.fund_monthly_chf)?,
        buy_in_chf: optional_amount(input.buy_in_chf)?,
        pillar3a_payments: input
            .pillar3a_payments
            .iter()
            .map(|payment| Ok((payment.year, parse_amount(&payment.amount_chf)?)))
            .collect::<Result<_, CommandError>>()?,
    };
    save_pension_plan(conn, member_id, &plan)?;
    pension_view(conn, member_id)
}

fn pension_view(conn: &Connection, member_id: i64) -> Result<PensionPlanView, CommandError> {
    let plan = get_pension_plan(conn, member_id)?;
    Ok(PensionPlanView {
        member_id,
        birth_year: plan.birth_year,
        ahv_monthly_chf: plan.ahv_monthly_chf.map(canonical_decimal),
        fund_monthly_chf: plan.fund_monthly_chf.map(canonical_decimal),
        buy_in_chf: plan.buy_in_chf.map(canonical_decimal),
        pillar3a_payments: plan
            .pillar3a_payments
            .into_iter()
            .map(|(year, amount)| Pillar3aPaymentView {
                year,
                amount_chf: canonical_decimal(amount),
            })
            .collect(),
    })
}

fn goal_view(goal: SavingGoal) -> SavingGoalView {
    SavingGoalView {
        id: goal.id,
        name: goal.name,
        target_chf: canonical_decimal(goal.target_chf),
        monthly_chf: canonical_decimal(goal.monthly_chf),
        due_month: goal.due_month.map(|day| day.format("%Y-%m").to_string()),
        account_key: goal.account_label,
        saved_chf: canonical_decimal(goal.saved_chf),
        owner_id: goal.owner_id,
    }
}

fn goal_input(input: SavingGoalInputView) -> Result<SavingGoalInput, CommandError> {
    Ok(SavingGoalInput {
        name: input.name,
        target_chf: parse_amount(&input.target_chf)?,
        monthly_chf: amount_or_zero(input.monthly_chf)?,
        due_month: input
            .due_month
            .as_deref()
            .filter(|month| !month.trim().is_empty())
            .map(parse_month)
            .transpose()?,
        account_label: input.account_key,
        saved_chf: amount_or_zero(input.saved_chf)?,
        owner_id: input.owner_id,
    })
}

fn amount_or_zero(raw: String) -> Result<Decimal, CommandError> {
    Ok(optional_amount(Some(raw))?.unwrap_or_default())
}

/// An empty field means that the amount is not known.
fn optional_amount(raw: Option<String>) -> Result<Option<Decimal>, CommandError> {
    raw.filter(|text| !text.trim().is_empty())
        .map(|text| parse_amount(&text))
        .transpose()
}
