//! Market prices, manual prices, tickers, and ISIN aliases.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use kinworth_app::{
    clear_manual_price_view, delete_isin_alias_view, list_isin_alias_views,
    refresh_prices_view_with, set_instrument_ticker_view, set_manual_price_view,
    upsert_isin_alias_view, CommandError, InstrumentTickerView, IsinAliasInput, IsinAliasView,
    ListingView, ManualPriceTarget, ManualPriceView, RefreshView,
};
use kinworth_core::{MarketHttp, RefreshMode, UreqHttp};

use crate::error::{ApiError, ApiResult};

use super::{blocking, with_ledger, with_refresh_ledger, AppState};

pub(super) async fn refresh_prices(State(state): State<AppState>) -> ApiResult<Json<RefreshView>> {
    let report = blocking("refresh task failed", move || {
        refresh_market(&state, RefreshMode::Explicit).map_err(ApiError::from)
    })
    .await?;
    Ok(Json(report))
}

pub(super) async fn set_manual_price(
    State(state): State<AppState>,
    Json(body): Json<ManualPriceView>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| set_manual_price_view(conn, body))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn clear_manual_price(
    State(state): State<AppState>,
    Query(target): Query<ManualPriceTarget>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| clear_manual_price_view(conn, target))?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn set_instrument_ticker(
    State(state): State<AppState>,
    Json(body): Json<InstrumentTickerView>,
) -> ApiResult<Json<ListingView>> {
    with_ledger(&state, |conn| set_instrument_ticker_view(conn, body)).map(Json)
}

pub(super) async fn list_isin_aliases(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<IsinAliasView>>> {
    with_ledger(&state, list_isin_alias_views).map(Json)
}

pub(super) async fn upsert_isin_alias(
    State(state): State<AppState>,
    Json(body): Json<IsinAliasInput>,
) -> ApiResult<Json<IsinAliasView>> {
    with_ledger(&state, |conn| upsert_isin_alias_view(conn, body)).map(Json)
}

pub(super) async fn delete_isin_alias(
    State(state): State<AppState>,
    Path(from_isin): Path<String>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_isin_alias_view(conn, &from_isin))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Run one market refresh on [`AppState::refresh_ledger`].
///
/// A refresh asks price and FX providers over the network and can take many
/// seconds. Every request handler shares the `ledger` connection, so running
/// the refresh there would stall the whole interface until the last provider
/// answered. On its own connection the refresh only holds SQLite's write lock
/// for each short cache write, and WAL mode lets handlers read meanwhile.
/// The refresh connection's mutex also keeps two refreshes from overlapping.
///
/// Blocks on the network. Call it off the async runtime.
pub fn refresh_market(state: &AppState, mode: RefreshMode) -> Result<RefreshView, CommandError> {
    refresh_market_with(state, &UreqHttp::new(), mode)
}

/// [`refresh_market`] with a caller-supplied HTTP client.
pub fn refresh_market_with(
    state: &AppState,
    http: &impl MarketHttp,
    mode: RefreshMode,
) -> Result<RefreshView, CommandError> {
    with_refresh_ledger(state, |conn| refresh_prices_view_with(conn, http, mode))
}
