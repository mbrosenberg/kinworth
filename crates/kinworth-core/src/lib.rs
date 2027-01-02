//! Kinworth ledger core.
//!
//! This crate parses broker CSV exports, stores exact decimals in SQLite,
//! derives positions, and values holdings in CHF.
//! The HTTP server and the command-line harness both call this crate.
//! Version 1 implements the CSV template described in `docs/import.md`.

#![forbid(unsafe_code)]
// The server log is not encrypted. Nothing from the ledger may be printed there.
#![deny(clippy::print_stdout, clippy::print_stderr)]

mod accounts;
mod app_settings;
mod audit;
mod backup_settings;
mod broker;
mod cash;
mod cashflow;
mod crypto;
mod crypto_price;
mod csv_text;
mod currency;
mod db_util;
mod decimal_util;
mod depot_history;
mod encryption;
mod error;
mod family;
mod fund_price;
mod fx_provider;
mod hash;
mod historical_market;
mod history;
mod http;
mod import_preview;
mod institutions;
mod investment_analysis;
mod isin_alias;
mod listing_choice;
mod listings;
mod manual;
mod model;
mod notification_settings;
mod openfigi;
mod pillar2;
mod planning;
mod position_detail;
mod positions;
mod pricing;
mod projection;
mod refresh;
mod settings;
mod storage;
mod summary;
mod users;
mod wealth_history;
mod yahoo;

