//! Sign-in through the OpenID Connect identity provider.
//!
//! The admin endpoints that configure the provider are in `crate::sso`.

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kinworth_core::AuditAction;
use serde::{Deserialize, Serialize};

use crate::audit::{user_summary, Changes, Client, Event};
use crate::auth::{cookie_secure, set_session_cookie, SsoSignIn};
use crate::config::OidcConfig;
use crate::error::ApiError;
use crate::oidc::{
    authorization_url, callback_redirect_uri, clear_oidc_state_cookie, exchange_code,
    identity_allowed, oidc_state_cookie, resolve_endpoints, resolve_group_role,
    set_oidc_state_cookie, start_login, validate_identity, OidcIdentity,
};
use crate::vault::VaultState;

use super::{with_ledger_core, with_no_store, AppState};

#[derive(Debug, Deserialize)]
pub(super) struct OidcCallbackQuery {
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

pub(super) async fn oidc_start(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> Response {
    oidc_start_redirect(begin_oidc_start(&state, client, &headers, true).await)
}

fn oidc_start_redirect(prepared: Result<PreparedOidcStart, OidcStartFailure>) -> Response {
    match prepared {
        Ok(prepared) => with_no_store(redirect_with_cookies(
            &prepared.authorization_url,
            [prepared.cookie],
        )),
        Err(OidcStartFailure::Disabled) => with_no_store(oidc_disabled_response()),
        Err(failure) => oidc_error_redirect(failure.reason()),
    }
}

pub(super) async fn oidc_start_post(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> Response {
    match begin_oidc_start(&state, client, &headers, true).await {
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
    fn reason(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::VaultLocked => "vault_locked",
            Self::InvalidRequest => "invalid_request",
            Self::Provider => "provider",
        }
    }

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

/// Record a failed sign-in, before or after the visit to the provider.
fn record_refusal(state: &AppState, client: Client, reason: &str, username: Option<String>) {
    Event::failed(AuditAction::SignIn)
        .via(client)
        .by_claimed(username)
        .detail(format!("method=sso, reason={reason}"))
        .record(state);
}

/// Prepare the visit to the provider. A failure goes to the audit log.
async fn begin_oidc_start(
    state: &AppState,
    client: Client,
    headers: &HeaderMap,
    offline_access: bool,
) -> Result<PreparedOidcStart, OidcStartFailure> {
    prepare_oidc_start(state, headers, offline_access)
        .await
        .inspect_err(|failure| record_refusal(state, client, failure.reason(), None))
}

/// Begin a sign-in. With `offline_access`, it asks for that scope where the
/// provider lists it.
async fn prepare_oidc_start(
    state: &AppState,
    headers: &HeaderMap,
    offline_access: bool,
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
    let started = start_login(redirect_uri, offline_access && endpoints.add_offline_access);
    state.oidc_pending.insert(&started);
    let authorization_url = authorization_url(&endpoints, &config, &started);
    tracing::info!(host, scheme, outcome = "started", "OIDC login started");
    Ok(PreparedOidcStart {
        authorization_url,
        cookie: set_oidc_state_cookie(&started.state, cookie_secure(headers)),
    })
}

pub(super) async fn oidc_callback(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Query(query): Query<OidcCallbackQuery>,
) -> Response {
    let refuse = |reason: &str, username: Option<String>| {
        record_refusal(&state, client, reason, username);
        oidc_error_redirect(reason)
    };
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
        return refuse("vault_locked", None);
    }
    if !oidc_login_enabled(&state) {
        tracing::warn!(
            host,
            scheme,
            outcome = "oidc_disabled",
            "OIDC callback rejected"
        );
        return refuse("disabled", None);
    }
    let Some(config) = state.oidc_config() else {
        tracing::warn!(
            host,
            scheme,
            outcome = "oidc_disabled",
            "OIDC callback rejected"
        );
        return refuse("disabled", None);
    };
    if let Some(error) = query.error.as_deref().filter(|value| !value.is_empty()) {
        if error == "invalid_scope" && take_offline_login(&state, &headers, &query) {
            tracing::info!(
                host,
                scheme,
                "the provider refuses offline_access, asking again without it"
            );
            return oidc_start_redirect(begin_oidc_start(&state, client, &headers, false).await);
        }
        tracing::warn!(
            host,
            scheme,
            outcome = "provider_error",
            error = %redact_oidc_diagnostic(error),
            "OIDC callback failed"
        );
        return refuse("provider", None);
    }
    let Some(query_state) = query.state.as_deref().filter(|value| !value.is_empty()) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_state",
            reason = "missing_query_state",
            "OIDC callback rejected"
        );
        return refuse("invalid_state", None);
    };
    let Some(cookie_state) = oidc_state_cookie(&headers) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_state",
            reason = "missing_cookie",
            "OIDC callback rejected"
        );
        return refuse("invalid_state", None);
    };
    if cookie_state != query_state {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_state",
            reason = "mismatched_cookie",
            "OIDC callback rejected"
        );
        return refuse("invalid_state", None);
    }
    let Some(login) = state.oidc_pending.take(query_state) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_state",
            reason = "unknown_or_expired",
            "OIDC callback rejected"
        );
        return refuse("invalid_state", None);
    };
    let Some(code) = query.code.as_deref().filter(|value| !value.is_empty()) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "invalid_request",
            "OIDC callback rejected"
        );
        return refuse("invalid_request", None);
    };
    let exchanged = tokio::task::spawn_blocking({
        let config = config.clone();
        let code = code.to_string();
        move || {
            let endpoints = resolve_endpoints(&config)?;
            let mut tokens = exchange_code(
                &config,
                &endpoints,
                &code,
                &login.code_verifier,
                &login.redirect_uri,
            )?;
            let identity = validate_identity(&config, &endpoints, &tokens, &login.nonce)?;
            let sign_in = SsoSignIn {
                subject: identity.subject.clone(),
                groups: identity.groups.clone(),
                refresh_token: tokens.take_refresh_token(),
                replaces_older_tokens: endpoints.keeps_one_refresh_token,
            };
            Ok::<_, String>((identity, sign_in))
        }
    })
    .await;
    let (identity, sign_in) = match exchanged {
        Ok(Ok(confirmed)) => confirmed,
        Ok(Err(err)) => {
            tracing::warn!(
                host,
                scheme,
                outcome = "provider_error",
                error = %redact_oidc_diagnostic(&err),
                "OIDC callback failed"
            );
            return refuse("provider", None);
        }
        Err(err) => {
            tracing::warn!(
                host,
                scheme,
                outcome = "provider_error",
                error = %redact_oidc_diagnostic(&err.to_string()),
                "OIDC callback failed"
            );
            return refuse("provider", None);
        }
    };
    if state.vault.status().state != VaultState::Unlocked {
        tracing::warn!(
            host,
            scheme,
            outcome = "vault_locked",
            "OIDC callback rejected"
        );
        return refuse("vault_locked", None);
    }
    let Some(signed_in) = authorize_oidc_user(&state, &config, &identity, sign_in) else {
        tracing::warn!(
            host,
            scheme,
            outcome = "unauthorized",
            "OIDC callback rejected"
        );
        return refuse("unauthorized", refused_username(&state, &identity));
    };
    tracing::info!(host, scheme, outcome = "succeeded", "OIDC login succeeded");
    signed_in.record(&state, client);
    redirect_with_cookies(
        "/",
        [
            set_session_cookie(&signed_in.token, cookie_secure(&headers)),
            clear_oidc_state_cookie(),
        ],
    )
}

