//! Admin endpoints for the identity provider that the settings page manages.
//!
//! The provider and its client secret live in the encrypted ledger. One from the
//! environment wins, and then these endpoints only test it.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use kinworth_app::CommandError;
use kinworth_core::{AuditAction, OidcClientSettings};
use serde::{Deserialize, Serialize};

use crate::admin::{admin_json, settings_view};
use crate::audit::{Changes, Client, Event};
use crate::auth::session_token;
use crate::config::{OidcConfig, OidcConfigError, RuntimeSettings};
use crate::error::{ApiError, ApiResult};
use crate::oidc::{callback_redirect_uri, probe_provider, resolve_group_role, ProviderProbe};
use crate::routes::{
    blocking, oidc_login_enabled, redact_oidc_diagnostic, require_admin, with_ledger, AppState,
};

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ProviderBody {
    issuer_url: String,
    internal_issuer_url: String,
    client_id: String,
    /// Empty keeps the stored secret, as the API never returns it.
    client_secret: String,
    admin_groups: Vec<String>,
    member_groups: Vec<String>,
    viewer_groups: Vec<String>,
    allowed_emails: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SaveProviderBody {
    enabled: bool,
    provider_name: String,
    #[serde(flatten)]
    provider: ProviderBody,
}

#[derive(Serialize)]
struct ProbeView {
    ok: bool,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

/// Store the identity provider and use it at once.
pub(crate) async fn put_admin_sso(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<SaveProviderBody>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    refuse_if_environment_wins(&state)?;
    let before = state.runtime_settings();
    let config = provider_from(&state, body.provider)?;
    store(
        &state,
        &headers,
        Some(config),
        body.enabled,
        &body.provider_name,
    )?;
    let changes = provider_changes(&before, &state.runtime_settings());
    if !changes.is_empty() {
        Event::new(AuditAction::SsoProviderSaved)
            .via(client)
            .by(&actor)
            .detail(changes.into_detail())
            .record(&state);
    }
    Ok(admin_json(settings_view(&state, &headers)))
}

/// Forget the identity provider together with its secret. The users stay.
pub(crate) async fn delete_admin_sso(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    refuse_if_environment_wins(&state)?;
    store(&state, &headers, None, false, "SSO")?;
    Event::new(AuditAction::SsoProviderRemoved)
        .via(client)
        .by(&actor)
        .record(&state);
    Ok(admin_json(settings_view(&state, &headers)))
}

/// Check the provider in the form, or the one from the environment, without storing it.
pub(crate) async fn test_admin_sso(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ProviderBody>,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let config = match state.oidc_env.clone() {
        Some(config) => config,
        None => provider_from(&state, body)?,
    };
    let redirect_uri = callback_redirect_uri(&headers).unwrap_or_default();
    let probe = blocking("provider test failed", move || {
        Ok(probe_provider(&config, &redirect_uri))
    })
    .await?;
    let (ok, status, detail) = match probe {
        ProviderProbe::Accepted => (true, "ok", None),
        ProviderProbe::Reachable => (true, "credentials_unchecked", None),
        ProviderProbe::CredentialsRejected => (false, "credentials_rejected", None),
        ProviderProbe::Unusable(detail) => (
            false,
            "provider_unusable",
            Some(redact_oidc_diagnostic(&detail)),
        ),
    };
    Ok(admin_json(ProbeView { ok, status, detail }))
}

/// Names the changed fields. The addresses and lists stay out of the log, as
/// the lists hold email addresses.
fn provider_changes(before: &RuntimeSettings, after: &RuntimeSettings) -> Changes {
    let stored = |runtime: &RuntimeSettings| {
        let client = runtime.oidc_client.as_ref();
        client.map(OidcConfig::to_settings).unwrap_or_default()
    };
    let mut changes = Changes::default();
    changes.value("enabled", before.oidc_enabled, after.oidc_enabled);
    changes.field(
        "provider_name",
        &before.oidc_provider_name,
        &after.oidc_provider_name,
    );
    let (before, after) = (stored(before), stored(after));
    changes.field("issuer_url", before.issuer_url, after.issuer_url);
    changes.field(
        "internal_issuer_url",
        before.internal_issuer_url,
        after.internal_issuer_url,
    );
    changes.field("client_id", before.client_id, after.client_id);
    changes.field("client_secret", before.client_secret, after.client_secret);
    changes.field("admin_groups", before.admin_groups, after.admin_groups);
    changes.field("member_groups", before.member_groups, after.member_groups);
    changes.field("viewer_groups", before.viewer_groups, after.viewer_groups);
    changes.field(
        "allowed_emails",
        before.allowed_emails,
        after.allowed_emails,
    );
    changes
}

fn refuse_if_environment_wins(state: &AppState) -> ApiResult<()> {
    if state.oidc_env.is_none() {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::CONFLICT,
        "oidc_env_managed",
        "the identity provider is set in the environment of the server",
    ))
}

fn provider_from(state: &AppState, body: ProviderBody) -> ApiResult<OidcConfig> {
    let stored = state.oidc_client();
    let typed_secret = !body.client_secret.trim().is_empty();
    let client_secret = match &stored {
        Some(stored) if !typed_secret => stored.client_secret.clone(),
        _ => body.client_secret,
    };
    let config = OidcConfig::from_settings(&OidcClientSettings {
        issuer_url: body.issuer_url,
        internal_issuer_url: body.internal_issuer_url,
        client_id: body.client_id,
        client_secret,
        admin_groups: body.admin_groups,
        member_groups: body.member_groups,
        viewer_groups: body.viewer_groups,
        allowed_emails: body.allowed_emails,
    })
    .map_err(config_error)?;
    // The stored secret belongs to the stored provider. Sending it to another
    // address would hand it to whoever runs that one.
    let other_provider = stored.is_some_and(|stored| !stored.same_client(&config));
    if other_provider && !typed_secret {
        return Err(config_error(OidcConfigError::ClientSecret));
    }
    Ok(config)
}

fn store(
    state: &AppState,
    headers: &HeaderMap,
    config: Option<OidcConfig>,
    enabled: bool,
    provider_name: &str,
) -> ApiResult<()> {
    let settings = config.as_ref().map(OidcConfig::to_settings);
    with_ledger(state, |conn| {
        if !enabled && oidc_login_enabled(state) {
            require_password_admin(state, conn)?;
        }
        if let Some(config) = config.as_ref().filter(|_| enabled) {
            require_own_admin_group(state, conn, headers, config)?;
        }
        kinworth_core::save_oidc_client(conn, settings.as_ref(), enabled, provider_name)
            .map_err(CommandError::from_ledger)?;
        let sso_users: Vec<String> = kinworth_core::list_users(conn)
            .map_err(CommandError::from_ledger)?
            .into_iter()
            .filter(|user| user.auth_mode != kinworth_core::AUTH_MODE_LOCAL)
            .map(|user| user.id)
            .collect();
        // Still under the ledger lock, so two saves cannot swap their order here.
        let mut runtime = state
            .runtime
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let changed = runtime.oidc_client != config;
        let same_client = matches!(
            (&runtime.oidc_client, &config),
            (Some(old), Some(new)) if old.same_client(new)
        );
        runtime.oidc_client = config;
        runtime.oidc_enabled = enabled;
        runtime.oidc_provider_name = provider_name.trim().to_string();
        drop(runtime);
        if changed {
            // Whoever signed in under the old rules has to pass the new ones.
            state.oidc_pending.clear();
            let own = session_token(headers);
            for id in sso_users {
                state.sessions.revoke_user(&id, own.as_deref());
            }
            // The session that stays must not send a refresh token elsewhere, not even
            // one that the sessions above have left to it.
            if let Some(own) = own.as_deref().filter(|_| !same_client) {
                state.sessions.forget_refresh_token(own);
            }
        }
        Ok(())
    })
}

/// Refuse a change that would leave no way to sign in as an administrator.
///
/// With OpenBao, neither the household password nor the recovery key opens a
/// session. So without SSO, an administrator needs a password of their own.
pub(crate) fn require_password_admin(
    state: &AppState,
    conn: &kinworth_core::Connection,
) -> Result<(), CommandError> {
    if !only_sso_opens(state, conn)? {
        return Ok(());
    }
    Err(admin_lockout())
}

/// Refuse the switch to OpenBao while only the household password lets an
/// administrator in, because it opens no session afterwards.
pub(crate) fn require_admin_after_switch(
    state: &AppState,
    conn: &kinworth_core::Connection,
) -> Result<(), CommandError> {
    if oidc_login_enabled(state)
        || kinworth_core::has_password_admin(conn).map_err(CommandError::from_ledger)?
    {
        return Ok(());
    }
    Err(admin_lockout())
}

fn admin_lockout() -> CommandError {
    CommandError::new(
        "admin_lockout",
        "without SSO, no administrator could sign in; give one a password first",
    )
}

/// True when an administrator can only sign in through SSO.
fn only_sso_opens(
    state: &AppState,
    conn: &kinworth_core::Connection,
) -> Result<bool, CommandError> {
    Ok(crate::kms_mode_active(state.vault.db_path())
        && !kinworth_core::has_password_admin(conn).map_err(CommandError::from_ledger)?)
}

/// Refuse new groups at the same provider that would not let the caller back in
/// as an administrator, when SSO is the only way in.
///
/// The next check would end the caller's own session, and then nobody could
/// correct a mistyped group. At another provider, that session is not checked.
fn require_own_admin_group(
    state: &AppState,
    conn: &kinworth_core::Connection,
    headers: &HeaderMap,
    config: &OidcConfig,
) -> Result<(), CommandError> {
    let same_provider = state
        .oidc_client()
        .is_some_and(|old| old != *config && old.same_client(config));
    if !same_provider || !config.group_mapping_enabled() {
        return Ok(());
    }
    let groups = session_token(headers).and_then(|own| state.sessions.sso_groups(&own));
    let stays_admin = groups.is_none_or(|groups| {
        resolve_group_role(config, &groups) == Some(kinworth_core::ROLE_ADMIN)
    });
    if stays_admin || !only_sso_opens(state, conn)? {
        return Ok(());
    }
    Err(CommandError::new(
        "admin_groups_lockout",
        "you are in none of the admin groups, and no administrator has a password",
    ))
}

fn config_error(err: OidcConfigError) -> ApiError {
    let (code, detail) = match err {
        OidcConfigError::Issuer => (
            "oidc_issuer_invalid",
            "the issuer must be an http(s) address",
        ),
        OidcConfigError::InternalIssuer => (
            "oidc_internal_issuer_invalid",
            "the internal issuer must be an http(s) address",
        ),
        OidcConfigError::ClientId => ("oidc_client_id_missing", "the client ID is missing"),
        OidcConfigError::ClientSecret => ("oidc_secret_missing", "the client secret is missing"),
        OidcConfigError::Access => (
            "oidc_access_missing",
            "name at least one group or one email address that may sign in",
        ),
    };
    ApiError::new(StatusCode::BAD_REQUEST, code, detail)
}
