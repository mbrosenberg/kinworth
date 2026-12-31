//! Cached security prices, FX rates, and base-currency valuation.
//!
//! Quotes are stored as exact decimal text. The pricing service reads a fresh
//! cache row first, asks a provider on a miss or a forced refresh, and writes
//! the provider's quote back to SQLite. A provider failure falls back to the
//! cached row. Valuation never invents a price or an FX rate.
//!
//! A price stored with the [`MANUAL_SOURCE`] source is an override. It wins
//! over every automatic quote for that instrument, whatever the dates, until
//! [`clear_manual_price`] removes it or a newer manual price replaces it.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;

use crate::cash::{list_account_cash, AccountCashBalance};
use crate::crypto::list_crypto_holdings;
use crate::currency::{major_unit, normalize_currency, normalize_instrument_id, normalize_source};
use crate::db_util::{parse_date, parse_decimal, parse_timestamp};
use crate::decimal_util::canonical_decimal;
use crate::error::{Error, Result};
use crate::isin_alias::{alias_map, resolve_isin};
use crate::manual::list_manual_items;
use crate::settings::get_base_currency;
use crate::storage::{list_positions, StoredPosition};

/// Source stored by [`set_manual_price`] and [`set_manual_fx_rate`].
pub const MANUAL_SOURCE: &str = "manual";

const IDENTITY_SOURCE: &str = "identity";

/// One cached or fetched security price.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceQuote {
    pub isin: String,
    pub as_of_date: NaiveDate,
    pub price: Decimal,
    pub currency: String,
    pub source: String,
    pub fetched_at: DateTime<Utc>,
}

impl PriceQuote {
    /// Validate and normalize a price quote.
    ///
    /// ISIN and currency are uppercased. The price must be positive and is
    /// stored without trailing zeros. `fetched_at` is truncated to seconds.
    pub fn new(
        isin: &str,
        as_of_date: NaiveDate,
        price: Decimal,
        currency: &str,
        source: &str,
        fetched_at: DateTime<Utc>,
    ) -> Result<Self> {
        if price <= Decimal::ZERO {
            return Err(Error::InvalidPrice);
        }
        let (price, currency) = major_unit(price, currency)?;
        Ok(Self {
            isin: normalize_instrument_id(isin)?,
            as_of_date,
            price: canonicalize(price)?,
            currency,
            source: normalize_source(source)?,
            fetched_at: truncate_utc_seconds(fetched_at),
        })
    }

    fn normalized(&self) -> Result<Self> {
        Self::new(
            &self.isin,
            self.as_of_date,
            self.price,
            &self.currency,
            &self.source,
            self.fetched_at,
        )
    }
}

/// One cached or fetched FX rate.
///
/// `rate` is the quote-currency amount for one unit of `base_currency`.
/// `USD/CHF 0.90` means 1 USD = 0.90 CHF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FxQuote {
    pub base_currency: String,
    pub quote_currency: String,
    pub as_of_date: NaiveDate,
    pub rate: Decimal,
    pub source: String,
    pub fetched_at: DateTime<Utc>,
}

impl FxQuote {
    /// Validate and normalize an FX quote. The rate must be positive.
    pub fn new(
        base_currency: &str,
        quote_currency: &str,
        as_of_date: NaiveDate,
        rate: Decimal,
        source: &str,
        fetched_at: DateTime<Utc>,
    ) -> Result<Self> {
        if rate <= Decimal::ZERO {
            return Err(Error::InvalidFxRate);
        }
        Ok(Self {
            base_currency: normalize_currency(base_currency)?,
            quote_currency: normalize_currency(quote_currency)?,
            as_of_date,
            rate: canonicalize(rate)?,
            source: normalize_source(source)?,
            fetched_at: truncate_utc_seconds(fetched_at),
        })
    }

    fn normalized(&self) -> Result<Self> {
        Self::new(
            &self.base_currency,
            &self.quote_currency,
            self.as_of_date,
            self.rate,
            &self.source,
            self.fetched_at,
        )
    }
}

/// An FX multiplier from `base_currency` into `quote_currency`.
///
/// Multiply an amount in `base_currency` by `rate` to get `quote_currency`.
/// Identity pairs use rate 1. `inverted` means the stored quote was the
/// reverse pair and `rate` is `1 / stored`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedFx {
    pub base_currency: String,
    pub quote_currency: String,
    pub as_of_date: Option<NaiveDate>,
    pub rate: Decimal,
    pub source: String,
    pub inverted: bool,
}

/// Why a holding or cash balance could not be converted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValuationGap {
    MissingPrice {
        isin: String,
    },
    MissingFx {
        base_currency: String,
        quote_currency: String,
    },
}

/// One position valued in the portfolio base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionValuation {
    pub account_label: String,
    pub isin: String,
    pub security_name: String,
    pub shares: Decimal,
    pub price: Option<PriceQuote>,
    pub market_value_native: Option<Decimal>,
    pub price_fx: Option<ResolvedFx>,
    pub market_value: Option<Decimal>,
    /// CHF cost summed from the fills that carried a CHF value. It is only a
    /// partial sum when `figures_incomplete` is set.
    pub cost_basis_chf: Decimal,
    pub cost_fx: Option<ResolvedFx>,
    /// Empty when `figures_incomplete` is set, because the real cost is unknown.
    pub cost_basis: Option<Decimal>,
    /// Empty whenever `market_value` or `cost_basis` is empty.
    pub unrealized_pnl: Option<Decimal>,
    pub figures_incomplete: bool,
    /// Price gaps win over FX gaps. Price-currency FX wins over cost-basis FX.
    pub gap: Option<ValuationGap>,
}

/// One manual cash balance converted into the portfolio base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashValuation {
    pub account_label: String,
    pub currency: String,
    /// Amount stored for `currency`, before conversion.
    pub amount_native: Decimal,
    pub fx: Option<ResolvedFx>,
    /// `amount_native` converted into the portfolio base currency.
    pub amount_base: Option<Decimal>,
    pub gap: Option<ValuationGap>,
}

/// Converted cash total for one account.
///
/// The total sums every cash line that has an FX rate into the base currency.
/// `None` only when the account holds cash and none of those lines can be
/// converted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountCashTotal {
    pub account_label: String,
    pub total_base: Option<Decimal>,
}

/// Manual cash converted into the portfolio base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CashBook {
    pub base_currency: String,
    pub lines: Vec<CashValuation>,
    pub accounts: Vec<AccountCashTotal>,
    pub total_base: Option<Decimal>,
}

/// One crypto holding valued in the portfolio base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoValuation {
    pub id: i64,
    pub symbol: String,
    pub name: String,
    /// Stored key of the crypto wallet account that holds this coin.
    pub account_label: String,
    /// Display name of that wallet.
    pub wallet_label: String,
    pub quantity: Decimal,
    pub avg_buy_price: Option<Decimal>,
    pub cost_currency: Option<String>,
    pub price: Option<PriceQuote>,
    pub market_value_native: Option<Decimal>,
    pub price_fx: Option<ResolvedFx>,
    pub market_value: Option<Decimal>,
    pub cost_basis_native: Option<Decimal>,
    pub cost_basis: Option<Decimal>,
    pub unrealized_pnl: Option<Decimal>,
    pub gap: Option<ValuationGap>,
}

/// One manual asset or liability converted into the portfolio base currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualValuation {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub is_liability: bool,
    pub amount_native: Decimal,
    pub currency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub institution: Option<String>,
    pub fx: Option<ResolvedFx>,
    /// Converted amount. Liabilities stay positive here and are subtracted in totals.
    pub amount_base: Option<Decimal>,
    /// Signed contribution to net worth: assets positive, liabilities negative.
    pub signed_base: Option<Decimal>,
    pub gap: Option<ValuationGap>,
    pub updated_at: String,
}

/// Portfolio market value, cash, and unrealized P&L in the base currency.
///
/// Individual unpriced positions keep `market_value`, `unrealized_pnl`, and
/// their gap flags empty. Aggregate totals sum every valued item and stay
/// `None` only when that aggregate has items and none of them can be valued.
/// Net worth is total valued assets minus liabilities. It stays `None` while
/// any liability has no base-currency value, because leaving a debt out would
/// report a net worth that is too high.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortfolioValuation {
    pub base_currency: String,
    pub positions: Vec<PositionValuation>,
    /// One row per stored currency. Zero balances are omitted.
    pub cash: Vec<CashValuation>,
    /// Per-account converted cash, including accounts that hold no cash.
    pub account_cash: Vec<AccountCashTotal>,
    /// Manual crypto holdings, valued from cached `CRYPTO:SYMBOL` quotes.
    pub crypto: Vec<CryptoValuation>,
    /// Manual long-term assets and liabilities.
    pub manual: Vec<ManualValuation>,
    pub positions_market_value: Option<Decimal>,
    pub crypto_market_value: Option<Decimal>,
    pub cash_total: Option<Decimal>,
    pub manual_assets_total: Option<Decimal>,
    /// Sum of the liabilities that could be converted.
    pub liabilities_total: Option<Decimal>,
    /// Valued positions, crypto, cash, and manual assets, before liabilities.
    pub assets_total: Option<Decimal>,
    /// Net worth: `assets_total` minus every liability.
    pub portfolio_total: Option<Decimal>,
    pub unrealized_pnl: Option<Decimal>,
    /// Open securities and crypto holdings whose market value is missing.
    pub unpriced_position_count: u64,
    /// Open securities and crypto holdings with no cached price.
    pub missing_price_count: u64,
    /// Positions, crypto, cash, or manual items that could not convert FX.
    pub missing_fx_count: u64,
}

/// How the service decides whether a cached quote is fresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachePolicy {
    /// Maximum age of `fetched_at`. `None` treats every cached row as fresh.
    pub max_age: Option<Duration>,
    /// Ignore a fresh cache row and ask the provider.
    pub force_refresh: bool,
    /// Clock used for the freshness check.
    pub now: DateTime<Utc>,
}

impl Default for CachePolicy {
    fn default() -> Self {
        Self {
            max_age: None,
            force_refresh: false,
            now: truncate_utc_seconds(Utc::now()),
        }
    }
}

impl CachePolicy {
    /// Measure freshness against `now`.
    pub fn at(mut self, now: DateTime<Utc>) -> Self {
        self.now = truncate_utc_seconds(now);
        self
    }

    /// Treat cache rows older than `max_age` as stale.
    pub fn max_age(mut self, max_age: Duration) -> Self {
        self.max_age = Some(max_age);
        self
    }

    /// Ask the provider even when the cache is fresh.
    pub fn force_refresh(mut self) -> Self {
        self.force_refresh = true;
        self
    }
}

/// Supplies security prices. Implementations may be in-memory or remote.
pub trait PriceProvider {
    fn fetch_price(&self, isin: &str, as_of: Option<NaiveDate>) -> Result<PriceQuote>;
}

impl<P> PriceProvider for &P
where
    P: PriceProvider + ?Sized,
{
    fn fetch_price(&self, isin: &str, as_of: Option<NaiveDate>) -> Result<PriceQuote> {
        P::fetch_price(self, isin, as_of)
    }
}

/// Supplies FX rates for an exact currency pair. Inverse pairs are resolved by
/// [`CachingPricingService`], not by the provider.
pub trait FxRateProvider {
    fn fetch_rate(
        &self,
        base_currency: &str,
        quote_currency: &str,
        as_of: Option<NaiveDate>,
    ) -> Result<FxQuote>;
}

impl<F> FxRateProvider for &F
where
    F: FxRateProvider + ?Sized,
{
    fn fetch_rate(
        &self,
        base_currency: &str,
        quote_currency: &str,
        as_of: Option<NaiveDate>,
    ) -> Result<FxQuote> {
        F::fetch_rate(self, base_currency, quote_currency, as_of)
    }
}

/// Provider that never fetches. Use it for a strictly offline valuation.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopProvider;

