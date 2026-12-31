//! Detail view for one security, cash, or crypto position.

use rusqlite::Connection;
use rust_decimal::Decimal;
use serde::Serialize;

use crate::crypto::get_crypto_holding;
use crate::currency::crypto_instrument_id;
use crate::decimal_util::canonical_decimal;
use crate::error::{Error, Result};
use crate::listings::get_listing;
use crate::pricing::{
    CachePolicy, CachingPricingService, NoopProvider, PortfolioValuation, ValuationGap,
};
use crate::storage::{list_positions, list_transactions, StoredTransaction};

/// Identifies one row in the unified assets table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionQuery {
    pub kind: String,
    pub account_key: String,
    pub instrument: String,
}

/// One ledger row shown in the position history.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PositionLedgerRow {
    pub trade_date: String,
    pub kind: String,
    pub quantity: Option<String>,
    pub price: String,
    pub fees: Option<String>,
    pub amount: String,
    pub currency: String,
}

/// Complete inspection payload for one position.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PositionDetail {
    pub kind: String,
    pub name: String,
    pub instrument: String,
    pub account_key: String,
    pub account_name: String,
    pub native_currency: String,
    pub quantity: String,
    /// Costs in `native_currency`. `None` when the ledger only knows them in
    /// another currency.
    pub avg_cost_native: Option<String>,
    pub avg_cost_base: Option<String>,
    pub cost_basis_native: Option<String>,
    pub cost_basis_base: Option<String>,
    pub price: Option<String>,
    pub price_date: Option<String>,
    pub price_source: Option<String>,
    pub fx_rate: Option<String>,
    pub fx_pair: Option<String>,
    pub market_value_native: Option<String>,
    pub market_value_base: Option<String>,
    pub unrealized_pnl: Option<String>,
    pub unrealized_pnl_pct: Option<String>,
    pub realized_pnl: Option<String>,
    pub dividends: Option<String>,
    pub portfolio_weight_pct: Option<String>,
    pub missing_price: bool,
    pub missing_fx: bool,
    /// A fill had no CHF value, so cost and unrealized figures are left empty.
    pub figures_incomplete: bool,
    pub editable: bool,
    pub ticker: Option<String>,
    pub listing_exchange: Option<String>,
    pub listing_currency: Option<String>,
    pub listing_source: Option<String>,
    pub transactions: Vec<PositionLedgerRow>,
}

/// Value one position and attach its ledger history when one exists.
pub fn get_position_detail(conn: &Connection, query: &PositionQuery) -> Result<PositionDetail> {
    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    let policy = CachePolicy::default();
    let valuation = engine.value_portfolio(conn, None, &policy)?;
    match query.kind.as_str() {
        "security" => security_detail(conn, query, &valuation),
        "cash" => cash_detail(query, &valuation),
        "crypto" => crypto_detail(conn, query, &valuation),
        "manual" => manual_detail(query, &valuation),
        _ => Err(Error::UnknownPositionKind(query.kind.clone())),
    }
}