pub use accounts::{
    account_accepts_import, create_account, create_cash_account, default_pillar,
    delete_cash_account, get_ledger_account, list_ledger_accounts, rename_cash_account,
    update_account, AccountInput, AccountUpdate, LedgerAccount, BROKER_ACCOUNT_KIND,
    CASH_ACCOUNT_BROKER, CASH_ACCOUNT_KIND, CATEGORY_FREE_ASSETS, CATEGORY_PILLAR3A,
    CRYPTO_ACCOUNT_KIND, DEFAULT_BROKER_ID,
};
pub use app_settings::{
    ensure_app_settings_table, link_users_to_issuer, load_oidc_client, load_or_seed_app_settings,
    save_app_settings, save_oidc_client, snapshot_enabled_at, validate_app_settings, AppSettings,
    OidcClientSettings, KEY_OIDC_CLIENT, KEY_OIDC_ENABLED, KEY_OIDC_PROVIDER_NAME,
    KEY_REFRESH_INTERVAL_HOURS, KEY_SNAPSHOT_ENABLED, KEY_SNAPSHOT_TIME, KEY_SNAPSHOT_TZ,
};
pub use audit::{
    append_audit_events, list_audit_log, AuditAction, AuditEntry, AuditEvent, AuditOutcome,
    AuditPage, AUDIT_PAGE_MAX,
};
pub use backup_settings::{
    load_backup_result, load_or_seed_backup_settings, save_backup_result, save_backup_settings,
    validate_backup_settings, BackupResult, BackupSettings, MAX_BACKUP_KEEP,
};
pub use broker::{BrokerProfile, DepotCsvParser, ParsedStatement, SkippedRow, StatementParser};
pub use cash::{
    delete_account_cash_entry, list_account_cash, list_account_cash_history, set_account_cash,
    set_account_cash_on, AccountCashBalance, AccountCashEntry,
};
pub use cashflow::{
    annual_equivalent, compute_cashflow_summary, create_cashflow_category,
    create_recurring_expense, create_recurring_saving, create_recurring_tax,
    delete_cashflow_category, delete_recurring_expense, delete_recurring_saving,
    delete_recurring_tax, get_cashflow_category, get_member_income, get_recurring_expense,
    list_cashflow_categories, list_member_incomes, list_recurring_expenses, list_recurring_savings,
    list_recurring_taxes, monthly_equivalent, summarize_cashflow, update_cashflow_category,
    update_recurring_expense, update_recurring_saving, update_recurring_tax, upsert_member_income,
    CashflowCategory, CashflowCategoryInput, CashflowCategoryUpdate, CashflowSummary,
    CategoryBreakdown, ExpenseCashflow, HouseholdTotals, MemberIncome, MemberIncomeInput,
    PeriodTotals, PersonCashflow, PersonPeriodTotals, RecurringExpense, RecurringExpenseInput,
    RecurringSaving, RecurringSavingInput, RecurringTax, RecurringTaxInput, SavingCashflow,
    SavingSplit, SavingSplitCashflow, SavingSplitInput, TaxCashflow, CATEGORY_CASH_RESERVES,
    CATEGORY_ETF, CATEGORY_GROCERIES, CATEGORY_HEALTH, CATEGORY_HOUSING, CATEGORY_LEISURE,
    CATEGORY_MOBILITY, CATEGORY_OTHER, CATEGORY_OTHER_SAVING, CATEGORY_PILLAR_2,
    CATEGORY_PILLAR_3A, CATEGORY_SUBSCRIPTIONS, CATEGORY_TAXES, CATEGORY_UTILITIES,
    FREQUENCY_MONTHLY, FREQUENCY_QUARTERLY, FREQUENCY_YEARLY, KIND_EXPENSE, KIND_SAVING, KIND_TAX,
};
pub use crypto::{
    create_crypto_holding, default_crypto_name, delete_crypto_holding, list_crypto_holdings,
    update_crypto_holding, CryptoHolding, CryptoHoldingInput, DEFAULT_CRYPTO_WALLET,
};
pub use crypto_price::{
    fetch_and_store_crypto_price, parse_binance_price, parse_coingecko_price, parse_kraken_price,
    BINANCE_SOURCE, COINGECKO_SOURCE, KRAKEN_SOURCE,
};
pub use csv_text::{protect_csv_text, restore_csv_text};
pub use currency::{crypto_instrument_id, normalize_crypto_symbol, CRYPTO_INSTRUMENT_PREFIX};
pub use decimal_util::{amount_in_range, canonical_decimal, parse_localized_decimal};
pub use depot_history::{
    list_depot_history, list_depot_history_on, DepotAccountOption, DepotCoverage,
    DepotFallbackPosition, DepotHistory, DepotHistoryFilter, DepotHistoryPoint,
    DepotHistorySummary, DepotRange,
};
pub use encryption::{
    create_envelope, create_kms_envelope, db_dir, key_file_exists, key_file_path, load_key_file,
    remove_key_file, restrict_db_permissions, restrict_permissions, rewrap_password,
    rotate_recovery, save_key_file, unwrap_with_password, unwrap_with_recovery, validate_password,
    CreatedEnvelope, KeyFile, MasterKey, RecoveryKey, KEY_FILE_NAME, MIN_PASSWORD_LEN,
};
pub use error::{Error, Result};
pub use family::{
    account_owner_id, create_family_member, delete_family_member, get_family_member,
    joint_member_id, list_family_members, rename_family_member, resolve_owner_id,
    set_account_owner, set_crypto_owner, FamilyMember, DEFAULT_JOINT, DEFAULT_PERSON_A,
    DEFAULT_PERSON_B, MEMBER_KIND_JOINT, MEMBER_KIND_PERSON,
};
pub use fund_price::{
    fetch_and_store_security_price, fetch_and_store_security_price_with_policy,
    fetch_fallback_quote, fuw_fund_url, onvista_search_url, parse_fuw_nav, parse_onvista_quote,
    parse_swiss_fund_data_details, parse_swiss_fund_data_suggestion, swiss_fund_data_details_url,
    swiss_fund_data_suggestions_url, QuotePolicy, AUTOMATIC_PRICE_SOURCES,
    DEFAULT_MAX_QUOTE_AGE_DAYS, FUW_SOURCE, ONVISTA_SOURCE, SWISS_FUND_DATA_SOURCE,
};
pub use fx_provider::{
    parse_ecb_xml, parse_frankfurter_json, DailyFxTable, EcbFxProvider, ECB_DAILY_XML_URL,
    FRANKFURTER_LATEST_URL,
};
pub use hash::{content_hash, CONTENT_HASH_PREFIX};
pub use historical_market::{
    ensure_historical_tables, frankfurter_series_url, parse_frankfurter_series,
    parse_yahoo_daily_closes, refresh_historical_market, world_index_history_incomplete,
    HistoricalFxPoint, HistoricalPricePoint, HistoricalRefreshReport, FRANKFURTER_SERIES_ROOT,
    WORLD_INDEX_ISIN,
};
pub use history::{
    household_snapshot_before, household_snapshot_exists, import_history_csv,
    last_household_snapshot, ledger_has_snapshot_data, list_net_worth_history,
    list_net_worth_history_for, list_net_worth_history_for_owner, list_net_worth_history_for_scope,
    mark_today_monthly_checkin, record_net_worth_snapshot, record_net_worth_snapshot_on,
    record_net_worth_snapshot_on_with, record_net_worth_snapshot_with, record_snapshot_if_complete,
    HistoryImportOutcome, LastSnapshotStamp, NetWorthSnapshot, SnapshotRecordOptions,
    SNAPSHOT_SOURCE_AUTO, SNAPSHOT_SOURCE_IMPORT, SNAPSHOT_SOURCE_MANUAL,
};
pub use http::{
    get_retrying, is_transient_status, post_json_retrying, HttpResponse, MarketHttp, UreqHttp,
    BROWSER_USER_AGENT, HTTP_TIMEOUT, MARKET_HTTP_RETRIES,
};
pub use import_preview::{
    preview_import_bytes, preview_import_transactions, ImportPreview, ImportPreviewSampleRow,
    ImportPreviewSecurity, PREVIEW_SAMPLE_LIMIT,
};
pub use institutions::{
    create_institution, delete_account, delete_institution, get_institution, list_institutions,
    orphaned_account_row_count, preview_account_delete, preview_institution_delete,
    rename_institution, DeleteImpact, Institution,
};
pub use investment_analysis::{
    analyse_depots, analyse_depots_on, list_allocation_targets, list_security_profiles,
    save_allocation_targets, save_security_profile, AnalysisPoint, AssetClass, DepotAnalysis,
    PeriodReturn, SecurityProfile,
};
pub use isin_alias::{
    alias_map, aliased_from_isins, delete_isin_alias, list_isin_aliases, resolve_isin,
    upsert_isin_alias, IsinAlias,
};
pub use listings::{
    get_listing, list_listings, set_manual_listing, set_manual_ticker, upsert_automatic_listing,
    upsert_listing, InstrumentListing, MANUAL_LISTING_SOURCE, OPENFIGI_LISTING_SOURCE,
    YAHOO_LISTING_EXCHANGE, YAHOO_LISTING_SOURCE,
};
pub use manual::{
    category_is_liability, create_manual_item, delete_manual_item, get_manual_item,
    list_manual_items, update_manual_item, ManualItem, ManualItemInput, CATEGORY_DEBT,
    CATEGORY_MORTGAGE, CATEGORY_OTHER_ASSET, CATEGORY_PILLAR2, CATEGORY_REAL_ESTATE,
};
pub use model::{NormalizedTransaction, TransactionKind};
pub use notification_settings::{
    load_notification_log, load_notification_settings, save_notification_log,
    save_notification_settings, NotificationKind, NotificationSettings,
};
pub use openfigi::{currency_for_exchange, resolve_listings};
pub use pillar2::{
    count_pillar2_entries_for_accounts, delete_pillar2_entry, ensure_pillar2_annual_table,
    latest_pillar2_values, ledger_has_pillar2_entries, list_all_pillar2_entries,
    list_pillar2_entries, merge_pillar2_annual_history, upsert_pillar2_entry, Pillar2AnnualEntry,
    Pillar2LatestValue, PILLAR2_YEAR_MAX, PILLAR2_YEAR_MIN,
};
pub use planning::{
    create_saving_goal, delete_saving_goal, get_pension_plan, get_saving_goal, list_saving_goals,
    parse_month, save_pension_plan, update_saving_goal, PensionPlan, SavingGoal, SavingGoalInput,
    PILLAR3A_FIRST_GAP_YEAR,
};
pub use position_detail::{get_position_detail, PositionDetail, PositionLedgerRow, PositionQuery};
pub use positions::{compute_positions, Fill, Position};
pub use pricing::{
    clear_manual_price, latest_fx_date, latest_price_date, list_fx_rates, list_market_prices,
    manual_price_override, parse_iso_date, render_cash_report, render_valuation,
    set_manual_fx_rate, set_manual_price, upsert_fx_rate, upsert_market_price, AccountCashTotal,
    CachePolicy, CachingPricingService, CashValuation, CryptoValuation, FxQuote, FxRateProvider,
    ManualValuation, NoopProvider, PortfolioValuation, PositionValuation, PriceProvider,
    PriceQuote, ResolvedFx, ValuationGap, MANUAL_SOURCE,
};
pub use projection::{
    clamp_projection_horizon_years, get_projection_horizon, set_projection_horizon,
    validate_projection_horizon_years, ProjectionHorizon, DEFAULT_PROJECTION_HORIZON_YEARS,
    MAX_PROJECTION_HORIZON_YEARS, MIN_PROJECTION_HORIZON_YEARS,
};
pub use refresh::{
    market_freshness, refresh_market_data, MarketFreshness, RefreshFailure, RefreshMode,
    RefreshReport,
};
pub use rusqlite::Connection;
pub use settings::{
    get_base_currency, get_snapshot_timezone, local_date, set_snapshot_timezone, snapshot_today,
    DEFAULT_BASE_CURRENCY, DEFAULT_SNAPSHOT_TIMEZONE,
};
pub use storage::{
    abort_encrypted_copy, commit_encrypted_copy, copy_ledger, encrypting_tmp_path,
    finish_interrupted_encryption, get_cash_balance, import_bytes, import_transactions,
    is_plaintext_sqlite, last_import_at, list_positions, list_transactions, open_in_memory,
    open_path, open_path_to_copy, open_path_with_key, plaintext_backup_paths, portfolio_summary,
    pre_upgrade_path, prepare_encrypted_copy, rebuild_all_positions, set_cash_balance, CashBalance,
    ImportOutcome, StoredPosition, StoredTransaction,
};
pub use summary::{
    render_summary, summarize, AccountSummary, KindTotals, PortfolioSummary, SummaryInput,
};
pub use users::{
    authenticate_local, bind_oidc_subject, bootstrap_users, create_user, create_user_with_hash,
    delete_user, ensure_users_table, find_oidc_account, find_oidc_user, find_unlinked_sso_user,
    find_user_by_id, find_user_by_username, first_active_admin, get_user, has_password_admin,
    hash_password, list_users, provision_oidc_admin, provision_oidc_user,
    replace_household_password, set_user_password, set_user_password_hash, sync_oidc_role,
    touch_login, update_user, verify_password, HashedPassword, OidcRoleSync, PasswordLogin,
    SessionUser, User, UserCreate, UserUpdate, VerifiedLogin, AUTH_MODE_BOTH, AUTH_MODE_LOCAL,
    AUTH_MODE_OIDC, BOOTSTRAP_ADMIN_DISPLAY_NAME, BOOTSTRAP_ADMIN_USERNAME, ROLE_ADMIN,
    ROLE_MEMBER, ROLE_VIEWER,
};
pub use wealth_history::{
    list_wealth_history, list_wealth_history_on, WealthGap, WealthGapKind, WealthHistory,
    WealthPoint,
};
pub use yahoo::{
    parse_chart_close, parse_search_quotes, resolve_listing_from_yahoo_search, yahoo_search_url,
    yahoo_symbol, YahooSearchQuote, YAHOO_SEARCH_URL, YAHOO_SOURCE,
};