impl PriceProvider for NoopProvider {
    fn fetch_price(&self, isin: &str, _as_of: Option<NaiveDate>) -> Result<PriceQuote> {
        let isin = normalize_instrument_id(isin).unwrap_or_else(|_| isin.trim().to_string());
        Err(Error::Provider {
            provider: "noop",
            message: format!("offline; no price fetched for {isin}"),
        })
    }
}

impl FxRateProvider for NoopProvider {
    fn fetch_rate(
        &self,
        base_currency: &str,
        quote_currency: &str,
        _as_of: Option<NaiveDate>,
    ) -> Result<FxQuote> {
        Err(Error::Provider {
            provider: "noop",
            message: format!("offline; no FX rate fetched for {base_currency}/{quote_currency}"),
        })
    }
}

/// Reads the SQLite cache, fills misses through providers, and values the book.
#[derive(Debug, Clone)]
pub struct CachingPricingService<P, F> {
    prices: P,
    fx: F,
}

impl<P, F> CachingPricingService<P, F> {
    pub fn new(prices: P, fx: F) -> Self {
        Self { prices, fx }
    }
}

impl<P, F> CachingPricingService<P, F>
where
    P: PriceProvider,
    F: FxRateProvider,
{
    /// Latest cached or fetched price for `isin`, optionally on or before `as_of`.
    ///
    /// A manual override is returned as stored. The provider is not asked, even
    /// on a forced refresh or when the override is older than `max_age`.
    pub fn latest_price(
        &self,
        conn: &Connection,
        isin: &str,
        as_of: Option<NaiveDate>,
        policy: &CachePolicy,
    ) -> Result<PriceQuote> {
        let isin = normalize_instrument_id(isin)?;
        let cached = load_latest_price(conn, &isin, as_of)?;
        if let Some(quote) = cached.as_ref().filter(|quote| is_manual_override(quote)) {
            return Ok(quote.clone());
        }
        if !policy.force_refresh {
            if let Some(quote) = cached.clone() {
                if is_fresh(quote.fetched_at, policy) {
                    return Ok(quote);
                }
            }
        }
        match self.fetch_and_store_price(conn, &isin, as_of) {
            Ok(Some(quote)) => Ok(quote),
            Ok(None) => cached.ok_or(Error::MissingPrice { isin }),
            Err(err) if is_soft_market_error(&err) => match cached {
                Some(quote) => Ok(quote),
                None => Err(Error::MissingPrice { isin }),
            },
            Err(err) => Err(err),
        }
    }

    /// FX multiplier from `base_currency` to `quote_currency`.
    ///
    /// Equal currencies return 1 without reading the cache. A missing direct
    /// pair uses `1 / rate` when the reverse pair is known. Provider failures
    /// fall back to a cached pair in either direction.
    pub fn fx_rate(
        &self,
        conn: &Connection,
        base_currency: &str,
        quote_currency: &str,
        as_of: Option<NaiveDate>,
        policy: &CachePolicy,
    ) -> Result<ResolvedFx> {
        let base_currency = normalize_currency(base_currency)?;
        let quote_currency = normalize_currency(quote_currency)?;
        if base_currency == quote_currency {
            return Ok(identity_rate(&base_currency, as_of));
        }
        let direct = load_latest_fx(conn, &base_currency, &quote_currency, as_of)?;
        let inverse = load_latest_fx(conn, &quote_currency, &base_currency, as_of)?;
        if !policy.force_refresh {
            if let Some(quote) = direct.clone() {
                if is_fresh(quote.fetched_at, policy) {
                    return Ok(direct_rate(&quote));
                }
            }
            if let Some(quote) = inverse.clone() {
                if is_fresh(quote.fetched_at, policy) {
                    return invert_quote(&quote);
                }
            }
        }
        match self.fetch_and_store_fx(conn, &base_currency, &quote_currency, as_of) {
            Ok(Some(quote)) => return Ok(direct_rate(&quote)),
            Ok(None) => {}
            Err(err) if !is_soft_market_error(&err) => return Err(err),
            Err(_) => {}
        }
        match self.fetch_and_store_fx(conn, &quote_currency, &base_currency, as_of) {
            Ok(Some(quote)) => return invert_quote(&quote),
            Err(err) if !is_soft_market_error(&err) => return Err(err),
            Ok(None) | Err(_) => {}
        }
        if let Some(quote) = direct {
            return Ok(direct_rate(&quote));
        }
        if let Some(quote) = inverse {
            return invert_quote(&quote);
        }
        Err(Error::MissingFx {
            base_currency,
            quote_currency,
        })
    }

    /// Value open positions and manual cash in the configured base currency.
    ///
    /// Closed positions (zero shares and zero cost) contribute zeros and do
    /// not require a price. A missing price or FX rate leaves that holding
    /// empty. Totals sum the valued remainder and stay empty only when every
    /// item in that aggregate is missing a price or FX rate. The net worth
    /// total is stricter: one unconverted liability leaves it empty.
    pub fn value_portfolio(
        &self,
        conn: &Connection,
        as_of: Option<NaiveDate>,
        policy: &CachePolicy,
    ) -> Result<PortfolioValuation> {
        let mut lookups = Lookups::load(conn)?;
        let cash_book = self.cash_book(conn, as_of, policy, &mut lookups)?;
        let mut positions = Vec::new();
        for position in list_positions(conn)? {
            positions.push(self.value_position(
                conn,
                &cash_book.base_currency,
                &position,
                as_of,
                policy,
                &mut lookups,
            )?);
        }
        let mut positions_bucket = PartialSum::default();
        let mut unrealized_bucket = PartialSum::default();
        let mut unpriced_position_count = 0u64;
        let mut missing_price_count = 0u64;
        let mut missing_fx_count = 0u64;
        for position in &positions {
            if position.shares.is_zero() {
                continue;
            }
            positions_bucket.add(position.market_value)?;
            unrealized_bucket.add(position.unrealized_pnl)?;
            if position.market_value.is_none() {
                unpriced_position_count += 1;
                count_gap(
                    position.gap.as_ref(),
                    &mut missing_price_count,
                    &mut missing_fx_count,
                );
            } else if matches!(position.gap, Some(ValuationGap::MissingFx { .. })) {
                missing_fx_count += 1;
            }
        }
        let mut crypto = Vec::new();
        for holding in list_crypto_holdings(conn)? {
            crypto.push(self.value_crypto(
                conn,
                &cash_book.base_currency,
                &holding,
                as_of,
                policy,
                &mut lookups,
            )?);
        }
        let mut crypto_bucket = PartialSum::default();
        for holding in &crypto {
            crypto_bucket.add(holding.market_value)?;
            if holding.cost_basis.is_some() {
                unrealized_bucket.add(holding.unrealized_pnl)?;
            }
            if holding.market_value.is_none() {
                unpriced_position_count += 1;
                count_gap(
                    holding.gap.as_ref(),
                    &mut missing_price_count,
                    &mut missing_fx_count,
                );
            } else if matches!(holding.gap, Some(ValuationGap::MissingFx { .. })) {
                missing_fx_count += 1;
            }
        }
        let mut manual = Vec::new();
        for item in list_manual_items(conn)? {
            manual.push(self.value_manual(
                conn,
                &cash_book.base_currency,
                &item,
                as_of,
                policy,
                &mut lookups,
            )?);
        }
        let mut manual_assets_bucket = PartialSum::default();
        let mut liabilities_bucket = PartialSum::default();
        for item in &manual {
            if item.is_liability {
                liabilities_bucket.add(item.amount_base)?;
            } else {
                manual_assets_bucket.add(item.amount_base)?;
            }
            if item.amount_base.is_none() {
                missing_fx_count += 1;
            }
        }
        for line in &cash_book.lines {
            if line.amount_base.is_none() {
                missing_fx_count += 1;
            }
        }
        let positions_market_value = positions_bucket.finish();
        let crypto_market_value = crypto_bucket.finish();
        let manual_assets_total = manual_assets_bucket.finish();
        let liabilities_total = liabilities_bucket.finish();
        let invested = combine_valued(&[
            (positions_market_value, positions_bucket.items),
            (crypto_market_value, crypto_bucket.items),
        ])?;
        let assets_total = combine_valued(&[
            (invested, positions_bucket.items + crypto_bucket.items),
            (cash_book.total_base, cash_book.lines.len() as u64),
            (manual_assets_total, manual_assets_bucket.items),
        ])?;
        let portfolio_total = net_worth(assets_total, &liabilities_bucket)?;
        Ok(PortfolioValuation {
            base_currency: cash_book.base_currency,
            positions,
            cash: cash_book.lines,
            account_cash: cash_book.accounts,
            crypto,
            manual,
            positions_market_value,
            crypto_market_value,
            cash_total: cash_book.total_base,
            manual_assets_total,
            liabilities_total,
            assets_total,
            portfolio_total,
            unrealized_pnl: unrealized_bucket.finish(),
            unpriced_position_count,
            missing_price_count,
            missing_fx_count,
        })
    }

    /// Convert every manual cash balance into the portfolio base currency.
    fn cash_book(
        &self,
        conn: &Connection,
        as_of: Option<NaiveDate>,
        policy: &CachePolicy,
        lookups: &mut Lookups,
    ) -> Result<CashBook> {
        let base_currency = get_base_currency(conn)?;
        let stored = list_account_cash(conn, None)?;
        let annual = crate::pillar2::latest_pillar2_values(conn)?;
        let mut labels = conn
            .prepare("SELECT label FROM accounts ORDER BY id")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for balance in &stored {
            if !labels.iter().any(|label| label == &balance.account_label) {
                labels.push(balance.account_label.clone());
            }
        }
        for label in annual.keys() {
            if !labels.iter().any(|existing| existing == label) {
                labels.push(label.clone());
            }
        }
        let mut lines = Vec::new();
        let mut accounts = Vec::new();
        let mut cash_bucket = PartialSum::default();
        for label in labels {
            let mut account_bucket = PartialSum::default();
            if let Some(latest) = annual.get(&label) {
                let balance = AccountCashBalance {
                    account_label: label.clone(),
                    currency: "CHF".to_string(),
                    amount: latest.value_chf,
                    updated_at: latest.updated_at.clone(),
                };
                let line =
                    self.value_cash_line(conn, &base_currency, &balance, as_of, policy, lookups)?;
                account_bucket.add(line.amount_base)?;
                cash_bucket.add(line.amount_base)?;
                lines.push(line);
            } else {
                for balance in stored
                    .iter()
                    .filter(|balance| balance.account_label == label)
                {
                    let line = self.value_cash_line(
                        conn,
                        &base_currency,
                        balance,
                        as_of,
                        policy,
                        lookups,
                    )?;
                    account_bucket.add(line.amount_base)?;
                    cash_bucket.add(line.amount_base)?;
                    lines.push(line);
                }
            }
            accounts.push(AccountCashTotal {
                account_label: label,
                total_base: account_bucket.finish(),
            });
        }
        Ok(CashBook {
            base_currency,
            lines,
            accounts,
            total_base: cash_bucket.finish(),
        })
    }

    fn fetch_and_store_price(
        &self,
        conn: &Connection,
        isin: &str,
        as_of: Option<NaiveDate>,
    ) -> Result<Option<PriceQuote>> {
        let fetched = self.prices.fetch_price(isin, as_of)?;
        let quote = fetched.normalized()?;
        if quote.isin != isin {
            return Err(Error::Provider {
                provider: "price",
                message: format!("provider returned {} for {isin}", quote.isin),
            });
        }
        let stored = upsert_market_price(conn, &quote)?;
        if as_of.is_some_and(|date| stored.as_of_date > date) {
            return Ok(None);
        }
        Ok(Some(stored))
    }

    fn fetch_and_store_fx(
        &self,
        conn: &Connection,
        base_currency: &str,
        quote_currency: &str,
        as_of: Option<NaiveDate>,
    ) -> Result<Option<FxQuote>> {
        let fetched = self.fx.fetch_rate(base_currency, quote_currency, as_of)?;
        let quote = fetched.normalized()?;
        if quote.base_currency != base_currency || quote.quote_currency != quote_currency {
            return Err(Error::Provider {
                provider: "fx",
                message: format!(
                    "provider returned {}/{} for {base_currency}/{quote_currency}",
                    quote.base_currency, quote.quote_currency
                ),
            });
        }
        let stored = upsert_fx_rate(conn, &quote)?;
        if as_of.is_some_and(|date| stored.as_of_date > date) {
            return Ok(None);
        }
        Ok(Some(stored))
    }

    fn value_position(
        &self,
        conn: &Connection,
        base_currency: &str,
        position: &StoredPosition,
        as_of: Option<NaiveDate>,
        policy: &CachePolicy,
        lookups: &mut Lookups,
    ) -> Result<PositionValuation> {
        let mut price = None;
        let mut market_value_native = None;
        let mut price_fx = None;
        let mut market_value = None;
        let mut price_gap = None;

        if position.shares.is_zero() {
            market_value_native = Some(Decimal::ZERO);
            market_value = Some(Decimal::ZERO);
        } else {
            let priced_isin = resolve_isin(&position.isin, &lookups.aliases)
                .unwrap_or_else(|_| position.isin.clone());
            match self.latest_price(conn, &priced_isin, as_of, policy) {
                Ok(quote) => {
                    let native = mul(position.shares, quote.price)?;
                    match self.fx_or_gap(
                        conn,
                        &quote.currency,
                        base_currency,
                        as_of,
                        policy,
                        lookups,
                    )? {
                        FxLookup::Rate(fx) => {
                            market_value = Some(mul(native, fx.rate)?);
                            price_fx = Some(fx);
                        }
                        FxLookup::Missing(gap) => price_gap = Some(gap),
                    }
                    market_value_native = Some(native);
                    price = Some(quote);
                }
                Err(Error::MissingPrice { isin }) => {
                    price_gap = Some(ValuationGap::MissingPrice { isin });
                }
                Err(err) => return Err(err),
            }
        }

        // A fill without a CHF value leaves the stored cost a partial sum, often
        // zero. Showing it would turn the missing cost into unrealized profit.
        let (cost_basis, cost_fx, cost_gap) = match position.known_cost_basis_chf() {
            None => (None, None, None),
            Some(cost) if cost.is_zero() => (Some(Decimal::ZERO), None, None),
            Some(cost) => {
                match self.fx_or_gap(conn, "CHF", base_currency, as_of, policy, lookups)? {
                    FxLookup::Rate(fx) => {
                        let converted = mul(cost, fx.rate)?;
                        (Some(converted), Some(fx), None)
                    }
                    FxLookup::Missing(gap) => (None, None, Some(gap)),
                }
            }
        };

        let unrealized = match (market_value, cost_basis) {
            (Some(market), Some(cost)) => Some(unrealized_pnl(position.shares, market, cost)?),
            _ => None,
        };
        let gap = price_gap.or(cost_gap);
        Ok(PositionValuation {
            account_label: position.account_label.clone(),
            isin: position.isin.clone(),
            security_name: position.security_name.clone(),
            shares: position.shares,
            price,
            market_value_native,
            price_fx,
            market_value,
            cost_basis_chf: position.cost_basis_chf,
            cost_fx,
            cost_basis,
            unrealized_pnl: unrealized,
            figures_incomplete: position.figures_incomplete,
            gap,
        })
    }

    fn value_crypto(
        &self,
        conn: &Connection,
        base_currency: &str,
        holding: &crate::crypto::CryptoHolding,
        as_of: Option<NaiveDate>,
        policy: &CachePolicy,
        lookups: &mut Lookups,
    ) -> Result<CryptoValuation> {
        let instrument = crate::currency::crypto_instrument_id(&holding.symbol)?;
        let mut price = None;
        let mut market_value_native = None;
        let mut price_fx = None;
        let mut market_value = None;
        let mut gap = None;
        match self.latest_price(conn, &instrument, as_of, policy) {
            Ok(quote) => {
                let native = mul(holding.quantity, quote.price)?;
                match self.fx_or_gap(
                    conn,
                    &quote.currency,
                    base_currency,
                    as_of,
                    policy,
                    lookups,
                )? {
                    FxLookup::Rate(fx) => {
                        market_value = Some(mul(native, fx.rate)?);
                        price_fx = Some(fx);
                    }
                    FxLookup::Missing(missing) => gap = Some(missing),
                }
                market_value_native = Some(native);
                price = Some(quote);
            }
            Err(Error::MissingPrice { isin }) => {
                gap = Some(ValuationGap::MissingPrice { isin });
            }
            Err(err) => return Err(err),
        }

        let cost_basis_native = match (holding.avg_buy_price, holding.quantity) {
            (Some(avg), quantity) => Some(mul(avg, quantity)?),
            _ => None,
        };
        let mut cost_basis = None;
        if let (Some(native_cost), Some(currency)) =
            (cost_basis_native, holding.cost_currency.as_deref())
        {
            match self.fx_or_gap(conn, currency, base_currency, as_of, policy, lookups)? {
                FxLookup::Rate(fx) => cost_basis = Some(mul(native_cost, fx.rate)?),
                FxLookup::Missing(missing) => {
                    if gap.is_none() {
                        gap = Some(missing);
                    }
                }
            }
        }
        let unrealized_pnl = match (market_value, cost_basis) {
            (Some(market), Some(cost)) => Some(
                market
                    .checked_sub(cost)
                    .ok_or_else(|| Error::Data("crypto unrealized P&L overflowed".to_string()))?,
            ),
            _ => None,
        };
        Ok(CryptoValuation {
            id: holding.id,
            symbol: holding.symbol.clone(),
            name: holding.name.clone(),
            account_label: holding.account_key.clone(),
            wallet_label: holding.wallet_label.clone(),
            quantity: holding.quantity,
            avg_buy_price: holding.avg_buy_price,
            cost_currency: holding.cost_currency.clone(),
            price,
            market_value_native,
            price_fx,
            market_value,
            cost_basis_native,
            cost_basis,
            unrealized_pnl,
            gap,
        })
    }

    fn value_manual(
        &self,
        conn: &Connection,
        base_currency: &str,
        item: &crate::manual::ManualItem,
        as_of: Option<NaiveDate>,
        policy: &CachePolicy,
        lookups: &mut Lookups,
    ) -> Result<ManualValuation> {
        let mut fx = None;
        let mut amount_base = None;
        let mut gap = None;
        match self.fx_or_gap(conn, &item.currency, base_currency, as_of, policy, lookups)? {
            FxLookup::Rate(rate) => {
                amount_base = Some(mul(item.amount, rate.rate)?);
                fx = Some(rate);
            }
            FxLookup::Missing(missing) => gap = Some(missing),
        }
        let signed_base =
            amount_base.map(|amount| if item.is_liability { -amount } else { amount });
        Ok(ManualValuation {
            id: item.id,
            name: item.name.clone(),
            category: item.category.clone(),
            is_liability: item.is_liability,
            amount_native: item.amount,
            currency: item.currency.clone(),
            owner_id: item.owner_id,
            notes: item.notes.clone(),
            institution: item.institution.clone(),
            fx,
            amount_base,
            signed_base,
            gap,
            updated_at: item.updated_at.clone(),
        })
    }

    fn value_cash_line(
        &self,
        conn: &Connection,
        base_currency: &str,
        balance: &AccountCashBalance,
        as_of: Option<NaiveDate>,
        policy: &CachePolicy,
        lookups: &mut Lookups,
    ) -> Result<CashValuation> {
        let account_label = balance.account_label.clone();
        let currency = balance.currency.clone();
        let amount_native = balance.amount;
        if amount_native.is_zero() {
            return Ok(CashValuation {
                account_label,
                currency,
                amount_native,
                fx: None,
                amount_base: Some(Decimal::ZERO),
                gap: None,
            });
        }
        match self.fx_or_gap(conn, &currency, base_currency, as_of, policy, lookups)? {
            FxLookup::Rate(fx) => {
                let amount_base = mul(amount_native, fx.rate)?;
                Ok(CashValuation {
                    account_label,
                    currency,
                    amount_native,
                    fx: Some(fx),
                    amount_base: Some(amount_base),
                    gap: None,
                })
            }
            FxLookup::Missing(gap) => Ok(CashValuation {
                account_label,
                currency,
                amount_native,
                fx: None,
                amount_base: None,
                gap: Some(gap),
            }),
        }
    }

    fn fx_or_gap(
        &self,
        conn: &Connection,
        base_currency: &str,
        quote_currency: &str,
        as_of: Option<NaiveDate>,
        policy: &CachePolicy,
        lookups: &mut Lookups,
    ) -> Result<FxLookup> {
        let pair = (base_currency.to_string(), quote_currency.to_string());
        if let Some(known) = lookups.fx.get(&pair) {
            return Ok(known.clone());
        }
        let lookup = match self.fx_rate(conn, base_currency, quote_currency, as_of, policy) {
            Ok(rate) => FxLookup::Rate(rate),
            Err(Error::MissingFx {
                base_currency,
                quote_currency,
            }) => FxLookup::Missing(ValuationGap::MissingFx {
                base_currency,
                quote_currency,
            }),
            Err(err) => return Err(err),
        };
        lookups.fx.insert(pair, lookup.clone());
        Ok(lookup)
    }
}