fn security_detail(
    conn: &Connection,
    query: &PositionQuery,
    valuation: &PortfolioValuation,
) -> Result<PositionDetail> {
    let stored = list_positions(conn)?
        .into_iter()
        .find(|position| {
            position.account_label == query.account_key && position.isin == query.instrument
        })
        .ok_or_else(|| Error::UnknownSecurity(query.instrument.clone()))?;
    let valued = valuation
        .positions
        .iter()
        .find(|position| {
            position.account_label == query.account_key && position.isin == query.instrument
        })
        .ok_or_else(|| Error::UnknownSecurity(query.instrument.clone()))?;
    let native_currency = valued
        .price
        .as_ref()
        .map(|quote| quote.currency.clone())
        .unwrap_or_else(|| "CHF".to_string());
    let cost_basis_native = stored
        .known_cost_basis_chf()
        .filter(|_| native_currency == "CHF");
    let avg_cost_native = cost_basis_native.and_then(|cost| average(cost, stored.shares));
    let avg_cost_base = valued
        .cost_basis
        .and_then(|cost| average(cost, stored.shares));
    let aliases = crate::isin_alias::alias_map(conn)?;
    let canonical = crate::isin_alias::resolve_isin(&query.instrument, &aliases)
        .unwrap_or_else(|_| query.instrument.clone());
    let transactions = list_transactions(conn)?
        .into_iter()
        .filter(|row| {
            if row.account_label != query.account_key {
                return false;
            }
            let Some(isin) = row.isin.as_deref() else {
                return false;
            };
            crate::isin_alias::resolve_isin(isin, &aliases)
                .map(|resolved| resolved == canonical)
                .unwrap_or(isin == query.instrument)
        })
        .map(ledger_row)
        .collect();
    let listing = get_listing(conn, &stored.isin)?;
    Ok(PositionDetail {
        kind: "security".to_string(),
        name: stored.security_name,
        instrument: stored.isin,
        account_key: stored.account_label.clone(),
        account_name: stored.account_label,
        native_currency,
        quantity: canonical_decimal(stored.shares),
        avg_cost_native: avg_cost_native.map(canonical_decimal),
        avg_cost_base: avg_cost_base.map(canonical_decimal),
        cost_basis_native: cost_basis_native.map(canonical_decimal),
        cost_basis_base: valued.cost_basis.map(canonical_decimal),
        price: valued
            .price
            .as_ref()
            .map(|quote| canonical_decimal(quote.price)),
        price_date: valued
            .price
            .as_ref()
            .map(|quote| quote.as_of_date.to_string()),
        price_source: valued.price.as_ref().map(|quote| quote.source.clone()),
        fx_rate: valued
            .price_fx
            .as_ref()
            .map(|fx| canonical_decimal(fx.rate)),
        fx_pair: valued
            .price_fx
            .as_ref()
            .map(|fx| format!("{}/{}", fx.base_currency, fx.quote_currency)),
        market_value_native: valued.market_value_native.map(canonical_decimal),
        market_value_base: valued.market_value.map(canonical_decimal),
        unrealized_pnl: valued.unrealized_pnl.map(canonical_decimal),
        unrealized_pnl_pct: percent(valued.unrealized_pnl, valued.cost_basis),
        realized_pnl: convert_optional_chf(conn, stored.realized_pnl_chf, valuation)?,
        dividends: convert_optional_chf(conn, stored.dividends_chf, valuation)?,
        portfolio_weight_pct: percent(valued.market_value, valuation.assets_total),
        missing_price: matches!(valued.gap, Some(ValuationGap::MissingPrice { .. })),
        missing_fx: matches!(valued.gap, Some(ValuationGap::MissingFx { .. })),
        figures_incomplete: stored.figures_incomplete,
        editable: false,
        ticker: listing.as_ref().map(|row| row.symbol.clone()),
        listing_exchange: listing.as_ref().map(|row| row.exchange.clone()),
        listing_currency: listing.as_ref().map(|row| row.currency.clone()),
        listing_source: listing.as_ref().map(|row| row.source.clone()),
        transactions,
    })
}

