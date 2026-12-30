//! Setup, sign-in with a password, recovery, and locking.

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kinworth_core::AuditAction;
use serde::{Deserialize, Serialize};

use crate::audit::{Client, Event};
use crate::auth::{
    clear_session_cookie, cookie_secure, session_token, set_session_cookie, LoginAttempt,
};
use crate::error::{ApiError, ApiResult};
use crate::vault::VaultState;

use super::{
    current_user, ensure_runtime_ready, map_vault_error, with_ledger_core, with_no_store, AppState,
};

/// Account name the login limiter uses for the household password, the
/// recovery key, and the setup code.
const HOUSEHOLD: &str = "";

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
pub(super) struct LoginBody {
    username: Option<String>,
    password: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetupBody {
    password: Option<String>,
    password_confirm: Option<String>,
    mode: Option<String>,
    setup_code: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RecoverBody {
    recovery_key: String,
    new_password: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChangePasswordBody {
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

pub(super) async fn health(State(state): State<AppState>, headers: HeaderMap) -> Response {
    with_no_store(Json(health_view(&state, &headers)).into_response())
}

pub(super) async fn auth_status(State(state): State<AppState>, headers: HeaderMap) -> Response {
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

pub(super) async fn setup(
    State(state): State<AppState>,
    client: Client,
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
    let guess = Guess {
        account: HOUSEHOLD,
        action: AuditAction::SetupCompleted,
        method: "setup_code",
        user: None,
        client,
    };
    let attempt = begin_attempt(&state, &guess)?;
    if !state
        .vault
        .setup_code_matches(body.setup_code.as_deref().unwrap_or_default())
    {
        let error = ApiError::invalid_setup_code();
        return Err(reject_attempt(&state, &guess, attempt, error));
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
        let user = bootstrap_session_user(&state, None).ok_or_else(|| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database",
                "the ledger is encrypted, but the administrator could not be created",
            )
        })?;
        record_setup(&state, client, &user, mode);
        return Ok(session_response_for(
            &state,
            &headers,
            SetupView {
                recovery_key: String::new(),
                state: VaultState::Unlocked,
                authenticated: true,
            },
            &user.id,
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
        .inspect(|user| record_setup(&state, client, user, mode))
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

fn record_setup(state: &AppState, client: Client, user: &kinworth_core::User, mode: &str) {
    Event::new(AuditAction::SetupCompleted)
        .via(client)
        .by(user)
        .detail(format!("mode={mode}"))
        .record(state);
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

/// A secret that somebody enters, as the login limiter and the audit log see it.
struct Guess<'a> {
    /// Username as typed, or [`HOUSEHOLD`].
    account: &'a str,
    /// What the right secret would do.
    action: AuditAction,
    method: &'static str,
    /// The signed-in user, if there is one already.
    user: Option<&'a kinworth_core::User>,
    client: Client,
}

impl Guess<'_> {
    fn record_failure(&self, state: &AppState, action: AuditAction, reason: &str) {
        let event = Event::failed(action)
            .via(self.client)
            .detail(format!("method={}, reason={reason}", self.method));
        match self.user {
            Some(user) => event.by(user),
            None => event.by_claimed(self.existing_username(state)),
        }
        .record(state);
    }

    /// The typed username, if it belongs to a user.
    fn existing_username(&self, state: &AppState) -> Option<String> {
        with_ledger_core(state, |conn| {
            kinworth_core::find_user_by_username(conn, self.account)
        })
        .ok()
        .flatten()
        .map(|user| user.username)
    }
}

/// Reserve one guess, or refuse while the login is blocked.
fn begin_attempt<'a>(state: &'a AppState, guess: &Guess<'_>) -> ApiResult<LoginAttempt<'a>> {
    state.login_limiter.attempt(guess.account).ok_or_else(|| {
        guess.record_failure(state, AuditAction::SignInBlocked, "too_many_attempts");
        ApiError::too_many_attempts()
    })
}

/// Count a wrong secret. The guess that starts a lockout says so.
fn reject_attempt(
    state: &AppState,
    guess: &Guess<'_>,
    attempt: LoginAttempt<'_>,
    error: ApiError,
) -> ApiError {
    guess.record_failure(state, guess.action, &error.body.code);
    if attempt.failed() {
        ApiError::too_many_attempts()
    } else {
        error
    }
}

/// Check a secret and count the result. A failure goes to the audit log.
///
/// Call this inside the blocking task that does the check. A handler ends when
/// its client hangs up, but the check goes on. Settled there, such a guess
/// would never count.
fn count_attempt<T>(
    state: &AppState,
    guess: &Guess<'_>,
    check: impl FnOnce() -> kinworth_core::Result<T>,
) -> ApiResult<T> {
    let attempt = begin_attempt(state, guess)?;
    let error = match check() {
        Ok(value) => {
            attempt.succeeded();
            return Ok(value);
        }
        Err(
            err
            @ (kinworth_core::Error::InvalidPassword | kinworth_core::Error::InvalidRecoveryKey),
        ) => return Err(reject_attempt(state, guess, attempt, map_vault_error(err))),
        Err(kinworth_core::Error::Encryption(detail))
            if crate::kms_mode_active(state.vault.db_path()) && detail.contains("OpenBao") =>
        {
            ApiError::openbao_locked()
        }
        Err(err) => map_vault_error(err),
    };
    guess.record_failure(state, guess.action, &error.body.code);
    Err(error)
}

pub(super) async fn login(
    State(state): State<AppState>,
    client: Client,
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
        move || -> ApiResult<_> {
            let username = username.as_deref();
            let method = if locked || username.is_none() {
                "household_password"
            } else {
                "password"
            };
            let guess = Guess {
                account: username.unwrap_or(HOUSEHOLD),
                action: AuditAction::SignIn,
                method,
                user: None,
                client,
            };
            let user = count_attempt(&state, &guess, || {
                authenticate_login(&state, locked, username, &password, &timezone)
            })?;
            let event = |action| {
                Event::new(action)
                    .via(client)
                    .by(&user)
                    .detail(format!("method={method}"))
            };
            if locked {
                event(AuditAction::LedgerUnlocked).record(&state);
            }
            event(AuditAction::SignIn).record(&state);
            Ok(user)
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

pub(super) async fn recover(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<RecoverBody>,
) -> ApiResult<Response> {
    if crate::kms_mode_active(state.vault.db_path()) {
        return Err(ApiError::kms_mode());
    }
    if state.vault.status().state == VaultState::NeedsSetup {
        return Err(ApiError::setup_required());
    }
    // Refused before the key is looked at, so it is no failed use of the key.
    kinworth_core::validate_password(&body.new_password).map_err(map_vault_error)?;
    let timezone = state.snapshot.timezone.clone();
    let recovery_key = tokio::task::spawn_blocking({
        let state = state.clone();
        let recovery_key = body.recovery_key.clone();
        let new_password = body.new_password.clone();
        move || -> ApiResult<_> {
            let locked = !state.vault.is_unlocked();
            let guess = Guess {
                account: HOUSEHOLD,
                action: AuditAction::RecoveryKeyUsed,
                method: "recovery_key",
                user: None,
                client,
            };
            let recovery_key = count_attempt(&state, &guess, || {
                state.vault.recover(&recovery_key, &new_password, &timezone)
            })?;
            record_recovery(&state, client, locked);
            Ok(recovery_key)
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

/// The recovery key opens a session of the first administrator.
fn record_recovery(state: &AppState, client: Client, was_locked: bool) {
    let admin = with_ledger_core(state, kinworth_core::first_active_admin)
        .ok()
        .flatten();
    let record = |action| {
        let event = Event::new(action).via(client).detail("method=recovery_key");
        match &admin {
            Some(admin) => event.by(admin),
            None => event.by_claimed(None),
        }
        .record(state);
    };
    if was_locked {
        record(AuditAction::LedgerUnlocked);
    }
    record(AuditAction::RecoveryKeyUsed);
}

pub(super) async fn change_password(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordBody>,
) -> ApiResult<StatusCode> {
    if crate::kms_mode_active(state.vault.db_path()) {
        return Err(ApiError::kms_mode());
    }
    let user = current_user(&state, &headers)?;
    kinworth_core::validate_password(&body.new_password).map_err(map_vault_error)?;
    tokio::task::spawn_blocking({
        let state = state.clone();
        move || -> ApiResult<()> {
            let guess = Guess {
                account: HOUSEHOLD,
                action: AuditAction::PasswordChanged,
                method: "household_password",
                user: Some(&user),
                client,
            };
            count_attempt(&state, &guess, || {
                state
                    .vault
                    .change_password(&body.current_password, &body.new_password)
            })?;
            Event::new(AuditAction::PasswordChanged)
                .via(client)
                .by(&user)
                .detail("method=household_password")
                .record(&state);
            Ok(())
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

pub(super) async fn logout(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> Response {
    if let Some(token) = session_token(&headers) {
        if let Ok(user) = current_user(&state, &headers) {
            Event::new(AuditAction::SignOut)
                .via(client)
                .by(&user)
                .record(&state);
        }
        state.sessions.revoke(&token);
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, clear_session_cookie());
    response
}

pub(super) async fn openbao_unlock(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if !crate::kms_mode_active(state.vault.db_path()) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "invalid_request",
            "OpenBao unlock is only available in OpenBao KMS mode",
        ));
    }
    crate::unlock_with_openbao(&state, Some(client)).await;
    if state.vault.status().state != VaultState::Unlocked {
        return Err(ApiError::openbao_locked());
    }
    Ok(with_no_store(
        Json(health_view(&state, &headers)).into_response(),
    ))
}

pub(super) async fn lock_vault(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if crate::kms_mode_active(state.vault.db_path()) {
        return Err(ApiError::kms_mode());
    }
    let user = current_user(&state, &headers)?;
    // Before the lock, so it is stored in the ledger right away.
    Event::new(AuditAction::LedgerLocked)
        .via(client)
        .by(&user)
        .record(&state);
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
