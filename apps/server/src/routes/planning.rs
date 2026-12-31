//! Saving goals and pension details.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use kinworth_app::{
    create_saving_goal_view, delete_saving_goal_view, load_planning_view, save_pension_plan_view,
    update_saving_goal_view, PensionPlanInputView, PensionPlanView, PlanningView,
    SavingGoalInputView, SavingGoalView,
};

use crate::error::ApiResult;

use super::{with_ledger, AppState};

pub(super) async fn load_planning(State(state): State<AppState>) -> ApiResult<Json<PlanningView>> {
    with_ledger(&state, load_planning_view).map(Json)
}

pub(super) async fn create_saving_goal(
    State(state): State<AppState>,
    Json(input): Json<SavingGoalInputView>,
) -> ApiResult<Json<SavingGoalView>> {
    with_ledger(&state, |conn| create_saving_goal_view(conn, input)).map(Json)
}

pub(super) async fn update_saving_goal(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<SavingGoalInputView>,
) -> ApiResult<Json<SavingGoalView>> {
    with_ledger(&state, |conn| update_saving_goal_view(conn, id, input)).map(Json)
}

pub(super) async fn delete_saving_goal(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_saving_goal_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn save_pension_plan(
    State(state): State<AppState>,
    Path(member_id): Path<i64>,
    Json(input): Json<PensionPlanInputView>,
) -> ApiResult<Json<PensionPlanView>> {
    with_ledger(&state, |conn| {
        save_pension_plan_view(conn, member_id, input)
    })
    .map(Json)
}
