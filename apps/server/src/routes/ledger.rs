//! Accounts, positions, imports, and the other records of the ledger.

use axum::extract::{FromRequest, Multipart, Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::Json;
use kinworth_app::{
    apply_account_cash, create_account_view, create_cash_account_view, create_crypto_view,
    create_family_member_view, create_institution_view, create_manual_item_view,
    delete_account_view, delete_cash_account_view, delete_cash_entry_view, delete_crypto_view,
    delete_family_member_view, delete_institution_view, delete_manual_item_view,
    delete_pillar2_entry_view, import_csv_bytes, list_account_views, list_crypto_views,
    list_family_member_views, list_institution_views, list_manual_item_views,
    list_pillar2_entry_views, load_dashboard, position_detail_view, preview_account_delete_view,
    preview_csv_bytes, preview_institution_delete_view, rename_cash_account_view,
    rename_family_member_view, rename_institution_view, set_account_owner_view,
    set_crypto_owner_view, update_account_view, update_crypto_view, update_manual_item_view,
    upsert_cash_entry_view, upsert_pillar2_entry_view, AccountInputView, AccountOwnerInput,
    AccountUpdateView, CashAccountView, CashLineView, CommandError, CryptoHoldingView,
    CryptoInputView, CryptoOwnerInput, Dashboard, DeleteImpactView, FamilyMemberInput,
    FamilyMemberView, ImportPreviewView, ImportReport, InstitutionInput, InstitutionView,
    LedgerAccountView, ManualItemInputView, ManualItemView, Pillar2EntryInput, Pillar2EntryView,
    PositionDetailView,
};
use kinworth_core::AuditAction;
use serde::Deserialize;

use crate::audit::{Client, Event};
use crate::error::{ApiError, ApiResult};

use super::{current_user, with_ledger, with_ledger_mut, AppState, MAX_CSV_BYTES};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PortfolioQuery {
    account_key: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PositionQueryParams {
    kind: String,
    account_key: String,
    instrument: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportJson {
    account_key: String,
    csv: Option<String>,
    filename: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct CashAccountBody {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CashBalanceBody {
    account_key: String,
    currency: String,
    amount: String,
}

pub(super) async fn portfolio(
    State(state): State<AppState>,
    Query(query): Query<PortfolioQuery>,
) -> ApiResult<Json<Dashboard>> {
    with_ledger(&state, |conn| load_dashboard(conn, query.account_key)).map(Json)
}

pub(super) async fn position_detail(
    State(state): State<AppState>,
    Query(query): Query<PositionQueryParams>,
) -> ApiResult<Json<PositionDetailView>> {
    position_detail_inner(state, query)
}

pub(super) async fn position_detail_post(
    State(state): State<AppState>,
    Json(query): Json<PositionQueryParams>,
) -> ApiResult<Json<PositionDetailView>> {
    position_detail_inner(state, query)
}

fn position_detail_inner(
    state: AppState,
    query: PositionQueryParams,
) -> ApiResult<Json<PositionDetailView>> {
    with_ledger(&state, |conn| {
        position_detail_view(conn, query.kind, query.account_key, query.instrument)
    })
    .map(Json)
}

struct ImportPayload {
    account_key: String,
    filename: Option<String>,
    csv: Vec<u8>,
}

async fn read_import_payload(state: &AppState, request: Request) -> ApiResult<ImportPayload> {
    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    if content_type.starts_with("multipart/form-data") {
        let mut multipart = Multipart::from_request(request, state)
            .await
            .map_err(|err| {
                ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
            })?;
        return read_import_multipart(&mut multipart).await;
    }
    let bytes = axum::body::to_bytes(request.into_body(), MAX_CSV_BYTES)
        .await
        .map_err(|err| {
            ApiError::new(StatusCode::BAD_REQUEST, "unreadable_file", err.to_string())
        })?;
    if content_type.starts_with("text/") {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_account",
            "account key is required",
        ));
    }
    let payload: ImportJson = serde_json::from_slice(&bytes)
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string()))?;
    let csv = payload.csv.unwrap_or_default();
    if csv.trim().is_empty() {
        return Err(CommandError::new("empty_path", "empty csv").into());
    }
    Ok(ImportPayload {
        account_key: payload.account_key,
        filename: payload.filename,
        csv: csv.into_bytes(),
    })
}

async fn read_import_multipart(multipart: &mut Multipart) -> ApiResult<ImportPayload> {
    let mut account_key = String::new();
    let mut filename = None;
    let mut csv = Vec::new();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|err| ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string()))?
    {
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "accountKey" | "account" | "account_key" => {
                account_key = field.text().await.map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
                })?;
            }
            "filename" => {
                filename = Some(field.text().await.map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
                })?);
            }
            "file" | "csv" => {
                if filename.is_none() {
                    filename = field.file_name().map(str::to_string);
                }
                csv = field
                    .bytes()
                    .await
                    .map_err(|err| {
                        ApiError::new(StatusCode::BAD_REQUEST, "unreadable_file", err.to_string())
                    })?
                    .to_vec();
            }
            _ => {}
        }
    }
    if csv.is_empty() {
        return Err(CommandError::new("empty_path", "empty csv").into());
    }
    Ok(ImportPayload {
        account_key,
        filename,
        csv,
    })
}