/// Consume the pending login of a refused callback. True when it asked for
/// `offline_access` on top of the configured scopes.
///
/// Some providers list the scope but refuse a client that is not allowed to use it.
fn take_offline_login(state: &AppState, headers: &HeaderMap, query: &OidcCallbackQuery) -> bool {
    let Some(query_state) = query.state.as_deref() else {
        return false;
    };
    oidc_state_cookie(headers).as_deref() == Some(query_state)
        && state
            .oidc_pending
            .take(query_state)
            .is_some_and(|login| login.offline_access)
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

/// A session opened through the identity provider.
struct SignedIn {
    token: String,
    user: kinworth_core::User,
    /// The user before this sign-in, unless it is a new one.
    before: Option<kinworth_core::User>,
}

impl SignedIn {
    /// Record the sign-in, and what the provider changed about the user.
    fn record(&self, state: &AppState, client: Client) {
        let by_provider = |action, detail: String| {
            Event::new(action)
                .on(&self.user.username)
                .detail(format!("method=sso, {detail}"))
                .record(state);
        };
        match &self.before {
            None => by_provider(AuditAction::UserCreated, user_summary(&self.user)),
            Some(before) => {
                let changes = Changes::of_user(before, &self.user);
                if !changes.is_empty() {
                    by_provider(AuditAction::UserChanged, changes.into_detail());
                }
            }
        }
        Event::new(AuditAction::SignIn)
            .via(client)
            .by(&self.user)
            .detail("method=sso")
            .record(state);
    }
}

/// Username of the account this identity belongs to, although it may not sign in.
fn refused_username(state: &AppState, identity: &OidcIdentity) -> Option<String> {
    with_ledger_core(state, |conn| {
        kinworth_core::find_oidc_account(conn, &identity.subject, identity.verified_email())
    })
    .ok()
    .flatten()
    .map(|user| user.username)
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
    sign_in: SsoSignIn,
) -> Option<SignedIn> {
    with_ledger_core(state, |conn| {
        if !oidc_login_enabled(state) || state.oidc_config().as_ref() != Some(config) {
            return Err(kinworth_core::Error::InvalidPassword);
        }
        let known = kinworth_core::list_users(conn)?;
        let user = if config.group_mapping_enabled() {
            authorize_oidc_group_user(conn, config, identity)?
        } else {
            authorize_oidc_listed_user(conn, config, identity)?
        };
        Ok(SignedIn {
            token: state.sessions.issue_sso(&user.id, sign_in),
            before: known.into_iter().find(|known| known.id == user.id),
            user,
        })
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
