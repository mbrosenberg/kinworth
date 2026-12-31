//! HTTP routes for the Kinworth ledger.
//!
//! This module holds the shared state, the router, the access check, the response
//! headers and the helpers around the open ledger. The handlers live in the
//! modules below.

mod analysis;
mod cashflow;
mod export;
mod history;
mod ledger;
mod oidc_login;
mod planning;
mod prices;
mod session;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use axum::Router;
use kinworth_app::CommandError;
use tokio::runtime::{Handle, RuntimeFlavor};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

use crate::admin::{
    create_admin_user, delete_admin_user, disable_admin_openbao, download_admin_backup,
    enable_admin_openbao, get_admin_openbao, get_admin_settings, list_admin_users,
    patch_admin_user, put_admin_settings, set_admin_user_password, test_admin_openbao,
};
use crate::audit::{list_admin_audit, store_waiting, AuditTrail};
use crate::auth::{session_token, LoginLimiter, SessionStore};
use crate::backup_admin::{
    download_backup, get_admin_backups, put_admin_backups, run_admin_backup,
};
use crate::config::{OidcConfig, RuntimeSettings, SnapshotSchedule};
use crate::error::{ApiError, ApiResult};
use crate::notify_admin::{
    get_admin_notifications, put_admin_notifications, test_admin_notifications,
};
use crate::oidc::OidcPendingStore;
use crate::sso::{delete_admin_sso, put_admin_sso, test_admin_sso};
use crate::vault::{lock_ledger, Vault, VaultState};

use analysis::{load_analysis, save_allocation_targets, save_security_profile};
use cashflow::{
    create_cashflow_category, create_recurring_expense, create_recurring_saving,
    create_recurring_tax, delete_cashflow_category, delete_recurring_expense,
    delete_recurring_saving, delete_recurring_tax, load_cashflow, load_projection_horizon,
    save_projection_horizon, update_cashflow_category, update_recurring_expense,
    update_recurring_saving, update_recurring_tax, upsert_member_income,
};
use export::{export_file, export_transactions};
use history::{
    history_status, import_history, list_depot_history, list_history, list_wealth_history,
    record_history_snapshot, refresh_depot_history,
};
use ledger::{
    create_account, create_cash_account, create_crypto, create_family_member, create_institution,
    create_manual_item, create_pillar2_entry, delete_account, delete_cash_account,
    delete_cash_entry, delete_crypto, delete_family_member, delete_institution, delete_manual_item,
    delete_pillar2_entry, import_csv, list_accounts, list_crypto, list_family_members,
    list_institutions, list_manual_items, list_pillar2_entries, portfolio, position_detail,
    position_detail_post, preview_account_delete, preview_csv, preview_institution_delete,
    rename_cash_account, rename_family_member, rename_institution, set_account_owner,
    set_cash_balance, set_crypto_owner, update_account, update_crypto, update_manual_item,
    upsert_cash_entry, upsert_pillar2_entry,
};
use oidc_login::{oidc_callback, oidc_start, oidc_start_post};
use planning::{
    create_saving_goal, delete_saving_goal, load_planning, save_pension_plan, update_saving_goal,
};
use prices::{
    clear_manual_price, delete_isin_alias, list_isin_aliases, refresh_prices,
    set_instrument_ticker, set_manual_price, upsert_isin_alias,
};
use session::{
    auth_status, change_password, health, lock_vault, login, logout, openbao_unlock, recover, setup,
};

pub(crate) use oidc_login::{oidc_login_enabled, redact_oidc_diagnostic};
pub use prices::{refresh_market, refresh_market_with};

