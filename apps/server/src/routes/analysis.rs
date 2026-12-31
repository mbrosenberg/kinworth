//! Returns, costs, and allocation of the depots.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use kinworth_app::{
    investment_analysis_view, parse_history_owner, save_allocation_targets_view,
    save_security_profile_view, AllocationTargetView, AllocationTargetsInputView,
    InvestmentAnalysisView, SecurityProfileInputView,
};
use serde::Deserialize;

use crate::error::ApiResult;

use super::{with_ledger, AppState};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AnalysisParams {
    owner_id: Option<String>,
    range: Option<String>,
}

pub(super) async fn load_analysis(
    State(state): State<AppState>,
    Query(query): Query<AnalysisParams>,
) -> ApiResult<Json<InvestmentAnalysisView>> {
    let owner_id = parse_history_owner(query.owner_id.as_deref())?;
    with_ledger(&state, |conn| {
        investment_analysis_view(conn, owner_id, query.range.as_deref())
    })
    .map(Json)
}

pub(super) async fn save_security_profile(
    State(state): State<AppState>,
    Path(isin): Path<String>,
    Json(input): Json<SecurityProfileInputView>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| {
        save_security_profile_view(conn, &isin, input)
    })?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn save_allocation_targets(
    State(state): State<AppState>,
    Json(input): Json<AllocationTargetsInputView>,
) -> ApiResult<Json<Vec<AllocationTargetView>>> {
    with_ledger(&state, |conn| save_allocation_targets_view(conn, input)).map(Json)
}
