//! Shared ledger commands and dashboard views.
//!
//! The home-network server calls this crate so the React dashboard sees a
//! stable JSON shape.

#![forbid(unsafe_code)]

mod cashflow;
mod depot;
mod ledger;
mod snapshot;
mod wealth;

pub use cashflow::{
    create_cashflow_category_view, create_recurring_expense_view, create_recurring_saving_view,
    create_recurring_tax_view, delete_cashflow_category_view, delete_recurring_expense_view,
    delete_recurring_saving_view, delete_recurring_tax_view, load_cashflow_view,
    update_cashflow_category_view, update_recurring_expense_view, update_recurring_saving_view,
    update_recurring_tax_view, upsert_member_income_view, CashflowCategoryInputView,
    CashflowCategoryUpdateView, CashflowCategoryView, CashflowView, CategoryBreakdownView,
    HouseholdTotalsView, JointSplitView, MemberIncomeInputView, MemberIncomeView, PeriodTotalsView,
    PersonCashflowView, PersonPeriodTotalsView, RecurringExpenseInputView, RecurringExpenseView,
    RecurringSavingInputView, RecurringSavingView, RecurringTaxInputView, RecurringTaxView,
    SavingSplitInputView, SavingSplitView, SplitShareView,
};
pub use depot::{
    list_depot_history_view, refresh_depot_history_view, DepotAccountView, DepotCoverageView,
    DepotFallbackView, DepotHistoryPointView, DepotHistoryRequest, DepotHistorySummaryView,
    DepotHistoryView,
};
pub use ledger::{
    apply_account_cash, apply_cash, create_account_view, create_cash_account_view,
    create_crypto_view, create_family_member_view, create_institution_view,
    create_manual_item_view, delete_account_view, delete_cash_account_view, delete_crypto_view,
    delete_family_member_view, delete_institution_view, delete_isin_alias_view,
    delete_manual_item_view, delete_pillar2_entry_view, import_csv_bytes, import_csv_file,
    import_history_csv_view, last_history_stamp_view, list_account_views, list_crypto_views,
    list_family_member_views, list_history_view, list_institution_views, list_isin_alias_views,
    list_manual_item_views, list_pillar2_entry_views, load_dashboard, parse_crypto_input,
    parse_history_owner, position_detail_view, preview_account_delete_view, preview_csv_bytes,
    preview_institution_delete_view, read_cash, record_snapshot_view, record_snapshot_view_with,
    refresh_prices_view, rename_cash_account_view, rename_family_member_view,
    rename_institution_view, set_account_owner_view, set_crypto_owner_view, set_crypto_price_view,
    set_instrument_ticker_view, set_manual_price_view, update_account_view, update_crypto_view,
    update_manual_item_view, upsert_isin_alias_view, upsert_pillar2_entry_view, AccountInputView,
    AccountOwnerInput, AccountUpdateView, CashAccountView, CashLineView, CashView, CommandError,
    CryptoHoldingView, CryptoInputView, CryptoOwnerInput, DeleteImpactView, FamilyMemberInput,
    FamilyMemberView, HistoryImportView, ImportPreviewSampleRowView, ImportPreviewSecurityView,
    ImportPreviewView, ImportReport, InstitutionInput, InstitutionView, InstrumentTickerView,
    IsinAliasInput, IsinAliasView, LastSnapshotView, LedgerAccountView, ListingView,
    ManualItemInputView, ManualItemView, ManualPriceView, NetWorthSnapshotView, Pillar2EntryInput,
    Pillar2EntryView, PositionDetailView, PositionLedgerView, RefreshFailureView, RefreshView,
    SnapshotRequest,
};
pub use ledger::{
    clear_manual_price_view, delete_cash_entry_view, refresh_prices_view_with,
    upsert_cash_entry_view, ImportSkippedRow, ManualPriceTarget,
};
pub use snapshot::{build_dashboard, Dashboard, Pillar2EntrySnapshot, SnapshotError};

pub use wealth::{list_wealth_history_view, WealthGapView, WealthHistoryView, WealthPointView};

mod projection;
pub use projection::{
    get_projection_horizon_view, set_projection_horizon_view, ProjectionHorizonInput,
    ProjectionHorizonView,
};

mod export;
pub use export::{export_file, export_transactions, CsvExport};

/// Stored account key for free assets. The on-screen label comes from translations.
pub const FREE_ASSETS_ACCOUNT: &str = "Freies";
/// Stored account key for pillar 3a. The on-screen label comes from translations.
pub const PILLAR_3A_ACCOUNT: &str = "3a";

pub fn known_account_keys() -> [&'static str; 2] {
    [FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT]
}

pub fn is_known_account(key: &str) -> bool {
    known_account_keys().contains(&key)
}