fn cash_detail(query: &PositionQuery, valuation: &PortfolioValuation) -> Result<PositionDetail> {
    let line = valuation
        .cash
        .iter()
        .find(|line| line.account_label == query.account_key && line.currency == query.instrument)
        .ok_or_else(|| Error::UnknownAccount(query.account_key.clone()))?;
    Ok(PositionDetail {
        kind: "cash".to_string(),
        name: query.instrument.clone(),
        instrument: query.instrument.clone(),
        account_key: query.account_key.clone(),
        account_name: query.account_key.clone(),
        native_currency: query.instrument.clone(),
        quantity: canonical_decimal(line.amount_native),
        avg_cost_native: Some(canonical_decimal(line.amount_native)),
        avg_cost_base: line.amount_base.map(canonical_decimal),
        cost_basis_native: Some(canonical_decimal(line.amount_native)),
        cost_basis_base: line.amount_base.map(canonical_decimal),
        price: Some("1".to_string()),
        price_date: line
            .fx
            .as_ref()
            .and_then(|fx| fx.as_of_date.map(|date| date.to_string())),
        price_source: line.fx.as_ref().map(|fx| fx.source.clone()),
        fx_rate: line.fx.as_ref().map(|fx| canonical_decimal(fx.rate)),
        fx_pair: line
            .fx
            .as_ref()
            .map(|fx| format!("{}/{}", fx.base_currency, fx.quote_currency)),
        market_value_native: Some(canonical_decimal(line.amount_native)),
        market_value_base: line.amount_base.map(canonical_decimal),
        unrealized_pnl: Some("0".to_string()),
        unrealized_pnl_pct: Some("0".to_string()),
        realized_pnl: Some("0".to_string()),
        dividends: Some("0".to_string()),
        portfolio_weight_pct: percent(line.amount_base, valuation.assets_total),
        missing_price: false,
        missing_fx: line.gap.is_some(),
        figures_incomplete: false,
        editable: true,
        ticker: None,
        listing_exchange: None,
        listing_currency: None,
        listing_source: None,
        transactions: Vec::new(),
    })
}

fn crypto_detail(
    conn: &Connection,
    query: &PositionQuery,
    valuation: &PortfolioValuation,
) -> Result<PositionDetail> {
    let id: i64 = query
        .instrument
        .parse()
        .map_err(|_| Error::UnknownCrypto(0))?;
    let holding = get_crypto_holding(conn, id)?;
    let valued = valuation
        .crypto
        .iter()
        .find(|row| row.id == id)
        .ok_or(Error::UnknownCrypto(id))?;
    let native_currency = valued
        .price
        .as_ref()
        .map(|quote| quote.currency.clone())
        .or_else(|| holding.cost_currency.clone())
        .unwrap_or_else(|| "USD".to_string());
    let cost_is_native = holding.cost_currency.as_deref() == Some(native_currency.as_str());
    crypto_instrument_id(&holding.symbol)?;
    Ok(PositionDetail {
        kind: "crypto".to_string(),
        name: holding.name,
        instrument: holding.symbol.clone(),
        account_key: holding.account_key,
        account_name: holding.wallet_label,
        native_currency,
        quantity: canonical_decimal(holding.quantity),
        avg_cost_native: holding
            .avg_buy_price
            .filter(|_| cost_is_native)
            .map(canonical_decimal),
        avg_cost_base: valued
            .cost_basis
            .and_then(|cost| average(cost, holding.quantity))
            .map(canonical_decimal),
        cost_basis_native: valued
            .cost_basis_native
            .filter(|_| cost_is_native)
            .map(canonical_decimal),
        cost_basis_base: valued.cost_basis.map(canonical_decimal),
        price: valued
            .price
            .as_ref()
            .map(|quote| canonical_decimal(quote.price)),
        price_date: valued
            .price
            .as_ref()
            .map(|quote| quote.as_of_date.to_string()),
        price_source: valued.price.as_ref().map(|quote| quote.source.clone()),
        fx_rate: valued
            .price_fx
            .as_ref()
            .map(|fx| canonical_decimal(fx.rate)),
        fx_pair: valued
            .price_fx
            .as_ref()
            .map(|fx| format!("{}/{}", fx.base_currency, fx.quote_currency)),
        market_value_native: valued.market_value_native.map(canonical_decimal),
        market_value_base: valued.market_value.map(canonical_decimal),
        unrealized_pnl: valued.unrealized_pnl.map(canonical_decimal),
        unrealized_pnl_pct: percent(valued.unrealized_pnl, valued.cost_basis),
        realized_pnl: Some("0".to_string()),
        dividends: Some("0".to_string()),
        portfolio_weight_pct: percent(valued.market_value, valuation.assets_total),
        missing_price: matches!(valued.gap, Some(ValuationGap::MissingPrice { .. })),
        missing_fx: matches!(valued.gap, Some(ValuationGap::MissingFx { .. })),
        figures_incomplete: false,
        editable: true,
        ticker: Some(holding.symbol.clone()),
        listing_exchange: None,
        listing_currency: None,
        listing_source: None,
        transactions: Vec::new(),
    })
}