const MAX_CSV_BYTES: usize = 8 * 1024 * 1024;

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
    /// Audit events that wait for the ledger to open.
    pub audit: Arc<AuditTrail>,
    /// Automatic backups: their folder, live settings, and last result.
    pub backup: Arc<crate::backup::BackupRuntime>,
    /// What needs attention, collected by the background jobs.
    pub problems: Arc<crate::problems::Problems>,
    pub notifier: Arc<crate::notify::Notifier>,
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
        .route("/export/transactions", get(export_transactions))
        .route("/export/{file}", get(export_file))
        .route("/analysis", get(load_analysis))
        .route("/analysis/targets", put(save_allocation_targets))
        .route("/analysis/securities/{isin}", put(save_security_profile))
        .route("/planning", get(load_planning))
        .route("/planning/goals", post(create_saving_goal))
        .route(
            "/planning/goals/{id}",
            put(update_saving_goal).delete(delete_saving_goal),
        )
        .route("/planning/people/{member_id}", put(save_pension_plan))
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
        .route("/admin/audit", get(list_admin_audit))
        .route("/admin/backup", get(download_admin_backup))
        .route(
            "/admin/backups",
            get(get_admin_backups)
                .put(put_admin_backups)
                .post(run_admin_backup),
        )
        .route("/admin/backups/{name}", get(download_backup))
        .route(
            "/admin/notifications",
            get(get_admin_notifications).put(put_admin_notifications),
        )
        .route("/admin/notifications/test", post(test_admin_notifications))
        .route("/admin/openbao", get(get_admin_openbao))
        .route("/admin/openbao/test", post(test_admin_openbao))
        .route("/admin/openbao/enable", post(enable_admin_openbao))
        .route("/admin/openbao/disable", post(disable_admin_openbao))
        .layer(DefaultBodyLimit::max(MAX_CSV_BYTES))
        .layer(middleware::from_fn_with_state(state.clone(), auth_gate))
        .layer(middleware::from_fn(refuse_other_sites));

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

/// Refuse a change that a page from somewhere else asks for.
///
/// The session cookie is `SameSite=Lax`. A browser still sends it for a page on
/// another subdomain or on another port of the same host, and a few routes need
/// no preflight. Requests without these headers do not come from a browser.
async fn refuse_other_sites(request: Request, next: Next) -> Response {
    let reads = matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    if !reads && from_other_site(request.headers()) {
        return ApiError::cross_site().into_response();
    }
    next.run(request).await
}

fn from_other_site(headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get("sec-fetch-site") {
        return !matches!(site.as_bytes(), b"same-origin" | b"none");
    }
    // Browsers leave that header out when the page came over plain HTTP.
    let Some(origin) = headers.get(header::ORIGIN) else {
        return false;
    };
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    let same = origin
        .to_str()
        .ok()
        .and_then(|origin| origin.split_once("://"))
        .zip(host)
        .is_some_and(|((scheme, origin), host)| {
            let port = if scheme == "https" { ":443" } else { ":80" };
            let bare = |host: &str| host.strip_suffix(port).unwrap_or(host).to_ascii_lowercase();
            bare(origin) == bare(host)
        });
    !same
}

/// Let a request pass if its user may do it.
///
/// It sits on the router below `/api`, so the paths here come without that part.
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
    let user = match current_user(&state, request.headers()) {
        Ok(user) => user,
        Err(err) => return err.into_response(),
    };
    if !may_write(&user) && !only_reads(request.method(), path) {
        return ApiError::read_only().into_response();
    }
    if is_admin_api(path) && user.role != kinworth_core::ROLE_ADMIN {
        return ApiError::forbidden().into_response();
    }
    next.run(request).await
}

/// Names the roles that may change the ledger, so any other one may not.
fn may_write(user: &kinworth_core::User) -> bool {
    matches!(
        user.role.as_str(),
        kinworth_core::ROLE_ADMIN | kinworth_core::ROLE_MEMBER
    )
}

/// Requests that change nothing. A viewer is refused everything else, so a new
/// route that writes needs no check of its own. A `GET` must never write anything
/// but its audit event.
///
/// Sign-in and sign-out are public and do not get here. Locking the ledger and
/// changing the household password affect everyone, so they are refused.
fn only_reads(method: &Method, path: &str) -> bool {
    *method == Method::GET
        || *method == Method::HEAD
        || (*method == Method::POST && path == "/positions/detail")
}

fn is_admin_api(path: &str) -> bool {
    path == "/admin" || path.starts_with("/admin/")
}

fn is_public_api(path: &str) -> bool {
    matches!(
        path,
        "/health"
            | "/auth/status"
            | "/auth/setup"
            | "/auth/login"
            | "/auth/oidc/start"
            | "/auth/oidc/callback"
            | "/auth/recover"
            | "/auth/logout"
            | "/auth/openbao-unlock"
    )
}