/// What every line of one valuation shares, read once: the ISIN aliases and
/// each currency pair resolved so far.
struct Lookups {
    aliases: BTreeMap<String, String>,
    fx: BTreeMap<(String, String), FxLookup>,
}

impl Lookups {
    fn load(conn: &Connection) -> Result<Self> {
        Ok(Self {
            aliases: alias_map(conn)?,
            fx: BTreeMap::new(),
        })
    }
}

#[derive(Clone)]
enum FxLookup {
    Rate(ResolvedFx),
    Missing(ValuationGap),
}

/// Insert or replace one price. The same ISIN, date, currency, and source update in place.
pub fn upsert_market_price(conn: &Connection, quote: &PriceQuote) -> Result<PriceQuote> {
    let quote = quote.normalized()?;
    conn.execute(
        "INSERT INTO market_prices (isin, as_of_date, price, currency, source, fetched_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (isin, as_of_date, currency, source) DO UPDATE SET
            price = excluded.price,
            fetched_at = excluded.fetched_at",
        params![
            quote.isin,
            quote.as_of_date.to_string(),
            canonical_decimal(quote.price),
            quote.currency,
            quote.source,
            format_timestamp(quote.fetched_at),
        ],
    )?;
    Ok(quote)
}

/// Insert or replace one FX rate. The same pair, date, and source update in place.
pub fn upsert_fx_rate(conn: &Connection, quote: &FxQuote) -> Result<FxQuote> {
    let quote = quote.normalized()?;
    conn.execute(
        "INSERT INTO fx_rates (
            base_currency, quote_currency, as_of_date, rate, source, fetched_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (base_currency, quote_currency, as_of_date, source) DO UPDATE SET
            rate = excluded.rate,
            fetched_at = excluded.fetched_at",
        params![
            quote.base_currency,
            quote.quote_currency,
            quote.as_of_date.to_string(),
            canonical_decimal(quote.rate),
            quote.source,
            format_timestamp(quote.fetched_at),
        ],
    )?;
    Ok(quote)
}

/// Store a manual price. `source` defaults to [`MANUAL_SOURCE`].
pub fn set_manual_price(
    conn: &Connection,
    isin: &str,
    as_of_date: &str,
    price: Decimal,
    currency: &str,
    source: Option<&str>,
) -> Result<PriceQuote> {
    let quote = PriceQuote::new(
        isin,
        parse_iso_date(as_of_date)?,
        price,
        currency,
        source.unwrap_or(MANUAL_SOURCE),
        Utc::now(),
    )?;
    upsert_market_price(conn, &quote)
}