pub(super) async fn import_csv(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    request: Request,
) -> ApiResult<Json<ImportReport>> {
    let user = current_user(&state, &headers)?;
    let payload = read_import_payload(&state, request).await?;
    let report = with_ledger_mut(&state, |conn| {
        import_csv_bytes(
            conn,
            &payload.account_key,
            payload.filename.as_deref(),
            &payload.csv,
        )
    })?;
    Event::new(AuditAction::StatementImported)
        .via(client)
        .by(&user)
        .on_ledger_item(&report.account_key)
        .detail(format!(
            "imported={}, duplicates={}, skipped={}",
            report.inserted,
            report.duplicates_skipped,
            report.skipped_rows.len()
        ))
        .record(&state);
    Ok(Json(report))
}

pub(super) async fn preview_csv(
    State(state): State<AppState>,
    request: Request,
) -> ApiResult<Json<ImportPreviewView>> {
    let payload = read_import_payload(&state, request).await?;
    with_ledger(&state, |conn| {
        preview_csv_bytes(conn, &payload.account_key, &payload.csv)
    })
    .map(Json)
}

pub(super) async fn create_cash_account(
    State(state): State<AppState>,
    Json(body): Json<CashAccountBody>,
) -> ApiResult<Json<CashAccountView>> {
    with_ledger(&state, |conn| create_cash_account_view(conn, &body.name)).map(Json)
}

pub(super) async fn list_accounts(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<LedgerAccountView>>> {
    with_ledger(&state, list_account_views).map(Json)
}

pub(super) async fn create_account(
    State(state): State<AppState>,
    Json(body): Json<AccountInputView>,
) -> ApiResult<Json<LedgerAccountView>> {
    with_ledger(&state, |conn| create_account_view(conn, body)).map(Json)
}

pub(super) async fn update_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<AccountUpdateView>,
) -> ApiResult<Json<LedgerAccountView>> {
    with_ledger(&state, |conn| update_account_view(conn, &id, body)).map(Json)
}

