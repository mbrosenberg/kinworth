//! View of the ledger for the dashboard.
//!
//! Market value, cost, cash, and unrealized profit and loss come from
//! `value_portfolio` in CHF. A missing price or FX
//! rate stays empty on that row. Totals sum the valued remainder. Cost basis
//! is never copied into the price field.
//!
//! Net worth is the exception to the valued remainder: it stays empty while
//! any liability in scope has no CHF value, so a debt is never left out of it.

use std::collections::HashMap;

use kinworth_core::{
    canonical_decimal, latest_fx_date, latest_pillar2_values, latest_price_date, list_account_cash,
    list_account_cash_history, list_all_pillar2_entries, list_crypto_holdings, list_family_members,
    list_institutions, list_ledger_accounts, list_positions, market_freshness, portfolio_summary,
    AccountSummary, CachePolicy, CachingPricingService, Connection, CryptoValuation, Error,
    FamilyMember, ManualValuation, NoopProvider, Pillar2AnnualEntry, PortfolioSummary,
    PortfolioValuation, PositionValuation, StoredPosition, TransactionKind, ValuationGap,
    CATEGORY_FREE_ASSETS, CATEGORY_PILLAR3A, CRYPTO_ACCOUNT_KIND,
};
use rust_decimal::Decimal;
use serde::Serialize;