/// The manual price override for `isin`, when one is stored.
///
/// While it exists, valuation uses it in place of every automatic quote and a
/// market refresh leaves the instrument alone.
pub fn manual_price_override(conn: &Connection, isin: &str) -> Result<Option<PriceQuote>> {
    let isin = normalize_instrument_id(isin)?;
    Ok(load_latest_price(conn, &isin, None)?.filter(is_manual_override))
}

/// Remove every manual price stored for `isin`. Returns the number of rows removed.
///
/// Automatic quotes stay in the cache, so the latest one applies again at once.
pub fn clear_manual_price(conn: &Connection, isin: &str) -> Result<usize> {
    let isin = normalize_instrument_id(isin)?;
    let removed = conn.execute(
        "DELETE FROM market_prices WHERE isin = ?1 AND source = ?2",
        params![isin, MANUAL_SOURCE],
    )?;
    Ok(removed)
}

/// Store a manual FX rate. `source` defaults to [`MANUAL_SOURCE`].
///
/// `rate` is the amount of `quote_currency` per 1 `base_currency`.
pub fn set_manual_fx_rate(
    conn: &Connection,
    base_currency: &str,
    quote_currency: &str,
    as_of_date: &str,
    rate: Decimal,
    source: Option<&str>,
) -> Result<FxQuote> {
    let quote = FxQuote::new(
        base_currency,
        quote_currency,
        parse_iso_date(as_of_date)?,
        rate,
        source.unwrap_or(MANUAL_SOURCE),
        Utc::now(),
    )?;
    upsert_fx_rate(conn, &quote)
}

/// List cached prices, optionally for one ISIN, oldest date first.
pub fn list_market_prices(conn: &Connection, isin: Option<&str>) -> Result<Vec<PriceQuote>> {
    let isin = isin.map(normalize_instrument_id).transpose()?;
    let mut stmt = conn.prepare(
        "SELECT isin, as_of_date, price, currency, source, fetched_at
         FROM market_prices
         WHERE (?1 IS NULL OR isin = ?1)
         ORDER BY isin, as_of_date, source",
    )?;
    let rows = stmt.query_map(params![isin], map_price_row)?;
    collect_prices(rows)
}

/// Newest date of any cached price.
pub fn latest_price_date(conn: &Connection) -> Result<Option<NaiveDate>> {
    newest_date(conn, "SELECT MAX(as_of_date) FROM market_prices")
}

/// Newest date of any cached exchange rate.
pub fn latest_fx_date(conn: &Connection) -> Result<Option<NaiveDate>> {
    newest_date(conn, "SELECT MAX(as_of_date) FROM fx_rates")
}

fn newest_date(conn: &Connection, sql: &str) -> Result<Option<NaiveDate>> {
    conn.query_row(sql, [], |row| row.get::<_, Option<String>>(0))?
        .map(|text| parse_date(&text))
        .transpose()
}

/// List cached FX rates, oldest date first.
pub fn list_fx_rates(conn: &Connection) -> Result<Vec<FxQuote>> {
    let mut stmt = conn.prepare(
        "SELECT base_currency, quote_currency, as_of_date, rate, source, fetched_at
         FROM fx_rates
         ORDER BY base_currency, quote_currency, as_of_date, source",
    )?;
    let rows = stmt.query_map([], map_fx_row)?;
    collect_fx(rows)
}

/// Parse `YYYY-MM-DD`.
pub fn parse_iso_date(raw: &str) -> Result<NaiveDate> {
    let text = raw.trim();
    NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| Error::InvalidDate(text.to_string()))
}

/// Cash section of a valuation: each currency, its converted amount, and the
/// account and portfolio totals. A missing FX rate is named and is not filled in.
pub fn render_cash_report(valuation: &PortfolioValuation) -> String {
    let base = &valuation.base_currency;
    let mut out = String::from("Cash:\n");
    if valuation.account_cash.is_empty() {
        out.push_str("  None.\n\n");
        return out;
    }
    for account in &valuation.account_cash {
        out.push_str(&format!("  {}\n", account.account_label));
        let lines: Vec<&CashValuation> = valuation
            .cash
            .iter()
            .filter(|line| line.account_label == account.account_label)
            .collect();
        if lines.is_empty() {
            out.push_str("    no manual cash\n");
        }
        for line in lines {
            out.push_str(&format!(
                "    balance {}: {}\n",
                line.currency,
                canonical_decimal(line.amount_native)
            ));
            if let Some(fx) = &line.fx {
                push_fx(&mut out, fx);
            }
            push_money(&mut out, &format!("converted ({base})"), line.amount_base);
            if let Some(gap) = &line.gap {
                out.push_str(&format!("    gap: {}\n", gap_label(gap)));
            }
        }
        push_money(
            &mut out,
            &format!("cash total ({base})"),
            account.total_base,
        );
    }
    out.push('\n');
    out
}

/// Plain-text valuation report. Missing amounts are written as `missing`.
pub fn render_valuation(valuation: &PortfolioValuation) -> String {
    let base = &valuation.base_currency;
    let mut out = format!("Base currency: {base}\n\nPositions:\n");
    if valuation.positions.is_empty() {
        out.push_str("  None.\n");
    }
    for position in &valuation.positions {
        out.push_str(&format!(
            "  {}  {}  {}\n",
            position.account_label, position.isin, position.security_name
        ));
        out.push_str(&format!(
            "    shares: {}\n",
            canonical_decimal(position.shares)
        ));
        match &position.price {
            Some(price) => out.push_str(&format!(
                "    price: {} {} as of {} ({})\n",
                canonical_decimal(price.price),
                price.currency,
                price.as_of_date,
                price.source
            )),
            None => out.push_str("    price: missing\n"),
        }
        if let Some(native) = position.market_value_native {
            let currency = position
                .price
                .as_ref()
                .map(|price| price.currency.as_str())
                .unwrap_or(base);
            out.push_str(&format!(
                "    market value ({currency}): {}\n",
                canonical_decimal(native)
            ));
        }
        if let Some(fx) = &position.price_fx {
            push_fx(&mut out, fx);
        }
        push_money(
            &mut out,
            &format!("market value ({base})"),
            position.market_value,
        );
        if position.figures_incomplete {
            out.push_str("    cost basis (CHF): missing\n");
        } else {
            out.push_str(&format!(
                "    cost basis (CHF): {}\n",
                canonical_decimal(position.cost_basis_chf)
            ));
        }
        if let Some(fx) = &position.cost_fx {
            push_fx(&mut out, fx);
        }
        push_money(
            &mut out,
            &format!("cost basis ({base})"),
            position.cost_basis,
        );
        push_money(
            &mut out,
            &format!("unrealized P&L ({base})"),
            position.unrealized_pnl,
        );
        if position.figures_incomplete {
            out.push_str("    figures incomplete: yes\n");
        }
        if let Some(gap) = &position.gap {
            out.push_str(&format!("    gap: {}\n", gap_label(gap)));
        }
    }
    out.push('\n');
    out.push_str(&render_cash_report(valuation));
    out.push_str("Crypto:\n");
    if valuation.crypto.is_empty() {
        out.push_str("  None.\n");
    }
    for holding in &valuation.crypto {
        out.push_str(&format!(
            "  {}  {}  {}\n",
            holding.wallet_label, holding.symbol, holding.name
        ));
        out.push_str(&format!(
            "    quantity: {}\n",
            canonical_decimal(holding.quantity)
        ));
        match &holding.price {
            Some(price) => out.push_str(&format!(
                "    price: {} {} as of {} ({})\n",
                canonical_decimal(price.price),
                price.currency,
                price.as_of_date,
                price.source
            )),
            None => out.push_str("    price: missing\n"),
        }
        push_money(
            &mut out,
            &format!("market value ({base})"),
            holding.market_value,
        );
        push_money(
            &mut out,
            &format!("unrealized P&L ({base})"),
            holding.unrealized_pnl,
        );
    }
    out.push('\n');
    out.push_str(&format!("Totals ({base}):\n"));
    push_total(&mut out, "positions", valuation.positions_market_value);
    push_total(&mut out, "crypto", valuation.crypto_market_value);
    push_total(&mut out, "cash", valuation.cash_total);
    push_total(&mut out, "manual assets", valuation.manual_assets_total);
    push_total(&mut out, "liabilities", valuation.liabilities_total);
    push_total(&mut out, "portfolio", valuation.portfolio_total);
    push_total(&mut out, "unrealized P&L", valuation.unrealized_pnl);
    out
}

fn push_fx(out: &mut String, fx: &ResolvedFx) {
    if fx.base_currency == fx.quote_currency {
        return;
    }
    let inverse = if fx.inverted { " (inverse)" } else { "" };
    out.push_str(&format!(
        "    fx {}/{}: {}{inverse}\n",
        fx.base_currency,
        fx.quote_currency,
        canonical_decimal(fx.rate)
    ));
}

fn push_money(out: &mut String, label: &str, value: Option<Decimal>) {
    match value {
        Some(value) => out.push_str(&format!("    {label}: {}\n", canonical_decimal(value))),
        None => out.push_str(&format!("    {label}: missing\n")),
    }
}

fn push_total(out: &mut String, label: &str, value: Option<Decimal>) {
    match value {
        Some(value) => out.push_str(&format!("  {label}: {}\n", canonical_decimal(value))),
        None => out.push_str(&format!("  {label}: missing\n")),
    }
}

fn gap_label(gap: &ValuationGap) -> String {
    match gap {
        ValuationGap::MissingPrice { isin } => format!("no price for {isin}"),
        ValuationGap::MissingFx {
            base_currency,
            quote_currency,
        } => format!("no FX rate from {base_currency} to {quote_currency}"),
    }
}

/// Latest manual price for `isin`. The date is found in the primary key alone.
const LATEST_MANUAL_PRICE: &str = "
SELECT isin, as_of_date, price, currency, source, fetched_at
FROM market_prices
WHERE isin = ?1 AND source = 'manual' AND as_of_date = (
    SELECT MAX(as_of_date) FROM market_prices
    WHERE isin = ?1 AND source = 'manual' AND (?2 IS NULL OR as_of_date <= ?2)
)
ORDER BY fetched_at DESC, rowid
LIMIT 1";

/// Latest price for `isin` from any source.
const LATEST_PRICE: &str = "
SELECT isin, as_of_date, price, currency, source, fetched_at
FROM market_prices
WHERE isin = ?1 AND (?2 IS NULL OR as_of_date <= ?2)
ORDER BY as_of_date DESC, fetched_at DESC, rowid
LIMIT 1";

/// Latest stored price for `isin`, optionally on or before `as_of`.
///
/// A manual row wins over automatic quotes with a later date. Within each
/// group the newest date wins, then the newest fetch. Two queries let the
/// indexes find the row without reading the whole price history.
fn load_latest_price(
    conn: &Connection,
    isin: &str,
    as_of: Option<NaiveDate>,
) -> Result<Option<PriceQuote>> {
    let as_of = as_of.map(|date| date.to_string());
    for sql in [LATEST_MANUAL_PRICE, LATEST_PRICE] {
        let row = conn
            .prepare_cached(sql)?
            .query_row(params![isin, as_of], map_price_row)
            .optional()?;
        if let Some(row) = row {
            return price_from_row(row).map(Some);
        }
    }
    Ok(None)
}

fn is_manual_override(quote: &PriceQuote) -> bool {
    quote.source == MANUAL_SOURCE
}

fn load_latest_fx(
    conn: &Connection,
    base_currency: &str,
    quote_currency: &str,
    as_of: Option<NaiveDate>,
) -> Result<Option<FxQuote>> {
    let as_of = as_of.map(|date| date.to_string());
    let row = conn
        .prepare_cached(
            "SELECT base_currency, quote_currency, as_of_date, rate, source, fetched_at
             FROM fx_rates
             WHERE base_currency = ?1 AND quote_currency = ?2
               AND (?3 IS NULL OR as_of_date <= ?3)
             ORDER BY as_of_date DESC, fetched_at DESC
             LIMIT 1",
        )?
        .query_row(params![base_currency, quote_currency, as_of], map_fx_row)
        .optional()?;
    row.map(fx_from_row).transpose()
}

