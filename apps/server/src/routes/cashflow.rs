//! Cash flow plan and projection horizon.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use kinworth_app::{
    create_cashflow_category_view, create_recurring_expense_view, create_recurring_saving_view,
    create_recurring_tax_view, delete_cashflow_category_view, delete_recurring_expense_view,
    delete_recurring_saving_view, delete_recurring_tax_view, get_projection_horizon_view,
    load_cashflow_view, set_projection_horizon_view, update_cashflow_category_view,
    update_recurring_expense_view, update_recurring_saving_view, update_recurring_tax_view,
    upsert_member_income_view, CashflowCategoryInputView, CashflowCategoryUpdateView,
    CashflowCategoryView, CashflowView, MemberIncomeInputView, MemberIncomeView,
    ProjectionHorizonInput, ProjectionHorizonView, RecurringExpenseInputView, RecurringExpenseView,
    RecurringSavingInputView, RecurringSavingView, RecurringTaxInputView, RecurringTaxView,
};
use serde::Deserialize;

use crate::error::ApiResult;

use super::{with_ledger, AppState};

pub(super) async fn load_projection_horizon(
    State(state): State<AppState>,
) -> ApiResult<Json<ProjectionHorizonView>> {
    with_ledger(&state, get_projection_horizon_view).map(Json)
}

pub(super) async fn save_projection_horizon(
    State(state): State<AppState>,
    Json(input): Json<ProjectionHorizonInput>,
) -> ApiResult<Json<ProjectionHorizonView>> {
    with_ledger(&state, |conn| set_projection_horizon_view(conn, input)).map(Json)
}

pub(super) async fn load_cashflow(State(state): State<AppState>) -> ApiResult<Json<CashflowView>> {
    with_ledger(&state, load_cashflow_view).map(Json)
}

pub(super) async fn upsert_member_income(
    State(state): State<AppState>,
    Path(member_id): Path<i64>,
    Json(input): Json<MemberIncomeInputView>,
) -> ApiResult<Json<MemberIncomeView>> {
    with_ledger(&state, |conn| {
        upsert_member_income_view(conn, member_id, input)
    })
    .map(Json)
}

pub(super) async fn create_recurring_expense(
    State(state): State<AppState>,
    Json(input): Json<RecurringExpenseInputView>,
) -> ApiResult<Json<RecurringExpenseView>> {
    with_ledger(&state, |conn| create_recurring_expense_view(conn, input)).map(Json)
}

pub(super) async fn update_recurring_expense(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RecurringExpenseInputView>,
) -> ApiResult<Json<RecurringExpenseView>> {
    with_ledger(&state, |conn| {
        update_recurring_expense_view(conn, id, input)
    })
    .map(Json)
}

pub(super) async fn delete_recurring_expense(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_recurring_expense_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CategoryDeleteQuery {
    reassign_to: Option<String>,
}

pub(super) async fn create_cashflow_category(
    State(state): State<AppState>,
    Json(input): Json<CashflowCategoryInputView>,
) -> ApiResult<Json<CashflowCategoryView>> {
    with_ledger(&state, |conn| create_cashflow_category_view(conn, input)).map(Json)
}

pub(super) async fn update_cashflow_category(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Json(input): Json<CashflowCategoryUpdateView>,
) -> ApiResult<Json<CashflowCategoryView>> {
    with_ledger(&state, |conn| {
        update_cashflow_category_view(conn, &slug, input)
    })
    .map(Json)
}

pub(super) async fn delete_cashflow_category(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<CategoryDeleteQuery>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| {
        delete_cashflow_category_view(conn, &slug, query.reassign_to.as_deref())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn create_recurring_saving(
    State(state): State<AppState>,
    Json(input): Json<RecurringSavingInputView>,
) -> ApiResult<Json<RecurringSavingView>> {
    with_ledger(&state, |conn| create_recurring_saving_view(conn, input)).map(Json)
}

pub(super) async fn update_recurring_saving(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RecurringSavingInputView>,
) -> ApiResult<Json<RecurringSavingView>> {
    with_ledger(&state, |conn| update_recurring_saving_view(conn, id, input)).map(Json)
}

pub(super) async fn delete_recurring_saving(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_recurring_saving_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn create_recurring_tax(
    State(state): State<AppState>,
    Json(input): Json<RecurringTaxInputView>,
) -> ApiResult<Json<RecurringTaxView>> {
    with_ledger(&state, |conn| create_recurring_tax_view(conn, input)).map(Json)
}

pub(super) async fn update_recurring_tax(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RecurringTaxInputView>,
) -> ApiResult<Json<RecurringTaxView>> {
    with_ledger(&state, |conn| update_recurring_tax_view(conn, id, input)).map(Json)
}

pub(super) async fn delete_recurring_tax(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_recurring_tax_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}
