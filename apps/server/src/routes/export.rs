//! Downloads of the ledger as CSV files, for every signed-in user.

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use kinworth_app::CsvExport;
use kinworth_core::AuditAction;
use serde::Deserialize;

use crate::audit::{Client, Event};
use crate::error::ApiResult;

use super::{current_user, no_store, with_ledger, AppState};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TransactionsQuery {
    account_key: String,
}

pub(super) async fn export_transactions(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Query(query): Query<TransactionsQuery>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers)?;
    let export = with_ledger(&state, |conn| {
        kinworth_app::export_transactions(conn, &query.account_key)
    })?;
    Event::new(AuditAction::DataExported)
        .via(client)
        .by(&user)
        .on_ledger_item(&query.account_key)
        .detail("file=transactions")
        .record(&state);
    Ok(download(export))
}

pub(super) async fn export_file(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Path(file): Path<String>,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers)?;
    let export = with_ledger(&state, |conn| kinworth_app::export_file(conn, &file))?;
    Event::new(AuditAction::DataExported)
        .via(client)
        .by(&user)
        .detail(format!("file={file}"))
        .record(&state);
    Ok(download(export))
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