struct PriceRow {
    isin: String,
    as_of_date: String,
    price: String,
    currency: String,
    source: String,
    fetched_at: String,
}

struct FxRow {
    base_currency: String,
    quote_currency: String,
    as_of_date: String,
    rate: String,
    source: String,
    fetched_at: String,
}

fn map_price_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PriceRow> {
    Ok(PriceRow {
        isin: row.get(0)?,
        as_of_date: row.get(1)?,
        price: row.get(2)?,
        currency: row.get(3)?,
        source: row.get(4)?,
        fetched_at: row.get(5)?,
    })
}

fn map_fx_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<FxRow> {
    Ok(FxRow {
        base_currency: row.get(0)?,
        quote_currency: row.get(1)?,
        as_of_date: row.get(2)?,
        rate: row.get(3)?,
        source: row.get(4)?,
        fetched_at: row.get(5)?,
    })
}

fn collect_prices(
    rows: rusqlite::MappedRows<'_, impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<PriceRow>>,
) -> Result<Vec<PriceQuote>> {
    let mut quotes = Vec::new();
    for row in rows {
        quotes.push(price_from_row(row?)?);
    }
    Ok(quotes)
}

fn collect_fx(
    rows: rusqlite::MappedRows<'_, impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<FxRow>>,
) -> Result<Vec<FxQuote>> {
    let mut quotes = Vec::new();
    for row in rows {
        quotes.push(fx_from_row(row?)?);
    }
    Ok(quotes)
}

fn price_from_row(row: PriceRow) -> Result<PriceQuote> {
    PriceQuote::new(
        &row.isin,
        parse_iso_date(&row.as_of_date)?,
        parse_decimal(&row.price)?,
        &row.currency,
        &row.source,
        parse_timestamp(&row.fetched_at)?,
    )
}

fn fx_from_row(row: FxRow) -> Result<FxQuote> {
    FxQuote::new(
        &row.base_currency,
        &row.quote_currency,
        parse_iso_date(&row.as_of_date)?,
        parse_decimal(&row.rate)?,
        &row.source,
        parse_timestamp(&row.fetched_at)?,
    )
}

fn direct_rate(quote: &FxQuote) -> ResolvedFx {
    ResolvedFx {
        base_currency: quote.base_currency.clone(),
        quote_currency: quote.quote_currency.clone(),
        as_of_date: Some(quote.as_of_date),
        rate: quote.rate,
        source: quote.source.clone(),
        inverted: false,
    }
}

fn invert_quote(quote: &FxQuote) -> Result<ResolvedFx> {
    Ok(ResolvedFx {
        base_currency: quote.quote_currency.clone(),
        quote_currency: quote.base_currency.clone(),
        as_of_date: Some(quote.as_of_date),
        rate: invert_rate(quote.rate)?,
        source: quote.source.clone(),
        inverted: true,
    })
}

fn identity_rate(currency: &str, as_of: Option<NaiveDate>) -> ResolvedFx {
    ResolvedFx {
        base_currency: currency.to_string(),
        quote_currency: currency.to_string(),
        as_of_date: as_of,
        rate: Decimal::ONE,
        source: IDENTITY_SOURCE.to_string(),
        inverted: false,
    }
}

fn invert_rate(rate: Decimal) -> Result<Decimal> {
    if rate <= Decimal::ZERO {
        return Err(Error::InvalidFxRate);
    }
    let inverted = Decimal::ONE
        .checked_div(rate)
        .ok_or_else(|| Error::Data("FX rate could not be inverted".to_string()))?;
    canonicalize(inverted)
}

fn is_fresh(fetched_at: DateTime<Utc>, policy: &CachePolicy) -> bool {
    let Some(max_age) = policy.max_age else {
        return true;
    };
    let Ok(max_age) = chrono::Duration::from_std(max_age) else {
        return true;
    };
    policy.now.signed_duration_since(fetched_at) <= max_age
}

fn is_soft_market_error(err: &Error) -> bool {
    matches!(
        err,
        Error::MissingPrice { .. }
            | Error::MissingFx { .. }
            | Error::Provider { .. }
            | Error::InvalidPrice
            | Error::InvalidFxRate
            | Error::InvalidCurrency(_)
            | Error::InvalidIsin(_)
            | Error::InvalidSource
            | Error::InvalidDate(_)
    )
}

fn unrealized_pnl(shares: Decimal, market_value: Decimal, cost_basis: Decimal) -> Result<Decimal> {
    let pnl = if shares.is_sign_negative() {
        cost_basis.checked_add(market_value)
    } else {
        market_value.checked_sub(cost_basis)
    };
    pnl.ok_or_else(|| Error::Data("decimal overflow while computing unrealized P&L".to_string()))
}

fn mul(left: Decimal, right: Decimal) -> Result<Decimal> {
    left.checked_mul(right)
        .ok_or_else(|| Error::Data("decimal overflow".to_string()))
}

fn add_decimal(left: Decimal, right: Decimal) -> Result<Decimal> {
    left.checked_add(right)
        .ok_or_else(|| Error::Data("decimal overflow while summing values".to_string()))
}

/// Running sum of valued amounts. Missing items are counted and skipped.
#[derive(Debug, Default)]
pub(crate) struct PartialSum {
    pub(crate) sum: Decimal,
    valued: u64,
    pub(crate) items: u64,
}

impl PartialSum {
    pub(crate) fn add(&mut self, next: Option<Decimal>) -> Result<()> {
        self.items += 1;
        if let Some(next) = next {
            self.sum = add_decimal(self.sum, next)?;
            self.valued += 1;
        }
        Ok(())
    }

    pub(crate) fn finish(&self) -> Option<Decimal> {
        if self.valued == 0 && self.items > 0 {
            None
        } else {
            Some(self.sum)
        }
    }

    /// True when at least one added item had no value.
    pub(crate) fn has_missing(&self) -> bool {
        self.valued < self.items
    }
}

fn count_gap(gap: Option<&ValuationGap>, missing_price: &mut u64, missing_fx: &mut u64) {
    match gap {
        Some(ValuationGap::MissingPrice { .. }) => *missing_price += 1,
        Some(ValuationGap::MissingFx { .. }) => *missing_fx += 1,
        None => {}
    }
}

/// Combine bucket totals. Empty buckets contribute zero. A bucket that has
/// items but no valued amount is skipped. The result is `None` only when
/// every bucket with items is unvalued.
pub(crate) fn combine_valued(parts: &[(Option<Decimal>, u64)]) -> Result<Option<Decimal>> {
    let mut sum = Decimal::ZERO;
    let mut valued_buckets = 0u64;
    let mut item_buckets = 0u64;
    for (total, items) in parts {
        if *items == 0 {
            continue;
        }
        item_buckets += 1;
        if let Some(total) = total {
            sum = add_decimal(sum, *total)?;
            valued_buckets += 1;
        }
    }
    if valued_buckets == 0 && item_buckets > 0 {
        Ok(None)
    } else {
        Ok(Some(sum))
    }
}

/// Net worth from the valued assets and the liabilities bucket.
///
/// One liability without a base-currency value makes the result `None`. A
/// partial liability sum would drop that debt and overstate net worth.
pub(crate) fn net_worth(
    assets: Option<Decimal>,
    liabilities: &PartialSum,
) -> Result<Option<Decimal>> {
    if liabilities.has_missing() {
        return Ok(None);
    }
    let assets = match assets {
        Some(assets) => assets,
        None if liabilities.items > 0 => Decimal::ZERO,
        None => return Ok(None),
    };
    assets
        .checked_sub(liabilities.sum)
        .map(Some)
        .ok_or_else(|| Error::Data("decimal overflow while summing values".to_string()))
}

fn canonicalize(value: Decimal) -> Result<Decimal> {
    let text = canonical_decimal(value);
    Decimal::from_str(&text).map_err(|_| Error::Data(format!("invalid decimal '{text}'")))
}

