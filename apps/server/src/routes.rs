//! HTTP routes for the Kinworth ledger.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use kinworth_app::{
    apply_account_cash, create_account_view, create_cash_account_view, create_crypto_view,
    create_family_member_view, create_institution_view, create_manual_item_view,
    delete_account_view, delete_cash_account_view, delete_cash_entry_view, delete_crypto_view,
    delete_family_member_view, delete_institution_view, delete_isin_alias_view,
    delete_manual_item_view, delete_pillar2_entry_view, get_projection_horizon_view,
    import_csv_bytes, import_history_csv_view, last_history_stamp_view, list_account_views,
    list_crypto_views, list_depot_history_view, list_family_member_views, list_history_view,
    list_institution_views, list_isin_alias_views, list_manual_item_views,
    list_pillar2_entry_views, list_wealth_history_view, load_dashboard, parse_history_owner,
    position_detail_view, preview_account_delete_view, preview_csv_bytes,
    preview_institution_delete_view, record_snapshot_view_with, refresh_depot_history_view,
    refresh_prices_view, rename_cash_account_view, rename_family_member_view,
    rename_institution_view, set_account_owner_view, set_crypto_owner_view,
    set_instrument_ticker_view, set_manual_price_view, set_projection_horizon_view,
    update_account_view, update_crypto_view, update_manual_item_view,
    update_recurring_expense_view, upsert_cash_entry_view, upsert_isin_alias_view,
    upsert_member_income_view, upsert_pillar2_entry_view, AccountInputView, AccountOwnerInput,
    AccountUpdateView, CashAccountView, CashLineView, CashflowCategoryInputView,
    CashflowCategoryUpdateView, CashflowCategoryView, CashflowView, CommandError,
    CryptoHoldingView, CryptoInputView, CryptoOwnerInput, Dashboard, DeleteImpactView,
    DepotHistoryRequest, FamilyMemberInput, FamilyMemberView, ImportPreviewView, ImportReport,
    InstitutionInput, InstitutionView, InstrumentTickerView, IsinAliasInput, IsinAliasView,
    LedgerAccountView, ListingView, ManualItemInputView, ManualItemView, ManualPriceView,
    MemberIncomeInputView, MemberIncomeView, NetWorthSnapshotView, Pillar2EntryInput,
    Pillar2EntryView, PositionDetailView, ProjectionHorizonInput, ProjectionHorizonView,
    RecurringExpenseInputView, RecurringExpenseView, RecurringSavingInputView, RecurringSavingView,
    RecurringTaxInputView, RecurringTaxView, RefreshView, SnapshotRequest, WealthHistoryView,
};
use kinworth_app::{clear_manual_price_view, refresh_prices_view_with, ManualPriceTarget};
use kinworth_app::{
    create_cashflow_category_view, create_recurring_expense_view, create_recurring_saving_view,
    create_recurring_tax_view, delete_cashflow_category_view, delete_recurring_expense_view,
    delete_recurring_saving_view, delete_recurring_tax_view, load_cashflow_view,
    update_cashflow_category_view, update_recurring_saving_view, update_recurring_tax_view,
};
use kinworth_core::MarketHttp;
use serde::{Deserialize, Serialize};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::admin::{
    create_admin_user, delete_admin_user, disable_admin_openbao, download_admin_backup,
    enable_admin_openbao, get_admin_openbao, get_admin_settings, list_admin_users,
    patch_admin_user, put_admin_settings, set_admin_user_password, test_admin_openbao,
};
use crate::auth::{
    clear_session_cookie, cookie_secure, session_token, set_session_cookie, LoginAttempt,
    LoginLimiter, SessionStore,
};
use crate::config::{OidcConfig, RuntimeSettings, SnapshotSchedule};
use crate::error::{ApiError, ApiResult};
use crate::oidc::{
    authorization_url, callback_redirect_uri, clear_oidc_state_cookie, exchange_code,
    identity_allowed, oidc_state_cookie, resolve_endpoints, resolve_group_role,
    set_oidc_state_cookie, start_login, validate_identity, OidcIdentity, OidcPendingStore,
};
use crate::sso::{delete_admin_sso, put_admin_sso, test_admin_sso};
use crate::vault::{Vault, VaultState};

const MAX_CSV_BYTES: usize = 8 * 1024 * 1024;

/// Account name the login limiter uses for the household password, the
/// recovery key, and the setup code.
const HOUSEHOLD: &str = "";

/// Shared process state.
#[derive(Clone)]
pub struct AppState {
    /// Encrypted ledger, master key, and lock state.
    pub vault: Arc<Vault>,
    pub sessions: Arc<SessionStore>,
    pub login_limiter: Arc<LoginLimiter>,
    pub static_dir: PathBuf,
    pub snapshot: SnapshotSchedule,
    /// Identity provider from the environment. It wins over the one in the settings.
    pub oidc_env: Option<OidcConfig>,
    pub oidc_pending: Arc<OidcPendingStore>,
    /// Live automation and SSO settings. Admin writes update this in place.
    pub runtime: Arc<Mutex<RuntimeSettings>>,
    /// OpenBao auto-unlock flags. Secrets stay on disk, never in API views.
    pub openbao: Arc<crate::openbao::OpenBaoRuntime>,
}

impl AppState {
    /// Snapshot schedule currently in effect.
    pub fn runtime_snapshot(&self) -> SnapshotSchedule {
        self.runtime
            .lock()
            .map(|guard| guard.snapshot.clone())
            .unwrap_or_else(|_| self.snapshot.clone())
    }

    /// Live settings as they are now.
    pub(crate) fn runtime_settings(&self) -> RuntimeSettings {
        self.runtime
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }

    /// Identity provider from the settings page, while the ledger is open.
    pub(crate) fn oidc_client(&self) -> Option<OidcConfig> {
        self.runtime_settings().oidc_client
    }

    /// Identity provider in effect.
    pub(crate) fn oidc_config(&self) -> Option<OidcConfig> {
        self.oidc_env.clone().or_else(|| self.oidc_client())
    }

