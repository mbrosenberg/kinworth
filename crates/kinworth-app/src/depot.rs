//! JSON views for transaction-based depot history.

use kinworth_core::{
    canonical_decimal, list_depot_history, refresh_historical_market, Connection, DepotHistory,
    DepotHistoryFilter, DepotRange, Error, MarketHttp,
};
use serde::Serialize;

use crate::ledger::CommandError;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DepotHistoryView {
    pub range: String,
    pub category: String,
    pub account_id: Option<i64>,
    pub account_key: Option<String>,
    pub owner_id: Option<i64>,
    pub as_of: String,
    pub points: Vec<DepotHistoryPointView>,
    pub summary: DepotHistorySummaryView,
    pub coverage: DepotCoverageView,
    pub accounts: Vec<DepotAccountView>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DepotHistoryPointView {
    pub date: String,
    pub market_value_chf: String,
    pub invested_capital_chf: String,
    pub unrealized_pnl_chf: String,
    pub return_pct: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DepotHistorySummaryView {
    pub market_value_chf: String,
    pub invested_capital_chf: String,
    pub unrealized_pnl_chf: String,
    pub return_pct: String,
    pub realized_gain_chf: String,
    pub dividends_chf: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DepotCoverageView {
    pub historical_fetched: bool,
    pub market_series_count: u32,
    pub fallback_count: u32,
    pub fallback_positions: Vec<DepotFallbackView>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DepotFallbackView {
    pub isin: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DepotAccountView {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub category: String,
    pub owner_id: Option<i64>,
    pub institution: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotHistoryRequest {
    pub owner_id: Option<i64>,
    pub category: Option<String>,
    pub account_id: Option<i64>,
    pub account_key: Option<String>,
    pub range: Option<String>,
}

pub fn list_depot_history_view(
    conn: &Connection,
    request: DepotHistoryRequest,
) -> Result<DepotHistoryView, CommandError> {
    let filter = filter_from_request(request)?;
    let history = list_depot_history(conn, &filter).map_err(map_ledger)?;
    Ok(history_view(history))
}

/// Fetch missing historical closes and FX rates, then return the series from SQLite.
pub fn refresh_depot_history_view(
    conn: &Connection,
    http: &impl MarketHttp,
    request: DepotHistoryRequest,
) -> Result<DepotHistoryView, CommandError> {
    refresh_historical_market(conn, http).map_err(map_ledger)?;
    list_depot_history_view(conn, request)
}

fn filter_from_request(request: DepotHistoryRequest) -> Result<DepotHistoryFilter, CommandError> {
    let range = match request
        .range
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        None => DepotRange::OneYear,
        Some(value) => DepotRange::parse(value).ok_or_else(|| {
            CommandError::new(
                "invalid_request",
                format!("unknown depot history range '{value}'"),
            )
        })?,
    };
    let category = match request
        .category
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        None | Some("all") => None,
        Some(value) => {
            if !matches!(value, "free_assets" | "pillar3a" | "pillar2") {
                return Err(CommandError::new(
                    "invalid_request",
                    format!("unknown depot category '{value}'"),
                ));
            }
            Some(value.to_string())
        }
    };
    let account_key = request
        .account_key
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    Ok(DepotHistoryFilter {
        owner_id: request.owner_id,
        category,
        account_id: request.account_id,
        account_key,
        range,
    })
}

fn history_view(history: DepotHistory) -> DepotHistoryView {
    DepotHistoryView {
        range: history.range.as_str().to_string(),
        category: history.category.unwrap_or_else(|| "all".to_string()),
        account_id: history.account_id,
        account_key: history.account_key,
        owner_id: history.owner_id,
        as_of: history.as_of.to_string(),
        points: history
            .points
            .into_iter()
            .map(|point| DepotHistoryPointView {
                date: point.date.to_string(),
                market_value_chf: canonical_decimal(point.market_value_chf),
                invested_capital_chf: canonical_decimal(point.invested_capital_chf),
                unrealized_pnl_chf: canonical_decimal(point.unrealized_pnl_chf),
                return_pct: canonical_decimal(point.return_pct),
            })
            .collect(),
        summary: DepotHistorySummaryView {
            market_value_chf: canonical_decimal(history.summary.market_value_chf),
            invested_capital_chf: canonical_decimal(history.summary.invested_capital_chf),
            unrealized_pnl_chf: canonical_decimal(history.summary.unrealized_pnl_chf),
            return_pct: canonical_decimal(history.summary.return_pct),
            realized_gain_chf: canonical_decimal(history.summary.realized_gain_chf),
            dividends_chf: canonical_decimal(history.summary.dividends_chf),
        },
        coverage: DepotCoverageView {
            historical_fetched: history.coverage.historical_fetched,
            market_series_count: history.coverage.market_series_count,
            fallback_count: history.coverage.fallback_count,
            fallback_positions: history
                .coverage
                .fallback_positions
                .into_iter()
                .map(|position| DepotFallbackView {
                    isin: position.isin,
                    name: position.name,
                })
                .collect(),
        },
        accounts: history
            .accounts
            .into_iter()
            .map(|account| DepotAccountView {
                id: account.id,
                key: account.key,
                name: account.name,
                category: account.category,
                owner_id: account.owner_id,
                institution: account.institution,
            })
            .collect(),
    }
}

fn map_ledger(err: Error) -> CommandError {
    CommandError::from_ledger(err)
}