pub(super) async fn delete_account(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<DeleteImpactView>> {
    let user = current_user(&state, &headers)?;
    let impact = with_ledger(&state, |conn| delete_account_view(conn, &id))?;
    record_deletion(&state, client, &user, &impact);
    Ok(Json(impact))
}

/// Record deleted accounts. An institution without accounts is no event.
fn record_deletion(
    state: &AppState,
    client: Client,
    user: &kinworth_core::User,
    impact: &DeleteImpactView,
) {
    if impact.account_count == 0 {
        return;
    }
    Event::new(AuditAction::AccountDeleted)
        .via(client)
        .by(user)
        .on_ledger_item(&impact.name)
        .detail(format!(
            "with={}, accounts={}, transactions={}",
            impact.kind, impact.account_count, impact.transaction_count
        ))
        .record(state);
}

pub(super) async fn preview_account_delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<DeleteImpactView>> {
    with_ledger(&state, |conn| preview_account_delete_view(conn, &id)).map(Json)
}

pub(super) async fn list_pillar2_entries(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<Pillar2EntryView>>> {
    with_ledger(&state, |conn| list_pillar2_entry_views(conn, &id)).map(Json)
}

pub(super) async fn create_pillar2_entry(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Pillar2EntryInput>,
) -> ApiResult<Json<Pillar2EntryView>> {
    let year = body.year.ok_or_else(|| {
        ApiError::new(
            axum::http::StatusCode::BAD_REQUEST,
            "invalid_pillar2",
            "year is required",
        )
    })?;
    with_ledger(&state, |conn| {
        upsert_pillar2_entry_view(conn, &id, year, &body.value_chf)
    })
    .map(Json)
}

pub(super) async fn upsert_pillar2_entry(
    State(state): State<AppState>,
    Path((id, year)): Path<(String, i32)>,
    Json(body): Json<Pillar2EntryInput>,
) -> ApiResult<Json<Pillar2EntryView>> {
    with_ledger(&state, |conn| {
        upsert_pillar2_entry_view(conn, &id, year, &body.value_chf)
    })
    .map(Json)
}

pub(super) async fn delete_pillar2_entry(
    State(state): State<AppState>,
    Path((id, year)): Path<(String, i32)>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_pillar2_entry_view(conn, &id, year))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub(super) struct CashEntryBody {
    amount: String,
}

pub(super) async fn upsert_cash_entry(
    State(state): State<AppState>,
    Path((id, currency, valid_from)): Path<(String, String, String)>,
    Json(body): Json<CashEntryBody>,
) -> ApiResult<Json<CashLineView>> {
    with_ledger(&state, |conn| {
        upsert_cash_entry_view(conn, &id, &currency, &valid_from, &body.amount)
    })
    .map(Json)
}

pub(super) async fn delete_cash_entry(
    State(state): State<AppState>,
    Path((id, currency, valid_from)): Path<(String, String, String)>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| {
        delete_cash_entry_view(conn, &id, &currency, &valid_from)
    })?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn list_institutions(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<InstitutionView>>> {
    with_ledger(&state, list_institution_views).map(Json)
}

pub(super) async fn create_institution(
    State(state): State<AppState>,
    Json(body): Json<InstitutionInput>,
) -> ApiResult<Json<InstitutionView>> {
    with_ledger(&state, |conn| create_institution_view(conn, &body.name)).map(Json)
}

pub(super) async fn rename_institution(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<InstitutionInput>,
) -> ApiResult<Json<InstitutionView>> {
    with_ledger(&state, |conn| rename_institution_view(conn, id, &body.name)).map(Json)
}

pub(super) async fn preview_institution_delete(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<DeleteImpactView>> {
    with_ledger(&state, |conn| preview_institution_delete_view(conn, id)).map(Json)
}

pub(super) async fn delete_institution(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<DeleteImpactView>> {
    let user = current_user(&state, &headers)?;
    let impact = with_ledger(&state, |conn| delete_institution_view(conn, id))?;
    record_deletion(&state, client, &user, &impact);
    Ok(Json(impact))
}

pub(super) async fn rename_cash_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CashAccountBody>,
) -> ApiResult<Json<CashAccountView>> {
    with_ledger(&state, |conn| {
        rename_cash_account_view(conn, &id, &body.name)
    })
    .map(Json)
}

pub(super) async fn delete_cash_account(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers)?;
    let impact = with_ledger(&state, |conn| {
        let impact = preview_account_delete_view(conn, &id)?;
        delete_cash_account_view(conn, &id)?;
        Ok(impact)
    })?;
    record_deletion(&state, client, &user, &impact);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn set_cash_balance(
    State(state): State<AppState>,
    Json(body): Json<CashBalanceBody>,
) -> ApiResult<Json<CashLineView>> {
    with_ledger(&state, |conn| {
        apply_account_cash(conn, &body.account_key, &body.currency, &body.amount)
    })
    .map(Json)
}

pub(super) async fn list_crypto(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<CryptoHoldingView>>> {
    with_ledger(&state, list_crypto_views).map(Json)
}

pub(super) async fn create_crypto(
    State(state): State<AppState>,
    Json(input): Json<CryptoInputView>,
) -> ApiResult<Json<CryptoHoldingView>> {
    with_ledger(&state, |conn| create_crypto_view(conn, input)).map(Json)
}

pub(super) async fn update_crypto(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<CryptoInputView>,
) -> ApiResult<Json<CryptoHoldingView>> {
    with_ledger(&state, |conn| update_crypto_view(conn, id, input)).map(Json)
}

pub(super) async fn delete_crypto(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_crypto_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn list_family_members(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<FamilyMemberView>>> {
    with_ledger(&state, list_family_member_views).map(Json)
}

pub(super) async fn create_family_member(
    State(state): State<AppState>,
    Json(body): Json<FamilyMemberInput>,
) -> ApiResult<Json<FamilyMemberView>> {
    with_ledger(&state, |conn| create_family_member_view(conn, &body.name)).map(Json)
}

pub(super) async fn rename_family_member(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<FamilyMemberInput>,
) -> ApiResult<Json<FamilyMemberView>> {
    with_ledger(&state, |conn| {
        rename_family_member_view(conn, id, &body.name)
    })
    .map(Json)
}

pub(super) async fn delete_family_member(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_family_member_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn list_manual_items(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<ManualItemView>>> {
    with_ledger(&state, list_manual_item_views).map(Json)
}

pub(super) async fn create_manual_item(
    State(state): State<AppState>,
    Json(input): Json<ManualItemInputView>,
) -> ApiResult<Json<ManualItemView>> {
    with_ledger(&state, |conn| create_manual_item_view(conn, input)).map(Json)
}

pub(super) async fn update_manual_item(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<ManualItemInputView>,
) -> ApiResult<Json<ManualItemView>> {
    with_ledger(&state, |conn| update_manual_item_view(conn, id, input)).map(Json)
}

pub(super) async fn delete_manual_item(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_manual_item_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn set_account_owner(
    State(state): State<AppState>,
    Json(body): Json<AccountOwnerInput>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| {
        set_account_owner_view(conn, &body.account_key, body.owner_id)
    })?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn set_crypto_owner(
    State(state): State<AppState>,
    Json(body): Json<CryptoOwnerInput>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| {
        set_crypto_owner_view(conn, body.id, body.owner_id)
    })?;
    Ok(StatusCode::NO_CONTENT)
}