    /// Hours between background refreshes. `0` disables the task.
    pub fn refresh_interval_hours(&self) -> u64 {
        self.runtime
            .lock()
            .map(|guard| guard.refresh_interval_hours)
            .unwrap_or(0)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthView {
    ok: bool,
    state: VaultState,
    authenticated: bool,
    has_existing_data: bool,
    auth_required: bool,
    oidc_enabled: bool,
    oidc_provider_name: Option<String>,
    user: Option<kinworth_core::SessionUser>,
    vault_key_mode: &'static str,
    openbao_available: bool,
}

#[derive(Debug, Deserialize)]
struct LoginBody {
    username: Option<String>,
    password: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetupBody {
    password: Option<String>,
    password_confirm: Option<String>,
    mode: Option<String>,
    setup_code: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecoverBody {
    recovery_key: String,
    new_password: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangePasswordBody {
    current_password: String,
    new_password: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SetupView {
    recovery_key: String,
    state: VaultState,
    authenticated: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecoverView {
    recovery_key: String,
    state: VaultState,
    authenticated: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PortfolioQuery {
    account_key: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryQuery {
    owner_id: Option<String>,
    owner: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DepotHistoryParams {
    owner_id: Option<String>,
    owner: Option<String>,
    category: Option<String>,
    account_id: Option<String>,
    account_key: Option<String>,
    range: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PositionQueryParams {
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
struct HistoryImportJson {
    csv: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryStatusView {
    auto_snapshot_enabled: bool,
    schedule_time: String,
    schedule_timezone: String,
    last_snapshot_date: Option<String>,
    last_snapshot_at: Option<String>,
    last_import_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CashAccountBody {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CashBalanceBody {
    account_key: String,
    currency: String,
    amount: String,
}

/// Build the application router.
pub fn app(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/auth/status", get(auth_status))
        .route("/auth/setup", post(setup))
        .route("/auth/login", post(login))
        .route("/auth/oidc/start", get(oidc_start).post(oidc_start_post))
        .route("/auth/oidc/callback", get(oidc_callback))
        .route("/auth/recover", post(recover))
        .route("/auth/change-password", post(change_password))
        .route("/auth/logout", post(logout))
        .route("/auth/lock", post(lock_vault))
        .route("/auth/openbao-unlock", post(openbao_unlock))
        .route("/portfolio", get(portfolio))
        .route(
            "/positions/detail",
            get(position_detail).post(position_detail_post),
        )
        .route("/import/csv", post(import_csv))
        .route("/import/preview", post(preview_csv))
        .route("/cash-accounts", post(create_cash_account))
        .route(
            "/cash-accounts/{id}",
            patch(rename_cash_account).delete(delete_cash_account),
        )
        .route("/accounts", get(list_accounts).post(create_account))
        .route(
            "/accounts/{id}",
            patch(update_account).delete(delete_account),
        )
        .route("/accounts/{id}/delete-preview", get(preview_account_delete))
        .route(
            "/accounts/{id}/pillar2-entries",
            get(list_pillar2_entries).post(create_pillar2_entry),
        )
        .route(
            "/accounts/{id}/pillar2-entries/{year}",
            put(upsert_pillar2_entry).delete(delete_pillar2_entry),
        )
        .route(
            "/accounts/{id}/cash-history/{currency}/{valid_from}",
            put(upsert_cash_entry).delete(delete_cash_entry),
        )
        .route(
            "/institutions",
            get(list_institutions).post(create_institution),
        )
        .route(
            "/institutions/{id}",
            patch(rename_institution).delete(delete_institution),
        )
        .route(
            "/institutions/{id}/delete-preview",
            get(preview_institution_delete),
        )
        .route("/cash-balances", put(set_cash_balance))
        .route("/crypto", get(list_crypto).post(create_crypto))
        .route("/crypto/{id}", put(update_crypto).delete(delete_crypto))
        .route("/prices/refresh", post(refresh_prices))
        .route(
            "/prices/manual",
            put(set_manual_price).delete(clear_manual_price),
        )
        .route("/instruments/ticker", put(set_instrument_ticker))
        .route(
            "/isin-aliases",
            get(list_isin_aliases)
                .put(upsert_isin_alias)
                .post(upsert_isin_alias),
        )
        .route(
            "/isin-aliases/{from_isin}",
            axum::routing::delete(delete_isin_alias),
        )
        .route("/history/depots", get(list_depot_history))
        .route("/history/depots/refresh", post(refresh_depot_history))
        .route("/history", get(list_history))
        .route("/history/wealth", get(list_wealth_history))
        .route("/history/snapshot", post(record_history_snapshot))
        .route("/history/status", get(history_status))
        .route("/history/import", post(import_history))
        .route(
            "/family-members",
            get(list_family_members).post(create_family_member),
        )
        .route(
            "/family-members/{id}",
            patch(rename_family_member).delete(delete_family_member),
        )
        .route(
            "/manual-items",
            get(list_manual_items).post(create_manual_item),
        )
        .route(
            "/manual-items/{id}",
            put(update_manual_item).delete(delete_manual_item),
        )
        .route("/accounts/owner", put(set_account_owner))
        .route("/crypto/owner", put(set_crypto_owner))
        .route(
            "/projection/horizon",
            get(load_projection_horizon).put(save_projection_horizon),
        )
        .route("/cashflow", get(load_cashflow))
        .route("/cashflow/incomes/{member_id}", put(upsert_member_income))
        .route("/cashflow/expenses", post(create_recurring_expense))
        .route(
            "/cashflow/expenses/{id}",
            put(update_recurring_expense).delete(delete_recurring_expense),
        )
        .route("/cashflow/categories", post(create_cashflow_category))
        .route(
            "/cashflow/categories/{slug}",
            put(update_cashflow_category).delete(delete_cashflow_category),
        )
        .route("/cashflow/savings", post(create_recurring_saving))
        .route(
            "/cashflow/savings/{id}",
            put(update_recurring_saving).delete(delete_recurring_saving),
        )
        .route("/cashflow/taxes", post(create_recurring_tax))
        .route(
            "/cashflow/taxes/{id}",
            put(update_recurring_tax).delete(delete_recurring_tax),
        )
        .route(
            "/admin/users",
            get(list_admin_users).post(create_admin_user),
        )
        .route(
            "/admin/users/{id}",
            patch(patch_admin_user).delete(delete_admin_user),
        )
        .route("/admin/users/{id}/password", post(set_admin_user_password))
        .route(
            "/admin/settings",
            get(get_admin_settings).put(put_admin_settings),
        )
        .route("/admin/sso", put(put_admin_sso).delete(delete_admin_sso))
        .route("/admin/sso/test", post(test_admin_sso))
        .route("/admin/backup", get(download_admin_backup))
        .route("/admin/openbao", get(get_admin_openbao))
        .route("/admin/openbao/test", post(test_admin_openbao))
        .route("/admin/openbao/enable", post(enable_admin_openbao))
        .route("/admin/openbao/disable", post(disable_admin_openbao))
        .layer(DefaultBodyLimit::max(MAX_CSV_BYTES))
        .layer(middleware::from_fn_with_state(state.clone(), auth_gate));

    let static_dir = state.static_dir.clone();
    let index = static_dir.join("index.html");
    let spa = ServeDir::new(&static_dir)
        .precompressed_gzip()
        .not_found_service(ServeFile::new(index));

    Router::new()
        .nest("/api", api)
        .fallback_service(spa)
        .layer(middleware::from_fn(cache_static_files))
        .layer(middleware::from_fn(security_headers))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn auth_gate(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if is_public_api(path) {
        return next.run(request).await;
    }
    let status = state.vault.status();
    if status.state != VaultState::Unlocked {
        return ApiError::locked(state_name(status.state)).into_response();
    }
    // Loads the user, so a deleted or deactivated account loses access at once.
    let allowed = if is_admin_api(path) {
        require_admin(&state, request.headers())
    } else {
        current_user(&state, request.headers())
    };
    match allowed {
        Ok(_) => next.run(request).await,
        Err(err) => err.into_response(),
    }
}

fn is_admin_api(path: &str) -> bool {
    path.starts_with("/admin/")
        || path.starts_with("/api/admin/")
        || path == "/admin"
        || path == "/api/admin"
}

fn is_public_api(path: &str) -> bool {
    matches!(
        path,
        "/health"
            | "/api/health"
            | "/auth/status"
            | "/api/auth/status"
            | "/auth/setup"
            | "/api/auth/setup"
            | "/auth/login"
            | "/api/auth/login"
            | "/auth/oidc/start"
            | "/api/auth/oidc/start"
            | "/auth/oidc/callback"
            | "/api/auth/oidc/callback"
            | "/auth/recover"
            | "/api/auth/recover"
            | "/auth/logout"
            | "/api/auth/logout"
            | "/auth/openbao-unlock"
            | "/api/auth/openbao-unlock"
    )
}

fn state_name(state: VaultState) -> &'static str {
    match state {
        VaultState::NeedsSetup => "needs_setup",
        VaultState::Locked => "locked",
        VaultState::Unlocked => "unlocked",
    }
}

fn health_view(state: &AppState, headers: &HeaderMap) -> HealthView {
    let status = state.vault.status();
    let user = if status.state == VaultState::Unlocked {
        current_user(state, headers).ok()
    } else {
        None
    };
    let runtime = state.runtime_settings();
    let oidc_enabled = state.oidc_config().is_some() && runtime.oidc_enabled;
    HealthView {
        ok: true,
        state: status.state,
        authenticated: user.is_some(),
        has_existing_data: status.has_existing_data,
        auth_required: !status.insecure,
        oidc_enabled,
        oidc_provider_name: if oidc_enabled {
            Some(runtime.oidc_provider_name)
        } else {
            None
        },
        user: user.as_ref().map(Into::into),
        vault_key_mode: crate::vault_key_mode(state.vault.db_path()),
        openbao_available: crate::env_configured(),
    }
}

async fn health(State(state): State<AppState>, headers: HeaderMap) -> Response {
    with_no_store(Json(health_view(&state, &headers)).into_response())
}

async fn auth_status(State(state): State<AppState>, headers: HeaderMap) -> Response {
    with_no_store(Json(health_view(&state, &headers)).into_response())
}

fn session_response_for(
    state: &AppState,
    headers: &HeaderMap,
    body: impl Serialize,
    user_id: &str,
) -> Response {
    let token = state.sessions.issue_for(user_id);
    let mut response = Json(body).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        set_session_cookie(&token, cookie_secure(headers)),
    );
    response
}

impl From<kinworth_core::Error> for ApiError {
    fn from(err: kinworth_core::Error) -> Self {
        map_vault_error(err)
    }
}

fn map_vault_error(err: kinworth_core::Error) -> ApiError {
    match err {
        kinworth_core::Error::PasswordTooShort => ApiError::password_too_short(),
        kinworth_core::Error::InvalidPassword => ApiError::invalid_password(),
        kinworth_core::Error::InvalidRecoveryKey => ApiError::invalid_recovery_key(),
        other => {
            tracing::error!("ledger error: {other}");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database",
                other.to_string(),
            )
        }
    }
}

async fn setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SetupBody>,
) -> ApiResult<Response> {
    let mode = body
        .mode
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("local_password");
    if mode != "local_password" && mode != "openbao_kms" {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "setup mode must be local_password or openbao_kms",
        ));
    }
    let password = body.password.clone().unwrap_or_default();
    if let Some(confirm) = body.password_confirm.as_deref() {
        if confirm != password {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "password_mismatch",
                "password confirmation does not match",
            ));
        }
    }
    if state.vault.status().state != VaultState::NeedsSetup {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "invalid_request",
            "the setup is already complete",
        ));
    }
    let attempt = begin_attempt(&state, HOUSEHOLD)?;
    if !state
        .vault
        .setup_code_matches(body.setup_code.as_deref().unwrap_or_default())
    {
        return Err(reject_attempt(attempt, ApiError::invalid_setup_code()));
    }
    attempt.succeeded();
    // Both modes store this password for the administrator. In OpenBao mode it
    // is the only way to sign in, so refuse it before anything is encrypted.
    kinworth_core::validate_password(&password).map_err(map_vault_error)?;
    let timezone = state.snapshot.timezone.clone();
    if mode == "openbao_kms" {
        if !crate::env_configured() {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "OpenBao KMS setup requires OpenBao environment configuration",
            ));
        }
        tokio::task::spawn_blocking({
            let state = state.clone();
            let timezone = timezone.clone();
            move || setup_openbao_kms(&state, &timezone)
        })
        .await
        .map_err(|err| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database",
                format!("setup task failed: {err}"),
            )
        })??;
        ensure_runtime_ready(&state, Some(&password));
        let user_id = bootstrap_session_user(&state, None)
            .map(|user| user.id)
            .ok_or_else(|| {
                ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "database",
                    "the ledger is encrypted, but the administrator could not be created",
                )
            })?;
        return Ok(session_response_for(
            &state,
            &headers,
            SetupView {
                recovery_key: String::new(),
                state: VaultState::Unlocked,
                authenticated: true,
            },
            &user_id,
        ));
    }
    let recovery = tokio::task::spawn_blocking({
        let state = state.clone();
        let password = password.clone();
        move || state.vault.setup(&password, &timezone)
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("setup task failed: {err}"),
        )
    })?
    .map_err(map_vault_error)?;
    ensure_runtime_ready(&state, Some(&password));
    let user_id = bootstrap_session_user(&state, None)
        .map(|user| user.id)
        .unwrap_or_default();
    Ok(session_response_for(
        &state,
        &headers,
        SetupView {
            recovery_key: recovery,
            state: VaultState::Unlocked,
            authenticated: true,
        },
        &user_id,
    ))
}

