//! Typed ledger operations used by the HTTP server.
//!
//! Account arguments are the stored keys (`Freies` and `3a`). Visible labels
//! are chosen in the interface translations, not here.

use std::path::Path;

use chrono::NaiveDate;
use kinworth_core::{
    account_accepts_import, canonical_decimal, create_account, create_cash_account,
    create_crypto_holding, create_family_member, create_institution, create_manual_item,
    crypto_instrument_id, delete_account, delete_cash_account, delete_crypto_holding,
    delete_family_member, delete_institution, delete_isin_alias, delete_manual_item,
    delete_pillar2_entry, get_cash_balance, get_ledger_account, get_position_detail, import_bytes,
    import_history_csv, last_household_snapshot, last_import_at, list_crypto_holdings,
    list_family_members, list_institutions, list_isin_aliases, list_ledger_accounts,
    list_manual_items, list_net_worth_history_for_scope, list_pillar2_entries,
    mark_today_monthly_checkin, merge_pillar2_annual_history, parse_localized_decimal,
    preview_account_delete, preview_import_bytes, preview_institution_delete,
    record_net_worth_snapshot_with, record_snapshot_if_complete, refresh_market_data,
    rename_cash_account, rename_family_member, rename_institution, set_account_cash_on,
    set_account_owner, set_crypto_owner, set_manual_price, set_manual_ticker, update_account,
    update_crypto_holding, update_manual_item, upsert_isin_alias, upsert_pillar2_entry,
    AccountInput, AccountUpdate, Connection, CryptoHolding, CryptoHoldingInput, DeleteImpact,
    DepotCsvParser, Error, FamilyMember, ImportOutcome, ImportPreview, Institution, IsinAlias,
    LedgerAccount, ManualItem, ManualItemInput, NetWorthSnapshot, Pillar2AnnualEntry,
    PositionDetail, PositionQuery, SnapshotRecordOptions, UreqHttp, BROKER_ACCOUNT_KIND,
    CRYPTO_ACCOUNT_KIND, SNAPSHOT_SOURCE_MANUAL,
};
use kinworth_core::{
    clear_manual_price, delete_account_cash_entry, parse_iso_date, snapshot_today, MarketHttp,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::snapshot::{build_dashboard, SnapshotError};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub code: String,
    pub detail: String,
}