fn manual_detail(query: &PositionQuery, valuation: &PortfolioValuation) -> Result<PositionDetail> {
    let id: i64 = query
        .instrument
        .parse()
        .map_err(|_| Error::UnknownManual(0))?;
    let valued = valuation
        .manual
        .iter()
        .find(|row| row.id == id)
        .ok_or(Error::UnknownManual(id))?;
    Ok(PositionDetail {
        kind: "manual".to_string(),
        name: valued.name.clone(),
        instrument: valued.id.to_string(),
        account_key: format!("manual:{}", valued.id),
        account_name: valued.category.clone(),
        native_currency: valued.currency.clone(),
        quantity: "1".to_string(),
        avg_cost_native: Some(canonical_decimal(valued.amount_native)),
        avg_cost_base: valued.amount_base.map(canonical_decimal),
        cost_basis_native: Some(canonical_decimal(valued.amount_native)),
        cost_basis_base: valued.amount_base.map(canonical_decimal),
        price: Some(canonical_decimal(valued.amount_native)),
        price_date: Some(valued.updated_at.clone()),
        price_source: Some("manual".to_string()),
        fx_rate: valued.fx.as_ref().map(|fx| canonical_decimal(fx.rate)),
        fx_pair: valued
            .fx
            .as_ref()
            .map(|fx| format!("{}/{}", fx.base_currency, fx.quote_currency)),
        market_value_native: Some(canonical_decimal(if valued.is_liability {
            -valued.amount_native
        } else {
            valued.amount_native
        })),
        market_value_base: valued.signed_base.map(canonical_decimal),
        unrealized_pnl: Some("0".to_string()),
        unrealized_pnl_pct: Some("0".to_string()),
        realized_pnl: Some("0".to_string()),
        dividends: Some("0".to_string()),
        portfolio_weight_pct: percent(valued.signed_base, valuation.assets_total),
        missing_price: false,
        missing_fx: valued.gap.is_some(),
        figures_incomplete: false,
        editable: true,
        ticker: None,
        listing_exchange: None,
        listing_currency: None,
        listing_source: None,
        transactions: Vec::new(),
    })
}

fn ledger_row(row: StoredTransaction) -> PositionLedgerRow {
    PositionLedgerRow {
        trade_date: row.trade_date.to_string(),
        kind: row.kind.as_str().to_string(),
        quantity: row.shares.map(canonical_decimal),
        price: canonical_decimal(row.price),
        fees: row.fees.map(canonical_decimal),
        amount: canonical_decimal(row.amount),
        currency: row.currency,
    }
}

fn average(total: Decimal, quantity: Decimal) -> Option<Decimal> {
    if quantity.is_zero() {
        None
    } else {
        total.checked_div(quantity)
    }
}

fn percent(part: Option<Decimal>, whole: Option<Decimal>) -> Option<String> {
    let (Some(part), Some(whole)) = (part, whole) else {
        return None;
    };
    if whole.is_zero() {
        return None;
    }
    part.checked_mul(Decimal::from(100))
        .and_then(|scaled| scaled.checked_div(whole))
        .map(canonical_decimal)
}

fn convert_optional_chf(
    conn: &Connection,
    amount: Decimal,
    valuation: &PortfolioValuation,
) -> Result<Option<String>> {
    if amount.is_zero() {
        return Ok(Some("0".to_string()));
    }
    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    match engine.fx_rate(
        conn,
        "CHF",
        &valuation.base_currency,
        None,
        &CachePolicy::default(),
    ) {
        Ok(fx) => Ok(amount.checked_mul(fx.rate).map(canonical_decimal)),
        Err(Error::MissingFx { .. }) => Ok(None),
        Err(err) => Err(err),
    }
}