fn openbao_gateway_error(err: crate::openbao::OpenBaoError) -> ApiError {
    ApiError::new(StatusCode::BAD_GATEWAY, err.outcome(), err.message())
}

/// Store a new vault key in OpenBao, then encrypt the ledger with it.
fn setup_openbao_kms(state: &AppState, timezone: &str) -> ApiResult<()> {
    let db_path = state.vault.db_path();
    let config = crate::openbao::load_config(db_path);
    let client =
        crate::openbao::OpenBaoClient::from_config(&config).map_err(openbao_gateway_error)?;
    client.health().map_err(openbao_gateway_error)?;
    client.authenticate().map_err(openbao_gateway_error)?;
    let mut saved = config;
    saved.enabled = true;
    let created = state.vault.setup_kms(timezone, |dek| {
        crate::openbao::store_vault_key(&client, dek).map_err(openbao_gateway_error)?;
        crate::openbao::save_config(db_path, &saved).map_err(|err| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                err.outcome(),
                err.message(),
            )
        })
    });
    if let Err(err) = created {
        // Keep the configuration when the ledger already uses the stored key.
        if !state.vault.holds_encrypted_ledger().unwrap_or(true) {
            let _ = crate::openbao::remove_config(db_path);
        }
        return Err(err);
    }
    state.openbao.mark_auto_unlocked();
    Ok(())
}

/// Reserve one guess for `account`, or refuse while the login is blocked.
fn begin_attempt<'a>(state: &'a AppState, account: &str) -> ApiResult<LoginAttempt<'a>> {
    state
        .login_limiter
        .attempt(account)
        .ok_or_else(ApiError::too_many_attempts)
}

/// Count a wrong secret. The guess that starts a lockout says so.
fn reject_attempt(attempt: LoginAttempt<'_>, error: ApiError) -> ApiError {
    if attempt.failed() {
        ApiError::too_many_attempts()
    } else {
        error
    }
}

/// Check a secret for `account` and count the result.
///
/// Call this inside the blocking task that does the check. A handler ends when
/// its client hangs up, but the check goes on. Settled there, such a guess
/// would never count.
fn count_attempt<T>(
    state: &AppState,
    account: &str,
    check: impl FnOnce() -> kinworth_core::Result<T>,
) -> ApiResult<T> {
    let attempt = begin_attempt(state, account)?;
    match check() {
        Ok(value) => {
            attempt.succeeded();
            Ok(value)
        }
        Err(
            err
            @ (kinworth_core::Error::InvalidPassword | kinworth_core::Error::InvalidRecoveryKey),
        ) => Err(reject_attempt(attempt, map_vault_error(err))),
        Err(kinworth_core::Error::Encryption(detail))
            if crate::kms_mode_active(state.vault.db_path()) && detail.contains("OpenBao") =>
        {
            Err(ApiError::openbao_locked())
        }
        Err(err) => Err(map_vault_error(err)),
    }
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> ApiResult<Response> {
    let status = state.vault.status();
    if status.insecure {
        return Ok(Json(health_view(&state, &headers)).into_response());
    }
    if status.state == VaultState::NeedsSetup {
        return Err(ApiError::setup_required());
    }
    let timezone = state.runtime_snapshot().timezone;
    let password = body.password.clone();
    let username = body
        .username
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let locked = status.state == VaultState::Locked;
    let user = tokio::task::spawn_blocking({
        let state = state.clone();
        move || {
            let username = username.as_deref();
            count_attempt(&state, username.unwrap_or(HOUSEHOLD), || {
                authenticate_login(&state, locked, username, &password, &timezone)
            })
        }
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("login task failed: {err}"),
        )
    })??;
    let mut view = health_view(&state, &headers);
    view.authenticated = true;
    view.user = Some((&user).into());
    Ok(session_response_for(&state, &headers, view, &user.id))
}

fn authenticate_login(
    state: &AppState,
    locked: bool,
    username: Option<&str>,
    password: &str,
    timezone: &str,
) -> kinworth_core::Result<kinworth_core::User> {
    if crate::kms_mode_active(state.vault.db_path()) {
        if locked {
            return Err(kinworth_core::Error::Encryption(
                "the vault is locked until OpenBao can unlock it".to_string(),
            ));
        }
        let username = username.ok_or(kinworth_core::Error::InvalidPassword)?;
        return with_ledger_core(state, |conn| {
            kinworth_core::authenticate_local(conn, username, password)
        });
    }
    if locked {
        state.vault.unlock_with_password(password, timezone)?;
        ensure_runtime_ready(state, Some(password));
        return bootstrap_session_user(state, username)
            .ok_or(kinworth_core::Error::InvalidPassword);
    }
    if let Some(username) = username {
        return with_ledger_core(state, |conn| {
            kinworth_core::authenticate_local(conn, username, password)
        });
    }
    state.vault.unlock_with_password(password, timezone)?;
    bootstrap_session_user(state, None).ok_or(kinworth_core::Error::InvalidPassword)
}

#[derive(Debug, Deserialize)]
struct OidcCallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OidcStartView {
    authorization_url: String,
}

enum OidcStartFailure {
    Disabled,
    VaultLocked,
    InvalidRequest,
    Provider,
}

struct PreparedOidcStart {
    authorization_url: String,
    cookie: axum::http::HeaderValue,
}