fn format_timestamp(dt: DateTime<Utc>) -> String {
    truncate_utc_seconds(dt)
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn truncate_utc_seconds(dt: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::from_timestamp(dt.timestamp(), 0).unwrap_or(dt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::DepotCsvParser;
    use crate::settings::{get_base_currency, DEFAULT_BASE_CURRENCY};
    use crate::storage::{import_bytes, open_in_memory, set_cash_balance};
    use chrono::TimeZone;
    use std::cell::Cell;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    fn ts(year: i32, month: u32, day: u32, hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(year, month, day, hour, 0, 0).unwrap()
    }

    fn price(
        isin: &str,
        date: NaiveDate,
        amount: &str,
        currency: &str,
        source: &str,
        fetched_at: DateTime<Utc>,
    ) -> PriceQuote {
        PriceQuote::new(isin, date, dec(amount), currency, source, fetched_at).unwrap()
    }

    fn fx(
        base: &str,
        quote: &str,
        date: NaiveDate,
        rate: &str,
        source: &str,
        fetched_at: DateTime<Utc>,
    ) -> FxQuote {
        FxQuote::new(base, quote, date, dec(rate), source, fetched_at).unwrap()
    }

    /// In-memory price book.
    #[derive(Debug, Clone, Default)]
    struct ManualPriceProvider {
        quotes: Vec<PriceQuote>,
    }

    impl ManualPriceProvider {
        fn new(quotes: impl IntoIterator<Item = PriceQuote>) -> Self {
            Self {
                quotes: quotes.into_iter().collect(),
            }
        }
    }

    impl PriceProvider for ManualPriceProvider {
        fn fetch_price(&self, isin: &str, as_of: Option<NaiveDate>) -> Result<PriceQuote> {
            let isin = normalize_instrument_id(isin)?;
            self.quotes
                .iter()
                .filter(|quote| quote.isin == isin && within_as_of(quote.as_of_date, as_of))
                .max_by(|left, right| {
                    left.as_of_date
                        .cmp(&right.as_of_date)
                        .then(left.fetched_at.cmp(&right.fetched_at))
                })
                .cloned()
                .ok_or(Error::MissingPrice { isin })
        }
    }

    /// In-memory FX book.
    #[derive(Debug, Clone, Default)]
    struct ManualFxProvider {
        quotes: Vec<FxQuote>,
    }

    impl ManualFxProvider {
        fn new(quotes: impl IntoIterator<Item = FxQuote>) -> Self {
            Self {
                quotes: quotes.into_iter().collect(),
            }
        }
    }

    impl FxRateProvider for ManualFxProvider {
        fn fetch_rate(
            &self,
            base_currency: &str,
            quote_currency: &str,
            as_of: Option<NaiveDate>,
        ) -> Result<FxQuote> {
            let base_currency = normalize_currency(base_currency)?;
            let quote_currency = normalize_currency(quote_currency)?;
            self.quotes
                .iter()
                .filter(|quote| {
                    quote.base_currency == base_currency
                        && quote.quote_currency == quote_currency
                        && within_as_of(quote.as_of_date, as_of)
                })
                .max_by(|left, right| {
                    left.as_of_date
                        .cmp(&right.as_of_date)
                        .then(left.fetched_at.cmp(&right.fetched_at))
                })
                .cloned()
                .ok_or(Error::MissingFx {
                    base_currency,
                    quote_currency,
                })
        }
    }

    fn within_as_of(as_of_date: NaiveDate, as_of: Option<NaiveDate>) -> bool {
        as_of.is_none_or(|date| as_of_date <= date)
    }

    struct ProbePrice {
        quotes: Vec<PriceQuote>,
        calls: Cell<u32>,
        fail: Cell<bool>,
    }

    impl PriceProvider for ProbePrice {
        fn fetch_price(&self, isin: &str, as_of: Option<NaiveDate>) -> Result<PriceQuote> {
            self.calls.set(self.calls.get() + 1);
            if self.fail.get() {
                return Err(Error::Provider {
                    provider: "probe",
                    message: "offline".to_string(),
                });
            }
            ManualPriceProvider::new(self.quotes.clone()).fetch_price(isin, as_of)
        }
    }

    struct ProbeFx {
        quotes: Vec<FxQuote>,
        calls: Cell<u32>,
        fail: Cell<bool>,
    }

    impl FxRateProvider for ProbeFx {
        fn fetch_rate(
            &self,
            base_currency: &str,
            quote_currency: &str,
            as_of: Option<NaiveDate>,
        ) -> Result<FxQuote> {
            self.calls.set(self.calls.get() + 1);
            if self.fail.get() {
                return Err(Error::Provider {
                    provider: "probe",
                    message: "offline".to_string(),
                });
            }
            ManualFxProvider::new(self.quotes.clone()).fetch_rate(
                base_currency,
                quote_currency,
                as_of,
            )
        }
    }

    #[test]
    fn price_upsert_is_idempotent_and_latest_as_of_wins() {
        let conn = open_in_memory().unwrap();
        let early = ts(2024, 6, 1, 8);
        let later = ts(2024, 6, 1, 18);
        upsert_market_price(
            &conn,
            &price(
                "ie00synth001",
                day(2024, 1, 1),
                "10.00",
                "usd",
                "manual",
                early,
            ),
        )
        .unwrap();
        upsert_market_price(
            &conn,
            &price(
                "IE00SYNTH001",
                day(2024, 1, 1),
                "11",
                "CHF",
                "manual",
                later,
            ),
        )
        .unwrap();
        upsert_market_price(
            &conn,
            &price("IE00SYNTH001", day(2024, 1, 1), "9", "EUR", "other", early),
        )
        .unwrap();
        upsert_market_price(
            &conn,
            &price(
                "IE00SYNTH001",
                day(2024, 1, 10),
                "12.50",
                "USD",
                "manual",
                early,
            ),
        )
        .unwrap();

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM market_prices", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 4);
        let raw: String = conn
            .query_row(
                "SELECT price FROM market_prices
                 WHERE isin = 'IE00SYNTH001' AND as_of_date = '2024-01-01'
                   AND currency = 'CHF' AND source = 'manual'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, "11");
        let usd: String = conn
            .query_row(
                "SELECT price FROM market_prices
                 WHERE isin = 'IE00SYNTH001' AND as_of_date = '2024-01-01'
                   AND currency = 'USD' AND source = 'manual'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(usd, "10");

        let engine = CachingPricingService::new(NoopProvider, NoopProvider);
        let policy = CachePolicy::default().at(later);
        let latest = engine
            .latest_price(&conn, "IE00SYNTH001", None, &policy)
            .unwrap();
        assert_eq!(latest.as_of_date, day(2024, 1, 10));
        assert_eq!(latest.price, dec("12.5"));
        assert_eq!(latest.currency, "USD");

        let on_day = engine
            .latest_price(&conn, "IE00SYNTH001", Some(day(2024, 1, 1)), &policy)
            .unwrap();
        assert_eq!(on_day.price, dec("11"));
        assert_eq!(on_day.currency, "CHF");
        assert_eq!(on_day.fetched_at, later);

        let before = engine
            .latest_price(&conn, "IE00SYNTH001", Some(day(2023, 12, 31)), &policy)
            .unwrap_err();
        assert!(matches!(before, Error::MissingPrice { .. }));
    }

    #[test]
    fn fx_upsert_identity_and_inverse_fallback() {
        let conn = open_in_memory().unwrap();
        let now = ts(2024, 6, 1, 0);
        upsert_fx_rate(
            &conn,
            &fx("CHF", "CHF", day(2024, 6, 1), "2", "manual", now),
        )
        .unwrap();
        upsert_fx_rate(
            &conn,
            &fx("eur", "usd", day(2024, 6, 1), "1.250", "manual", now),
        )
        .unwrap();
        upsert_fx_rate(
            &conn,
            &fx("EUR", "USD", day(2024, 6, 1), "1.25", "manual", now),
        )
        .unwrap();
        upsert_fx_rate(
            &conn,
            &fx("EUR", "USD", day(2024, 5, 1), "1.10", "manual", now),
        )
        .unwrap();

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM fx_rates", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 3);
        let raw: String = conn
            .query_row(
                "SELECT rate FROM fx_rates
                 WHERE base_currency = 'EUR' AND quote_currency = 'USD' AND as_of_date = '2024-06-01'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, "1.25");

        let engine = CachingPricingService::new(NoopProvider, NoopProvider);
        let policy = CachePolicy::default().at(now);
        let identity = engine.fx_rate(&conn, "chf", "CHF", None, &policy).unwrap();
        assert_eq!(identity.rate, Decimal::ONE);
        assert_eq!(identity.source, "identity");
        assert!(!identity.inverted);

        let inverse = engine.fx_rate(&conn, "USD", "EUR", None, &policy).unwrap();
        assert!(inverse.inverted);
        assert_eq!(inverse.rate, dec("0.8"));
        assert_eq!(inverse.base_currency, "USD");
        assert_eq!(inverse.quote_currency, "EUR");
        assert_eq!(list_fx_rates(&conn).unwrap().len(), 3);

        let older = engine
            .fx_rate(&conn, "USD", "EUR", Some(day(2024, 5, 15)), &policy)
            .unwrap();
        assert_eq!(older.as_of_date, Some(day(2024, 5, 1)));
        assert_eq!(older.rate, invert_rate(dec("1.10")).unwrap());
    }

    #[test]
    fn direct_fx_beats_inverse_and_fresh_inverse_beats_stale_direct() {
        let conn = open_in_memory().unwrap();
        let old = ts(2024, 6, 1, 0);
        let now = ts(2024, 6, 2, 12);
        upsert_fx_rate(
            &conn,
            &fx("USD", "EUR", day(2024, 6, 2), "0.5", "manual", now),
        )
        .unwrap();
        upsert_fx_rate(
            &conn,
            &fx("EUR", "USD", day(2024, 6, 2), "1.25", "manual", now),
        )
        .unwrap();
        let engine = CachingPricingService::new(NoopProvider, NoopProvider);
        let policy = CachePolicy::default().at(now);
        let direct = engine.fx_rate(&conn, "USD", "EUR", None, &policy).unwrap();
        assert!(!direct.inverted);
        assert_eq!(direct.rate, dec("0.5"));

        let conn = open_in_memory().unwrap();
        upsert_fx_rate(
            &conn,
            &fx("USD", "EUR", day(2024, 6, 1), "0.5", "manual", old),
        )
        .unwrap();
        upsert_fx_rate(
            &conn,
            &fx("EUR", "USD", day(2024, 6, 2), "1.25", "manual", now),
        )
        .unwrap();
        let stale = CachePolicy::default()
            .at(now)
            .max_age(Duration::from_secs(3600));
        let inverse = engine.fx_rate(&conn, "USD", "EUR", None, &stale).unwrap();
        assert!(inverse.inverted);
        assert_eq!(inverse.rate, dec("0.8"));
    }

    #[test]
    fn cache_hit_skips_the_provider_and_a_miss_persists_the_quote() {
        let conn = open_in_memory().unwrap();
        let now = ts(2024, 6, 2, 12);
        let cached = price("US00SYNTH001", day(2024, 6, 1), "10", "USD", "cache", now);
        upsert_market_price(&conn, &cached).unwrap();
        let probe = ProbePrice {
            quotes: vec![price(
                "US00SYNTH001",
                day(2024, 6, 2),
                "99",
                "USD",
                "static",
                now,
            )],
            calls: Cell::new(0),
            fail: Cell::new(false),
        };
        let engine = CachingPricingService::new(&probe, NoopProvider);
        let policy = CachePolicy::default()
            .at(now)
            .max_age(Duration::from_secs(3600));
        let hit = engine
            .latest_price(&conn, "US00SYNTH001", None, &policy)
            .unwrap();
        assert_eq!(hit.price, dec("10"));
        assert_eq!(probe.calls.get(), 0);

        let refreshed = engine
            .latest_price(&conn, "US00SYNTH001", None, &policy.force_refresh())
            .unwrap();
        assert_eq!(refreshed.price, dec("99"));
        assert_eq!(refreshed.source, "static");
        assert_eq!(probe.calls.get(), 1);
        assert_eq!(
            list_market_prices(&conn, Some("US00SYNTH001"))
                .unwrap()
                .iter()
                .find(|quote| quote.as_of_date == day(2024, 6, 2))
                .unwrap()
                .price,
            dec("99")
        );

        let conn = open_in_memory().unwrap();
        let probe = ProbePrice {
            quotes: vec![cached.clone()],
            calls: Cell::new(0),
            fail: Cell::new(false),
        };
        let engine = CachingPricingService::new(&probe, NoopProvider);
        let fetched = engine
            .latest_price(&conn, "US00SYNTH001", None, &policy)
            .unwrap();
        assert_eq!(fetched.price, dec("10"));
        assert_eq!(probe.calls.get(), 1);
        let again = engine
            .latest_price(&conn, "US00SYNTH001", None, &policy)
            .unwrap();
        assert_eq!(again.price, dec("10"));
        assert_eq!(probe.calls.get(), 1);
    }

    #[test]
    fn provider_error_falls_back_to_a_stale_price_and_does_not_invent_one() {
        let conn = open_in_memory().unwrap();
        let now = ts(2024, 6, 2, 12);
        let stale_at = ts(2024, 6, 1, 0);
        upsert_market_price(
            &conn,
            &price(
                "US00SYNTH001",
                day(2024, 6, 1),
                "10",
                "USD",
                "cache",
                stale_at,
            ),
        )
        .unwrap();
        let probe = ProbePrice {
            quotes: vec![],
            calls: Cell::new(0),
            fail: Cell::new(true),
        };
        let engine = CachingPricingService::new(&probe, NoopProvider);
        let policy = CachePolicy::default()
            .at(now)
            .max_age(Duration::from_secs(60));
        let fallback = engine
            .latest_price(&conn, "US00SYNTH001", None, &policy)
            .unwrap();
        assert_eq!(fallback.price, dec("10"));
        assert_eq!(probe.calls.get(), 1);

        let mut empty = open_in_memory().unwrap();
        let missing = engine
            .latest_price(&empty, "US00SYNTH001", None, &policy)
            .unwrap_err();
        assert!(matches!(missing, Error::MissingPrice { .. }));

        import_sample(&mut empty);
        let valuation = engine
            .value_portfolio(&empty, None, &CachePolicy::default().at(now))
            .unwrap();
        let position = &valuation.positions[0];
        assert!(position.market_value.is_none());
        assert!(position.unrealized_pnl.is_none());
        assert!(matches!(
            position.gap,
            Some(ValuationGap::MissingPrice { .. })
        ));
        assert!(valuation.portfolio_total.is_none());
        assert!(valuation.positions_market_value.is_none());
        let text = render_valuation(&valuation);
        assert!(text.contains("    price: missing\n"));
        assert!(text.contains("    market value (CHF): missing\n"));
        assert!(text.contains("  portfolio: missing\n"));
        assert!(text.contains("gap: no price for US00SYNTH001"));
        assert!(!text.contains("    market value (CHF): 0\n"));
    }

    #[test]
    fn fx_provider_miss_persists_the_inverse_pair_only() {
        let conn = open_in_memory().unwrap();
        let now = ts(2024, 6, 2, 12);
        let probe = ProbeFx {
            quotes: vec![fx("EUR", "USD", day(2024, 6, 1), "1.25", "static", now)],
            calls: Cell::new(0),
            fail: Cell::new(false),
        };
        let engine = CachingPricingService::new(NoopProvider, &probe);
        let policy = CachePolicy::default().at(now);
        let rate = engine.fx_rate(&conn, "USD", "EUR", None, &policy).unwrap();
        assert!(rate.inverted);
        assert_eq!(rate.rate, dec("0.8"));
        assert_eq!(probe.calls.get(), 2);
        let stored = list_fx_rates(&conn).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].base_currency, "EUR");
        assert_eq!(stored[0].quote_currency, "USD");
        assert_eq!(stored[0].rate, dec("1.25"));

        let again = engine.fx_rate(&conn, "USD", "EUR", None, &policy).unwrap();
        assert_eq!(again.rate, dec("0.8"));
        assert_eq!(probe.calls.get(), 2);
    }

    #[test]
    fn fx_provider_error_falls_back_to_a_stale_rate() {
        let conn = open_in_memory().unwrap();
        let old = ts(2024, 6, 1, 0);
        let now = ts(2024, 6, 2, 12);
        upsert_fx_rate(
            &conn,
            &fx("USD", "CHF", day(2024, 6, 1), "0.9", "manual", old),
        )
        .unwrap();
        let probe = ProbeFx {
            quotes: vec![],
            calls: Cell::new(0),
            fail: Cell::new(true),
        };
        let engine = CachingPricingService::new(NoopProvider, &probe);
        let policy = CachePolicy::default()
            .at(now)
            .max_age(Duration::from_secs(60));
        let rate = engine.fx_rate(&conn, "USD", "CHF", None, &policy).unwrap();
        assert_eq!(rate.rate, dec("0.9"));
        assert!(!rate.inverted);
        assert_eq!(probe.calls.get(), 2);
    }

    #[test]
    fn base_currency_is_fixed_at_chf_and_ignores_a_stored_settings_row() {
        let conn = open_in_memory().unwrap();
        assert_eq!(get_base_currency(&conn).unwrap(), DEFAULT_BASE_CURRENCY);
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('base_currency', 'EUR')",
            [],
        )
        .unwrap();
        assert_eq!(get_base_currency(&conn).unwrap(), "CHF");
        assert!(matches!(
            set_manual_price(&conn, "SHORT", "2024-06-01", dec("1"), "CHF", None),
            Err(Error::InvalidIsin(_))
        ));
        assert!(matches!(
            set_manual_fx_rate(&conn, "USD", "CHF", "2024-06-01", dec("0"), None),
            Err(Error::InvalidFxRate)
        ));
        assert!(matches!(
            parse_iso_date("01.06.2024"),
            Err(Error::InvalidDate(_))
        ));
    }

    #[test]
    fn values_a_holding_and_cash_in_chf() {
        let mut conn = open_in_memory().unwrap();
        import_sample(&mut conn);
        set_cash_balance(&conn, "Sample", dec("100")).unwrap();
        let now = ts(2024, 6, 2, 12);
        upsert_market_price(
            &conn,
            &price("US00SYNTH001", day(2024, 6, 1), "12", "USD", "manual", now),
        )
        .unwrap();
        upsert_fx_rate(
            &conn,
            &fx("USD", "CHF", day(2024, 6, 1), "0.9", "manual", now),
        )
        .unwrap();
        upsert_fx_rate(
            &conn,
            &fx("USD", "EUR", day(2024, 6, 1), "0.8", "manual", now),
        )
        .unwrap();
        upsert_fx_rate(
            &conn,
            &fx("CHF", "EUR", day(2024, 6, 1), "0.95", "manual", now),
        )
        .unwrap();

        let engine = CachingPricingService::new(NoopProvider, NoopProvider);
        let policy = CachePolicy::default().at(now);
        let chf = engine.value_portfolio(&conn, None, &policy).unwrap();
        assert_eq!(chf.base_currency, "CHF");
        let position = &chf.positions[0];
        assert_eq!(position.market_value, Some(dec("43.2")));
        assert_eq!(position.cost_basis, Some(dec("36")));
        assert_eq!(position.unrealized_pnl, Some(dec("7.2")));
        assert!(position.gap.is_none());
        assert_eq!(chf.cash[0].currency, "CHF");
        assert_eq!(chf.cash[0].amount_native, dec("100"));
        assert_eq!(chf.cash[0].amount_base, Some(dec("100")));
        assert_eq!(chf.positions_market_value, Some(dec("43.2")));
        assert_eq!(chf.cash_total, Some(dec("100")));
        assert_eq!(chf.portfolio_total, Some(dec("143.2")));
        assert_eq!(chf.unrealized_pnl, Some(dec("7.2")));
        let text = render_valuation(&chf);
        assert!(text.contains("Base currency: CHF\n"));
        assert!(text.contains("    market value (CHF): 43.2\n"));
        assert!(text.contains("  portfolio: 143.2\n"));

        crate::cash::set_account_cash(&conn, "Sample", "GBP", dec("5")).unwrap();
        let missing = engine.value_portfolio(&conn, None, &policy).unwrap();
        let gbp = missing
            .cash
            .iter()
            .find(|line| line.currency == "GBP")
            .unwrap();
        assert!(gbp.amount_base.is_none());
        assert!(matches!(gbp.gap, Some(ValuationGap::MissingFx { .. })));
        assert_eq!(missing.cash_total, Some(dec("100")));
        assert_eq!(missing.missing_fx_count, 1);
        let text = render_valuation(&missing);
        assert!(text.contains("gap: no FX rate from GBP to CHF"));
    }

    #[test]
    fn values_named_cash_and_crypto_in_the_portfolio_total() {
        let conn = open_in_memory().unwrap();
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        crate::cash::set_account_cash(&conn, "Joint Savings", "EUR", dec("100")).unwrap();
        crate::crypto::create_crypto_holding(
            &conn,
            crate::crypto::CryptoHoldingInput {
                symbol: "BTC".to_string(),
                name: None,
                quantity: dec("0.5"),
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
        set_manual_fx_rate(&conn, "EUR", "CHF", "2024-06-01", dec("0.95"), None).unwrap();
        set_manual_fx_rate(&conn, "USD", "CHF", "2024-06-01", dec("0.90"), None).unwrap();
        set_manual_price(&conn, "CRYPTO:BTC", "2024-06-01", dec("60000"), "USD", None).unwrap();
        let engine = CachingPricingService::new(NoopProvider, NoopProvider);
        let valuation = engine
            .value_portfolio(&conn, None, &CachePolicy::default())
            .unwrap();
        assert_eq!(valuation.cash_total, Some(dec("95")));
        assert_eq!(valuation.crypto_market_value, Some(dec("27000")));
        assert_eq!(valuation.portfolio_total, Some(dec("27095")));
        assert_eq!(valuation.crypto[0].unrealized_pnl, Some(dec("9000")));
        let detail = crate::position_detail::get_position_detail(
            &conn,
            &crate::position_detail::PositionQuery {
                kind: "crypto".to_string(),
                account_key: valuation.crypto[0].account_label.clone(),
                instrument: valuation.crypto[0].id.to_string(),
            },
        )
        .unwrap();
        assert_eq!(detail.instrument, "BTC");
        assert_eq!(detail.account_key, "Crypto");
        assert_eq!(detail.account_name, "Crypto");
        assert_eq!(detail.market_value_base.as_deref(), Some("27000"));
        assert_eq!(detail.cost_basis_native.as_deref(), Some("20000"));
        assert!(detail.editable);

        // A cost entered in another currency than the price is not native.
        conn.execute("UPDATE crypto_holdings SET cost_currency = 'CHF'", [])
            .unwrap();
        let detail = crate::position_detail::get_position_detail(
            &conn,
            &crate::position_detail::PositionQuery {
                kind: "crypto".to_string(),
                account_key: valuation.crypto[0].account_label.clone(),
                instrument: valuation.crypto[0].id.to_string(),
            },
        )
        .unwrap();
        assert_eq!(detail.native_currency, "USD");
        assert_eq!(detail.avg_cost_native, None);
        assert_eq!(detail.cost_basis_native, None);
        assert_eq!(detail.cost_basis_base.as_deref(), Some("20000"));
    }

    #[test]
    fn subtracts_manual_liabilities_from_net_worth() {
        let conn = open_in_memory().unwrap();
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        crate::cash::set_account_cash(&conn, "Joint Savings", "CHF", dec("1000")).unwrap();
        crate::manual::create_manual_item(
            &conn,
            crate::manual::ManualItemInput {
                name: "Sample Pension (Pillar 2)".to_string(),
                category: crate::manual::CATEGORY_PILLAR2.to_string(),
                is_liability: None,
                amount: dec("5000"),
                currency: "CHF".to_string(),
                owner_id: None,
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        crate::manual::create_manual_item(
            &conn,
            crate::manual::ManualItemInput {
                name: "Sample Mortgage".to_string(),
                category: crate::manual::CATEGORY_MORTGAGE.to_string(),
                is_liability: None,
                amount: dec("2000"),
                currency: "CHF".to_string(),
                owner_id: None,
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        let engine = CachingPricingService::new(NoopProvider, NoopProvider);
        let valuation = engine
            .value_portfolio(&conn, None, &CachePolicy::default())
            .unwrap();
        assert_eq!(valuation.manual_assets_total, Some(dec("5000")));
        assert_eq!(valuation.liabilities_total, Some(dec("2000")));
        assert_eq!(valuation.portfolio_total, Some(dec("4000")));
        let snapshot = crate::history::record_net_worth_snapshot(&conn).unwrap();
        assert_eq!(snapshot.total_net_worth, dec("4000"));
        assert_eq!(snapshot.manual_assets, dec("5000"));
        assert_eq!(snapshot.liabilities, dec("2000"));
    }

    fn add_manual(conn: &Connection, name: &str, category: &str, amount: &str, currency: &str) {
        crate::manual::create_manual_item(
            conn,
            crate::manual::ManualItemInput {
                name: name.to_string(),
                category: category.to_string(),
                is_liability: None,
                amount: dec(amount),
                currency: currency.to_string(),
                owner_id: None,
                notes: None,
                institution: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn a_liability_without_fx_leaves_net_worth_empty() {
        let conn = open_in_memory().unwrap();
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        crate::cash::set_account_cash(&conn, "Joint Savings", "CHF", dec("1000")).unwrap();
        add_manual(
            &conn,
            "Sample foreign loan",
            crate::manual::CATEGORY_DEBT,
            "300",
            "GBP",
        );
        let engine = CachingPricingService::new(NoopProvider, NoopProvider);
        let missing = engine
            .value_portfolio(&conn, None, &CachePolicy::default())
            .unwrap();
        assert_eq!(missing.assets_total, Some(dec("1000")));
        assert_eq!(missing.liabilities_total, None);
        assert_eq!(missing.portfolio_total, None);
        assert_eq!(missing.missing_fx_count, 1);
        assert!(render_valuation(&missing).contains("  portfolio: missing\n"));

        add_manual(
            &conn,
            "Sample mortgage",
            crate::manual::CATEGORY_MORTGAGE,
            "200",
            "CHF",
        );
        let partial = engine
            .value_portfolio(&conn, None, &CachePolicy::default())
            .unwrap();
        assert_eq!(partial.liabilities_total, Some(dec("200")));
        assert_eq!(partial.assets_total, Some(dec("1000")));
        assert_eq!(
            partial.portfolio_total, None,
            "one converted liability must not stand in for both"
        );

        set_manual_fx_rate(&conn, "GBP", "CHF", "2024-06-01", dec("1.1"), None).unwrap();
        let complete = engine
            .value_portfolio(&conn, None, &CachePolicy::default())
            .unwrap();
        assert_eq!(complete.liabilities_total, Some(dec("530")));
        assert_eq!(complete.portfolio_total, Some(dec("470")));
        assert_eq!(complete.missing_fx_count, 0);
    }

    #[test]
    fn an_asset_without_fx_still_leaves_a_partial_net_worth() {
        let conn = open_in_memory().unwrap();
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        crate::cash::set_account_cash(&conn, "Joint Savings", "CHF", dec("1000")).unwrap();
        crate::cash::set_account_cash(&conn, "Joint Savings", "GBP", dec("50")).unwrap();
        add_manual(
            &conn,
            "Sample mortgage",
            crate::manual::CATEGORY_MORTGAGE,
            "200",
            "CHF",
        );
        let engine = CachingPricingService::new(NoopProvider, NoopProvider);
        let valuation = engine
            .value_portfolio(&conn, None, &CachePolicy::default())
            .unwrap();
        assert_eq!(valuation.portfolio_total, Some(dec("800")));
        assert_eq!(valuation.missing_fx_count, 1);
    }

    #[test]
    fn incomplete_chf_cost_leaves_cost_and_unrealized_empty() {
        let mut conn = open_in_memory().unwrap();
        let csv = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,USD,Sample US Fund
2024-01-16,Buy,CHF,10,2,20,,,CH00SYNTH001,20,CHF,Sample CHF Fund
";
        import_bytes(
            &mut conn,
            &DepotCsvParser,
            "Sample",
            Some("synthetic.csv"),
            csv,
        )
        .unwrap();
        set_manual_price(&conn, "US00SYNTH001", "2024-06-01", dec("12"), "CHF", None).unwrap();
        set_manual_price(&conn, "CH00SYNTH001", "2024-06-01", dec("11"), "CHF", None).unwrap();
        let engine = CachingPricingService::new(NoopProvider, NoopProvider);
        let valuation = engine
            .value_portfolio(&conn, None, &CachePolicy::default())
            .unwrap();

        let incomplete = valuation
            .positions
            .iter()
            .find(|position| position.isin == "US00SYNTH001")
            .unwrap();
        assert!(incomplete.figures_incomplete);
        assert_eq!(incomplete.cost_basis_chf, Decimal::ZERO);
        assert_eq!(incomplete.market_value, Some(dec("48")));
        assert_eq!(incomplete.cost_basis, None);
        assert_eq!(
            incomplete.unrealized_pnl, None,
            "a zero partial cost must not turn the market value into profit"
        );
        assert!(incomplete.gap.is_none());

        let complete = valuation
            .positions
            .iter()
            .find(|position| position.isin == "CH00SYNTH001")
            .unwrap();
        assert_eq!(complete.cost_basis, Some(dec("20")));
        assert_eq!(complete.unrealized_pnl, Some(dec("2")));

        assert_eq!(valuation.positions_market_value, Some(dec("70")));
        assert_eq!(valuation.unrealized_pnl, Some(dec("2")));
        let text = render_valuation(&valuation);
        assert!(text.contains("    cost basis (CHF): missing\n"));
        assert!(text.contains("    figures incomplete: yes\n"));

        let detail = crate::position_detail::get_position_detail(
            &conn,
            &crate::position_detail::PositionQuery {
                kind: "security".to_string(),
                account_key: "Sample".to_string(),
                instrument: "US00SYNTH001".to_string(),
            },
        )
        .unwrap();
        assert!(detail.figures_incomplete);
        assert_eq!(detail.cost_basis_native, None);
        assert_eq!(detail.cost_basis_base, None);
        assert_eq!(detail.avg_cost_native, None);
        assert_eq!(detail.unrealized_pnl, None);
        assert_eq!(detail.unrealized_pnl_pct, None);
        assert_eq!(detail.market_value_base.as_deref(), Some("48"));
    }

    #[test]
    fn a_manual_price_overrides_newer_automatic_quotes_until_cleared() {
        let conn = open_in_memory().unwrap();
        let now = ts(2024, 6, 10, 12);
        set_manual_price(&conn, "US00SYNTH001", "2024-06-01", dec("10"), "USD", None).unwrap();
        upsert_market_price(
            &conn,
            &price("US00SYNTH001", day(2024, 6, 9), "99", "USD", "yahoo", now),
        )
        .unwrap();
        let probe = ProbePrice {
            quotes: vec![price(
                "US00SYNTH001",
                day(2024, 6, 10),
                "101",
                "USD",
                "static",
                now,
            )],
            calls: Cell::new(0),
            fail: Cell::new(false),
        };
        let engine = CachingPricingService::new(&probe, NoopProvider);
        let stale = CachePolicy::default()
            .at(now)
            .max_age(Duration::from_secs(60));

        let active = manual_price_override(&conn, "us00synth001")
            .unwrap()
            .unwrap();
        assert_eq!(active.price, dec("10"));
        let held = engine
            .latest_price(&conn, "US00SYNTH001", None, &stale.force_refresh())
            .unwrap();
        assert_eq!(held.price, dec("10"));
        assert_eq!(held.source, MANUAL_SOURCE);
        assert_eq!(
            probe.calls.get(),
            0,
            "an override must not ask the provider"
        );

        set_manual_price(&conn, "US00SYNTH001", "2024-06-05", dec("11"), "USD", None).unwrap();
        let replaced = engine
            .latest_price(&conn, "US00SYNTH001", None, &stale)
            .unwrap();
        assert_eq!(replaced.price, dec("11"));

        let before_override = engine
            .latest_price(&conn, "US00SYNTH001", Some(day(2024, 5, 31)), &stale)
            .unwrap_err();
        assert!(matches!(before_override, Error::MissingPrice { .. }));

        assert_eq!(clear_manual_price(&conn, "US00SYNTH001").unwrap(), 2);
        assert!(manual_price_override(&conn, "US00SYNTH001")
            .unwrap()
            .is_none());
        let cached = CachingPricingService::new(NoopProvider, NoopProvider)
            .latest_price(&conn, "US00SYNTH001", None, &CachePolicy::default().at(now))
            .unwrap();
        assert_eq!(cached.price, dec("99"));
        assert_eq!(cached.source, "yahoo");
        assert_eq!(clear_manual_price(&conn, "US00SYNTH001").unwrap(), 0);
    }

    #[test]
    fn a_valuation_resolves_each_pair_once_and_values_each_line_the_same() {
        let mut conn = open_in_memory().unwrap();
        let csv = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,CHF,Sample US Fund
2024-01-16,Buy,USD,10,2,20,,,US00SYNTH002,20,CHF,Sample Second Fund
2024-01-17,Buy,GBP,10,3,30,,,GB00SYNTH001,30,CHF,Sample UK Fund
";
        import_bytes(&mut conn, &DepotCsvParser, "Sample", None, csv).unwrap();
        // The stored position keeps its ISIN, so the valuation has to resolve it.
        conn.execute(
            "INSERT INTO isin_aliases (from_isin, to_isin, note, created_at)
             VALUES ('US00SYNTH002', 'US00SYNTH003', NULL, '2024-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let now = ts(2024, 6, 10, 12);
        for (isin, amount, currency) in [
            ("US00SYNTH001", "10", "USD"),
            ("US00SYNTH002", "1", "USD"),
            ("US00SYNTH003", "12", "USD"),
            ("GB00SYNTH001", "13", "GBP"),
        ] {
            let quote = price(isin, day(2024, 6, 9), amount, currency, "yahoo", now);
            upsert_market_price(&conn, &quote).unwrap();
        }
        crate::accounts::create_cash_account(&conn, "Joint Savings").unwrap();
        crate::cash::set_account_cash(&conn, "Joint Savings", "USD", dec("100")).unwrap();
        crate::cash::set_account_cash(&conn, "Joint Savings", "GBP", dec("50")).unwrap();
        add_manual(
            &conn,
            "Sample foreign loan",
            crate::manual::CATEGORY_DEBT,
            "300",
            "USD",
        );
        let provider = ProbeFx {
            quotes: vec![fx("USD", "CHF", day(2024, 6, 10), "0.91", "static", now)],
            calls: Cell::new(0),
            fail: Cell::new(false),
        };
        let engine = CachingPricingService::new(NoopProvider, &provider);
        let policy = CachePolicy::default().at(now).force_refresh();
        let valuation = engine.value_portfolio(&conn, None, &policy).unwrap();
        assert_eq!(
            provider.calls.get(),
            3,
            "one request for dollars, and pounds once in each direction"
        );

        let rate = |currency: &str| match engine.fx_rate(&conn, currency, "CHF", None, &policy) {
            Ok(rate) => Some(rate),
            Err(Error::MissingFx { .. }) => None,
            Err(err) => panic!("{err}"),
        };
        assert_eq!(valuation.positions.len(), 3);
        let aliases = alias_map(&conn).unwrap();
        for position in &valuation.positions {
            let isin = resolve_isin(&position.isin, &aliases).unwrap();
            let quote = engine.latest_price(&conn, &isin, None, &policy).unwrap();
            let fx = rate(&quote.currency);
            assert_eq!(
                position.market_value,
                fx.as_ref()
                    .map(|fx| position.shares * quote.price * fx.rate)
            );
            assert_eq!(position.price_fx, fx);
            assert_eq!(position.price, Some(quote));
        }
        for line in &valuation.cash {
            assert_eq!(line.fx, rate(&line.currency));
        }
        assert_eq!(valuation.manual[0].fx, rate("USD"));
        // 4 x 10 + 2 x 12 dollars. The pounds stay without a value.
        assert_eq!(valuation.positions_market_value, Some(dec("58.24")));
        assert_eq!(valuation.cash_total, Some(dec("91")));
        assert_eq!(valuation.liabilities_total, Some(dec("273")));
        assert_eq!(valuation.missing_fx_count, 2);
    }

    /// Both lookups as one query that ranks every stored quote.
    fn latest_price_ranked(
        conn: &Connection,
        isin: &str,
        as_of: Option<NaiveDate>,
    ) -> Option<PriceQuote> {
        conn.query_row(
            "SELECT isin, as_of_date, price, currency, source, fetched_at
             FROM market_prices
             WHERE isin = ?1 AND (?2 IS NULL OR as_of_date <= ?2)
             ORDER BY (source = ?3) DESC, as_of_date DESC, fetched_at DESC
             LIMIT 1",
            params![isin, as_of.map(|date| date.to_string()), MANUAL_SOURCE],
            map_price_row,
        )
        .optional()
        .unwrap()
        .map(|row| price_from_row(row).unwrap())
    }

    #[test]
    fn the_latest_price_equals_ranking_every_quote() {
        let conn = open_in_memory().unwrap();
        let early = ts(2024, 6, 20, 8);
        let late = ts(2024, 6, 20, 18);
        // The last two quotes of each day share their fetch time, so the one
        // stored first is taken.
        for (date, amount, currency, source, fetched_at) in [
            (day(2024, 6, 3), "10", "USD", "yahoo", late),
            (day(2024, 6, 9), "11", "USD", "yahoo", early),
            (day(2024, 6, 9), "12", "USD", "onvista", late),
            (day(2024, 6, 9), "13", "CHF", "fuw", late),
            (day(2024, 6, 5), "20", "USD", MANUAL_SOURCE, late),
            (day(2024, 6, 7), "21", "USD", MANUAL_SOURCE, early),
            (day(2024, 6, 7), "22", "EUR", MANUAL_SOURCE, late),
            (day(2024, 6, 7), "23", "CHF", MANUAL_SOURCE, late),
        ] {
            upsert_market_price(
                &conn,
                &price("US00SYNTH001", date, amount, currency, source, fetched_at),
            )
            .unwrap();
        }
        let expect = |as_of: Option<NaiveDate>, amount: Option<&str>| {
            let found = load_latest_price(&conn, "US00SYNTH001", as_of).unwrap();
            assert_eq!(found, latest_price_ranked(&conn, "US00SYNTH001", as_of));
            assert_eq!(found.map(|quote| quote.price), amount.map(dec), "{as_of:?}");
        };
        expect(None, Some("22"));
        expect(Some(day(2024, 6, 9)), Some("22"));
        expect(Some(day(2024, 6, 6)), Some("20"));
        expect(Some(day(2024, 6, 4)), Some("10"));
        expect(Some(day(2024, 6, 2)), None);
        clear_manual_price(&conn, "US00SYNTH001").unwrap();
        expect(None, Some("12"));
        expect(Some(day(2024, 6, 8)), Some("10"));
        assert_eq!(
            load_latest_price(&conn, "US00SYNTH002", None).unwrap(),
            None
        );
    }

    fn import_sample(conn: &mut Connection) {
        let csv = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,USD,9,4,36,,,US00SYNTH001,36,CHF,Sample US Fund
";
        import_bytes(conn, &DepotCsvParser, "Sample", Some("synthetic.csv"), csv).unwrap();
    }
}