#[derive(Debug)]
pub enum SnapshotError {
    InvalidAccount,
    Ledger(Error),
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub scope: Option<String>,
    pub headline: Headline,
    pub accounts: Vec<AccountSnapshot>,
    pub holdings: Vec<HoldingRow>,
    pub crypto: Vec<CryptoRow>,
    pub manuals: Vec<ManualRow>,
    pub family_members: Vec<FamilyMemberView>,
    pub institutions: Vec<InstitutionSnapshot>,
    pub owners: Vec<OwnerBreakdown>,
    pub unpriced_open_count: u64,
    pub unpriced_position_count: u64,
    pub missing_price_count: u64,
    pub missing_fx_count: u64,
    pub has_transactions: bool,
    pub last_market_refresh_at: Option<String>,
    pub cached_quote_count: u64,
    pub fallback_quote_count: u64,
    pub missing_historical_count: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Headline {
    pub cash_balance_chf: String,
    pub invested_cost: Option<String>,
    pub cash_plus_cost: Option<String>,
    pub market_value: Option<String>,
    pub unrealized_pnl: Option<String>,
    pub portfolio_value: Option<String>,
    pub realized_pnl: Option<String>,
    pub dividends: Option<String>,
    pub interest: Option<String>,
    pub buys: Option<String>,
    pub sells: Option<String>,
    pub transaction_count: u64,
    pub fx_count: u64,
    pub prices_complete: bool,
    pub figures_incomplete: bool,
    pub base_currency: String,
    pub cash_lines: Vec<CashLineSnapshot>,
    pub cash_total_base: Option<String>,
    pub prices_as_of: Option<String>,
    pub fx_as_of: Option<String>,
    pub missing_fx: bool,
    pub manual_assets_total: Option<String>,
    pub liabilities_total: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CashLineSnapshot {
    pub currency: String,
    pub amount: String,
    pub amount_base: Option<String>,
    pub updated_at: String,
    pub missing_fx: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstitutionSnapshot {
    pub id: i64,
    pub name: String,
    pub sort_order: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AccountSnapshot {
    pub key: String,
    pub kind: String,
    pub name: String,
    pub cash_balance_chf: String,
    pub cash_updated_at: Option<String>,
    pub invested_cost: Option<String>,
    pub market_value: Option<String>,
    pub unrealized_pnl: Option<String>,
    pub realized_pnl: Option<String>,
    pub dividends: Option<String>,
    pub interest: Option<String>,
    pub transaction_count: u64,
    pub prices_complete: bool,
    pub unpriced_position_count: u64,
    pub cash_lines: Vec<CashLineSnapshot>,
    pub cash_total_base: Option<String>,
    pub owner_id: Option<i64>,
    pub institution: Option<String>,
    pub category: String,
    pub institution_id: Option<i64>,
    pub latest_pillar2_year: Option<i32>,
    pub pillar2_entries: Vec<Pillar2EntrySnapshot>,
    /// Dated balances, oldest first per currency.
    pub cash_history: Vec<CashEntrySnapshot>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CashEntrySnapshot {
    pub currency: String,
    pub valid_from: String,
    pub amount: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Pillar2EntrySnapshot {
    pub year: i32,
    pub value_chf: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HoldingRow {
    pub account_key: String,
    pub isin: String,
    pub security_name: String,
    pub shares: String,
    pub cost_basis_chf: String,
    pub cost_basis: Option<String>,
    pub realized_pnl_chf: String,
    pub realized_pnl: Option<String>,
    pub dividends_chf: String,
    pub dividends: Option<String>,
    pub figures_incomplete: bool,
    pub closed: bool,
    pub price: Option<String>,
    pub price_currency: Option<String>,
    pub price_as_of: Option<String>,
    pub price_source: Option<String>,
    pub market_value: Option<String>,
    pub unrealized_pnl: Option<String>,
    pub missing_price: bool,
    pub missing_fx: bool,
    pub owner_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CryptoRow {
    pub id: i64,
    pub symbol: String,
    pub name: String,
    pub wallet_label: String,
    pub account_key: String,
    pub quantity: String,
    pub avg_buy_price: Option<String>,
    pub cost_currency: Option<String>,
    pub cost_basis: Option<String>,
    pub price: Option<String>,
    pub price_currency: Option<String>,
    pub price_as_of: Option<String>,
    pub price_source: Option<String>,
    pub market_value: Option<String>,
    pub unrealized_pnl: Option<String>,
    pub missing_price: bool,
    pub missing_fx: bool,
    pub owner_id: Option<i64>,
    pub institution: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ManualRow {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub is_liability: bool,
    pub amount: String,
    pub currency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub institution: Option<String>,
    pub amount_base: Option<String>,
    pub signed_base: Option<String>,
    pub missing_fx: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FamilyMemberView {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub sort_order: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OwnerBreakdown {
    pub owner_id: i64,
    pub name: String,
    pub kind: String,
    pub net_worth: Option<String>,
    pub share_pct: Option<String>,
}

#[derive(Debug, Clone)]
struct Marked {
    row: HoldingRow,
    open: bool,
    long_cost: Option<Decimal>,
    market: Option<Decimal>,
    unrealized: Option<Decimal>,
    realized: Option<Decimal>,
    figures_incomplete: bool,
}

#[derive(Debug, Clone, Copy)]
struct Rollup {
    invested: Option<Decimal>,
    realized: Option<Decimal>,
    market: Option<Decimal>,
    unrealized: Option<Decimal>,
    unpriced_open: u64,
    figures_incomplete: bool,
}

/// `scope` is `None` for the combined book, or one stored account key.
pub fn build_dashboard(conn: &Connection, scope: Option<&str>) -> Result<Dashboard, SnapshotError> {
    if let Some(key) = scope {
        let exists = list_ledger_accounts(conn)
            .map_err(SnapshotError::Ledger)?
            .iter()
            .any(|account| account.label == key);
        if !exists {
            return Err(SnapshotError::InvalidAccount);
        }
    }
    let summary = portfolio_summary(conn).map_err(SnapshotError::Ledger)?;
    let stored_positions = list_positions(conn).map_err(SnapshotError::Ledger)?;
    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    let policy = CachePolicy::default();
    let valuation = engine
        .value_portfolio(conn, None, &policy)
        .map_err(SnapshotError::Ledger)?;
    let chf_fx = chf_to_base(conn, &engine, &valuation.base_currency, &policy)
        .map_err(SnapshotError::Ledger)?;
    let stored_by_key: HashMap<(String, String), &StoredPosition> = stored_positions
        .iter()
        .map(|position| {
            (
                (position.account_label.clone(), position.isin.clone()),
                position,
            )
        })
        .collect();
    let marked = valuation
        .positions
        .iter()
        .map(|position| {
            let stored = stored_by_key
                .get(&(position.account_label.clone(), position.isin.clone()))
                .copied();
            mark_holding(position, stored, chf_fx)
        })
        .collect::<Vec<_>>();

    let ledger_accounts = list_ledger_accounts(conn).map_err(SnapshotError::Ledger)?;
    let mut keys: Vec<String> = ledger_accounts
        .iter()
        .map(|account| account.label.clone())
        .collect();
    for account in &summary.accounts {
        if !keys.iter().any(|key| key == &account.label) {
            keys.push(account.label.clone());
        }
    }

    let stored_cash = list_account_cash(conn, None).map_err(SnapshotError::Ledger)?;
    let pillar2_latest = latest_pillar2_values(conn).map_err(SnapshotError::Ledger)?;
    let pillar2_entries = list_all_pillar2_entries(conn).map_err(SnapshotError::Ledger)?;
    let cash_history = list_account_cash_history(conn).map_err(SnapshotError::Ledger)?;
    let stored_crypto = list_crypto_holdings(conn).map_err(SnapshotError::Ledger)?;
    let members = list_family_members(conn).map_err(SnapshotError::Ledger)?;
    let crypto_owner: HashMap<i64, Option<i64>> = stored_crypto
        .iter()
        .map(|holding| (holding.id, holding.owner_id))
        .collect();
    let crypto_institution: HashMap<i64, Option<String>> = stored_crypto
        .iter()
        .map(|holding| (holding.id, holding.institution.clone()))
        .collect();
    let crypto_rows = valuation
        .crypto
        .iter()
        .map(|holding| {
            crypto_row(
                holding,
                crypto_owner.get(&holding.id).copied().flatten(),
                crypto_institution.get(&holding.id).cloned().flatten(),
            )
        })
        .collect::<Vec<_>>();
    let accounts = keys
        .iter()
        .map(|key| {
            let ledger = ledger_accounts.iter().find(|account| account.label == *key);
            let kind = ledger
                .map(|account| account.kind.as_str())
                .unwrap_or("broker");
            let name = ledger
                .map(|account| account.display_name.as_str())
                .unwrap_or(key);
            let owner_id = ledger.and_then(|account| account.owner_id);
            let institution = ledger.and_then(|account| account.institution.clone());
            let institution_id = ledger.and_then(|account| account.institution_id);
            if kind == CRYPTO_ACCOUNT_KIND {
                return crypto_wallet_snapshot(CryptoWalletInput {
                    key,
                    name,
                    holdings: &valuation.crypto,
                    owner_id,
                    institution,
                    institution_id,
                });
            }
            account_snapshot(AccountSnapshotInput {
                key,
                kind,
                name,
                summary: &summary,
                marked: &marked,
                valuation: &valuation,
                stored_cash: &stored_cash,
                chf_fx,
                owner_id,
                institution,
                institution_id,
                category: ledger
                    .map(|account| account.category.clone())
                    .unwrap_or_else(|| {
                        if *key == "3a" {
                            CATEGORY_PILLAR3A.to_string()
                        } else {
                            CATEGORY_FREE_ASSETS.to_string()
                        }
                    }),
                latest_pillar2_year: pillar2_latest.get(key).map(|latest| latest.year),
                pillar2_entries: pillar2_entries
                    .iter()
                    .filter(|entry| entry.account_label == *key)
                    .map(pillar2_entry_snapshot)
                    .collect(),
                pillar2_updated_at: pillar2_latest
                    .get(key)
                    .map(|latest| latest.updated_at.clone()),
                pillar2_value: pillar2_latest
                    .get(key)
                    .map(|latest| canonical_decimal(latest.value_chf)),
                cash_history: cash_history
                    .iter()
                    .filter(|entry| entry.account_label == *key)
                    .map(|entry| CashEntrySnapshot {
                        currency: entry.currency.clone(),
                        valid_from: entry.valid_from.to_string(),
                        amount: canonical_decimal(entry.amount),
                    })
                    .collect(),
            })
        })
        .collect::<Vec<_>>();

    let in_scope: Vec<&Marked> = marked
        .iter()
        .filter(|holding| scope.is_none_or(|key| holding.row.account_key == key))
        .collect();
    let mut rollup = rollup(in_scope.iter().copied());
    if scope.is_none() {
        rollup = add_crypto_rollup(rollup, &valuation);
    }
    let flows = summary_for(&summary, scope);
    let prices_as_of = latest_price_date(conn)
        .map_err(SnapshotError::Ledger)?
        .map(|date| date.to_string());
    let fx_as_of = latest_fx_date(conn)
        .map_err(SnapshotError::Ledger)?
        .map(|date| date.to_string());
    let headline = headline_from(HeadlineInput {
        flows: &flows,
        rollup,
        scope,
        valuation: &valuation,
        stored_cash: &stored_cash,
        chf_fx,
        prices_as_of,
        fx_as_of,
    });
    let mut holdings: Vec<HoldingRow> = in_scope
        .into_iter()
        .map(|holding| {
            let mut row = holding.row.clone();
            row.owner_id = ledger_accounts
                .iter()
                .find(|account| account.label == row.account_key)
                .and_then(|account| account.owner_id);
            row
        })
        .collect();
    holdings.sort_by(|left, right| {
        right
            .closed
            .cmp(&left.closed)
            .then(left.security_name.cmp(&right.security_name))
            .then(left.account_key.cmp(&right.account_key))
            .then(left.isin.cmp(&right.isin))
    });

    let has_transactions = summary
        .accounts
        .iter()
        .any(|account| account.by_kind.values().any(|totals| totals.count > 0));
    let owners = owner_breakdown(&members, &accounts, &valuation, &crypto_rows, scope);
    let freshness = market_freshness(conn).map_err(SnapshotError::Ledger)?;

    Ok(Dashboard {
        scope: scope.map(str::to_string),
        headline,
        accounts,
        holdings,
        crypto: if scope.is_none() {
            crypto_rows
        } else {
            Vec::new()
        },
        manuals: if scope.is_none() {
            valuation.manual.iter().map(manual_row).collect()
        } else {
            Vec::new()
        },
        family_members: members.iter().map(member_view).collect(),
        institutions: list_institutions(conn)
            .map_err(SnapshotError::Ledger)?
            .into_iter()
            .map(|institution| InstitutionSnapshot {
                id: institution.id,
                name: institution.name,
                sort_order: institution.sort_order,
            })
            .collect(),
        owners,
        unpriced_open_count: rollup.unpriced_open,
        unpriced_position_count: rollup.unpriced_open,
        missing_price_count: valuation.missing_price_count,
        missing_fx_count: valuation.missing_fx_count,
        has_transactions,
        last_market_refresh_at: freshness.last_market_refresh_at,
        cached_quote_count: freshness.cached_quote_count,
        fallback_quote_count: freshness.fallback_quote_count,
        missing_historical_count: freshness.missing_historical_count,
    })
}

struct AccountSnapshotInput<'a> {
    key: &'a str,
    kind: &'a str,
    name: &'a str,
    summary: &'a PortfolioSummary,
    marked: &'a [Marked],
    valuation: &'a PortfolioValuation,
    stored_cash: &'a [kinworth_core::AccountCashBalance],
    chf_fx: Option<Decimal>,
    owner_id: Option<i64>,
    institution: Option<String>,
    institution_id: Option<i64>,
    category: String,
    latest_pillar2_year: Option<i32>,
    pillar2_entries: Vec<Pillar2EntrySnapshot>,
    pillar2_updated_at: Option<String>,
    pillar2_value: Option<String>,
    cash_history: Vec<CashEntrySnapshot>,
}

fn account_snapshot(input: AccountSnapshotInput<'_>) -> AccountSnapshot {
    let AccountSnapshotInput {
        key,
        kind,
        name,
        summary,
        marked,
        valuation,
        stored_cash,
        chf_fx,
        owner_id,
        institution,
        institution_id,
        category,
        latest_pillar2_year,
        pillar2_entries,
        pillar2_updated_at,
        pillar2_value,
        cash_history,
    } = input;
    let flows = summary.accounts.iter().find(|account| account.label == key);
    let cash = flows
        .map(|account| account.cash_balance_chf)
        .unwrap_or(Decimal::ZERO);
    let own: Vec<&Marked> = marked
        .iter()
        .filter(|holding| holding.row.account_key == key)
        .collect();
    let rollup = rollup(own.into_iter());
    let empty = AccountSummary::empty(key);
    let flows = flows.unwrap_or(&empty);
    AccountSnapshot {
        key: key.to_string(),
        kind: kind.to_string(),
        name: name.to_string(),
        cash_balance_chf: pillar2_value.clone().unwrap_or_else(|| money(cash)),
        cash_updated_at: pillar2_updated_at.clone().or_else(|| {
            stored_cash
                .iter()
                .filter(|row| row.account_label == key)
                .map(|row| row.updated_at.as_str())
                .max()
                .map(str::to_string)
        }),
        invested_cost: rollup.invested.map(money),
        market_value: rollup.market.map(money),
        unrealized_pnl: rollup.unrealized.map(money),
        realized_pnl: rollup.realized.map(money),
        dividends: convert_chf(kind_amount(flows, TransactionKind::Dividend), chf_fx).map(money),
        interest: convert_chf(kind_amount(flows, TransactionKind::Interest), chf_fx).map(money),
        transaction_count: transaction_count(flows),
        prices_complete: rollup.unpriced_open == 0,
        unpriced_position_count: rollup.unpriced_open,
        cash_lines: cash_lines_for(key, valuation, stored_cash),
        cash_total_base: valuation
            .account_cash
            .iter()
            .find(|account| account.account_label == key)
            .and_then(|account| account.total_base)
            .map(money),
        owner_id,
        institution,
        institution_id,
        category,
        latest_pillar2_year,
        pillar2_entries,
        cash_history,
    }
}

fn pillar2_entry_snapshot(entry: &Pillar2AnnualEntry) -> Pillar2EntrySnapshot {
    Pillar2EntrySnapshot {
        year: entry.year,
        value_chf: canonical_decimal(entry.value_chf),
        updated_at: entry.updated_at.clone(),
    }
}

struct HeadlineInput<'a> {
    flows: &'a AccountSummary,
    rollup: Rollup,
    scope: Option<&'a str>,
    valuation: &'a PortfolioValuation,
    stored_cash: &'a [kinworth_core::AccountCashBalance],
    chf_fx: Option<Decimal>,
    prices_as_of: Option<String>,
    fx_as_of: Option<String>,
}

fn headline_from(input: HeadlineInput<'_>) -> Headline {
    let HeadlineInput {
        flows,
        rollup,
        scope,
        valuation,
        stored_cash,
        chf_fx,
        prices_as_of,
        fx_as_of,
    } = input;
    let cash = flows.cash_balance_chf;
    let cash_total = scoped_cash_total(scope, valuation);
    let market = rollup.market;
    let portfolio_value = if scope.is_none() {
        valuation.portfolio_total
    } else {
        match (market, cash_total) {
            (Some(market), Some(cash_total)) => Some(market + cash_total),
            (Some(market), None) => Some(market),
            (None, Some(cash_total)) => Some(cash_total),
            (None, None) => None,
        }
    };
    let cash_plus_cost = match (cash_total, rollup.invested) {
        (Some(cash_total), Some(invested)) => Some(cash_total + invested),
        _ => None,
    };
    Headline {
        cash_balance_chf: money(cash),
        invested_cost: rollup.invested.map(money),
        cash_plus_cost: cash_plus_cost.map(money),
        market_value: market.map(money),
        unrealized_pnl: rollup.unrealized.map(money),
        portfolio_value: portfolio_value.map(money),
        realized_pnl: rollup.realized.map(money),
        dividends: convert_chf(kind_amount(flows, TransactionKind::Dividend), chf_fx).map(money),
        interest: convert_chf(kind_amount(flows, TransactionKind::Interest), chf_fx).map(money),
        buys: convert_chf(kind_amount(flows, TransactionKind::Buy), chf_fx).map(money),
        sells: convert_chf(kind_amount(flows, TransactionKind::Sell), chf_fx).map(money),
        transaction_count: transaction_count(flows),
        fx_count: flows
            .by_kind
            .get(&TransactionKind::Fx)
            .map(|totals| totals.count)
            .unwrap_or(0),
        prices_complete: rollup.unpriced_open == 0,
        figures_incomplete: rollup.figures_incomplete,
        base_currency: valuation.base_currency.clone(),
        cash_lines: cash_lines_for_scope(scope, valuation, stored_cash),
        cash_total_base: cash_total.map(money),
        prices_as_of,
        fx_as_of,
        missing_fx: chf_fx.is_none()
            || valuation.cash.iter().any(|line| {
                scope.is_none_or(|key| line.account_label == key) && line.gap.is_some()
            })
            || valuation.positions.iter().any(|position| {
                scope.is_none_or(|key| position.account_label == key)
                    && matches!(position.gap, Some(ValuationGap::MissingFx { .. }))
            })
            || (scope.is_none()
                && valuation
                    .crypto
                    .iter()
                    .any(|holding| matches!(holding.gap, Some(ValuationGap::MissingFx { .. }))))
            || (scope.is_none()
                && valuation
                    .manual
                    .iter()
                    .any(|item| matches!(item.gap, Some(ValuationGap::MissingFx { .. })))),
        manual_assets_total: if scope.is_none() {
            valuation.manual_assets_total.map(money)
        } else {
            Some("0".to_string())
        },
        liabilities_total: if scope.is_none() {
            valuation.liabilities_total.map(money)
        } else {
            Some("0".to_string())
        },
    }
}

fn add_crypto_rollup(mut rollup: Rollup, valuation: &PortfolioValuation) -> Rollup {
    let mut crypto_market = Decimal::ZERO;
    let mut crypto_valued = 0u64;
    for holding in &valuation.crypto {
        if let Some(market) = holding.market_value {
            crypto_market += market;
            crypto_valued += 1;
        } else {
            rollup.unpriced_open += 1;
        }
        if holding.cost_basis.is_some() {
            if let Some(unrealized) = holding.unrealized_pnl {
                rollup.unrealized = Some(rollup.unrealized.unwrap_or(Decimal::ZERO) + unrealized);
            }
            rollup.invested = add_opt(rollup.invested, holding.cost_basis);
        }
    }
    if crypto_valued > 0 {
        rollup.market = Some(rollup.market.unwrap_or(Decimal::ZERO) + crypto_market);
    } else if !valuation.crypto.is_empty() && rollup.market.is_none() {
        rollup.market = None;
    }
    rollup
}

fn crypto_row(
    holding: &CryptoValuation,
    owner_id: Option<i64>,
    institution: Option<String>,
) -> CryptoRow {
    CryptoRow {
        id: holding.id,
        symbol: holding.symbol.clone(),
        name: holding.name.clone(),
        wallet_label: holding.wallet_label.clone(),
        account_key: holding.account_label.clone(),
        quantity: money(holding.quantity),
        avg_buy_price: holding.avg_buy_price.map(money),
        cost_currency: holding.cost_currency.clone(),
        cost_basis: holding.cost_basis.map(money),
        price: holding.price.as_ref().map(|quote| money(quote.price)),
        price_currency: holding.price.as_ref().map(|quote| quote.currency.clone()),
        price_as_of: holding
            .price
            .as_ref()
            .map(|quote| quote.as_of_date.to_string()),
        price_source: holding.price.as_ref().map(|quote| quote.source.clone()),
        market_value: holding.market_value.map(money),
        unrealized_pnl: holding.unrealized_pnl.map(money),
        missing_price: matches!(holding.gap, Some(ValuationGap::MissingPrice { .. })),
        missing_fx: matches!(holding.gap, Some(ValuationGap::MissingFx { .. })),
        owner_id,
        institution,
    }
}

struct CryptoWalletInput<'a> {
    key: &'a str,
    name: &'a str,
    holdings: &'a [CryptoValuation],
    owner_id: Option<i64>,
    institution: Option<String>,
    institution_id: Option<i64>,
}

/// One crypto wallet account, valued from the coins it holds. An empty wallet is worth zero.
fn crypto_wallet_snapshot(input: CryptoWalletInput<'_>) -> AccountSnapshot {
    let own: Vec<&CryptoValuation> = input
        .holdings
        .iter()
        .filter(|holding| holding.account_label == input.key)
        .collect();
    let mut market_sum = Decimal::ZERO;
    let mut unrealized_sum = Decimal::ZERO;
    let mut invested = Some(Decimal::ZERO);
    let mut valued = 0u64;
    let mut unrealized_valued = 0u64;
    let mut unpriced = 0u64;
    for holding in &own {
        match holding.market_value {
            Some(value) => {
                market_sum += value;
                valued += 1;
            }
            None => unpriced += 1,
        }
        if holding.cost_basis.is_some() {
            invested = add_opt(invested, holding.cost_basis);
            if let Some(unrealized) = holding.unrealized_pnl {
                unrealized_sum += unrealized;
                unrealized_valued += 1;
            }
        }
    }
    let market = if valued == 0 && unpriced > 0 {
        None
    } else {
        Some(market_sum)
    };
    let unrealized = if unrealized_valued == 0 && unpriced > 0 {
        None
    } else {
        Some(unrealized_sum)
    };
    AccountSnapshot {
        key: input.key.to_string(),
        kind: CRYPTO_ACCOUNT_KIND.to_string(),
        name: input.name.to_string(),
        cash_balance_chf: "0".to_string(),
        cash_updated_at: None,
        invested_cost: invested.map(money),
        market_value: market.map(money),
        unrealized_pnl: unrealized.map(money),
        realized_pnl: Some("0".to_string()),
        dividends: Some("0".to_string()),
        interest: Some("0".to_string()),
        transaction_count: 0,
        prices_complete: unpriced == 0,
        unpriced_position_count: unpriced,
        cash_lines: Vec::new(),
        cash_total_base: Some("0".to_string()),
        owner_id: input.owner_id,
        institution: input.institution,
        institution_id: input.institution_id,
        category: CATEGORY_FREE_ASSETS.to_string(),
        latest_pillar2_year: None,
        pillar2_entries: Vec::new(),
        cash_history: Vec::new(),
    }
}

fn manual_row(item: &ManualValuation) -> ManualRow {
    ManualRow {
        id: item.id,
        name: item.name.clone(),
        category: item.category.clone(),
        is_liability: item.is_liability,
        amount: money(item.amount_native),
        currency: item.currency.clone(),
        owner_id: item.owner_id,
        notes: item.notes.clone(),
        institution: item.institution.clone(),
        amount_base: item.amount_base.map(money),
        signed_base: item.signed_base.map(money),
        missing_fx: item.gap.is_some(),
        updated_at: item.updated_at.clone(),
    }
}

fn member_view(member: &FamilyMember) -> FamilyMemberView {
    FamilyMemberView {
        id: member.id,
        name: member.name.clone(),
        kind: member.kind.clone(),
        sort_order: member.sort_order,
    }
}

fn owner_breakdown(
    members: &[FamilyMember],
    accounts: &[AccountSnapshot],
    valuation: &PortfolioValuation,
    crypto: &[CryptoRow],
    scope: Option<&str>,
) -> Vec<OwnerBreakdown> {
    members
        .iter()
        .map(|member| {
            let mut total = Decimal::ZERO;
            let mut valued = false;
            let mut missing = false;
            let mut liability_missing = false;
            for account in accounts {
                if scope.is_some_and(|key| account.key != key) {
                    continue;
                }
                if account.owner_id != Some(member.id) {
                    continue;
                }
                // Coins are summed from the crypto rows below, not from their wallet.
                if account.kind == CRYPTO_ACCOUNT_KIND {
                    continue;
                }
                match parse_opt(account.market_value.as_deref()) {
                    Some(market) => {
                        total += market;
                        valued = true;
                    }
                    None if account.kind != "cash" => missing = true,
                    None => {}
                }
                match parse_opt(account.cash_total_base.as_deref()) {
                    Some(cash) => {
                        total += cash;
                        valued = true;
                    }
                    None => missing = true,
                }
            }
            if scope.is_none() {
                for holding in crypto {
                    if holding.owner_id == Some(member.id) {
                        match parse_opt(holding.market_value.as_deref()) {
                            Some(market) => {
                                total += market;
                                valued = true;
                            }
                            None => missing = true,
                        }
                    }
                }
                for item in &valuation.manual {
                    if item.owner_id == member.id {
                        match item.signed_base {
                            Some(amount) => {
                                total += amount;
                                valued = true;
                            }
                            None => {
                                missing = true;
                                liability_missing |= item.is_liability;
                            }
                        }
                    }
                }
            }
            let total = if liability_missing {
                None
            } else if valued {
                Some(total)
            } else if missing {
                None
            } else {
                Some(Decimal::ZERO)
            };
            let share = match (total, valuation.portfolio_total) {
                (Some(part), Some(whole)) if !whole.is_zero() => part
                    .checked_mul(Decimal::from(100))
                    .and_then(|scaled| scaled.checked_div(whole))
                    .map(money),
                _ => None,
            };
            OwnerBreakdown {
                owner_id: member.id,
                name: member.name.clone(),
                kind: member.kind.clone(),
                net_worth: total.map(money),
                share_pct: share,
            }
        })
        .collect()
}

fn parse_opt(value: Option<&str>) -> Option<Decimal> {
    value.and_then(|text| text.parse().ok())
}

fn cash_lines_for(
    account: &str,
    valuation: &PortfolioValuation,
    stored_cash: &[kinworth_core::AccountCashBalance],
) -> Vec<CashLineSnapshot> {
    cash_lines_matching(valuation, stored_cash, |line| line.account_label == account)
}

fn cash_lines_for_scope(
    scope: Option<&str>,
    valuation: &PortfolioValuation,
    stored_cash: &[kinworth_core::AccountCashBalance],
) -> Vec<CashLineSnapshot> {
    cash_lines_matching(valuation, stored_cash, |line| {
        scope.is_none_or(|key| line.account_label == key)
    })
}

fn cash_lines_matching(
    valuation: &PortfolioValuation,
    stored_cash: &[kinworth_core::AccountCashBalance],
    include: impl Fn(&kinworth_core::CashValuation) -> bool,
) -> Vec<CashLineSnapshot> {
    valuation
        .cash
        .iter()
        .filter(|line| include(line))
        .map(|line| {
            let updated_at = stored_cash
                .iter()
                .find(|row| {
                    row.account_label == line.account_label && row.currency == line.currency
                })
                .map(|row| row.updated_at.clone())
                .unwrap_or_default();
            CashLineSnapshot {
                currency: line.currency.clone(),
                amount: money(line.amount_native),
                amount_base: line.amount_base.map(money),
                updated_at,
                missing_fx: line.gap.is_some(),
            }
        })
        .collect()
}

fn scoped_cash_total(scope: Option<&str>, valuation: &PortfolioValuation) -> Option<Decimal> {
    let mut total = Decimal::ZERO;
    let mut valued = 0u64;
    let mut missing = 0u64;
    let mut saw = false;
    for account in &valuation.account_cash {
        if scope.is_some_and(|key| account.account_label != key) {
            continue;
        }
        saw = true;
        match account.total_base {
            Some(amount) => {
                total += amount;
                valued += 1;
            }
            None => missing += 1,
        }
    }
    if !saw {
        Some(Decimal::ZERO)
    } else if valued == 0 && missing > 0 {
        None
    } else {
        Some(total)
    }
}

fn summary_for(summary: &PortfolioSummary, scope: Option<&str>) -> AccountSummary {
    match scope {
        None => summary.combined(),
        Some(key) => summary
            .accounts
            .iter()
            .find(|account| account.label == key)
            .cloned()
            .unwrap_or_else(|| AccountSummary::empty(key)),
    }
}

fn rollup<'a>(holdings: impl Iterator<Item = &'a Marked>) -> Rollup {
    let mut invested = Some(Decimal::ZERO);
    let mut realized = Some(Decimal::ZERO);
    let mut market_sum = Decimal::ZERO;
    let mut unrealized_sum = Decimal::ZERO;
    let mut valued_open = 0u64;
    let mut unpriced_open = 0u64;
    let mut unrealized_valued = 0u64;
    let mut figures_incomplete = false;
    for holding in holdings {
        realized = add_opt(realized, holding.realized);
        figures_incomplete |= holding.figures_incomplete;
        if !holding.open {
            continue;
        }
        invested = add_opt(invested, holding.long_cost);
        match holding.market {
            Some(market) => {
                market_sum += market;
                valued_open += 1;
                if let Some(unrealized) = holding.unrealized {
                    unrealized_sum += unrealized;
                    unrealized_valued += 1;
                }
            }
            None => unpriced_open += 1,
        }
    }
    Rollup {
        invested,
        realized,
        market: if valued_open == 0 && unpriced_open > 0 {
            None
        } else {
            Some(market_sum)
        },
        unrealized: if unrealized_valued == 0 && unpriced_open > 0 {
            None
        } else {
            Some(unrealized_sum)
        },
        unpriced_open,
        figures_incomplete,
    }
}

fn mark_holding(
    position: &PositionValuation,
    stored: Option<&StoredPosition>,
    chf_fx: Option<Decimal>,
) -> Marked {
    let closed = position.shares.is_zero();
    let missing_price = matches!(position.gap, Some(ValuationGap::MissingPrice { .. }));
    let missing_fx = matches!(position.gap, Some(ValuationGap::MissingFx { .. }));
    let realized_chf = stored
        .map(|row| row.realized_pnl_chf)
        .unwrap_or(Decimal::ZERO);
    let dividends_chf = stored.map(|row| row.dividends_chf).unwrap_or(Decimal::ZERO);
    let row = HoldingRow {
        account_key: position.account_label.clone(),
        isin: position.isin.clone(),
        security_name: position.security_name.clone(),
        shares: money(position.shares),
        cost_basis_chf: money(position.cost_basis_chf),
        cost_basis: position.cost_basis.map(money),
        realized_pnl_chf: money(realized_chf),
        realized_pnl: convert_chf(realized_chf, chf_fx).map(money),
        dividends_chf: money(dividends_chf),
        dividends: convert_chf(dividends_chf, chf_fx).map(money),
        figures_incomplete: position.figures_incomplete,
        closed,
        price: position
            .price
            .as_ref()
            .map(|quote| money(quote.price))
            .filter(|_| !closed),
        price_currency: position
            .price
            .as_ref()
            .map(|quote| quote.currency.clone())
            .filter(|_| !closed),
        price_as_of: position
            .price
            .as_ref()
            .map(|quote| quote.as_of_date.to_string())
            .filter(|_| !closed),
        price_source: position
            .price
            .as_ref()
            .map(|quote| quote.source.clone())
            .filter(|_| !closed),
        market_value: position.market_value.map(money),
        unrealized_pnl: position.unrealized_pnl.map(money),
        missing_price: missing_price && !closed,
        missing_fx: missing_fx && !closed,
        owner_id: None,
    };
    Marked {
        row,
        open: !closed,
        long_cost: if position.shares.is_sign_positive() {
            position.cost_basis
        } else {
            Some(Decimal::ZERO)
        },
        market: position.market_value,
        unrealized: position.unrealized_pnl,
        realized: convert_chf(realized_chf, chf_fx),
        figures_incomplete: position.figures_incomplete,
    }
}

fn chf_to_base(
    conn: &Connection,
    engine: &CachingPricingService<NoopProvider, NoopProvider>,
    base_currency: &str,
    policy: &CachePolicy,
) -> Result<Option<Decimal>, Error> {
    match engine.fx_rate(conn, "CHF", base_currency, None, policy) {
        Ok(rate) => Ok(Some(rate.rate)),
        Err(Error::MissingFx { .. }) => Ok(None),
        Err(err) => Err(err),
    }
}

fn convert_chf(amount: Decimal, chf_fx: Option<Decimal>) -> Option<Decimal> {
    if amount.is_zero() {
        return Some(Decimal::ZERO);
    }
    chf_fx.and_then(|rate| amount.checked_mul(rate))
}

fn add_opt(sum: Option<Decimal>, next: Option<Decimal>) -> Option<Decimal> {
    match (sum, next) {
        (Some(sum), Some(next)) => Some(sum + next),
        _ => None,
    }
}

fn kind_amount(account: &AccountSummary, kind: TransactionKind) -> Decimal {
    account
        .by_kind
        .get(&kind)
        .map(|totals| totals.chf_total)
        .unwrap_or(Decimal::ZERO)
}

fn transaction_count(account: &AccountSummary) -> u64 {
    account.by_kind.values().map(|totals| totals.count).sum()
}

fn money(value: Decimal) -> String {
    canonical_decimal(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT};
    use kinworth_core::{
        import_bytes, open_in_memory, set_cash_balance, set_manual_fx_rate, set_manual_price,
        Connection, DepotCsvParser,
    };
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    fn sample_book() -> Connection {
        let mut conn = open_in_memory().unwrap();
        let csv = include_bytes!("../../kinworth-core/tests/fixtures/synthetic_depot.csv");
        let parser = DepotCsvParser;
        import_bytes(
            &mut conn,
            &parser,
            FREE_ASSETS_ACCOUNT,
            Some("sample.csv"),
            csv,
        )
        .unwrap();
        import_bytes(
            &mut conn,
            &parser,
            PILLAR_3A_ACCOUNT,
            Some("sample.csv"),
            csv,
        )
        .unwrap();
        conn
    }

    fn cache_chf_prices(conn: &Connection, price: Decimal) {
        for isin in ["IE00SYNTH001", "IE00SYNTH002"] {
            set_manual_price(conn, isin, "2024-06-01", price, "CHF", None).unwrap();
        }
    }

    #[test]
    fn open_holdings_have_no_market_value_until_a_price_is_cached() {
        let conn = sample_book();
        let dashboard = build_dashboard(&conn, None).unwrap();
        assert!(dashboard.headline.market_value.is_none());
        assert!(dashboard.headline.unrealized_pnl.is_none());
        assert!(dashboard.headline.portfolio_value.is_none());
        assert!(!dashboard.headline.prices_complete);
        assert!(dashboard.unpriced_open_count > 0);
        assert!(dashboard
            .holdings
            .iter()
            .filter(|row| !row.closed)
            .all(|row| row.market_value.is_none() && row.price.is_none() && row.missing_price));
        assert!(dashboard.headline.cash_plus_cost.is_some());
    }

    #[test]
    fn cached_price_fills_market_value_and_keeps_cash_in_the_total() {
        let conn = sample_book();
        set_cash_balance(&conn, FREE_ASSETS_ACCOUNT, dec("1000")).unwrap();
        set_cash_balance(&conn, PILLAR_3A_ACCOUNT, dec("50")).unwrap();
        cache_chf_prices(&conn, dec("10"));

        let dashboard = build_dashboard(&conn, Some(FREE_ASSETS_ACCOUNT)).unwrap();
        assert_eq!(dashboard.headline.cash_balance_chf, "1000");
        assert_eq!(dashboard.headline.base_currency, "CHF");
        assert!(dashboard
            .accounts
            .iter()
            .find(|account| account.key == FREE_ASSETS_ACCOUNT)
            .unwrap()
            .cash_updated_at
            .is_some());
        assert!(dashboard.headline.prices_complete);
        let positions = kinworth_core::list_positions(&conn).unwrap();
        let mut expected_market = Decimal::ZERO;
        let mut expected_unrealized = Decimal::ZERO;
        let mut expected_cost = Decimal::ZERO;
        for position in positions
            .iter()
            .filter(|position| position.account_label == FREE_ASSETS_ACCOUNT)
        {
            if position.shares.is_zero() {
                continue;
            }
            if position.shares.is_sign_positive() {
                expected_cost += position.cost_basis_chf;
            }
            let market = position.shares * dec("10");
            expected_market += market;
            expected_unrealized += market - position.cost_basis_chf;
        }
        assert_eq!(
            dashboard.headline.market_value.as_deref(),
            Some(money(expected_market).as_str())
        );
        assert_eq!(
            dashboard.headline.unrealized_pnl.as_deref(),
            Some(money(expected_unrealized).as_str())
        );
        assert_eq!(
            dashboard.headline.invested_cost.as_deref(),
            Some(money(expected_cost).as_str())
        );
        assert_eq!(
            dashboard.headline.portfolio_value.as_deref(),
            Some(money(dec("1000") + expected_market).as_str())
        );
        assert_eq!(
            dashboard.headline.cash_plus_cost.as_deref(),
            Some(money(dec("1000") + expected_cost).as_str())
        );
        assert!(dashboard
            .holdings
            .iter()
            .all(|row| row.account_key == FREE_ASSETS_ACCOUNT));
        assert_eq!(
            dashboard.headline.prices_as_of.as_deref(),
            Some("2024-06-01")
        );

        let combined = build_dashboard(&conn, None).unwrap();
        assert_eq!(combined.headline.cash_balance_chf, "1050");
        assert!(combined.holdings.len() > dashboard.holdings.len());
        assert_eq!(
            combined
                .accounts
                .iter()
                .find(|account| account.key == PILLAR_3A_ACCOUNT)
                .unwrap()
                .cash_balance_chf,
            "50"
        );
    }

    #[test]
    fn one_missing_price_keeps_valued_totals_and_the_priced_row_filled() {
        let conn = sample_book();
        set_manual_price(&conn, "IE00SYNTH002", "2024-06-01", dec("8"), "CHF", None).unwrap();
        let dashboard = build_dashboard(&conn, Some(FREE_ASSETS_ACCOUNT)).unwrap();
        assert!(dashboard.headline.market_value.is_some());
        assert!(dashboard.unpriced_open_count > 0);
        assert_eq!(
            dashboard.unpriced_position_count,
            dashboard.unpriced_open_count
        );
        let priced = dashboard
            .holdings
            .iter()
            .find(|row| row.isin == "IE00SYNTH002")
            .unwrap();
        assert!(priced.market_value.is_some());
        let unpriced = dashboard
            .holdings
            .iter()
            .find(|row| row.isin == "IE00SYNTH001")
            .unwrap();
        assert!(unpriced.market_value.is_none());
        assert!(unpriced.price.is_none());
        assert!(unpriced.missing_price);
        let combined = build_dashboard(&conn, None).unwrap();
        assert!(combined.headline.portfolio_value.is_some());
        assert!(combined
            .owners
            .iter()
            .any(|owner| owner.net_worth.is_some()));
    }

    #[test]
    fn usd_quotes_convert_into_chf_and_flag_missing_fx() {
        let conn = sample_book();
        for isin in ["IE00SYNTH001", "IE00SYNTH002"] {
            set_manual_price(&conn, isin, "2024-06-01", dec("10"), "USD", None).unwrap();
        }
        set_cash_balance(&conn, FREE_ASSETS_ACCOUNT, dec("100")).unwrap();
        let missing = build_dashboard(&conn, Some(FREE_ASSETS_ACCOUNT)).unwrap();
        assert_eq!(missing.headline.base_currency, "CHF");
        assert!(missing.headline.market_value.is_none());
        assert!(missing.headline.missing_fx);
        assert!(missing
            .holdings
            .iter()
            .filter(|row| !row.closed)
            .all(|row| row.missing_fx && row.market_value.is_none()));

        set_manual_fx_rate(&conn, "USD", "CHF", "2024-06-01", dec("0.90"), None).unwrap();
        let converted = build_dashboard(&conn, Some(FREE_ASSETS_ACCOUNT)).unwrap();
        assert!(converted.headline.market_value.is_some());
        assert!(!converted.headline.missing_fx);
        assert_eq!(converted.headline.fx_as_of.as_deref(), Some("2024-06-01"));
        let priced = converted
            .holdings
            .iter()
            .find(|row| !row.closed && row.price.is_some())
            .unwrap();
        assert_eq!(priced.price_currency.as_deref(), Some("USD"));
        assert!(priced.cost_basis.is_some());
        assert_eq!(converted.headline.cash_total_base.as_deref(), Some("100"));
    }

    #[test]
    fn fx_rows_do_not_become_holdings_and_stay_out_of_chf_totals() {
        let conn = sample_book();
        let dashboard = build_dashboard(&conn, None).unwrap();
        assert!(dashboard.headline.fx_count > 0);
        assert!(dashboard
            .holdings
            .iter()
            .all(|row| row.isin.starts_with("IE00")));
        assert_eq!(dashboard.holdings.len(), 4);
    }

    #[test]
    fn unknown_scope_is_rejected() {
        let conn = sample_book();
        let err = build_dashboard(&conn, Some("other")).unwrap_err();
        assert!(matches!(err, SnapshotError::InvalidAccount));
    }

    #[test]
    fn named_cash_and_crypto_appear_in_the_combined_dashboard() {
        let conn = sample_book();
        cache_chf_prices(&conn, dec("10"));
        kinworth_core::create_cash_account(&conn, "Joint Savings").unwrap();
        kinworth_core::set_account_cash(&conn, "Joint Savings", "CHF", dec("200")).unwrap();
        kinworth_core::create_crypto_holding(
            &conn,
            kinworth_core::CryptoHoldingInput {
                symbol: "BTC".to_string(),
                name: None,
                quantity: dec("0.1"),
                avg_buy_price: Some(dec("40000")),
                cost_currency: Some("USD".to_string()),
                account_key: None,
                wallet_label: None,
                coingecko_id: None,
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        kinworth_core::set_manual_price(
            &conn,
            "CRYPTO:BTC",
            "2024-06-01",
            dec("50000"),
            "USD",
            None,
        )
        .unwrap();
        kinworth_core::set_manual_fx_rate(&conn, "USD", "CHF", "2024-06-01", dec("0.90"), None)
            .unwrap();
        let dashboard = build_dashboard(&conn, None).unwrap();
        assert!(dashboard
            .accounts
            .iter()
            .any(|account| account.key == "Joint Savings" && account.kind == "cash"));
        assert!(dashboard
            .accounts
            .iter()
            .any(|account| account.kind == "crypto" && account.name == "Crypto"));
        assert_eq!(dashboard.crypto.len(), 1);
        assert_eq!(dashboard.crypto[0].market_value.as_deref(), Some("4500"));
        let cash_only = dashboard
            .accounts
            .iter()
            .find(|account| account.key == "Joint Savings")
            .unwrap();
        assert_eq!(cash_only.cash_total_base.as_deref(), Some("200"));
    }

    fn owned_account(
        conn: &Connection,
        name: &str,
        kind: &str,
        pillar: Option<&str>,
        owner_id: i64,
    ) -> String {
        kinworth_core::create_account(
            conn,
            kinworth_core::AccountInput {
                name: name.to_string(),
                kind: kind.to_string(),
                category: pillar.map(str::to_string),
                owner_id: Some(owner_id),
                institution: Some("Exchange Gamma".to_string()),
            },
        )
        .unwrap()
        .label
    }

    fn coin_in(conn: &Connection, wallet_key: &str, symbol: &str, quantity: &str) {
        kinworth_core::create_crypto_holding(
            conn,
            kinworth_core::CryptoHoldingInput {
                symbol: symbol.to_string(),
                name: None,
                quantity: dec(quantity),
                avg_buy_price: None,
                cost_currency: None,
                account_key: Some(wallet_key.to_string()),
                wallet_label: None,
                coingecko_id: None,
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn crypto_wallets_are_accounts_valued_from_their_coins() {
        let conn = open_in_memory().unwrap();
        let members = kinworth_core::list_family_members(&conn).unwrap();
        let (person_a, person_b) = (members[0].id, members[1].id);
        let cold = owned_account(&conn, "Cold wallet", CRYPTO_ACCOUNT_KIND, None, person_a);
        let spot = owned_account(&conn, "Spot wallet", CRYPTO_ACCOUNT_KIND, None, person_b);
        let empty = owned_account(&conn, "Empty wallet", CRYPTO_ACCOUNT_KIND, None, person_b);
        coin_in(&conn, &cold, "BTC", "0.1");
        coin_in(&conn, &cold, "ETH", "2");
        coin_in(&conn, &spot, "BTC", "0.5");
        set_manual_price(&conn, "CRYPTO:BTC", "2024-06-01", dec("50000"), "CHF", None).unwrap();
        set_manual_price(&conn, "CRYPTO:ETH", "2024-06-01", dec("3000"), "CHF", None).unwrap();

        let dashboard = build_dashboard(&conn, None).unwrap();
        let wallet = |key: &str| {
            dashboard
                .accounts
                .iter()
                .find(|account| account.key == key)
                .unwrap()
        };
        assert_eq!(wallet(&cold).kind, "crypto");
        assert_eq!(wallet(&cold).category, "free_assets");
        assert_eq!(wallet(&cold).name, "Cold wallet");
        assert_eq!(wallet(&cold).owner_id, Some(person_a));
        assert_eq!(wallet(&cold).institution.as_deref(), Some("Exchange Gamma"));
        assert!(wallet(&cold).institution_id.is_some());
        assert_eq!(wallet(&cold).market_value.as_deref(), Some("11000"));
        assert_eq!(wallet(&spot).market_value.as_deref(), Some("25000"));
        assert_eq!(wallet(&empty).market_value.as_deref(), Some("0"));
        assert!(wallet(&empty).prices_complete);
        assert_eq!(dashboard.crypto.len(), 3);
        assert!(dashboard
            .crypto
            .iter()
            .filter(|row| row.account_key == cold)
            .all(|row| row.wallet_label == "Cold wallet" && row.owner_id == Some(person_a)));
        assert_eq!(dashboard.headline.portfolio_value.as_deref(), Some("36000"));
        let share = |owner_id: i64| {
            dashboard
                .owners
                .iter()
                .find(|owner| owner.owner_id == owner_id)
                .unwrap()
                .net_worth
                .clone()
        };
        assert_eq!(share(person_a).as_deref(), Some("11000"));
        assert_eq!(share(person_b).as_deref(), Some("25000"));
    }

    #[test]
    fn bank_accounts_and_depots_report_their_pillar() {
        let conn = open_in_memory().unwrap();
        let owner = kinworth_core::list_family_members(&conn).unwrap()[0].id;
        let bank_3a = owned_account(&conn, "3a account", "cash", Some("pillar3a"), owner);
        let bank_2 = owned_account(&conn, "Vested benefits", "cash", Some("pillar2"), owner);
        let depot_2 = owned_account(&conn, "Pension depot", "broker", Some("pillar2"), owner);
        kinworth_core::set_account_cash(&conn, &bank_3a, "CHF", dec("300")).unwrap();
        kinworth_core::set_account_cash(&conn, &bank_2, "CHF", dec("200")).unwrap();
        kinworth_core::set_account_cash(&conn, &depot_2, "CHF", dec("60")).unwrap();
        kinworth_core::set_account_cash(&conn, &depot_2, "EUR", dec("10")).unwrap();
        set_manual_fx_rate(&conn, "EUR", "CHF", "2024-06-01", dec("0.95"), None).unwrap();

        let dashboard = build_dashboard(&conn, None).unwrap();
        let find = |key: &str| {
            dashboard
                .accounts
                .iter()
                .find(|account| account.key == key)
                .unwrap()
        };
        assert_eq!(
            (
                find(&bank_3a).kind.as_str(),
                find(&bank_3a).category.as_str()
            ),
            ("cash", "pillar3a")
        );
        assert_eq!(
            (find(&bank_2).kind.as_str(), find(&bank_2).category.as_str()),
            ("cash", "pillar2")
        );
        assert_eq!(
            (
                find(&depot_2).kind.as_str(),
                find(&depot_2).category.as_str()
            ),
            ("broker", "pillar2")
        );
        let lines: Vec<(&str, Option<&str>)> = find(&depot_2)
            .cash_lines
            .iter()
            .map(|line| (line.currency.as_str(), line.amount_base.as_deref()))
            .collect();
        assert_eq!(lines, vec![("CHF", Some("60")), ("EUR", Some("9.5"))]);
        assert_eq!(find(&depot_2).cash_total_base.as_deref(), Some("69.5"));
        assert_eq!(dashboard.headline.portfolio_value.as_deref(), Some("569.5"));
    }

    fn manual_input(
        name: &str,
        category: &str,
        amount: &str,
        currency: &str,
        owner_id: i64,
    ) -> kinworth_core::ManualItemInput {
        kinworth_core::ManualItemInput {
            name: name.to_string(),
            category: category.to_string(),
            is_liability: None,
            amount: dec(amount),
            currency: currency.to_string(),
            owner_id: Some(owner_id),
            notes: None,
            institution: None,
        }
    }

    #[test]
    fn a_liability_without_fx_empties_net_worth_for_the_household_and_its_owner() {
        let conn = open_in_memory().unwrap();
        let members = kinworth_core::list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let person_b = members[1].id;
        for (name, owner) in [("Person A cash", person_a), ("Person B cash", person_b)] {
            kinworth_core::create_account(
                &conn,
                kinworth_core::AccountInput {
                    name: name.to_string(),
                    kind: kinworth_core::CASH_ACCOUNT_KIND.to_string(),
                    category: Some(CATEGORY_FREE_ASSETS.to_string()),
                    owner_id: Some(owner),
                    institution: None,
                },
            )
            .unwrap();
            kinworth_core::set_account_cash(&conn, name, "CHF", dec("1000")).unwrap();
        }
        kinworth_core::create_manual_item(
            &conn,
            manual_input(
                "Sample foreign loan",
                kinworth_core::CATEGORY_DEBT,
                "300",
                "GBP",
                person_a,
            ),
        )
        .unwrap();
        kinworth_core::create_manual_item(
            &conn,
            manual_input(
                "Sample mortgage",
                kinworth_core::CATEGORY_MORTGAGE,
                "200",
                "CHF",
                person_a,
            ),
        )
        .unwrap();

        let dashboard = build_dashboard(&conn, None).unwrap();
        assert_eq!(
            dashboard.headline.portfolio_value, None,
            "gross assets must not be reported as net worth"
        );
        assert!(dashboard.headline.missing_fx);
        assert_eq!(dashboard.headline.liabilities_total.as_deref(), Some("200"));
        let owner = |id: i64| {
            dashboard
                .owners
                .iter()
                .find(|owner| owner.owner_id == id)
                .unwrap()
        };
        assert_eq!(owner(person_a).net_worth, None);
        assert_eq!(owner(person_b).net_worth.as_deref(), Some("1000"));

        set_manual_fx_rate(&conn, "GBP", "CHF", "2024-06-01", dec("1.1"), None).unwrap();
        let converted = build_dashboard(&conn, None).unwrap();
        assert_eq!(converted.headline.portfolio_value.as_deref(), Some("1470"));
    }

    #[test]
    fn incomplete_chf_cost_leaves_the_holding_row_without_cost_or_profit() {
        let mut conn = open_in_memory().unwrap();
        let csv = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,USD,Sample US Fund
2024-01-16,Buy,CHF,10,2,20,,,CH00SYNTH001,20,CHF,Sample CHF Fund
";
        import_bytes(
            &mut conn,
            &DepotCsvParser,
            FREE_ASSETS_ACCOUNT,
            Some("synthetic.csv"),
            csv,
        )
        .unwrap();
        set_manual_price(&conn, "US00SYNTH001", "2024-06-01", dec("12"), "CHF", None).unwrap();
        set_manual_price(&conn, "CH00SYNTH001", "2024-06-01", dec("11"), "CHF", None).unwrap();

        let dashboard = build_dashboard(&conn, None).unwrap();
        let incomplete = dashboard
            .holdings
            .iter()
            .find(|row| row.isin == "US00SYNTH001")
            .unwrap();
        assert!(incomplete.figures_incomplete);
        assert_eq!(incomplete.market_value.as_deref(), Some("48"));
        assert_eq!(incomplete.cost_basis, None);
        assert_eq!(incomplete.unrealized_pnl, None);
        let complete = dashboard
            .holdings
            .iter()
            .find(|row| row.isin == "CH00SYNTH001")
            .unwrap();
        assert!(!complete.figures_incomplete);
        assert_eq!(complete.cost_basis.as_deref(), Some("20"));
        assert_eq!(complete.unrealized_pnl.as_deref(), Some("2"));

        assert!(dashboard.headline.figures_incomplete);
        assert_eq!(dashboard.headline.market_value.as_deref(), Some("70"));
        assert_eq!(
            dashboard.headline.invested_cost, None,
            "an unknown cost must not be summed as zero"
        );
        assert_eq!(dashboard.headline.unrealized_pnl.as_deref(), Some("2"));
        assert_eq!(dashboard.headline.portfolio_value.as_deref(), Some("70"));
    }

    #[test]
    fn a_new_depot_reports_its_owner_institution_and_pillar() {
        let mut conn = sample_book();
        let members = kinworth_core::list_family_members(&conn).unwrap();
        let person_a = members[0].id;
        let person_b = members[1].id;
        kinworth_core::set_account_owner(&conn, FREE_ASSETS_ACCOUNT, person_a).unwrap();
        kinworth_core::set_account_owner(&conn, PILLAR_3A_ACCOUNT, person_b).unwrap();
        let created = kinworth_core::create_account(
            &conn,
            kinworth_core::AccountInput {
                name: "Person A pillar".to_string(),
                kind: kinworth_core::BROKER_ACCOUNT_KIND.to_string(),
                category: Some(kinworth_core::CATEGORY_PILLAR3A.to_string()),
                owner_id: Some(person_a),
                institution: Some("Broker Beta".to_string()),
            },
        )
        .unwrap();
        let csv = include_bytes!("../../kinworth-core/tests/fixtures/synthetic_depot.csv");
        import_bytes(
            &mut conn,
            &DepotCsvParser,
            &created.label,
            Some("synthetic.csv"),
            csv,
        )
        .unwrap();
        cache_chf_prices(&conn, dec("10"));
        let dashboard = build_dashboard(&conn, None).unwrap();
        assert!(dashboard.accounts.iter().any(|account| {
            account.key == created.label
                && account.owner_id == Some(person_a)
                && account.institution.as_deref() == Some("Broker Beta")
                && account.category == "pillar3a"
        }));
        let imported =
            crate::import_csv_bytes(&mut conn, &created.label, Some("synthetic.csv"), csv).unwrap();
        assert_eq!(imported.duplicates_skipped, imported.parsed);
    }
}