async fn oidc_start(State(state): State<AppState>, headers: HeaderMap) -> Response {
    match prepare_oidc_start(&state, &headers).await {
        Ok(prepared) => with_no_store(redirect_with_cookies(
            &prepared.authorization_url,
            [prepared.cookie],
        )),
        Err(OidcStartFailure::Disabled) => with_no_store(oidc_disabled_response()),
        Err(OidcStartFailure::VaultLocked) => oidc_error_redirect("vault_locked"),
        Err(OidcStartFailure::InvalidRequest) => oidc_error_redirect("invalid_request"),
        Err(OidcStartFailure::Provider) => oidc_error_redirect("provider"),
    }
}

async fn oidc_start_post(State(state): State<AppState>, headers: HeaderMap) -> Response {
    match prepare_oidc_start(&state, &headers).await {
        Ok(prepared) => {
            let mut response = Json(OidcStartView {
                authorization_url: prepared.authorization_url,
            })
            .into_response();
            response
                .headers_mut()
                .insert(header::SET_COOKIE, prepared.cookie);
            with_no_store(response)
        }
        Err(failure) => with_no_store(failure.into_json_response()),
    }
}

impl OidcStartFailure {
    fn into_json_response(self) -> Response {
        match self {
            Self::Disabled => oidc_disabled_response(),
            Self::VaultLocked => {
                ApiError::new(StatusCode::LOCKED, "vault_locked", "the vault is locked")
                    .into_response()
            }
            Self::InvalidRequest => ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "OIDC login could not be started",
            )
            .into_response(),
            Self::Provider => ApiError::new(
                StatusCode::BAD_GATEWAY,
                "provider",
                "the identity provider is unavailable",
            )
            .into_response(),
        }
    }
}

fn oidc_disabled_response() -> Response {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "oidc_disabled",
        "OIDC is not enabled",
    )
    .into_response()
}

async fn prepare_oidc_start(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<PreparedOidcStart, OidcStartFailure> {
    let host = request_host(headers);
    let scheme = request_scheme(headers);
    if !oidc_login_enabled(state) && state.vault.status().state != VaultState::Locked {
        tracing::warn!(
            host,
            scheme,
            outcome = "oidc_disabled",
            "OIDC login start rejected"
        );
        return Err(OidcStartFailure::Disabled);
    }
    if state.vault.status().state != VaultState::Unlocked {
        tracing::warn!(
            host,
            scheme,
            outcome = "vault_locked",
            "OIDC login start rejected"
        );
        return Err(OidcStartFailure::VaultLocked);
    }
    let Some(mut config) = state.oidc_config() else {
        tracing::warn!(
            host,
            scheme,
            outcome = "oidc_disabled",
            "OIDC login start rejected"
        );
        return Err(OidcStartFailure::Disabled);
    };
    config.provider_name = oidc_provider_name(state);
    let redirect_uri = match callback_redirect_uri(headers) {
        Ok(uri) => uri,
        Err(_) => {
            tracing::warn!(
                host,
                scheme,
                outcome = "invalid_request",
                "OIDC login start rejected"
            );
            return Err(OidcStartFailure::InvalidRequest);
        }
    };
    let started = start_login(redirect_uri);
    let endpoints = match tokio::task::spawn_blocking({
        let config = config.clone();
        move || resolve_endpoints(&config)
    })
    .await
    {
        Ok(Ok(endpoints)) => endpoints,
        Ok(Err(err)) => {
            tracing::warn!(
                host,
                scheme,
                outcome = "provider_error",
                error = %redact_oidc_diagnostic(&err),
                "OIDC login start failed"
            );
            return Err(OidcStartFailure::Provider);
        }
        Err(err) => {
            tracing::warn!(
                host,
                scheme,
                outcome = "provider_error",
                error = %redact_oidc_diagnostic(&err.to_string()),
                "OIDC login start failed"
            );
            return Err(OidcStartFailure::Provider);
        }
    };
    state.oidc_pending.insert(&started);
    let authorization_url = authorization_url(&endpoints, &config, &started);
    tracing::info!(host, scheme, outcome = "started", "OIDC login started");
    Ok(PreparedOidcStart {
        authorization_url,
        cookie: set_oidc_state_cookie(&started.state, cookie_secure(headers)),
    })
}

async fn oidc_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<OidcCallbackQuery>,
) -> Response {
    let host = request_host(&headers);
    let scheme = request_scheme(&headers);
    // A provider from the settings is only known while the ledger is open.
    if state.vault.status().state != VaultState::Unlocked {
        tracing::warn!(
            host,
            scheme,
            outcome = "vault_locked",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("vault_locked");
    }
    if !oidc_login_enabled(&state) {
        tracing::warn!(
            host,
            scheme,
            outcome = "oidc_disabled",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("disabled");
    }
    let Some(config) = state.oidc_config() else {
        tracing::warn!(
            host,
            scheme,
            outcome = "oidc_disabled",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("disabled");
    };
    if let Some(error) = query.error.as_deref().filter(|value| !value.is_empty()) {
        tracing::warn!(
            host,
            scheme,
            outcome = "provider_error",
            error = %redact_oidc_diagnostic(error),
            "OIDC callback failed"
        );
        return oidc_error_redirect("provider");
    }
    let Some(query_state) = query.state.as_deref().filter(|value| !value.is_empty()) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_state",
            reason = "missing_query_state",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("invalid_state");
    };
    let Some(cookie_state) = oidc_state_cookie(&headers) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_state",
            reason = "missing_cookie",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("invalid_state");
    };
    if cookie_state != query_state {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_state",
            reason = "mismatched_cookie",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("invalid_state");
    }
    let Some((nonce, code_verifier, redirect_uri)) = state.oidc_pending.take(query_state) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_state",
            reason = "unknown_or_expired",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("invalid_state");
    };
    let Some(code) = query.code.as_deref().filter(|value| !value.is_empty()) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_request",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("invalid_request");
    };
    let exchanged = tokio::task::spawn_blocking({
        let config = config.clone();
        let code = code.to_string();
        move || {
            let endpoints = resolve_endpoints(&config)?;
            let (id_token, access_token) =
                exchange_code(&config, &endpoints, &code, &code_verifier, &redirect_uri)?;
            let identity = validate_identity(
                &config,
                &endpoints,
                &id_token,
                &nonce,
                access_token.as_deref(),
            )?;
            Ok::<_, String>((identity, endpoints))
        }
    })
    .await;
    let identity = match exchanged {
        Ok(Ok((identity, _))) => identity,
        Ok(Err(err)) => {
            tracing::warn!(
                host,
                scheme,
                outcome = "provider_error",
                error = %redact_oidc_diagnostic(&err),
                "OIDC callback failed"
            );
            return oidc_error_redirect("provider");
        }
        Err(err) => {
            tracing::warn!(
                host,
                scheme,
                outcome = "provider_error",
                error = %redact_oidc_diagnostic(&err.to_string()),
                "OIDC callback failed"
            );
            return oidc_error_redirect("provider");
        }
    };
    if state.vault.status().state != VaultState::Unlocked {
        tracing::warn!(
            host,
            scheme,
            outcome = "vault_locked",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("vault_locked");
    }
    let Some(token) = authorize_oidc_user(&state, &config, &identity) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "unauthorized",
            "OIDC callback rejected"
        );
        return oidc_error_redirect("unauthorized");
    };
    tracing::info!(host, scheme, outcome = "succeeded", "OIDC login succeeded");
    redirect_with_cookies(
        "/",
        [
            set_session_cookie(&token, cookie_secure(&headers)),
            clear_oidc_state_cookie(),
        ],
    )
}

fn oidc_error_redirect(code: &str) -> Response {
    with_no_store(redirect_with_cookies(
        &format!("/?oidc_error={code}"),
        [clear_oidc_state_cookie()],
    ))
}

fn redirect_with_cookies(
    location: &str,
    cookies: impl IntoIterator<Item = axum::http::HeaderValue>,
) -> Response {
    let mut response = StatusCode::FOUND.into_response();
    if let Ok(value) = axum::http::HeaderValue::from_str(location) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    for cookie in cookies {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    with_no_store(response)
}

fn with_no_store(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

/// HTML is never cached. Files under `/assets` carry a hash of their content in
/// the name, so a browser can keep them for good.
async fn cache_static_files(request: Request, next: Next) -> Response {
    let is_asset = request.uri().path().starts_with("/assets/");
    let mut response = next.run(request).await;
    let is_html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/html"));
    if is_html {
        return with_no_store(response);
    }
    if is_asset && (response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED)
    {
        let headers = response.headers_mut();
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
        headers.insert(
            header::VARY,
            header::HeaderValue::from_static("accept-encoding"),
        );
    }
    response
}

/// The dashboard loads nothing from other hosts. Inline styles stay allowed
/// because the charts set them.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; \
     style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; \
     connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; \
     frame-ancestors 'none'";

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        response
            .headers_mut()
            .insert(name, header::HeaderValue::from_static(value));
    }
    response
}

