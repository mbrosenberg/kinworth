//! Setup, sign-in with a password, recovery, and locking.

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kinworth_core::AuditAction;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::audit::{Client, Event};
use crate::auth::{
    clear_session_cookie, cookie_secure, session_token, set_session_cookie, LoginAttempt,
};
use crate::error::{ApiError, ApiResult};
use crate::vault::VaultState;

use super::{
    blocking, current_user, ensure_runtime_ready, map_vault_error, with_ledger_core, with_no_store,
    AppState,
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
    /// Replace the key of another ledger in OpenBao.
    #[serde(default)]
    overwrite_key: bool,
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

/// Answer with the cookie of the new session, if there is one.
fn session_response(headers: &HeaderMap, body: impl Serialize, token: Option<&str>) -> Response {
    let mut response = Json(body).into_response();
    if let Some(token) = token {
        response.headers_mut().insert(
            header::SET_COOKIE,
            set_session_cookie(token, cookie_secure(headers)),
        );
    }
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
    let with_openbao = mode == "openbao_kms";
    if with_openbao && !crate::env_configured() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "OpenBao KMS setup requires OpenBao environment configuration",
        ));
    }
    let (recovery_key, token) = blocking("setup task failed", {
        let state = state.clone();
        let mode = mode.to_string();
        // All of it belongs into this task. A handler ends when its client hangs
        // up, and a ledger without its administrator would remain.
        move || -> ApiResult<_> {
            let seen = state.sessions.revocations();
            let recovery_key = if with_openbao {
                setup_openbao_kms(&state, &timezone, body.overwrite_key)?;
                String::new()
            } else {
                state
                    .vault
                    .setup(&password, &timezone)
                    .map_err(map_vault_error)?
            };
            ensure_runtime_ready(&state, Some(&password));
            let user = bootstrap_session_user(&state, None);
            if with_openbao && user.is_none() {
                return Err(ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "database",
                    "the ledger is encrypted, but the administrator could not be created",
                ));
            }
            if let Some(user) = &user {
                record_setup(&state, client, user, &mode);
            }
            let user_id = user.map(|user| user.id).unwrap_or_default();
            // Without a session the answer still has to show the recovery key.
            let token = state.sessions.issue_if_unchanged(&user_id, seen);
            Ok((recovery_key, token))
        }
    })
    .await?;
    Ok(session_response(
        &headers,
        SetupView {
            recovery_key,
            state: VaultState::Unlocked,
            authenticated: token.is_some(),
        },
        token.as_deref(),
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
    let status = match err {
        crate::openbao::OpenBaoError::KeyExists => StatusCode::CONFLICT,
        _ => StatusCode::BAD_GATEWAY,
    };
    ApiError::new(status, err.outcome(), err.message())
}

/// Store a new vault key in OpenBao, then encrypt the ledger with it.
fn setup_openbao_kms(state: &AppState, timezone: &str, overwrite_key: bool) -> ApiResult<()> {
    let db_path = state.vault.db_path();
    let config = crate::openbao::load_config(db_path);
    let client = crate::openbao::connect(&config).map_err(openbao_gateway_error)?;
    let mut stored_key = None;
    let created = state.vault.setup_kms(timezone, |dek| {
        stored_key = Some(Zeroizing::new(dek.to_vec()));
        crate::openbao::store_key_and_enable(&client, db_path, &config, dek, overwrite_key)
            .map_err(openbao_gateway_error)
    });
    if let Err(err) = created {
        // Keep the configuration when the ledger already uses the stored key.
        if !state.vault.holds_encrypted_ledger().unwrap_or(true) {
            let _ = crate::openbao::remove_config(db_path);
            // No ledger uses the new key, and the next attempt would take it for
            // the key of another server.
            if let Some(dek) = stored_key {
                if let Err(err) = client.discard_vault_key(&dek) {
                    tracing::warn!("could not remove the unused key from OpenBao: {err}");
                }
            }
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

    fn record_success(&self, state: &AppState, action: AuditAction, user: &kinworth_core::User) {
        Event::new(action)
            .via(self.client)
            .by(user)
            .detail(format!("method={}", self.method))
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
    let (user, token) = blocking("login task failed", {
        let state = state.clone();
        move || {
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
            sign_in(&state, &guess, || {
                let user = authenticate_login(&state, locked, username, &password, &timezone)?;
                if locked {
                    guess.record_success(&state, AuditAction::LedgerUnlocked, &user);
                }
                Ok(user)
            })
        }
    })
    .await?;
    let mut view = health_view(&state, &headers);
    view.authenticated = true;
    view.user = Some((&user).into());
    Ok(session_response(&headers, view, Some(&token)))
}

/// Check the credentials and open a session for their user.
///
/// A reset or a change of the password ends the sessions that exist by then. A
/// check that began before it may have accepted the old password, so it opens none.
fn sign_in(
    state: &AppState,
    guess: &Guess<'_>,
    check: impl FnOnce() -> kinworth_core::Result<kinworth_core::User>,
) -> ApiResult<(kinworth_core::User, String)> {
    let seen = state.sessions.revocations();
    let user = count_attempt(state, guess, check)?;
    let Some(token) = state.sessions.issue_if_unchanged(&user.id, seen) else {
        guess.record_failure(state, guess.action, "sessions_revoked");
        return Err(ApiError::unauthorized());
    };
    guess.record_success(state, guess.action, &user);
    Ok((user, token))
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
        return authenticate_local(state, username, password);
    }
    if locked {
        state.vault.unlock_with_password(password, timezone)?;
        ensure_runtime_ready(state, Some(password));
        return bootstrap_session_user(state, username)
            .ok_or(kinworth_core::Error::InvalidPassword);
    }
    if let Some(username) = username {
        return authenticate_local(state, username, password);
    }
    state.vault.unlock_with_password(password, timezone)?;
    bootstrap_session_user(state, None).ok_or(kinworth_core::Error::InvalidPassword)
}

/// Check a user's own password. The check is slow on purpose, so the ledger is free
/// for other requests meanwhile.
fn authenticate_local(
    state: &AppState,
    username: &str,
    password: &str,
) -> kinworth_core::Result<kinworth_core::User> {
    let login = with_ledger_core(state, |conn| {
        kinworth_core::PasswordLogin::find(conn, username)
    })?;
    let verified = login.verify(password)?;
    with_ledger_core(state, |conn| verified.finish(conn))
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
    let (recovery_key, token) = blocking("recovery task failed", {
        let state = state.clone();
        move || -> ApiResult<_> {
            let locked = !state.vault.is_unlocked();
            let guess = Guess {
                account: HOUSEHOLD,
                action: AuditAction::RecoveryKeyUsed,
                method: "recovery_key",
                user: None,
                client,
            };
            let seen = state.sessions.revocations();
            let recovery_key = count_attempt(&state, &guess, || {
                state
                    .vault
                    .recover(&body.recovery_key, &body.new_password, &timezone)
            })?;
            // Here and not in the handler, which ends when its client hangs up.
            state.sessions.clear_all();
            ensure_runtime_ready(&state, Some(&body.new_password));
            record_recovery(&state, client, locked);
            let user_id = bootstrap_session_user(&state, None)
                .map(|user| user.id)
                .unwrap_or_default();
            // The recovery itself has revoked the sessions once. If somebody else
            // did as well, the answer still has to show the new recovery key.
            let token = state.sessions.issue_if_unchanged(&user_id, seen + 1);
            Ok((recovery_key, token))
        }
    })
    .await?;
    Ok(session_response(
        &headers,
        RecoverView {
            recovery_key,
            state: VaultState::Unlocked,
            authenticated: token.is_some(),
        },
        token.as_deref(),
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
    blocking("password change failed", {
        let own_session = session_token(&headers);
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
            // Here and not in the handler, which ends when its client hangs up.
            state.sessions.revoke_others(own_session.as_deref());
            Event::new(AuditAction::PasswordChanged)
                .via(client)
                .by(&user)
                .detail("method=household_password")
                .record(&state);
            Ok(())
        }
    })
    .await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_reset_during_the_sign_in_leaves_no_session() {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::open_test_state(dir.path());
        let old = "household-secret";
        let admin = with_ledger_core(&state, |conn| {
            let admin = kinworth_core::first_active_admin(conn)?.unwrap();
            kinworth_core::set_user_password(conn, &admin.id, old)
        })
        .unwrap();
        let guess = Guess {
            account: "admin",
            action: AuditAction::SignIn,
            method: "password",
            user: None,
            client: Client::default(),
        };
        let check = || authenticate_login(&state, false, Some("admin"), old, "Europe/Zurich");

        let refused = sign_in(&state, &guess, || {
            let user = check()?;
            with_ledger_core(&state, |conn| {
                kinworth_core::set_user_password(conn, &admin.id, "another-secret")
            })?;
            state.sessions.revoke_user(&admin.id, None);
            Ok(user)
        });
        assert_eq!(refused.unwrap_err().status, StatusCode::UNAUTHORIZED);

        let wrong = sign_in(&state, &guess, check);
        assert_eq!(wrong.unwrap_err().body.code, "invalid_password");
        let (_, token) = sign_in(&state, &guess, || {
            authenticate_login(
                &state,
                false,
                Some("admin"),
                "another-secret",
                "Europe/Zurich",
            )
        })
        .unwrap();
        assert!(state.sessions.contains(&token));
    }
}
