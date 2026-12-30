//! Net worth and depot history.

use axum::extract::{FromRequest, Multipart, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::Json;
use kinworth_app::{
    import_history_csv_view, last_history_stamp_view, list_depot_history_view, list_history_view,
    list_wealth_history_view, parse_history_owner, record_snapshot_view_with,
    refresh_depot_history_view, CommandError, DepotHistoryRequest, NetWorthSnapshotView,
    SnapshotRequest, WealthHistoryView,
};
use kinworth_core::AuditAction;
use serde::{Deserialize, Serialize};

use crate::audit::{Client, Event};
use crate::error::{ApiError, ApiResult};

use super::{current_user, with_ledger, AppState, MAX_CSV_BYTES};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HistoryQuery {
    owner_id: Option<String>,
    owner: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DepotHistoryParams {
    owner_id: Option<String>,
    owner: Option<String>,
    category: Option<String>,
    account_id: Option<String>,
    account_key: Option<String>,
    range: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HistoryImportJson {
    csv: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct HistoryStatusView {
    auto_snapshot_enabled: bool,
    schedule_time: String,
    schedule_timezone: String,
    last_snapshot_date: Option<String>,
    last_snapshot_at: Option<String>,
    last_import_at: Option<String>,
}

fn depot_history_request(query: DepotHistoryParams) -> ApiResult<DepotHistoryRequest> {
    let owner_id = parse_history_owner(query.owner_id.as_deref().or(query.owner.as_deref()))?;
    let account_id = match query
        .account_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        None => None,
        Some(value) => Some(value.parse::<i64>().map_err(|_| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                format!("invalid depot account id '{value}'"),
            )
        })?),
    };
    Ok(DepotHistoryRequest {
        owner_id,
        category: query.category,
        account_id,
        account_key: query.account_key,
        range: query.range,
    })
}

pub(super) async fn list_depot_history(
    State(state): State<AppState>,
    Query(query): Query<DepotHistoryParams>,
) -> ApiResult<Json<kinworth_app::DepotHistoryView>> {
    let request = depot_history_request(query)?;
    with_ledger(&state, |conn| list_depot_history_view(conn, request)).map(Json)
}

pub(super) async fn refresh_depot_history(
    State(state): State<AppState>,
    Query(query): Query<DepotHistoryParams>,
) -> ApiResult<Json<kinworth_app::DepotHistoryView>> {
    let request = depot_history_request(query)?;
    let report = tokio::task::spawn_blocking(move || {
        if !state.vault.is_unlocked() {
            return Err(CommandError::new("locked", "the ledger is locked"));
        }
        let ledger = state
            .vault
            .refresh_ledger()
            .map_err(|err| CommandError::new("locked", err.to_string()))?;
        let conn = ledger
            .lock()
            .map_err(|_| CommandError::new("database", "refresh lock poisoned"))?;
        refresh_depot_history_view(&conn, &kinworth_core::UreqHttp::new(), request)
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("depot history refresh failed: {err}"),
        )
    })??;
    Ok(Json(report))
}

pub(super) async fn list_history(
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> ApiResult<Json<Vec<NetWorthSnapshotView>>> {
    let owner = parse_history_owner(query.owner_id.as_deref().or(query.owner.as_deref()))?;
    with_ledger(&state, |conn| list_history_view(conn, owner)).map(Json)
}

pub(super) async fn list_wealth_history(
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> ApiResult<Json<WealthHistoryView>> {
    let owner = parse_history_owner(query.owner_id.as_deref().or(query.owner.as_deref()))?;
    with_ledger(&state, |conn| list_wealth_history_view(conn, owner)).map(Json)
}

pub(super) async fn record_history_snapshot(
    State(state): State<AppState>,
    request: Request,
) -> ApiResult<Json<NetWorthSnapshotView>> {
    let bytes = axum::body::to_bytes(request.into_body(), MAX_CSV_BYTES)
        .await
        .map_err(|err| {
            ApiError::new(StatusCode::BAD_REQUEST, "invalid_request", err.to_string())
        })?;
    let body = if bytes.is_empty() {
        SnapshotRequest::default()
    } else {
        serde_json::from_slice(&bytes).map_err(|err| {
            ApiError::new(StatusCode::BAD_REQUEST, "invalid_request", err.to_string())
        })?
    };
    with_ledger(&state, |conn| record_snapshot_view_with(conn, body)).map(Json)
}

pub(super) async fn history_status(
    State(state): State<AppState>,
) -> ApiResult<Json<HistoryStatusView>> {
    let stamp = with_ledger(&state, last_history_stamp_view)?;
    Ok(Json(HistoryStatusView {
        auto_snapshot_enabled: state.runtime_snapshot().enabled,
        schedule_time: state.runtime_snapshot().time,
        schedule_timezone: state.runtime_snapshot().timezone,
        last_snapshot_date: stamp.last_snapshot_date,
        last_snapshot_at: stamp.last_snapshot_at,
        last_import_at: stamp.last_import_at,
    }))
}

pub(super) async fn import_history(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    request: Request,
) -> ApiResult<Json<kinworth_app::HistoryImportView>> {
    let user = current_user(&state, &headers)?;
    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let csv =
        if content_type.starts_with("multipart/form-data") {
            let mut multipart = Multipart::from_request(request, &state)
                .await
                .map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
                })?;
            let mut csv = String::new();
            while let Some(field) = multipart.next_field().await.map_err(|err| {
                ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
            })? {
                let name = field.name().unwrap_or("").to_string();
                if matches!(name.as_str(), "file" | "csv") {
                    csv = field.text().await.map_err(|err| {
                        ApiError::new(StatusCode::BAD_REQUEST, "unreadable_file", err.to_string())
                    })?;
                }
            }
            csv
        } else {
            let bytes = axum::body::to_bytes(request.into_body(), MAX_CSV_BYTES)
                .await
                .map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "unreadable_file", err.to_string())
                })?;
            if content_type.starts_with("text/") {
                String::from_utf8(bytes.to_vec()).map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
                })?
            } else {
                let payload: HistoryImportJson = serde_json::from_slice(&bytes).map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
                })?;
                payload.csv.unwrap_or_default()
            }
        };
    if csv.trim().is_empty() {
        return Err(CommandError::new("empty_path", "empty csv").into());
    }
    let report = with_ledger(&state, |conn| import_history_csv_view(conn, &csv))?;
    Event::new(AuditAction::HistoryImported)
        .via(client)
        .by(&user)
        .detail(format!(
            "imported={}, skipped={}",
            report.imported, report.skipped
        ))
        .record(&state);
    Ok(Json(report))
}