fn request_host(headers: &HeaderMap) -> &str {
    headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("-")
}

fn request_scheme(headers: &HeaderMap) -> &'static str {
    if cookie_secure(headers) {
        "https"
    } else {
        "http"
    }
}

/// Strip secrets and tokens from OIDC diagnostic text before it is logged.
pub(crate) fn redact_oidc_diagnostic(value: &str) -> String {
    let mut redacted = value.to_string();
    for key in [
        "code",
        "state",
        "nonce",
        "code_verifier",
        "client_secret",
        "id_token",
        "access_token",
        "refresh_token",
        "session",
    ] {
        redacted = redact_assignment(&redacted, key);
    }
    redact_token_like(&redacted)
}

fn redact_assignment(value: &str, key: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let lower = value.to_ascii_lowercase();
    let needle = format!("{key}=");
    let mut index = 0;
    while let Some(found) = lower[index..].find(&needle) {
        let start = index + found;
        output.push_str(&value[index..start]);
        output.push_str(key);
        output.push_str("=[redacted]");
        let value_start = start + needle.len();
        let rest = &value[value_start..];
        let value_len = rest.find(['&', ' ', '"', '\'']).unwrap_or(rest.len());
        index = value_start + value_len;
    }
    output.push_str(&value[index..]);
    output
}

fn redact_token_like(value: &str) -> String {
    value
        .split_whitespace()
        .map(|part| {
            if looks_like_secret(part) {
                "[redacted]"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn looks_like_secret(value: &str) -> bool {
    let trimmed = value.trim_matches(|ch: char| {
        !ch.is_ascii_alphanumeric() && ch != '-' && ch != '_' && ch != '.'
    });
    if trimmed.len() < 24 {
        return false;
    }
    let jwt_parts = trimmed.split('.').count();
    jwt_parts == 3
        || trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.')
}

async fn recover(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RecoverBody>,
) -> ApiResult<Response> {
    if crate::kms_mode_active(state.vault.db_path()) {
        return Err(ApiError::kms_mode());
    }
    if state.vault.status().state == VaultState::NeedsSetup {
        return Err(ApiError::setup_required());
    }
    let timezone = state.snapshot.timezone.clone();
    let recovery_key = tokio::task::spawn_blocking({
        let state = state.clone();
        let recovery_key = body.recovery_key.clone();
        let new_password = body.new_password.clone();
        move || {
            count_attempt(&state, HOUSEHOLD, || {
                state.vault.recover(&recovery_key, &new_password, &timezone)
            })
        }
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("recovery task failed: {err}"),
        )
    })??;
    state.sessions.clear_all();
    ensure_runtime_ready(&state, Some(&body.new_password));
    let user_id = bootstrap_session_user(&state, None)
        .map(|user| user.id)
        .unwrap_or_default();
    Ok(session_response_for(
        &state,
        &headers,
        RecoverView {
            recovery_key,
            state: VaultState::Unlocked,
            authenticated: true,
        },
        &user_id,
    ))
}

async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordBody>,
) -> ApiResult<StatusCode> {
    if crate::kms_mode_active(state.vault.db_path()) {
        return Err(ApiError::kms_mode());
    }
    tokio::task::spawn_blocking({
        let state = state.clone();
        move || {
            count_attempt(&state, HOUSEHOLD, || {
                state
                    .vault
                    .change_password(&body.current_password, &body.new_password)
            })
        }
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("password change failed: {err}"),
        )
    })??;
    state
        .sessions
        .revoke_others(session_token(&headers).as_deref());
    Ok(StatusCode::NO_CONTENT)
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(token) = session_token(&headers) {
        state.sessions.revoke(&token);
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, clear_session_cookie());
    response
}

async fn openbao_unlock(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    if !crate::kms_mode_active(state.vault.db_path()) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "invalid_request",
            "OpenBao unlock is only available in OpenBao KMS mode",
        ));
    }
    crate::try_auto_unlock(&state).await;
    if state.vault.status().state != VaultState::Unlocked {
        return Err(ApiError::openbao_locked());
    }
    Ok(with_no_store(
        Json(health_view(&state, &headers)).into_response(),
    ))
}

async fn lock_vault(State(state): State<AppState>) -> ApiResult<Response> {
    if crate::kms_mode_active(state.vault.db_path()) {
        return Err(ApiError::kms_mode());
    }
    state.sessions.clear_all();
    state.vault.lock().map_err(map_vault_error)?;
    // Its client secret comes from the ledger, so it leaves memory with the key.
    if let Ok(mut runtime) = state.runtime.lock() {
        runtime.oidc_client = None;
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, clear_session_cookie());
    Ok(response)
}

async fn portfolio(
    State(state): State<AppState>,
    Query(query): Query<PortfolioQuery>,
) -> ApiResult<Json<Dashboard>> {
    with_ledger(&state, |conn| load_dashboard(conn, query.account_key)).map(Json)
}

async fn position_detail(
    State(state): State<AppState>,
    Query(query): Query<PositionQueryParams>,
) -> ApiResult<Json<PositionDetailView>> {
    position_detail_inner(state, query)
}

async fn position_detail_post(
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

async fn import_csv(
    State(state): State<AppState>,
    request: Request,
) -> ApiResult<Json<ImportReport>> {
    let payload = read_import_payload(&state, request).await?;
    with_ledger_mut(&state, |conn| {
        import_csv_bytes(
            conn,
            &payload.account_key,
            payload.filename.as_deref(),
            &payload.csv,
        )
    })
    .map(Json)
}

async fn preview_csv(
    State(state): State<AppState>,
    request: Request,
) -> ApiResult<Json<ImportPreviewView>> {
    let payload = read_import_payload(&state, request).await?;
    with_ledger(&state, |conn| {
        preview_csv_bytes(conn, &payload.account_key, &payload.csv)
    })
    .map(Json)
}

async fn create_cash_account(
    State(state): State<AppState>,
    Json(body): Json<CashAccountBody>,
) -> ApiResult<Json<CashAccountView>> {
    with_ledger(&state, |conn| create_cash_account_view(conn, &body.name)).map(Json)
}

async fn list_accounts(State(state): State<AppState>) -> ApiResult<Json<Vec<LedgerAccountView>>> {
    with_ledger(&state, list_account_views).map(Json)
}

async fn create_account(
    State(state): State<AppState>,
    Json(body): Json<AccountInputView>,
) -> ApiResult<Json<LedgerAccountView>> {
    with_ledger(&state, |conn| create_account_view(conn, body)).map(Json)
}

async fn update_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<AccountUpdateView>,
) -> ApiResult<Json<LedgerAccountView>> {
    with_ledger(&state, |conn| update_account_view(conn, &id, body)).map(Json)
}

async fn delete_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<DeleteImpactView>> {
    with_ledger(&state, |conn| delete_account_view(conn, &id)).map(Json)
}

async fn preview_account_delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<DeleteImpactView>> {
    with_ledger(&state, |conn| preview_account_delete_view(conn, &id)).map(Json)
}