impl CommandError {
    pub fn new(code: &str, detail: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            detail: detail.into(),
        }
    }

    /// Map a ledger error to a stable code the interface can translate.
    ///
    /// Each code names one cause. The HTTP layer derives the status from it:
    /// a rejected input is a 4xx, and only `database` and `unsupported_schema`
    /// are a 500.
    pub fn from_ledger(err: Error) -> Self {
        let code = match &err {
            Error::UnknownAccount(_) => "unknown_account",
            Error::EmptyAccount | Error::InvalidAccountName => "invalid_account",
            Error::DuplicateAccount(_) => "duplicate_account",
            Error::ProtectedAccount(_) => "protected_account",
            Error::UnknownInstitution(_) => "unknown_institution",
            Error::InvalidInstitutionName => "invalid_institution",
            Error::DuplicateInstitution(_) => "duplicate_institution",
            Error::InvalidAccountCategory(_) => "invalid_account",
            Error::InvalidCryptoSymbol(_) => "invalid_crypto",
            Error::UnknownCrypto(_) => "unknown_crypto",
            Error::InvalidQuantity => "invalid_amount",
            Error::DuplicateCrypto { .. } => "duplicate_crypto",
            Error::Csv(_) | Error::Row { .. } => "invalid_csv",
            Error::UnsupportedSchema(_) => "unsupported_schema",
            Error::Io(_) => "unreadable_file",
            Error::InvalidCurrency(_) => "invalid_currency",
            // Storage failures and corrupt stored values. These are the only
            // ledger errors the server reports as its own fault.
            Error::Db(_) | Error::Data(_) => "database",
            Error::BrokerMismatch { .. } => "broker_mismatch",
            Error::UnknownSecurity(_) => "unknown_security",
            Error::UnknownPositionKind(_) => "invalid_position_kind",
            Error::InvalidPrice => "invalid_price",
            Error::EmptyPriceSource | Error::InvalidSource => "invalid_source",
            Error::InvalidIsin(_) => "invalid_isin",
            Error::InvalidDate(_) => "invalid_date",
            Error::InvalidBalanceDate(_) => "invalid_balance_date",
            Error::UnknownCashEntry(_) => "unknown_cash_entry",
            Error::InvalidFxRate => "invalid_fx_rate",
            Error::InvalidTimezone(_) => "invalid_timezone",
            Error::InvalidProjectionHorizon(_) => "invalid_projection_horizon",
            Error::InvalidPillar2Year(_) | Error::InvalidPillar2Value => "invalid_pillar2",
            Error::UnknownPillar2Entry { .. } => "unknown_pillar2_entry",
            Error::Pillar2AccountRequired(_) => "invalid_account",
            Error::MissingPrice { .. } => "missing_price",
            Error::MissingFx { .. } => "missing_fx",
            Error::Provider { .. } => "provider_unavailable",
            Error::IncompleteValuation => "incomplete_valuation",
            Error::UnknownMember(_) => "unknown_member",
            Error::InvalidMemberName => "invalid_member",
            Error::DuplicateMember(_) => "duplicate_member",
            Error::ProtectedMember(_) => "protected_member",
            Error::UnknownManual(_) => "unknown_manual",
            Error::InvalidManualName | Error::InvalidManualCategory(_) => "invalid_manual",
            Error::JointIncome => "joint_income",
            Error::InvalidSalaryMonths(_) => "invalid_salary_months",
            Error::UnknownExpense(_) => "unknown_expense",
            Error::InvalidExpenseName
            | Error::InvalidExpenseCategory(_)
            | Error::InvalidExpenseFrequency(_) => "invalid_expense",
            Error::UnknownCashflowCategory(_) => "unknown_cashflow_category",
            Error::ProtectedCashflowCategory(_) => "protected_cashflow_category",
            Error::InvalidCashflowCategory(_) | Error::InvalidCashflowColor(_) => {
                "invalid_cashflow_category"
            }
            Error::UnknownSaving(_) => "unknown_saving",
            Error::InvalidSavingCategory(_)
            | Error::InvalidSavingSplit
            | Error::InvalidSavingOwner => "invalid_saving",
            Error::UnknownTax(_) => "unknown_tax",
            Error::InvalidTaxCategory(_) | Error::InvalidTaxSplit | Error::InvalidTaxOwner => {
                "invalid_tax"
            }
            Error::InvalidIsinAlias(_) | Error::IsinAliasCycle { .. } => "invalid_isin_alias",
            Error::UnknownIsinAlias(_) => "unknown_isin_alias",
            Error::PasswordTooShort => "password_too_short",
            Error::InvalidPassword => "invalid_password",
            Error::InvalidRecoveryKey => "invalid_recovery_key",
            Error::Encryption(_) => "database",
            Error::UnknownUser(_) => "unknown_user",
            Error::DuplicateUsername(_) => "duplicate_username",
            Error::DuplicateOidcSubject(_) => "duplicate_oidc_subject",
            Error::InvalidUser(_) | Error::InvalidSettings(_) => "invalid_request",
            Error::LastAdmin => "last_admin",
        };
        Self::new(code, err.to_string())
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CashView {
    pub account_key: String,
    pub amount_chf: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CashLineView {
    pub account_key: String,
    pub currency: String,
    pub amount: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RefreshFailureView {
    pub instrument: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RefreshView {
    pub listings_resolved: u64,
    pub prices_updated: u64,
    pub prices_skipped: u64,
    pub prices_failed: u64,
    pub crypto_updated: u64,
    pub crypto_skipped: u64,
    pub crypto_failed: u64,
    pub fx_updated: u64,
    pub fx_failed: u64,
    pub prices_as_of: Option<String>,
    pub fx_as_of: Option<String>,
    pub failed_prices: Vec<RefreshFailureView>,
    pub failed_crypto: Vec<RefreshFailureView>,
    pub fx_ok: bool,
    pub fx_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub account_key: String,
    pub source_name: Option<String>,
    pub parsed: u64,
    pub inserted: u64,
    pub duplicates_skipped: u64,
    /// Rows left out because the ledger does not model their type.
    pub skipped_rows: Vec<ImportSkippedRow>,
}

/// Read-only statement preview shown before a CSV import is committed.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewView {
    pub broker_profile: String,
    pub account_name: String,
    pub account_id: Option<i64>,
    pub account_would_be_created: bool,
    pub total_rows: u64,
    pub new_rows: u64,
    pub duplicate_rows: u64,
    pub skipped_rows: u64,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub securities: Vec<ImportPreviewSecurityView>,
    pub warnings: Vec<String>,
    pub sample_new_rows: Vec<ImportPreviewSampleRowView>,
    pub skipped: Vec<ImportSkippedRow>,
    pub unknown_currencies: Vec<String>,
}

/// One security named by a dry-run preview.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewSecurityView {
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub name: String,
    pub new_rows: u64,
}

/// One new row shown in a dry-run preview.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewSampleRowView {
    pub date: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub security_name: String,
    pub amount: String,
    pub currency: String,
}

/// One statement row that was not imported.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportSkippedRow {
    /// One-based line number in the uploaded file.
    pub line: u64,
    /// The row's type label as written in the file. The interface names it in
    /// its own language.
    pub row_type: String,
    /// English explanation, for logs.
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CashAccountView {
    pub key: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstitutionView {
    pub id: i64,
    pub name: String,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstitutionInput {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeleteImpactView {
    pub kind: String,
    pub name: String,
    pub account_count: i64,
    pub transaction_count: i64,
    pub position_count: i64,
    pub cash_balance_count: i64,
    pub import_batch_count: i64,
    pub crypto_holding_count: i64,
    pub pillar2_entry_count: i64,
}

/// One coin to store. `account_key` names the crypto wallet account. When it
/// is missing, `wallet_label`, `owner_id`, and `institution` pick a wallet by name.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CryptoInputView {
    pub symbol: String,
    pub name: Option<String>,
    pub quantity: String,
    pub avg_buy_price: Option<String>,
    pub cost_currency: Option<String>,
    #[serde(default)]
    pub account_key: Option<String>,
    #[serde(default)]
    pub wallet_label: Option<String>,
    pub coingecko_id: Option<String>,
    #[serde(default)]
    pub owner_id: Option<i64>,
    #[serde(default)]
    pub institution: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CryptoHoldingView {
    pub id: i64,
    pub symbol: String,
    pub name: String,
    pub quantity: String,
    pub avg_buy_price: Option<String>,
    pub cost_currency: Option<String>,
    pub account_key: String,
    pub wallet_label: String,
    pub coingecko_id: Option<String>,
    pub owner_id: Option<i64>,
    pub institution: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PositionLedgerView {
    pub trade_date: String,
    pub kind: String,
    pub quantity: Option<String>,
    pub price: String,
    pub fees: Option<String>,
    pub amount: String,
    pub currency: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PositionDetailView {
    pub kind: String,
    pub name: String,
    pub instrument: String,
    pub account_key: String,
    pub account_name: String,
    pub native_currency: String,
    pub quantity: String,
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
    pub figures_incomplete: bool,
    pub editable: bool,
    pub ticker: Option<String>,
    pub listing_exchange: Option<String>,
    pub listing_currency: Option<String>,
    pub listing_source: Option<String>,
    pub transactions: Vec<PositionLedgerView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManualPriceView {
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub date: String,
    pub price: String,
    pub currency: String,
}

/// The instrument whose manual price override is removed: an ISIN or a crypto symbol.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ManualPriceTarget {
    #[serde(default)]
    pub isin: Option<String>,
    #[serde(default)]
    pub symbol: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentTickerView {
    pub isin: String,
    pub symbol: String,
    pub exchange: Option<String>,
    pub currency: Option<String>,
}

/// One stored mapping from a retired ISIN onto its successor.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IsinAliasView {
    pub from_isin: String,
    pub to_isin: String,
    pub note: Option<String>,
    pub created_at: String,
}

/// Payload for creating or replacing an ISIN alias.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IsinAliasInput {
    #[serde(alias = "from_isin")]
    pub from_isin: String,
    #[serde(alias = "to_isin")]
    pub to_isin: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ListingView {
    pub isin: String,
    pub exchange: String,
    pub symbol: String,
    pub currency: String,
    pub source: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NetWorthSnapshotView {
    pub snapshot_date: String,
    pub base_currency: String,
    pub owner_id: Option<i64>,
    pub total_net_worth: String,
    pub invested_assets: String,
    pub cash_total: String,
    pub crypto_total: String,
    pub unrealized_pnl: String,
    pub recorded_at: String,
    pub manual_assets: String,
    pub liabilities: String,
    pub free_assets: Option<String>,
    pub pillar_3a: Option<String>,
    pub pillar_2: Option<String>,
    pub is_monthly_checkin: bool,
    pub checkin_note: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRequest {
    pub monthly_checkin: Option<bool>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryImportView {
    pub imported: u64,
    pub skipped: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LastSnapshotView {
    pub last_snapshot_date: Option<String>,
    pub last_snapshot_at: Option<String>,
    pub last_import_at: Option<String>,
}

/// Portfolio summary and positions. `account_key` is omitted for the combined book.
pub fn load_dashboard(
    conn: &Connection,
    account_key: Option<String>,
) -> Result<crate::Dashboard, CommandError> {
    let scope = normalize_scope(account_key)?;
    build_dashboard(conn, scope.as_deref()).map_err(snapshot_error)
}

pub fn read_cash(conn: &Connection, account_key: &str) -> Result<CashView, CommandError> {
    let key = require_account(account_key)?;
    let balance = get_cash_balance(conn, key).map_err(CommandError::from_ledger)?;
    Ok(CashView {
        account_key: balance.account_label,
        amount_chf: canonical_decimal(balance.amount_chf),
        updated_at: balance.updated_at,
    })
}

pub fn apply_cash(
    conn: &Connection,
    account_key: &str,
    amount: &str,
) -> Result<CashView, CommandError> {
    let saved = apply_account_cash(conn, account_key, "CHF", amount)?;
    Ok(CashView {
        account_key: saved.account_key,
        amount_chf: saved.amount,
        updated_at: Some(saved.updated_at),
    })
}

pub fn apply_account_cash(
    conn: &Connection,
    account_key: &str,
    currency: &str,
    amount: &str,
) -> Result<CashLineView, CommandError> {
    let today = snapshot_today(conn).map_err(CommandError::from_ledger)?;
    write_cash_on(conn, account_key, currency, amount, today)
}

/// Store the balance an account had from `valid_from` (YYYY-MM-DD) on.
pub fn upsert_cash_entry_view(
    conn: &Connection,
    account_key: &str,
    currency: &str,
    valid_from: &str,
    amount: &str,
) -> Result<CashLineView, CommandError> {
    let day = parse_iso_date(valid_from).map_err(CommandError::from_ledger)?;
    write_cash_on(conn, account_key, currency, amount, day)
}

pub fn delete_cash_entry_view(
    conn: &Connection,
    account_key: &str,
    currency: &str,
    valid_from: &str,
) -> Result<(), CommandError> {
    let key = require_account(account_key)?;
    let day = parse_iso_date(valid_from).map_err(CommandError::from_ledger)?;
    delete_account_cash_entry(conn, key, currency, day).map_err(CommandError::from_ledger)
}

fn write_cash_on(
    conn: &Connection,
    account_key: &str,
    currency: &str,
    amount: &str,
    day: NaiveDate,
) -> Result<CashLineView, CommandError> {
    let key = require_account(account_key)?;
    let parsed = parse_amount(amount)?;
    let account = get_ledger_account(conn, key).map_err(CommandError::from_ledger)?;
    if account.kind == CRYPTO_ACCOUNT_KIND {
        return Err(CommandError::new(
            "invalid_account",
            "crypto wallets hold coins, not cash balances",
        ));
    }
    let balance =
        set_account_cash_on(conn, key, currency, parsed, day).map_err(CommandError::from_ledger)?;
    Ok(CashLineView {
        account_key: balance.account_label,
        currency: balance.currency,
        amount: canonical_decimal(balance.amount),
        updated_at: balance.updated_at,
    })
}

pub fn list_history_view(
    conn: &Connection,
    owner_id: Option<i64>,
) -> Result<Vec<NetWorthSnapshotView>, CommandError> {
    let snapshots =
        list_net_worth_history_for_scope(conn, owner_id).map_err(CommandError::from_ledger)?;
    merge_pillar2_annual_history(conn, owner_id, snapshots)
        .map_err(CommandError::from_ledger)
        .map(|rows| rows.into_iter().map(snapshot_view).collect())
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Pillar2EntryView {
    pub year: i32,
    pub value_chf: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Pillar2EntryInput {
    pub year: Option<i32>,
    pub value_chf: String,
}

pub fn list_pillar2_entry_views(
    conn: &Connection,
    account_key: &str,
) -> Result<Vec<Pillar2EntryView>, CommandError> {
    list_pillar2_entries(conn, account_key)
        .map_err(CommandError::from_ledger)
        .map(|rows| rows.into_iter().map(pillar2_entry_view).collect())
}

pub fn upsert_pillar2_entry_view(
    conn: &Connection,
    account_key: &str,
    year: i32,
    value_chf: &str,
) -> Result<Pillar2EntryView, CommandError> {
    upsert_pillar2_entry(conn, account_key, year, value_chf)
        .map_err(CommandError::from_ledger)
        .map(pillar2_entry_view)
}

pub fn delete_pillar2_entry_view(
    conn: &Connection,
    account_key: &str,
    year: i32,
) -> Result<(), CommandError> {
    delete_pillar2_entry(conn, account_key, year).map_err(CommandError::from_ledger)
}

fn pillar2_entry_view(entry: Pillar2AnnualEntry) -> Pillar2EntryView {
    Pillar2EntryView {
        year: entry.year,
        value_chf: canonical_decimal(entry.value_chf),
        updated_at: entry.updated_at,
    }
}

/// Parse an optional history owner filter. Empty values and `all` mean household.
pub fn parse_history_owner(raw: Option<&str>) -> Result<Option<i64>, CommandError> {
    let Some(value) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.eq_ignore_ascii_case("all") {
        return Ok(None);
    }
    value.parse::<i64>().map(Some).map_err(|_| {
        CommandError::new("unknown_member", format!("invalid history owner '{value}'"))
    })
}

pub fn record_snapshot_view(conn: &Connection) -> Result<NetWorthSnapshotView, CommandError> {
    record_snapshot_view_with(conn, SnapshotRequest::default())
}

pub fn record_snapshot_view_with(
    conn: &Connection,
    request: SnapshotRequest,
) -> Result<NetWorthSnapshotView, CommandError> {
    record_net_worth_snapshot_with(
        conn,
        SnapshotRecordOptions {
            monthly_checkin: request.monthly_checkin.unwrap_or(false),
            note: request.note,
            source: Some(SNAPSHOT_SOURCE_MANUAL.to_string()),
        },
    )
    .map(snapshot_view)
    .map_err(CommandError::from_ledger)
}

pub fn import_history_csv_view(
    conn: &Connection,
    csv: &str,
) -> Result<HistoryImportView, CommandError> {
    let outcome = import_history_csv(conn, csv).map_err(CommandError::from_ledger)?;
    Ok(HistoryImportView {
        imported: outcome.imported,
        skipped: outcome.skipped,
    })
}

pub fn last_history_stamp_view(conn: &Connection) -> Result<LastSnapshotView, CommandError> {
    let stamp = last_household_snapshot(conn).map_err(CommandError::from_ledger)?;
    Ok(LastSnapshotView {
        last_snapshot_date: stamp.as_ref().map(|item| item.snapshot_date.to_string()),
        last_snapshot_at: stamp.map(|item| item.recorded_at),
        last_import_at: last_import_at(conn).map_err(CommandError::from_ledger)?,
    })
}

pub fn set_instrument_ticker_view(
    conn: &Connection,
    input: InstrumentTickerView,
) -> Result<ListingView, CommandError> {
    let listing = set_manual_ticker(
        conn,
        &input.isin,
        &input.symbol,
        input.exchange.as_deref(),
        input.currency.as_deref(),
    )
    .map_err(CommandError::from_ledger)?;
    Ok(ListingView {
        isin: listing.isin,
        exchange: listing.exchange,
        symbol: listing.symbol,
        currency: listing.currency,
        source: listing.source,
        updated_at: listing.updated_at,
    })
}

/// Refresh listings, prices, and FX rates over the network.
///
/// The fetches are slow. Pass a connection that no request handler waits on.
pub fn refresh_prices_view(conn: &Connection) -> Result<RefreshView, CommandError> {
    refresh_prices_view_with(conn, &UreqHttp::new())
}

/// [`refresh_prices_view`] with a caller-supplied HTTP client.
pub fn refresh_prices_view_with(
    conn: &Connection,
    http: &impl MarketHttp,
) -> Result<RefreshView, CommandError> {
    let report = refresh_market_data(conn, http).map_err(CommandError::from_ledger)?;
    // Depot history uses the same refresh. A provider miss keeps the previous cache.
    let _ = kinworth_core::refresh_historical_market(conn, http);
    Ok(RefreshView {
        listings_resolved: report.listings_resolved,
        prices_updated: report.prices_updated,
        prices_skipped: report.prices_skipped,
        prices_failed: report.prices_failed,
        crypto_updated: report.crypto_updated,
        crypto_skipped: report.crypto_skipped,
        crypto_failed: report.crypto_failed,
        fx_updated: report.fx_updated,
        fx_failed: report.fx_failed,
        prices_as_of: report.prices_as_of.map(|date| date.to_string()),
        fx_as_of: report.fx_as_of.map(|date| date.to_string()),
        failed_prices: report
            .failed_prices
            .into_iter()
            .map(|failure| RefreshFailureView {
                instrument: failure.instrument,
                reason: failure.reason,
            })
            .collect(),
        failed_crypto: report
            .failed_crypto
            .into_iter()
            .map(|failure| RefreshFailureView {
                instrument: failure.instrument,
                reason: failure.reason,
            })
            .collect(),
        fx_ok: report.fx_ok,
        fx_error: report.fx_error,
    })
}

pub fn create_cash_account_view(
    conn: &Connection,
    name: &str,
) -> Result<CashAccountView, CommandError> {
    let account = create_cash_account(conn, name).map_err(CommandError::from_ledger)?;
    Ok(cash_account_view(account))
}

pub fn create_account_view(
    conn: &Connection,
    input: AccountInputView,
) -> Result<LedgerAccountView, CommandError> {
    let account = create_account(
        conn,
        AccountInput {
            name: input.name,
            kind: input.kind,
            category: input.category,
            owner_id: input.owner_id,
            institution: input.institution,
        },
    )
    .map_err(CommandError::from_ledger)?;
    Ok(ledger_account_view(account))
}

pub fn update_account_view(
    conn: &Connection,
    account_key: &str,
    input: AccountUpdateView,
) -> Result<LedgerAccountView, CommandError> {
    let account = update_account(
        conn,
        account_key,
        AccountUpdate {
            display_name: input.display_name.or(input.name),
            category: input.category,
            owner_id: input.owner_id,
            institution: input.institution,
        },
    )
    .map_err(CommandError::from_ledger)?;
    Ok(ledger_account_view(account))
}

pub fn list_account_views(conn: &Connection) -> Result<Vec<LedgerAccountView>, CommandError> {
    list_ledger_accounts(conn)
        .map_err(CommandError::from_ledger)
        .map(|rows| rows.into_iter().map(ledger_account_view).collect())
}

pub fn rename_cash_account_view(
    conn: &Connection,
    account_key: &str,
    name: &str,
) -> Result<CashAccountView, CommandError> {
    let account =
        rename_cash_account(conn, account_key, name).map_err(CommandError::from_ledger)?;
    Ok(cash_account_view(account))
}

pub fn delete_cash_account_view(conn: &Connection, account_key: &str) -> Result<(), CommandError> {
    delete_cash_account(conn, account_key).map_err(CommandError::from_ledger)
}

pub fn delete_account_view(
    conn: &Connection,
    account_key: &str,
) -> Result<DeleteImpactView, CommandError> {
    delete_account(conn, account_key)
        .map(delete_impact_view)
        .map_err(CommandError::from_ledger)
}

pub fn preview_account_delete_view(
    conn: &Connection,
    account_key: &str,
) -> Result<DeleteImpactView, CommandError> {
    preview_account_delete(conn, account_key)
        .map(delete_impact_view)
        .map_err(CommandError::from_ledger)
}

pub fn list_institution_views(conn: &Connection) -> Result<Vec<InstitutionView>, CommandError> {
    list_institutions(conn)
        .map_err(CommandError::from_ledger)
        .map(|rows| rows.into_iter().map(institution_view).collect())
}

pub fn create_institution_view(
    conn: &Connection,
    name: &str,
) -> Result<InstitutionView, CommandError> {
    create_institution(conn, name)
        .map(institution_view)
        .map_err(CommandError::from_ledger)
}

pub fn rename_institution_view(
    conn: &Connection,
    id: i64,
    name: &str,
) -> Result<InstitutionView, CommandError> {
    rename_institution(conn, id, name)
        .map(institution_view)
        .map_err(CommandError::from_ledger)
}

pub fn preview_institution_delete_view(
    conn: &Connection,
    id: i64,
) -> Result<DeleteImpactView, CommandError> {
    preview_institution_delete(conn, id)
        .map(delete_impact_view)
        .map_err(CommandError::from_ledger)
}

pub fn delete_institution_view(
    conn: &Connection,
    id: i64,
) -> Result<DeleteImpactView, CommandError> {
    delete_institution(conn, id)
        .map(delete_impact_view)
        .map_err(CommandError::from_ledger)
}

pub fn list_crypto_views(conn: &Connection) -> Result<Vec<CryptoHoldingView>, CommandError> {
    list_crypto_holdings(conn)
        .map_err(CommandError::from_ledger)
        .map(|rows| rows.into_iter().map(crypto_view).collect())
}

pub fn create_crypto_view(
    conn: &Connection,
    input: CryptoInputView,
) -> Result<CryptoHoldingView, CommandError> {
    let holding = create_crypto_holding(conn, parse_crypto_input(input)?)
        .map_err(CommandError::from_ledger)?;
    Ok(crypto_view(holding))
}

pub fn update_crypto_view(
    conn: &Connection,
    id: i64,
    input: CryptoInputView,
) -> Result<CryptoHoldingView, CommandError> {
    let holding = update_crypto_holding(conn, id, parse_crypto_input(input)?)
        .map_err(CommandError::from_ledger)?;
    Ok(crypto_view(holding))
}

pub fn delete_crypto_view(conn: &Connection, id: i64) -> Result<(), CommandError> {
    delete_crypto_holding(conn, id).map_err(CommandError::from_ledger)
}

pub fn set_crypto_price_view(
    conn: &Connection,
    symbol: &str,
    price: &str,
    currency: &str,
    date: &str,
) -> Result<(), CommandError> {
    let parsed = parse_amount(price)?;
    let instrument = crypto_instrument_id(symbol).map_err(CommandError::from_ledger)?;
    set_manual_price(conn, &instrument, date, parsed, currency, None)
        .map_err(CommandError::from_ledger)?;
    Ok(())
}

pub fn set_manual_price_view(
    conn: &Connection,
    input: ManualPriceView,
) -> Result<(), CommandError> {
    if let Some(symbol) = input
        .symbol
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return set_crypto_price_view(conn, symbol, &input.price, &input.currency, &input.date);
    }
    let isin = input
        .isin
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| CommandError::new("invalid_isin", "missing instrument"))?;
    let parsed = parse_amount(&input.price)?;
    set_manual_price(conn, isin, &input.date, parsed, &input.currency, None)
        .map_err(CommandError::from_ledger)?;
    Ok(())
}

/// Remove the manual price override of one security or crypto symbol.
///
/// The latest automatic quote applies again at once, and the next market
/// refresh fetches the instrument as usual.
pub fn clear_manual_price_view(
    conn: &Connection,
    target: ManualPriceTarget,
) -> Result<(), CommandError> {
    let symbol = target
        .symbol
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let isin = target
        .isin
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let instrument = match (symbol, isin) {
        (Some(symbol), _) => crypto_instrument_id(symbol).map_err(CommandError::from_ledger)?,
        (None, Some(isin)) => isin.to_string(),
        (None, None) => return Err(CommandError::new("invalid_isin", "missing instrument")),
    };
    clear_manual_price(conn, &instrument).map_err(CommandError::from_ledger)?;
    Ok(())
}

pub fn list_isin_alias_views(conn: &Connection) -> Result<Vec<IsinAliasView>, CommandError> {
    list_isin_aliases(conn)
        .map_err(CommandError::from_ledger)
        .map(|rows| rows.into_iter().map(alias_view).collect())
}

pub fn upsert_isin_alias_view(
    conn: &Connection,
    input: IsinAliasInput,
) -> Result<IsinAliasView, CommandError> {
    upsert_isin_alias(
        conn,
        &input.from_isin,
        &input.to_isin,
        input.note.as_deref(),
    )
    .map(alias_view)
    .map_err(CommandError::from_ledger)
}

pub fn delete_isin_alias_view(conn: &Connection, from_isin: &str) -> Result<(), CommandError> {
    delete_isin_alias(conn, from_isin).map_err(CommandError::from_ledger)
}

fn alias_view(alias: IsinAlias) -> IsinAliasView {
    IsinAliasView {
        from_isin: alias.from_isin,
        to_isin: alias.to_isin,
        note: alias.note,
        created_at: alias.created_at,
    }
}

pub fn position_detail_view(
    conn: &Connection,
    kind: String,
    account_key: String,
    instrument: String,
) -> Result<PositionDetailView, CommandError> {
    let detail = get_position_detail(
        conn,
        &PositionQuery {
            kind,
            account_key,
            instrument,
        },
    )
    .map_err(CommandError::from_ledger)?;
    Ok(position_view(detail))
}

pub fn import_csv_file(
    conn: &mut Connection,
    account_key: &str,
    path: &str,
) -> Result<ImportReport, CommandError> {
    let key = require_broker_account(conn, account_key)?;
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(CommandError::new("empty_path", "empty path"));
    }
    let bytes = std::fs::read(trimmed)
        .map_err(|err| CommandError::new("unreadable_file", err.to_string()))?;
    let source_name = Path::new(trimmed)
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string);
    import_csv_bytes(conn, &key, source_name.as_deref(), &bytes)
}

pub fn import_csv_bytes(
    conn: &mut Connection,
    account_key: &str,
    source_name: Option<&str>,
    bytes: &[u8],
) -> Result<ImportReport, CommandError> {
    let key = require_broker_account(conn, account_key)?;
    if bytes.is_empty() {
        return Err(CommandError::new("empty_path", "empty csv"));
    }
    let parser = DepotCsvParser;
    let outcome =
        import_bytes(conn, &parser, &key, source_name, bytes).map_err(CommandError::from_ledger)?;
    if outcome.inserted > 0 || outcome.parsed > 0 {
        let _ = record_snapshot_if_complete(conn);
        let _ = mark_today_monthly_checkin(conn, None);
    }
    Ok(report(outcome))
}

pub fn preview_csv_bytes(
    conn: &Connection,
    account_key: &str,
    bytes: &[u8],
) -> Result<ImportPreviewView, CommandError> {
    let key = require_broker_account(conn, account_key)?;
    if bytes.is_empty() {
        return Err(CommandError::new("empty_path", "empty csv"));
    }
    let preview = preview_import_bytes(conn, &DepotCsvParser, &key, bytes)
        .map_err(CommandError::from_ledger)?;
    Ok(preview_view(preview))
}

fn preview_view(preview: ImportPreview) -> ImportPreviewView {
    ImportPreviewView {
        broker_profile: preview.broker_profile,
        account_name: preview.account_name,
        account_id: preview.account_id,
        account_would_be_created: preview.account_would_be_created,
        total_rows: preview.total_rows as u64,
        new_rows: preview.new_rows as u64,
        duplicate_rows: preview.duplicate_rows as u64,
        skipped_rows: preview.skipped_rows as u64,
        date_from: preview.date_from.map(|date| date.to_string()),
        date_to: preview.date_to.map(|date| date.to_string()),
        securities: preview
            .securities
            .into_iter()
            .map(|security| ImportPreviewSecurityView {
                isin: security.isin,
                symbol: security.symbol,
                name: security.name,
                new_rows: security.new_rows as u64,
            })
            .collect(),
        warnings: preview.warnings,
        sample_new_rows: preview
            .sample_new_rows
            .into_iter()
            .map(|row| ImportPreviewSampleRowView {
                date: row.date.to_string(),
                kind: row.kind.as_str().to_string(),
                isin: row.isin,
                symbol: row.symbol,
                security_name: row.security_name,
                amount: row.amount,
                currency: row.currency,
            })
            .collect(),
        skipped: preview
            .skipped
            .into_iter()
            .map(|row| ImportSkippedRow {
                line: row.line,
                row_type: row.row_type,
                reason: row.reason,
            })
            .collect(),
        unknown_currencies: preview.unknown_currencies,
    }
}

fn report(outcome: ImportOutcome) -> ImportReport {
    ImportReport {
        account_key: outcome.account_label,
        source_name: outcome.source_name,
        parsed: outcome.parsed as u64,
        inserted: outcome.inserted as u64,
        duplicates_skipped: outcome.duplicates_skipped as u64,
        skipped_rows: outcome
            .skipped_rows
            .into_iter()
            .map(|row| ImportSkippedRow {
                line: row.line,
                row_type: row.row_type,
                reason: row.reason,
            })
            .collect(),
    }
}

fn normalize_scope(account_key: Option<String>) -> Result<Option<String>, CommandError> {
    let Some(raw) = account_key else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(Some(trimmed.to_string()))
}

fn require_account(account_key: &str) -> Result<&str, CommandError> {
    let trimmed = account_key.trim();
    if trimmed.is_empty() {
        return Err(CommandError::new("invalid_account", "unknown account key"));
    }
    Ok(trimmed)
}

fn require_broker_account(conn: &Connection, account_key: &str) -> Result<String, CommandError> {
    let trimmed = account_key.trim();
    if trimmed.is_empty() {
        return Err(CommandError::new("invalid_account", "unknown account key"));
    }
    if crate::is_known_account(trimmed) {
        return Ok(trimmed.to_string());
    }
    match get_ledger_account(conn, trimmed) {
        Ok(account) if account.kind == BROKER_ACCOUNT_KIND => Ok(account.label),
        Ok(_) => Err(CommandError::new(
            "invalid_account",
            "only depots can receive a statement import",
        )),
        Err(_) => {
            if account_accepts_import(conn, trimmed).map_err(CommandError::from_ledger)? {
                Ok(trimmed.to_string())
            } else {
                Err(CommandError::new("invalid_account", "unknown account key"))
            }
        }
    }
}

pub fn parse_crypto_input(input: CryptoInputView) -> Result<CryptoHoldingInput, CommandError> {
    let quantity = parse_amount(&input.quantity)?;
    let avg_buy_price = match input.avg_buy_price.as_deref().map(str::trim) {
        Some(value) if !value.is_empty() => Some(parse_amount(value)?),
        _ => None,
    };
    Ok(CryptoHoldingInput {
        symbol: input.symbol,
        name: input.name,
        quantity,
        avg_buy_price,
        cost_currency: input.cost_currency,
        account_key: input.account_key,
        wallet_label: input.wallet_label,
        coingecko_id: input.coingecko_id,
        owner_id: input.owner_id,
        institution: input.institution,
    })
}

fn crypto_view(holding: CryptoHolding) -> CryptoHoldingView {
    CryptoHoldingView {
        id: holding.id,
        symbol: holding.symbol,
        name: holding.name,
        quantity: canonical_decimal(holding.quantity),
        avg_buy_price: holding.avg_buy_price.map(canonical_decimal),
        cost_currency: holding.cost_currency,
        account_key: holding.account_key,
        wallet_label: holding.wallet_label,
        coingecko_id: holding.coingecko_id,
        owner_id: holding.owner_id,
        institution: holding.institution,
    }
}

fn position_view(detail: PositionDetail) -> PositionDetailView {
    PositionDetailView {
        kind: detail.kind,
        name: detail.name,
        instrument: detail.instrument,
        account_key: detail.account_key,
        account_name: detail.account_name,
        native_currency: detail.native_currency,
        quantity: detail.quantity,
        avg_cost_native: detail.avg_cost_native,
        avg_cost_base: detail.avg_cost_base,
        cost_basis_native: detail.cost_basis_native,
        cost_basis_base: detail.cost_basis_base,
        price: detail.price,
        price_date: detail.price_date,
        price_source: detail.price_source,
        fx_rate: detail.fx_rate,
        fx_pair: detail.fx_pair,
        market_value_native: detail.market_value_native,
        market_value_base: detail.market_value_base,
        unrealized_pnl: detail.unrealized_pnl,
        unrealized_pnl_pct: detail.unrealized_pnl_pct,
        realized_pnl: detail.realized_pnl,
        dividends: detail.dividends,
        portfolio_weight_pct: detail.portfolio_weight_pct,
        missing_price: detail.missing_price,
        missing_fx: detail.missing_fx,
        figures_incomplete: detail.figures_incomplete,
        editable: detail.editable,
        ticker: detail.ticker,
        listing_exchange: detail.listing_exchange,
        listing_currency: detail.listing_currency,
        listing_source: detail.listing_source,
        transactions: detail
            .transactions
            .into_iter()
            .map(|row| PositionLedgerView {
                trade_date: row.trade_date,
                kind: row.kind,
                quantity: row.quantity,
                price: row.price,
                fees: row.fees,
                amount: row.amount,
                currency: row.currency,
            })
            .collect(),
    }
}

pub(crate) fn parse_amount(raw: &str) -> Result<Decimal, CommandError> {
    if raw.trim().is_empty() {
        return Err(CommandError::new("invalid_amount", "empty amount"));
    }
    parse_localized_decimal(raw)
        .ok_or_else(|| CommandError::new("invalid_amount", "invalid amount"))
}

fn snapshot_view(snapshot: NetWorthSnapshot) -> NetWorthSnapshotView {
    NetWorthSnapshotView {
        snapshot_date: snapshot.snapshot_date.to_string(),
        base_currency: snapshot.base_currency,
        owner_id: snapshot.owner_id,
        total_net_worth: canonical_decimal(snapshot.total_net_worth),
        invested_assets: canonical_decimal(snapshot.invested_assets),
        cash_total: canonical_decimal(snapshot.cash_total),
        crypto_total: canonical_decimal(snapshot.crypto_total),
        unrealized_pnl: canonical_decimal(snapshot.unrealized_pnl),
        recorded_at: snapshot.recorded_at,
        manual_assets: canonical_decimal(snapshot.manual_assets),
        liabilities: canonical_decimal(snapshot.liabilities),
        free_assets: snapshot.free_assets.map(canonical_decimal),
        pillar_3a: snapshot.pillar_3a.map(canonical_decimal),
        pillar_2: snapshot.pillar_2.map(canonical_decimal),
        is_monthly_checkin: snapshot.is_monthly_checkin,
        checkin_note: snapshot.checkin_note,
        source: snapshot.source,
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FamilyMemberView {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub sort_order: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FamilyMemberInput {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManualItemInputView {
    pub name: String,
    pub category: String,
    pub is_liability: Option<bool>,
    pub amount: String,
    pub currency: String,
    pub owner_id: Option<i64>,
    pub notes: Option<String>,
    #[serde(default)]
    pub institution: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManualItemView {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub is_liability: bool,
    pub amount: String,
    pub currency: String,
    pub owner_id: i64,
    pub notes: Option<String>,
    pub institution: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountOwnerInput {
    pub account_key: String,
    pub owner_id: i64,
}

/// Hands one coin to another owner. The coin moves into that owner's wallet of the same name.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CryptoOwnerInput {
    pub id: i64,
    pub owner_id: i64,
}

pub fn list_family_member_views(conn: &Connection) -> Result<Vec<FamilyMemberView>, CommandError> {
    list_family_members(conn)
        .map_err(CommandError::from_ledger)
        .map(|rows| rows.into_iter().map(member_view).collect())
}

pub fn create_family_member_view(
    conn: &Connection,
    name: &str,
) -> Result<FamilyMemberView, CommandError> {
    create_family_member(conn, name)
        .map(member_view)
        .map_err(CommandError::from_ledger)
}

pub fn rename_family_member_view(
    conn: &Connection,
    id: i64,
    name: &str,
) -> Result<FamilyMemberView, CommandError> {
    rename_family_member(conn, id, name)
        .map(member_view)
        .map_err(CommandError::from_ledger)
}

pub fn delete_family_member_view(conn: &Connection, id: i64) -> Result<(), CommandError> {
    delete_family_member(conn, id).map_err(CommandError::from_ledger)
}

pub fn set_account_owner_view(
    conn: &Connection,
    account_key: &str,
    owner_id: i64,
) -> Result<(), CommandError> {
    set_account_owner(conn, account_key, owner_id).map_err(CommandError::from_ledger)
}

pub fn set_crypto_owner_view(
    conn: &Connection,
    id: i64,
    owner_id: i64,
) -> Result<(), CommandError> {
    set_crypto_owner(conn, id, owner_id).map_err(CommandError::from_ledger)
}

pub fn list_manual_item_views(conn: &Connection) -> Result<Vec<ManualItemView>, CommandError> {
    list_manual_items(conn)
        .map_err(CommandError::from_ledger)
        .map(|rows| rows.into_iter().map(manual_view).collect())
}

pub fn create_manual_item_view(
    conn: &Connection,
    input: ManualItemInputView,
) -> Result<ManualItemView, CommandError> {
    create_manual_item(conn, parse_manual_input(input)?)
        .map(manual_view)
        .map_err(CommandError::from_ledger)
}

pub fn update_manual_item_view(
    conn: &Connection,
    id: i64,
    input: ManualItemInputView,
) -> Result<ManualItemView, CommandError> {
    update_manual_item(conn, id, parse_manual_input(input)?)
        .map(manual_view)
        .map_err(CommandError::from_ledger)
}

pub fn delete_manual_item_view(conn: &Connection, id: i64) -> Result<(), CommandError> {
    delete_manual_item(conn, id).map_err(CommandError::from_ledger)
}

fn parse_manual_input(input: ManualItemInputView) -> Result<ManualItemInput, CommandError> {
    Ok(ManualItemInput {
        name: input.name,
        category: input.category,
        is_liability: input.is_liability,
        amount: parse_amount(&input.amount)?,
        currency: input.currency,
        owner_id: input.owner_id,
        notes: input.notes,
        institution: input.institution,
    })
}

fn member_view(member: FamilyMember) -> FamilyMemberView {
    FamilyMemberView {
        id: member.id,
        name: member.name,
        kind: member.kind,
        sort_order: member.sort_order,
    }
}

fn manual_view(item: ManualItem) -> ManualItemView {
    ManualItemView {
        id: item.id,
        name: item.name,
        category: item.category,
        is_liability: item.is_liability,
        amount: canonical_decimal(item.amount),
        currency: item.currency,
        owner_id: item.owner_id,
        notes: item.notes,
        institution: item.institution,
        updated_at: item.updated_at,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountInputView {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub owner_id: Option<i64>,
    #[serde(default)]
    pub institution: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountUpdateView {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub owner_id: Option<i64>,
    #[serde(default)]
    pub institution: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LedgerAccountView {
    pub key: String,
    pub kind: String,
    pub name: String,
    pub category: String,
    pub owner_id: Option<i64>,
    pub institution: Option<String>,
    pub institution_id: Option<i64>,
}

fn cash_account_view(account: LedgerAccount) -> CashAccountView {
    CashAccountView {
        key: account.label,
        kind: account.kind,
    }
}

fn ledger_account_view(account: LedgerAccount) -> LedgerAccountView {
    LedgerAccountView {
        key: account.label,
        kind: account.kind,
        name: account.display_name,
        category: account.category,
        owner_id: account.owner_id,
        institution: account.institution,
        institution_id: account.institution_id,
    }
}

fn institution_view(institution: Institution) -> InstitutionView {
    InstitutionView {
        id: institution.id,
        name: institution.name,
        sort_order: institution.sort_order,
        created_at: institution.created_at,
        updated_at: institution.updated_at,
    }
}

fn delete_impact_view(impact: DeleteImpact) -> DeleteImpactView {
    DeleteImpactView {
        kind: impact.kind,
        name: impact.name,
        account_count: impact.account_count,
        transaction_count: impact.transaction_count,
        position_count: impact.position_count,
        cash_balance_count: impact.cash_balance_count,
        import_batch_count: impact.import_batch_count,
        crypto_holding_count: impact.crypto_holding_count,
        pillar2_entry_count: impact.pillar2_entry_count,
    }
}

fn snapshot_error(err: SnapshotError) -> CommandError {
    match err {
        SnapshotError::InvalidAccount => {
            CommandError::new("invalid_account", "unknown account key")
        }
        SnapshotError::Ledger(err) => CommandError::from_ledger(err),
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;
    use crate::{FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT};
    use kinworth_core::open_in_memory;

    fn ready() -> Connection {
        let conn = open_in_memory().unwrap();
        kinworth_core::create_account(
            &conn,
            kinworth_core::AccountInput {
                name: FREE_ASSETS_ACCOUNT.to_string(),
                kind: kinworth_core::BROKER_ACCOUNT_KIND.to_string(),
                category: Some(kinworth_core::CATEGORY_FREE_ASSETS.to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        kinworth_core::create_account(
            &conn,
            kinworth_core::AccountInput {
                name: PILLAR_3A_ACCOUNT.to_string(),
                kind: kinworth_core::BROKER_ACCOUNT_KIND.to_string(),
                category: Some(kinworth_core::CATEGORY_PILLAR3A.to_string()),
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        conn
    }

    #[test]
    fn cash_round_trip_accepts_a_comma_decimal() {
        let conn = ready();
        let saved = apply_cash(&conn, FREE_ASSETS_ACCOUNT, " 1 500,50 ").unwrap();
        assert_eq!(saved.amount_chf, "1500.5");
        assert!(saved.updated_at.is_some());
        let read = read_cash(&conn, FREE_ASSETS_ACCOUNT).unwrap();
        assert_eq!(read, saved);
        assert_eq!(
            apply_cash(&conn, "other", "1").unwrap_err().code,
            "unknown_account"
        );
        assert_eq!(
            apply_cash(&conn, PILLAR_3A_ACCOUNT, "abc")
                .unwrap_err()
                .code,
            "invalid_amount"
        );
    }

    #[test]
    fn import_is_tagged_and_repeat_imports_do_not_change_cash() {
        let mut conn = ready();
        apply_cash(&conn, PILLAR_3A_ACCOUNT, "25").unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../kinworth-core/tests/fixtures/synthetic_depot.csv");
        let path = path.to_str().unwrap();
        let first = import_csv_file(&mut conn, PILLAR_3A_ACCOUNT, path).unwrap();
        assert!(first.inserted > 0);
        assert_eq!(first.inserted + first.duplicates_skipped, first.parsed);
        assert_eq!(first.account_key, PILLAR_3A_ACCOUNT);
        let second = import_csv_file(&mut conn, PILLAR_3A_ACCOUNT, path).unwrap();
        assert_eq!(second.inserted, 0);
        assert_eq!(second.duplicates_skipped, first.parsed);
        let preview_bytes = std::fs::read(path).unwrap();
        let before_preview = kinworth_core::list_transactions(&conn).unwrap().len();
        let preview = preview_csv_bytes(&conn, PILLAR_3A_ACCOUNT, &preview_bytes).unwrap();
        assert_eq!(
            kinworth_core::list_transactions(&conn).unwrap().len(),
            before_preview
        );
        assert_eq!(preview.new_rows, 0);
        assert_eq!(preview.duplicate_rows, first.parsed);
        assert_eq!(preview.broker_profile, "Kinworth CSV");
        assert_eq!(
            read_cash(&conn, PILLAR_3A_ACCOUNT).unwrap().amount_chf,
            "25"
        );
        let dashboard = build_dashboard(&conn, Some(PILLAR_3A_ACCOUNT)).unwrap();
        assert!(dashboard
            .holdings
            .iter()
            .all(|row| row.account_key == PILLAR_3A_ACCOUNT));
        assert!(dashboard.headline.market_value.is_none());
        let free = build_dashboard(&conn, Some(FREE_ASSETS_ACCOUNT)).unwrap();
        assert!(free.holdings.is_empty());
        assert_eq!(free.headline.cash_balance_chf, "0");
    }

    #[test]
    fn preview_csv_is_read_only_and_matches_the_following_import() {
        let mut conn = ready();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../kinworth-core/tests/fixtures/synthetic_depot.csv");
        let bytes = std::fs::read(&path).unwrap();
        let before = kinworth_core::list_transactions(&conn).unwrap().len();
        let preview = preview_csv_bytes(&conn, FREE_ASSETS_ACCOUNT, &bytes).unwrap();
        assert_eq!(
            kinworth_core::list_transactions(&conn).unwrap().len(),
            before
        );
        assert_eq!(preview.new_rows, 9);
        assert_eq!(preview.duplicate_rows, 0);
        let report = import_csv_bytes(
            &mut conn,
            FREE_ASSETS_ACCOUNT,
            Some("synthetic.csv"),
            &bytes,
        )
        .unwrap();
        assert_eq!(report.inserted, preview.new_rows);
        assert_eq!(
            kinworth_core::list_transactions(&conn).unwrap().len() as u64,
            preview.new_rows
        );
    }

    #[test]
    fn several_currencies_stay_on_the_account() {
        let conn = ready();
        let usd = apply_account_cash(&conn, FREE_ASSETS_ACCOUNT, "usd", "40").unwrap();
        assert_eq!(usd.currency, "USD");
        assert_eq!(usd.amount, "40");
        apply_account_cash(&conn, FREE_ASSETS_ACCOUNT, "EUR", "10").unwrap();
        apply_cash(&conn, FREE_ASSETS_ACCOUNT, "100").unwrap();
        let dashboard = build_dashboard(&conn, Some(FREE_ASSETS_ACCOUNT)).unwrap();
        assert_eq!(dashboard.headline.base_currency, "CHF");
        assert_eq!(dashboard.headline.cash_balance_chf, "100");
        assert_eq!(dashboard.headline.cash_total_base.as_deref(), Some("100"));
        assert!(dashboard.headline.cash_lines.iter().any(|line| {
            line.currency == "USD" && line.missing_fx && line.amount_base.is_none()
        }));
        assert_eq!(
            apply_account_cash(&conn, FREE_ASSETS_ACCOUNT, "US", "1")
                .unwrap_err()
                .code,
            "invalid_currency"
        );
        apply_account_cash(&conn, FREE_ASSETS_ACCOUNT, "USD", "0").unwrap();
        apply_account_cash(&conn, FREE_ASSETS_ACCOUNT, "EUR", "0").unwrap();
        let chf_only = build_dashboard(&conn, Some(FREE_ASSETS_ACCOUNT)).unwrap();
        assert!(chf_only
            .headline
            .cash_lines
            .iter()
            .all(|line| line.currency == "CHF"));
    }

    #[test]
    fn import_rejects_an_empty_path_and_a_bad_file() {
        let mut conn = ready();
        assert_eq!(
            import_csv_file(&mut conn, FREE_ASSETS_ACCOUNT, "  ")
                .unwrap_err()
                .code,
            "empty_path"
        );
        let path = std::env::temp_dir().join("kinworth-not-a-statement.csv");
        std::fs::write(&path, b"not,a,statement\n").unwrap();
        let err =
            import_csv_file(&mut conn, FREE_ASSETS_ACCOUNT, path.to_str().unwrap()).unwrap_err();
        assert_eq!(err.code, "invalid_csv");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejected_input_gets_a_specific_code_instead_of_database() {
        let conn = ready();
        let kind = position_detail_view(
            &conn,
            "bond".to_string(),
            FREE_ASSETS_ACCOUNT.to_string(),
            "IE00SYNTH001".to_string(),
        )
        .unwrap_err();
        assert_eq!(kind.code, "invalid_position_kind");

        let missing = position_detail_view(
            &conn,
            "security".to_string(),
            FREE_ASSETS_ACCOUNT.to_string(),
            "IE00SYNTH001".to_string(),
        )
        .unwrap_err();
        assert_eq!(missing.code, "unknown_security");

        let mismatch = CommandError::from_ledger(Error::BrokerMismatch {
            label: "Sample".to_string(),
            existing: "depot_csv".to_string(),
            incoming: "other-broker".to_string(),
        });
        assert_eq!(mismatch.code, "broker_mismatch");

        let price = |isin: &str, date: &str, price: &str| ManualPriceView {
            isin: Some(isin.to_string()),
            symbol: None,
            date: date.to_string(),
            price: price.to_string(),
            currency: "CHF".to_string(),
        };
        assert_eq!(
            set_manual_price_view(&conn, price("SHORT", "2024-06-01", "10"))
                .unwrap_err()
                .code,
            "invalid_isin"
        );
        assert_eq!(
            set_manual_price_view(&conn, price("IE00SYNTH001", "01.06.2024", "10"))
                .unwrap_err()
                .code,
            "invalid_date"
        );
        assert_eq!(
            set_manual_price_view(&conn, price("IE00SYNTH001", "2024-06-01", "0"))
                .unwrap_err()
                .code,
            "invalid_price"
        );
        assert_eq!(
            CommandError::from_ledger(Error::Data("corrupt".to_string())).code,
            "database"
        );
    }

    #[test]
    fn a_manual_price_can_be_set_and_cleared() {
        let mut conn = ready();
        let csv = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,CHF,10,2,20,,,CH00SYNTH001,20,CHF,Sample CHF Fund
";
        import_csv_bytes(&mut conn, FREE_ASSETS_ACCOUNT, Some("synthetic.csv"), csv).unwrap();
        set_manual_price(
            &conn,
            "CH00SYNTH001",
            "2024-06-10",
            Decimal::from_str("15").unwrap(),
            "CHF",
            Some("yahoo"),
        )
        .unwrap();
        let detail = |conn: &Connection| {
            position_detail_view(
                conn,
                "security".to_string(),
                FREE_ASSETS_ACCOUNT.to_string(),
                "CH00SYNTH001".to_string(),
            )
            .unwrap()
        };
        assert_eq!(detail(&conn).price_source.as_deref(), Some("yahoo"));

        set_manual_price_view(
            &conn,
            ManualPriceView {
                isin: Some("CH00SYNTH001".to_string()),
                symbol: None,
                date: "2024-06-01".to_string(),
                price: "12".to_string(),
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        let overridden = detail(&conn);
        assert_eq!(overridden.price.as_deref(), Some("12"));
        assert_eq!(overridden.price_source.as_deref(), Some("manual"));

        clear_manual_price_view(
            &conn,
            ManualPriceTarget {
                isin: Some("ch00synth001".to_string()),
                symbol: None,
            },
        )
        .unwrap();
        let cleared = detail(&conn);
        assert_eq!(cleared.price.as_deref(), Some("15"));
        assert_eq!(cleared.price_source.as_deref(), Some("yahoo"));
        assert_eq!(
            clear_manual_price_view(&conn, ManualPriceTarget::default())
                .unwrap_err()
                .code,
            "invalid_isin"
        );
    }

    #[test]
    fn an_import_reports_skipped_rows() {
        let mut conn = ready();
        let csv = b"\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,CHF,10,2,20,,,CH00SYNTH001,20,CHF,Sample CHF Fund
2024-01-16,Transfer,CHF,,,500,,,,500,CHF,Deposit
";
        let report =
            import_csv_bytes(&mut conn, FREE_ASSETS_ACCOUNT, Some("synthetic.csv"), csv).unwrap();
        assert_eq!(report.parsed, 1);
        assert_eq!(report.inserted, 1);
        assert_eq!(
            report.skipped_rows,
            vec![ImportSkippedRow {
                line: 3,
                row_type: "Transfer".to_string(),
                reason: "unsupported transaction type 'Transfer'".to_string(),
            }]
        );
    }

    #[test]
    fn named_cash_and_crypto_round_trip() {
        let conn = ready();
        let created = create_cash_account(&conn, "Joint Savings").unwrap();
        apply_account_cash(&conn, &created.label, "EUR", "80").unwrap();
        rename_cash_account(&conn, "Joint Savings", "Travel Account").unwrap();
        let dashboard = build_dashboard(&conn, None).unwrap();
        assert!(dashboard
            .accounts
            .iter()
            .any(|account| account.key == "Travel Account"));
        let holding = create_crypto_holding(
            &conn,
            CryptoHoldingInput {
                symbol: "ETH".to_string(),
                name: None,
                quantity: rust_decimal::Decimal::ONE,
                avg_buy_price: None,
                cost_currency: None,
                account_key: None,
                wallet_label: None,
                coingecko_id: None,
                owner_id: None,
                institution: None,
            },
        )
        .unwrap();
        assert_eq!(holding.symbol, "ETH");
        delete_crypto_holding(&conn, holding.id).unwrap();
        delete_cash_account(&conn, "Travel Account").unwrap();
        kinworth_core::delete_account(&conn, FREE_ASSETS_ACCOUNT).unwrap();
        assert!(kinworth_core::get_ledger_account(&conn, FREE_ASSETS_ACCOUNT).is_err());
    }

    #[test]
    fn snapshot_and_ticker_round_trip() {
        let conn = ready();
        apply_cash(&conn, FREE_ASSETS_ACCOUNT, "1000").unwrap();
        let recorded = record_snapshot_view(&conn).unwrap();
        assert_eq!(recorded.total_net_worth, "1000");
        assert_eq!(recorded.cash_total, "1000");
        assert_eq!(list_history_view(&conn, None).unwrap().len(), 1);
        let members = list_family_member_views(&conn).unwrap();
        let person_b = members[1].id;
        let person_b_history = list_history_view(&conn, Some(person_b)).unwrap();
        assert_eq!(person_b_history.len(), 1);
        assert_eq!(person_b_history[0].owner_id, Some(person_b));
        assert_eq!(person_b_history[0].total_net_worth, "0");
        let listing = set_instrument_ticker_view(
            &conn,
            InstrumentTickerView {
                isin: "IE00SYNTH001".to_string(),
                symbol: "SAMP".to_string(),
                exchange: Some("SW".to_string()),
                currency: Some("CHF".to_string()),
            },
        )
        .unwrap();
        assert_eq!(listing.symbol, "SAMP");
        assert_eq!(listing.source, "manual");
    }
}
