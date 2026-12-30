//! Downloads of the ledger as CSV files, for every signed-in user.

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue};
use axum::response::{IntoResponse, Response};
use kinworth_app::CsvExport;
use serde::Deserialize;

use crate::error::ApiResult;

use super::{no_store, with_ledger, AppState};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TransactionsQuery {
    account_key: String,
}

pub(super) async fn export_transactions(
    State(state): State<AppState>,
    Query(query): Query<TransactionsQuery>,
) -> ApiResult<Response> {
    with_ledger(&state, |conn| {
        kinworth_app::export_transactions(conn, &query.account_key)
    })
    .map(download)
}

pub(super) async fn export_file(
    State(state): State<AppState>,
    Path(file): Path<String>,
) -> ApiResult<Response> {
    with_ledger(&state, |conn| kinworth_app::export_file(conn, &file)).map(download)
}

/// The file as an attachment that no cache keeps.
fn download(export: CsvExport) -> Response {
    let disposition = format!("attachment; filename=\"{}\"", export.file_name);
    let mut response = export.bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    no_store(&mut response);
    response
}