pub(crate) fn state_name(state: VaultState) -> &'static str {
    match state {
        VaultState::NeedsSetup => "needs_setup",
        VaultState::Locked => "locked",
        VaultState::Unlocked => "unlocked",
    }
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

fn with_no_store(mut response: Response) -> Response {
    no_store(&mut response);
    response
}

pub(crate) fn no_store(response: &mut Response) {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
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

/// Run a job that takes long or waits on the disk or the network on the blocking
/// pool. It runs to its end, also when the client hangs up. `failure` describes a
/// panic in it.
pub(crate) async fn blocking<T: Send + 'static>(
    failure: &str,
    job: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    tokio::task::spawn_blocking(job).await.map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("{failure}: {err}"),
        )
    })?
}

/// Do work that waits for the ledger or for its answers.
///
/// On a server thread, tokio then moves the other requests to another thread, so
/// they go on meanwhile. The runtime of most tests has one thread and cannot.
pub(crate) fn block_worker<T>(work: impl FnOnce() -> T) -> T {
    match Handle::try_current().map(|runtime| runtime.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}

pub(crate) fn with_ledger<T>(
    state: &AppState,
    body: impl FnOnce(&kinworth_core::Connection) -> Result<T, CommandError>,
) -> ApiResult<T> {
    with_ledger_mut(state, |conn| body(conn))
}

fn with_ledger_mut<T>(
    state: &AppState,
    body: impl FnOnce(&mut kinworth_core::Connection) -> Result<T, CommandError>,
) -> ApiResult<T> {
    let ledger = state
        .vault
        .ledger()
        .map_err(|_| ApiError::locked(state_name(state.vault.status().state)))?;
    block_worker(|| body(&mut lock_ledger(&ledger))).map_err(ApiError::from)
}

pub(crate) fn with_ledger_core<T>(
    state: &AppState,
    body: impl FnOnce(&kinworth_core::Connection) -> kinworth_core::Result<T>,
) -> kinworth_core::Result<T> {
    let ledger = state.vault.ledger()?;
    block_worker(|| body(&lock_ledger(&ledger)))
}

/// Run `body` on the connection for market data, which does not hold up the other
/// requests. Its lock keeps two refreshes from overlapping.
///
/// Such a body waits on the network. Call it off the async runtime.
fn with_refresh_ledger<T>(
    state: &AppState,
    body: impl FnOnce(&kinworth_core::Connection) -> Result<T, CommandError>,
) -> Result<T, CommandError> {
    if !state.vault.is_unlocked() {
        return Err(CommandError::new("locked", "the ledger is locked"));
    }
    let ledger = state
        .vault
        .refresh_ledger()
        .map_err(|err| CommandError::new("locked", err.to_string()))?;
    let conn = lock_ledger(&ledger);
    body(&conn)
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
    // On its own, so that a user who cannot be prepared costs no settings and no SSO.
    if let Err(err) = with_ledger_core(state, |conn| kinworth_core::bootstrap_users(conn, password))
    {
        tracing::error!("could not prepare the users: {err}");
    }
    let loaded = with_ledger_core(state, |conn| {
        let stored = kinworth_core::load_or_seed_app_settings(conn, &defaults)?;
        let provider = stored_provider(conn);
        if let Ok(mut runtime) = state.runtime.lock() {
            runtime.apply_stored(&stored);
            runtime.oidc_client = provider.clone();
        }
        // Whichever provider is in effect, as the one from the environment can come and go.
        if let Some(config) = state.oidc_env.as_ref().or(provider.as_ref()) {
            if kinworth_core::link_users_to_issuer(conn, &config.issuer_url)? {
                tracing::warn!(
                    "another OIDC issuer is set, SSO users are linked again at their next sign-in"
                );
            }
        }
        Ok(())
    });
    if let Err(err) = loaded {
        tracing::error!("could not load the settings: {err}");
    }
    // Without this there are no automatic backups, so nothing above may prevent it.
    if let Err(err) = with_ledger_core(state, |conn| state.backup.load(conn)) {
        tracing::error!("could not read the backup settings: {err}");
    }
    store_waiting(state);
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