async fn list_pillar2_entries(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<Pillar2EntryView>>> {
    with_ledger(&state, |conn| list_pillar2_entry_views(conn, &id)).map(Json)
}

async fn create_pillar2_entry(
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

async fn upsert_pillar2_entry(
    State(state): State<AppState>,
    Path((id, year)): Path<(String, i32)>,
    Json(body): Json<Pillar2EntryInput>,
) -> ApiResult<Json<Pillar2EntryView>> {
    with_ledger(&state, |conn| {
        upsert_pillar2_entry_view(conn, &id, year, &body.value_chf)
    })
    .map(Json)
}

async fn delete_pillar2_entry(
    State(state): State<AppState>,
    Path((id, year)): Path<(String, i32)>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_pillar2_entry_view(conn, &id, year))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
struct CashEntryBody {
    amount: String,
}

async fn upsert_cash_entry(
    State(state): State<AppState>,
    Path((id, currency, valid_from)): Path<(String, String, String)>,
    Json(body): Json<CashEntryBody>,
) -> ApiResult<Json<CashLineView>> {
    with_ledger(&state, |conn| {
        upsert_cash_entry_view(conn, &id, &currency, &valid_from, &body.amount)
    })
    .map(Json)
}

async fn delete_cash_entry(
    State(state): State<AppState>,
    Path((id, currency, valid_from)): Path<(String, String, String)>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| {
        delete_cash_entry_view(conn, &id, &currency, &valid_from)
    })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_institutions(State(state): State<AppState>) -> ApiResult<Json<Vec<InstitutionView>>> {
    with_ledger(&state, list_institution_views).map(Json)
}

async fn create_institution(
    State(state): State<AppState>,
    Json(body): Json<InstitutionInput>,
) -> ApiResult<Json<InstitutionView>> {
    with_ledger(&state, |conn| create_institution_view(conn, &body.name)).map(Json)
}

async fn rename_institution(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<InstitutionInput>,
) -> ApiResult<Json<InstitutionView>> {
    with_ledger(&state, |conn| rename_institution_view(conn, id, &body.name)).map(Json)
}

async fn preview_institution_delete(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<DeleteImpactView>> {
    with_ledger(&state, |conn| preview_institution_delete_view(conn, id)).map(Json)
}

async fn delete_institution(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<DeleteImpactView>> {
    with_ledger(&state, |conn| delete_institution_view(conn, id)).map(Json)
}

async fn rename_cash_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CashAccountBody>,
) -> ApiResult<Json<CashAccountView>> {
    with_ledger(&state, |conn| {
        rename_cash_account_view(conn, &id, &body.name)
    })
    .map(Json)
}

async fn delete_cash_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_cash_account_view(conn, &id))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_cash_balance(
    State(state): State<AppState>,
    Json(body): Json<CashBalanceBody>,
) -> ApiResult<Json<CashLineView>> {
    with_ledger(&state, |conn| {
        apply_account_cash(conn, &body.account_key, &body.currency, &body.amount)
    })
    .map(Json)
}

async fn list_crypto(State(state): State<AppState>) -> ApiResult<Json<Vec<CryptoHoldingView>>> {
    with_ledger(&state, list_crypto_views).map(Json)
}

async fn create_crypto(
    State(state): State<AppState>,
    Json(input): Json<CryptoInputView>,
) -> ApiResult<Json<CryptoHoldingView>> {
    with_ledger(&state, |conn| create_crypto_view(conn, input)).map(Json)
}

async fn update_crypto(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<CryptoInputView>,
) -> ApiResult<Json<CryptoHoldingView>> {
    with_ledger(&state, |conn| update_crypto_view(conn, id, input)).map(Json)
}

async fn delete_crypto(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_crypto_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn refresh_prices(State(state): State<AppState>) -> ApiResult<Json<RefreshView>> {
    let report = tokio::task::spawn_blocking(move || refresh_market(&state))
        .await
        .map_err(|err| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database",
                format!("refresh task failed: {err}"),
            )
        })??;
    Ok(Json(report))
}

async fn set_manual_price(
    State(state): State<AppState>,
    Json(body): Json<ManualPriceView>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| set_manual_price_view(conn, body))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_manual_price(
    State(state): State<AppState>,
    Query(target): Query<ManualPriceTarget>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| clear_manual_price_view(conn, target))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_instrument_ticker(
    State(state): State<AppState>,
    Json(body): Json<InstrumentTickerView>,
) -> ApiResult<Json<ListingView>> {
    with_ledger(&state, |conn| set_instrument_ticker_view(conn, body)).map(Json)
}

async fn list_isin_aliases(State(state): State<AppState>) -> ApiResult<Json<Vec<IsinAliasView>>> {
    with_ledger(&state, list_isin_alias_views).map(Json)
}

async fn upsert_isin_alias(
    State(state): State<AppState>,
    Json(body): Json<IsinAliasInput>,
) -> ApiResult<Json<IsinAliasView>> {
    with_ledger(&state, |conn| upsert_isin_alias_view(conn, body)).map(Json)
}

async fn delete_isin_alias(
    State(state): State<AppState>,
    Path(from_isin): Path<String>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_isin_alias_view(conn, &from_isin))?;
    Ok(StatusCode::NO_CONTENT)
}

fn depot_history_request(query: DepotHistoryParams) -> ApiResult<DepotHistoryRequest> {
    let owner_id = parse_history_owner(query.owner_id.as_deref().or(query.owner.as_deref()))?;
    let account_id = match query
        .account_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        None => None,
        Some(value) => Some(value.parse::<i64>().map_err(|_| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                format!("invalid depot account id '{value}'"),
            )
        })?),
    };
    Ok(DepotHistoryRequest {
        owner_id,
        category: query.category,
        account_id,
        account_key: query.account_key,
        range: query.range,
    })
}

async fn list_depot_history(
    State(state): State<AppState>,
    Query(query): Query<DepotHistoryParams>,
) -> ApiResult<Json<kinworth_app::DepotHistoryView>> {
    let request = depot_history_request(query)?;
    with_ledger(&state, |conn| list_depot_history_view(conn, request)).map(Json)
}

async fn refresh_depot_history(
    State(state): State<AppState>,
    Query(query): Query<DepotHistoryParams>,
) -> ApiResult<Json<kinworth_app::DepotHistoryView>> {
    let request = depot_history_request(query)?;
    let report = tokio::task::spawn_blocking(move || {
        if !state.vault.is_unlocked() {
            return Err(CommandError::new("locked", "the ledger is locked"));
        }
        let ledger = state
            .vault
            .refresh_ledger()
            .map_err(|err| CommandError::new("locked", err.to_string()))?;
        let conn = ledger
            .lock()
            .map_err(|_| CommandError::new("database", "refresh lock poisoned"))?;
        refresh_depot_history_view(&conn, &kinworth_core::UreqHttp::new(), request)
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("depot history refresh failed: {err}"),
        )
    })??;
    Ok(Json(report))
}

async fn list_history(
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> ApiResult<Json<Vec<NetWorthSnapshotView>>> {
    let owner = parse_history_owner(query.owner_id.as_deref().or(query.owner.as_deref()))?;
    with_ledger(&state, |conn| list_history_view(conn, owner)).map(Json)
}

async fn list_wealth_history(
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> ApiResult<Json<WealthHistoryView>> {
    let owner = parse_history_owner(query.owner_id.as_deref().or(query.owner.as_deref()))?;
    with_ledger(&state, |conn| list_wealth_history_view(conn, owner)).map(Json)
}

async fn record_history_snapshot(
    State(state): State<AppState>,
    request: Request,
) -> ApiResult<Json<NetWorthSnapshotView>> {
    let bytes = axum::body::to_bytes(request.into_body(), MAX_CSV_BYTES)
        .await
        .map_err(|err| {
            ApiError::new(StatusCode::BAD_REQUEST, "invalid_request", err.to_string())
        })?;
    let body = if bytes.is_empty() {
        SnapshotRequest::default()
    } else {
        serde_json::from_slice(&bytes).map_err(|err| {
            ApiError::new(StatusCode::BAD_REQUEST, "invalid_request", err.to_string())
        })?
    };
    with_ledger(&state, |conn| record_snapshot_view_with(conn, body)).map(Json)
}

async fn history_status(State(state): State<AppState>) -> ApiResult<Json<HistoryStatusView>> {
    let stamp = with_ledger(&state, last_history_stamp_view)?;
    Ok(Json(HistoryStatusView {
        auto_snapshot_enabled: state.runtime_snapshot().enabled,
        schedule_time: state.runtime_snapshot().time,
        schedule_timezone: state.runtime_snapshot().timezone,
        last_snapshot_date: stamp.last_snapshot_date,
        last_snapshot_at: stamp.last_snapshot_at,
        last_import_at: stamp.last_import_at,
    }))
}

async fn import_history(
    State(state): State<AppState>,
    request: Request,
) -> ApiResult<Json<kinworth_app::HistoryImportView>> {
    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let csv =
        if content_type.starts_with("multipart/form-data") {
            let mut multipart = Multipart::from_request(request, &state)
                .await
                .map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
                })?;
            let mut csv = String::new();
            while let Some(field) = multipart.next_field().await.map_err(|err| {
                ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
            })? {
                let name = field.name().unwrap_or("").to_string();
                if matches!(name.as_str(), "file" | "csv") {
                    csv = field.text().await.map_err(|err| {
                        ApiError::new(StatusCode::BAD_REQUEST, "unreadable_file", err.to_string())
                    })?;
                }
            }
            csv
        } else {
            let bytes = axum::body::to_bytes(request.into_body(), MAX_CSV_BYTES)
                .await
                .map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "unreadable_file", err.to_string())
                })?;
            if content_type.starts_with("text/") {
                String::from_utf8(bytes.to_vec()).map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
                })?
            } else {
                let payload: HistoryImportJson = serde_json::from_slice(&bytes).map_err(|err| {
                    ApiError::new(StatusCode::BAD_REQUEST, "invalid_csv", err.to_string())
                })?;
                payload.csv.unwrap_or_default()
            }
        };
    if csv.trim().is_empty() {
        return Err(CommandError::new("empty_path", "empty csv").into());
    }
    with_ledger(&state, |conn| import_history_csv_view(conn, &csv)).map(Json)
}

async fn list_family_members(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<FamilyMemberView>>> {
    with_ledger(&state, list_family_member_views).map(Json)
}

async fn create_family_member(
    State(state): State<AppState>,
    Json(body): Json<FamilyMemberInput>,
) -> ApiResult<Json<FamilyMemberView>> {
    with_ledger(&state, |conn| create_family_member_view(conn, &body.name)).map(Json)
}

async fn rename_family_member(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<FamilyMemberInput>,
) -> ApiResult<Json<FamilyMemberView>> {
    with_ledger(&state, |conn| {
        rename_family_member_view(conn, id, &body.name)
    })
    .map(Json)
}

async fn delete_family_member(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_family_member_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_manual_items(State(state): State<AppState>) -> ApiResult<Json<Vec<ManualItemView>>> {
    with_ledger(&state, list_manual_item_views).map(Json)
}

async fn create_manual_item(
    State(state): State<AppState>,
    Json(input): Json<ManualItemInputView>,
) -> ApiResult<Json<ManualItemView>> {
    with_ledger(&state, |conn| create_manual_item_view(conn, input)).map(Json)
}

async fn update_manual_item(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<ManualItemInputView>,
) -> ApiResult<Json<ManualItemView>> {
    with_ledger(&state, |conn| update_manual_item_view(conn, id, input)).map(Json)
}

async fn delete_manual_item(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_manual_item_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_account_owner(
    State(state): State<AppState>,
    Json(body): Json<AccountOwnerInput>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| {
        set_account_owner_view(conn, &body.account_key, body.owner_id)
    })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_crypto_owner(
    State(state): State<AppState>,
    Json(body): Json<CryptoOwnerInput>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| {
        set_crypto_owner_view(conn, body.id, body.owner_id)
    })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn load_projection_horizon(
    State(state): State<AppState>,
) -> ApiResult<Json<ProjectionHorizonView>> {
    with_ledger(&state, get_projection_horizon_view).map(Json)
}

async fn save_projection_horizon(
    State(state): State<AppState>,
    Json(input): Json<ProjectionHorizonInput>,
) -> ApiResult<Json<ProjectionHorizonView>> {
    with_ledger(&state, |conn| set_projection_horizon_view(conn, input)).map(Json)
}

async fn load_cashflow(State(state): State<AppState>) -> ApiResult<Json<CashflowView>> {
    with_ledger(&state, load_cashflow_view).map(Json)
}

async fn upsert_member_income(
    State(state): State<AppState>,
    Path(member_id): Path<i64>,
    Json(input): Json<MemberIncomeInputView>,
) -> ApiResult<Json<MemberIncomeView>> {
    with_ledger(&state, |conn| {
        upsert_member_income_view(conn, member_id, input)
    })
    .map(Json)
}

async fn create_recurring_expense(
    State(state): State<AppState>,
    Json(input): Json<RecurringExpenseInputView>,
) -> ApiResult<Json<RecurringExpenseView>> {
    with_ledger(&state, |conn| create_recurring_expense_view(conn, input)).map(Json)
}

async fn update_recurring_expense(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RecurringExpenseInputView>,
) -> ApiResult<Json<RecurringExpenseView>> {
    with_ledger(&state, |conn| {
        update_recurring_expense_view(conn, id, input)
    })
    .map(Json)
}

async fn delete_recurring_expense(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_recurring_expense_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CategoryDeleteQuery {
    reassign_to: Option<String>,
}

async fn create_cashflow_category(
    State(state): State<AppState>,
    Json(input): Json<CashflowCategoryInputView>,
) -> ApiResult<Json<CashflowCategoryView>> {
    with_ledger(&state, |conn| create_cashflow_category_view(conn, input)).map(Json)
}

async fn update_cashflow_category(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Json(input): Json<CashflowCategoryUpdateView>,
) -> ApiResult<Json<CashflowCategoryView>> {
    with_ledger(&state, |conn| {
        update_cashflow_category_view(conn, &slug, input)
    })
    .map(Json)
}

async fn delete_cashflow_category(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<CategoryDeleteQuery>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| {
        delete_cashflow_category_view(conn, &slug, query.reassign_to.as_deref())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_recurring_saving(
    State(state): State<AppState>,
    Json(input): Json<RecurringSavingInputView>,
) -> ApiResult<Json<RecurringSavingView>> {
    with_ledger(&state, |conn| create_recurring_saving_view(conn, input)).map(Json)
}

async fn update_recurring_saving(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RecurringSavingInputView>,
) -> ApiResult<Json<RecurringSavingView>> {
    with_ledger(&state, |conn| update_recurring_saving_view(conn, id, input)).map(Json)
}

async fn delete_recurring_saving(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_recurring_saving_view(conn, id))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_recurring_tax(
    State(state): State<AppState>,
    Json(input): Json<RecurringTaxInputView>,
) -> ApiResult<Json<RecurringTaxView>> {
    with_ledger(&state, |conn| create_recurring_tax_view(conn, input)).map(Json)
}

async fn update_recurring_tax(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RecurringTaxInputView>,
) -> ApiResult<Json<RecurringTaxView>> {
    with_ledger(&state, |conn| update_recurring_tax_view(conn, id, input)).map(Json)
}

async fn delete_recurring_tax(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    with_ledger(&state, |conn| delete_recurring_tax_view(conn, id))?;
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
pub fn refresh_market(state: &AppState) -> Result<RefreshView, CommandError> {
    if !state.vault.is_unlocked() {
        return Err(CommandError::new("locked", "the ledger is locked"));
    }
    let ledger = state
        .vault
        .refresh_ledger()
        .map_err(|err| CommandError::new("locked", err.to_string()))?;
    let conn = ledger
        .lock()
        .map_err(|_| CommandError::new("database", "refresh lock poisoned"))?;
    refresh_prices_view(&conn)
}

/// [`refresh_market`] with a caller-supplied HTTP client.
pub fn refresh_market_with(
    state: &AppState,
    http: &impl MarketHttp,
) -> Result<RefreshView, CommandError> {
    if !state.vault.is_unlocked() {
        return Err(CommandError::new("locked", "the ledger is locked"));
    }
    let ledger = state
        .vault
        .refresh_ledger()
        .map_err(|err| CommandError::new("locked", err.to_string()))?;
    let conn = ledger
        .lock()
        .map_err(|_| CommandError::new("database", "refresh lock poisoned"))?;
    refresh_prices_view_with(&conn, http)
}

pub(crate) fn with_ledger<T>(
    state: &AppState,
    body: impl FnOnce(&kinworth_core::Connection) -> Result<T, CommandError>,
) -> ApiResult<T> {
    let ledger = state
        .vault
        .ledger()
        .map_err(|_| ApiError::locked(state_name(state.vault.status().state)))?;
    let conn = ledger.lock().map_err(|_| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            "lock poisoned",
        )
    })?;
    body(&conn).map_err(ApiError::from)
}

fn with_ledger_mut<T>(
    state: &AppState,
    body: impl FnOnce(&mut kinworth_core::Connection) -> Result<T, CommandError>,
) -> ApiResult<T> {
    let ledger = state
        .vault
        .ledger()
        .map_err(|_| ApiError::locked(state_name(state.vault.status().state)))?;
    let mut conn = ledger.lock().map_err(|_| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            "lock poisoned",
        )
    })?;
    body(&mut conn).map_err(ApiError::from)
}

/// Seed users and settings after the vault opens, then load live runtime values.
///
/// Every path that unlocks the vault calls this once. It writes to the ledger,
/// so it does not belong into the handling of an ordinary request.
pub(crate) fn ensure_runtime_ready(state: &AppState, password: Option<&str>) {
    if !state.vault.is_unlocked() {
        return;
    }
    let defaults = state
        .runtime
        .lock()
        .map(|guard| guard.defaults())
        .unwrap_or_else(|poisoned| poisoned.into_inner().defaults());
    let seeded = with_ledger_core(state, |conn| {
        kinworth_core::bootstrap_users(conn, password)?;
        let stored = kinworth_core::load_or_seed_app_settings(conn, &defaults)?;
        if let Ok(mut runtime) = state.runtime.lock() {
            runtime.apply_stored(&stored);
            runtime.oidc_client = stored_provider(conn);
        }
        if let Some(config) = &state.oidc_env {
            if kinworth_core::link_users_to_issuer(conn, &config.issuer_url)? {
                tracing::warn!(
                    "another OIDC issuer is set, SSO users are linked again at their next sign-in"
                );
            }
        }
        kinworth_core::set_snapshot_timezone(conn, &stored.snapshot_tz)
    });
    if let Err(err) = seeded {
        tracing::error!("could not prepare users and settings: {err}");
    }
}

/// The identity provider from the settings. A broken one only costs SSO, so the
/// administrator can still sign in with a password and enter it again.
fn stored_provider(conn: &kinworth_core::Connection) -> Option<OidcConfig> {
    match kinworth_core::load_oidc_client(conn) {
        Ok(stored) => OidcConfig::from_settings(&stored?)
            .inspect_err(|err| tracing::error!("stored identity provider is not usable: {err:?}"))
            .ok(),
        Err(err) => {
            tracing::error!("could not read the stored identity provider: {err}");
            None
        }
    }
}

fn bootstrap_session_user(state: &AppState, username: Option<&str>) -> Option<kinworth_core::User> {
    with_ledger_core(state, |conn| {
        if let Some(username) = username {
            if let Some(user) = kinworth_core::find_user_by_username(conn, username)? {
                if user.is_active {
                    kinworth_core::touch_login(conn, &user.id)?;
                    return kinworth_core::get_user(conn, &user.id);
                }
            }
        }
        let admin = kinworth_core::first_active_admin(conn)?
            .ok_or_else(|| kinworth_core::Error::Data("no active admin".to_string()))?;
        kinworth_core::touch_login(conn, &admin.id)?;
        kinworth_core::get_user(conn, &admin.id)
    })
    .ok()
}

pub(crate) fn current_user(
    state: &AppState,
    headers: &HeaderMap,
) -> ApiResult<kinworth_core::User> {
    if state.vault.insecure() {
        return with_ledger_core(state, |conn| {
            kinworth_core::first_active_admin(conn)?
                .ok_or_else(|| kinworth_core::Error::Data("no active admin".to_string()))
        })
        .map_err(map_vault_error);
    }
    let token = session_token(headers);
    let Some(token) = token else {
        return Err(ApiError::unauthorized());
    };
    let Some(user_id) = state.sessions.user_id(&token) else {
        return Err(ApiError::unauthorized());
    };
    if user_id.is_empty() {
        return with_ledger_core(state, |conn| {
            kinworth_core::first_active_admin(conn)?
                .ok_or_else(|| kinworth_core::Error::Data("no active admin".to_string()))
        })
        .map_err(map_vault_error);
    }
    with_ledger_core(state, |conn| kinworth_core::find_user_by_id(conn, &user_id))
        .map_err(map_vault_error)?
        .filter(|user| user.is_active)
        .ok_or_else(ApiError::unauthorized)
}

pub(crate) fn require_admin(
    state: &AppState,
    headers: &HeaderMap,
) -> ApiResult<kinworth_core::User> {
    let user = current_user(state, headers)?;
    if user.role != kinworth_core::ROLE_ADMIN {
        return Err(ApiError::forbidden());
    }
    Ok(user)
}

pub(crate) fn no_store(response: &mut Response) {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
}

pub(crate) fn oidc_login_enabled(state: &AppState) -> bool {
    if state.oidc_config().is_none() {
        return false;
    }
    state
        .runtime
        .lock()
        .map(|guard| guard.oidc_enabled)
        .unwrap_or(true)
}

fn oidc_provider_name(state: &AppState) -> String {
    state
        .runtime
        .lock()
        .map(|guard| guard.oidc_provider_name.clone())
        .unwrap_or_else(|_| "SSO".to_string())
}

/// Match the identity with a user and open a session for it.
///
/// All of it happens under the ledger lock, like a change of the provider. So a
/// sign-in that began under other rules is either refused here, or its session
/// exists by the time the change ends them.
fn authorize_oidc_user(
    state: &AppState,
    config: &OidcConfig,
    identity: &OidcIdentity,
) -> Option<String> {
    with_ledger_core(state, |conn| {
        if !oidc_login_enabled(state) || state.oidc_config().as_ref() != Some(config) {
            return Err(kinworth_core::Error::InvalidPassword);
        }
        let user = if config.group_mapping_enabled() {
            authorize_oidc_group_user(conn, config, identity)?
        } else {
            authorize_oidc_listed_user(conn, config, identity)?
        };
        Ok(state.sessions.issue_for(&user.id))
    })
    .ok()
}

fn authorize_oidc_listed_user(
    conn: &kinworth_core::Connection,
    config: &OidcConfig,
    identity: &OidcIdentity,
) -> kinworth_core::Result<kinworth_core::User> {
    if let Some(user) =
        kinworth_core::find_oidc_account(conn, &identity.subject, identity.verified_email())?
    {
        if !user.is_active {
            return Err(kinworth_core::Error::InvalidPassword);
        }
        let user = kinworth_core::bind_oidc_subject(conn, &user.id, &identity.subject)?;
        kinworth_core::touch_login(conn, &user.id)?;
        return kinworth_core::get_user(conn, &user.id);
    }
    if !identity_allowed(config, identity) {
        return Err(kinworth_core::Error::InvalidPassword);
    }
    let user = kinworth_core::provision_oidc_admin(
        conn,
        &identity.subject,
        identity.verified_email(),
        identity.email.as_deref(),
    )?;
    kinworth_core::touch_login(conn, &user.id)?;
    kinworth_core::get_user(conn, &user.id)
}

fn authorize_oidc_group_user(
    conn: &kinworth_core::Connection,
    config: &OidcConfig,
    identity: &OidcIdentity,
) -> kinworth_core::Result<kinworth_core::User> {
    let Some(role) = resolve_group_role(config, &identity.groups) else {
        return Err(kinworth_core::Error::InvalidPassword);
    };
    let known =
        kinworth_core::find_oidc_account(conn, &identity.subject, identity.verified_email())?;
    // The groups decide about the role, so a username may link a prepared user.
    // Without groups it must not, because there the user carries the rights.
    let known = match (known, identity.preferred_username.as_deref()) {
        (None, Some(username)) => kinworth_core::find_unlinked_sso_user(conn, username, role)?,
        (known, _) => known,
    };
    if let Some(user) = known {
        if !user.is_active {
            return Err(kinworth_core::Error::InvalidPassword);
        }
        let user = kinworth_core::bind_oidc_subject(conn, &user.id, &identity.subject)?;
        let synced = kinworth_core::sync_oidc_role(conn, &user.id, role)?;
        if synced.demotion_skipped {
            tracing::warn!(
                user_id = %synced.user.id,
                "OIDC group mapping skipped demoting the last active admin"
            );
        }
        kinworth_core::touch_login(conn, &synced.user.id)?;
        return kinworth_core::get_user(conn, &synced.user.id);
    }
    let display_name = identity
        .name
        .as_deref()
        .or(identity.preferred_username.as_deref())
        .or(identity.email.as_deref());
    let user = kinworth_core::provision_oidc_user(
        conn,
        &identity.subject,
        identity.verified_email(),
        display_name,
        identity.preferred_username.as_deref(),
        role,
    )?;
    kinworth_core::touch_login(conn, &user.id)?;
    kinworth_core::get_user(conn, &user.id)
}

fn with_ledger_core<T>(
    state: &AppState,
    body: impl FnOnce(&kinworth_core::Connection) -> kinworth_core::Result<T>,
) -> kinworth_core::Result<T> {
    let ledger = state.vault.ledger()?;
    let conn = ledger
        .lock()
        .map_err(|_| kinworth_core::Error::Encryption("ledger lock poisoned".to_string()))?;
    body(&conn)
}
