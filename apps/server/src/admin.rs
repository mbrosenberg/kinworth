//! Admin-only user, settings, backup, and OpenBao endpoints.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use kinworth_core::{
    create_user, delete_user, list_users, save_app_settings, set_user_password, update_user,
    validate_app_settings, AppSettings, AuditAction, UserCreate, UserUpdate,
};
use serde::{Deserialize, Serialize};

use crate::audit::{user_summary, Changes, Client, Event};
use crate::auth::session_token;
use crate::config::RuntimeSettings;
use crate::error::{ApiError, ApiResult};
use crate::oidc::callback_redirect_uri;
use crate::openbao::{
    self, load_config, remove_config, save_config, store_vault_key, AuthMode, OpenBaoClient,
    OpenBaoConfig, OpenBaoError,
};
use crate::routes::{no_store, oidc_login_enabled, require_admin, with_ledger, AppState};
use crate::sso::require_password_admin;
use crate::vault::VaultState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UsersView {
    users: Vec<kinworth_core::User>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateUserBody {
    username: String,
    display_name: String,
    role: String,
    auth_mode: String,
    password: Option<String>,
    oidc_subject: Option<String>,
    oidc_email: Option<String>,
    is_break_glass: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateUserBody {
    display_name: Option<String>,
    role: Option<String>,
    auth_mode: Option<String>,
    oidc_subject: Option<String>,
    oidc_email: Option<String>,
    is_active: Option<bool>,
    is_break_glass: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PasswordBody {
    password: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    oidc_enabled: bool,
    oidc_provider_name: String,
    refresh_interval_hours: u32,
    snapshot_enabled: bool,
    snapshot_time: String,
    snapshot_tz: String,
    oidc_configured: bool,
    /// `environment`, `settings`, or nothing while no provider is known.
    oidc_source: Option<&'static str>,
    /// Address to register at the provider, as this browser reaches the server.
    oidc_callback_url: Option<String>,
    issuer_url: Option<String>,
    internal_issuer_url: Option<String>,
    client_id: Option<String>,
    oidc_admin_groups: Vec<String>,
    oidc_member_groups: Vec<String>,
    oidc_allowed_emails: Vec<String>,
    oidc_group_mapping: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsBody {
    /// Missing fields of single sign-on keep their value.
    oidc_enabled: Option<bool>,
    oidc_provider_name: Option<String>,
    refresh_interval_hours: u32,
    snapshot_enabled: bool,
    snapshot_time: String,
    snapshot_tz: String,
}

pub(crate) async fn list_admin_users(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let users = with_ledger(&state, |conn| {
        list_users(conn).map_err(|err| kinworth_app::CommandError::new("database", err.to_string()))
    })?;
    Ok(admin_json(UsersView { users }))
}

pub(crate) async fn create_admin_user(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<CreateUserBody>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let user = with_ledger(&state, |conn| {
        create_user(
            conn,
            UserCreate {
                username: body.username,
                display_name: body.display_name,
                role: body.role,
                auth_mode: body.auth_mode,
                password: body.password,
                oidc_subject: body.oidc_subject,
                oidc_email: body.oidc_email,
                is_break_glass: body.is_break_glass.unwrap_or(false),
            },
        )
        .map_err(map_user_error)
    })?;
    Event::new(AuditAction::UserCreated)
        .via(client)
        .by(&actor)
        .on(&user.username)
        .detail(user_summary(&user))
        .record(&state);
    Ok(admin_json_status(StatusCode::CREATED, user))
}

pub(crate) async fn patch_admin_user(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdateUserBody>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let (user, access_changed, changes) = change_users(&state, |conn| {
        let before = kinworth_core::get_user(conn, &id).map_err(map_user_error)?;
        let user = update_user(
            conn,
            &id,
            UserUpdate {
                display_name: body.display_name,
                role: body.role,
                auth_mode: body.auth_mode,
                oidc_subject: body.oidc_subject.map(Some),
                oidc_email: body.oidc_email.map(Some),
                is_active: body.is_active,
                is_break_glass: body.is_break_glass,
            },
        )
        .map_err(map_user_error)?;
        let access_changed = !user.is_active
            || user.auth_mode != before.auth_mode
            || user.oidc_subject != before.oidc_subject
            || user.oidc_email != before.oidc_email;
        let changes = Changes::of_user(&before, &user);
        Ok((user, access_changed, changes))
    })?;
    if access_changed {
        revoke_sessions(&state, &headers, &id);
    }
    if !changes.is_empty() {
        Event::new(AuditAction::UserChanged)
            .via(client)
            .by(&actor)
            .on(&user.username)
            .detail(changes.into_detail())
            .record(&state);
    }
    Ok(admin_json(user))
}

/// Change users, unless that takes the last way to sign in as an administrator.
fn change_users<T>(
    state: &AppState,
    change: impl FnOnce(&kinworth_core::Connection) -> Result<T, kinworth_app::CommandError>,
) -> ApiResult<T> {
    with_ledger(state, |conn| {
        let tx = conn
            .unchecked_transaction()
            .map_err(|err| map_user_error(err.into()))?;
        let had_way_in = kinworth_core::has_password_admin(&tx).map_err(map_user_error)?;
        let changed = change(&tx)?;
        if had_way_in && !oidc_login_enabled(state) {
            require_password_admin(state, &tx)?;
        }
        tx.commit().map_err(|err| map_user_error(err.into()))?;
        Ok(changed)
    })
}

/// End the sessions of a user whose access changed, except the caller's own.
fn revoke_sessions(state: &AppState, headers: &HeaderMap, user_id: &str) {
    state
        .sessions
        .revoke_user(user_id, session_token(headers).as_deref());
}

pub(crate) async fn set_admin_user_password(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PasswordBody>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let user = with_ledger(&state, |conn| {
        set_user_password(conn, &id, &body.password).map_err(map_user_error)
    })?;
    revoke_sessions(&state, &headers, &id);
    Event::new(AuditAction::PasswordReset)
        .via(client)
        .by(&actor)
        .on(&user.username)
        .record(&state);
    Ok(admin_json(user))
}

pub(crate) async fn delete_admin_user(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    if actor.id == id {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "cannot_delete_self",
            "the signed-in user cannot delete their own account",
        ));
    }
    let deleted = change_users(&state, |conn| {
        let user = kinworth_core::get_user(conn, &id).map_err(map_user_error)?;
        delete_user(conn, &id).map_err(map_user_error)?;
        Ok(user)
    })?;
    revoke_sessions(&state, &headers, &id);
    Event::new(AuditAction::UserDeleted)
        .via(client)
        .by(&actor)
        .on(&deleted.username)
        .detail(user_summary(&deleted))
        .record(&state);
    let mut response = StatusCode::NO_CONTENT.into_response();
    no_store(&mut response);
    Ok(response)
}

pub(crate) async fn get_admin_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    Ok(admin_json(settings_view(&state, &headers)))
}

pub(crate) async fn put_admin_settings(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<SettingsBody>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let current = state.runtime_settings();
    let before = current.clone();
    let incoming = AppSettings {
        oidc_enabled: body.oidc_enabled.unwrap_or(current.oidc_enabled),
        oidc_provider_name: body
            .oidc_provider_name
            .unwrap_or(current.oidc_provider_name),
        refresh_interval_hours: body.refresh_interval_hours,
        snapshot_enabled: body.snapshot_enabled,
        snapshot_time: body.snapshot_time,
        snapshot_tz: body.snapshot_tz,
    };
    let validated = validate_app_settings(&incoming).map_err(map_user_error)?;
    if body.oidc_enabled == Some(true) && state.oidc_config().is_none() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_settings",
            "SSO cannot be enabled before an identity provider is set",
        ));
    }
    with_ledger(&state, |conn| {
        if !validated.oidc_enabled && oidc_login_enabled(&state) {
            require_password_admin(&state, conn)?;
        }
        save_app_settings(conn, &validated)
            .map_err(|err| kinworth_app::CommandError::new("invalid_settings", err.to_string()))
    })?;
    if let Ok(mut runtime) = state.runtime.lock() {
        runtime.apply_stored(&validated);
    }
    if let Ok(ledger) = state.vault.ledger() {
        if let Ok(conn) = ledger.lock() {
            let _ = kinworth_core::set_snapshot_timezone(&conn, &validated.snapshot_tz);
        }
    }
    let changes = settings_changes(&before, &state.runtime_settings());
    if !changes.is_empty() {
        Event::new(AuditAction::SettingsChanged)
            .via(client)
            .by(&actor)
            .detail(changes.into_detail())
            .record(&state);
    }
    Ok(admin_json(settings_view(&state, &headers)))
}

fn settings_changes(before: &RuntimeSettings, after: &RuntimeSettings) -> Changes {
    let mut changes = Changes::default();
    changes.value("sso_enabled", before.oidc_enabled, after.oidc_enabled);
    changes.field(
        "sso_provider_name",
        &before.oidc_provider_name,
        &after.oidc_provider_name,
    );
    changes.value(
        "refresh_interval_hours",
        before.refresh_interval_hours,
        after.refresh_interval_hours,
    );
    let (before, after) = (&before.snapshot, &after.snapshot);
    changes.value("snapshot_enabled", before.enabled, after.enabled);
    changes.value("snapshot_time", &before.time, &after.time);
    changes.value("snapshot_tz", &before.timezone, &after.timezone);
    changes
}

pub(crate) async fn download_admin_backup(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let stamp = backup_stamp(&state);
    let filename = format!("kinworth-backup-{stamp}.tar");
    let bytes = tokio::task::spawn_blocking({
        let state = state.clone();
        move || {
            write_backup(&state).inspect(|_| {
                Event::new(AuditAction::BackupDownloaded)
                    .via(client)
                    .by(&actor)
                    .record(&state);
            })
        }
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("backup task failed: {err}"),
        )
    })??;
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-tar"),
    );
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
    no_store(&mut response);
    Ok(response)
}

/// One archive with everything a restore needs, except for what OpenBao holds.
///
/// The key file only holds the wrapped key. The OpenBao settings go in without
/// their credentials, because these open the ledger.
fn write_backup(state: &AppState) -> ApiResult<Vec<u8>> {
    build_backup(state).map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            err.to_string(),
        )
    })
}

fn build_backup(state: &AppState) -> kinworth_core::Result<Vec<u8>> {
    let db_path = state.vault.db_path();
    // Created with mode 0700 next to the ledger and removed on drop, also after an error.
    let dir = tempfile::Builder::new()
        .prefix(".kinworth-backup-")
        .tempdir_in(kinworth_core::db_dir(db_path))?;
    let copy = dir.path().join("ledger.db");
    state.vault.backup_to(&copy)?;

    let mut archive = tar::Builder::new(Vec::new());
    let ledger_name = db_path.file_name().unwrap_or(copy.as_os_str());
    append_private(&mut archive, ledger_name.as_ref(), &std::fs::read(&copy)?)?;
    // Without a login there is no key file.
    if !state.vault.insecure() {
        append_private(
            &mut archive,
            kinworth_core::KEY_FILE_NAME.as_ref(),
            &std::fs::read(kinworth_core::key_file_path(db_path))?,
        )?;
    }
    let notes = if openbao::kms_mode_active(db_path) {
        let settings = openbao::config_without_credentials(db_path)
            .map_err(|err| kinworth_core::Error::Encryption(err.message()))?;
        append_private(&mut archive, openbao::OPENBAO_FILE_NAME.as_ref(), &settings)?;
        RESTORE_WITH_OPENBAO
    } else {
        RESTORE_WITH_PASSWORD
    };
    append_private(&mut archive, "RESTORE.txt".as_ref(), notes.as_bytes())?;
    Ok(archive.into_inner()?)
}

/// Add a file that only its owner can read after unpacking.
fn append_private(
    archive: &mut tar::Builder<Vec<u8>>,
    name: &std::path::Path,
    content: &[u8],
) -> std::io::Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(content.len() as u64);
    header.set_mode(0o600);
    archive.append_data(&mut header, name, content)
}

const RESTORE_WITH_PASSWORD: &str = "\
To restore this backup, stop the server and put both files into its data
directory, replacing the ones there. Remove leftover files that end in -wal or
-shm. Then start the server and sign in with the password that was valid when
the backup was made. The recovery key from that time works as well.
";

const RESTORE_WITH_OPENBAO: &str = "\
The key for this ledger is in OpenBao, not in this archive. Back up OpenBao as
well: without that key nobody can open the ledger.

To restore, stop the server and put the three files into its data directory,
replacing the ones there. Remove leftover files that end in -wal or -shm. The
credentials for OpenBao are not in this archive. Add the one that belongs to
\"auth_mode\" to kinworth.openbao.json before you start the server: \"secret_id\"
for approle, or \"token\" for token.
";

fn backup_stamp(state: &AppState) -> String {
    let tz_name = state.runtime_snapshot().timezone;
    let tz = tz_name
        .parse::<chrono_tz::Tz>()
        .unwrap_or(chrono_tz::Europe::Zurich);
    Utc::now()
        .with_timezone(&tz)
        .format("%Y%m%d-%H%M")
        .to_string()
}

pub(crate) fn settings_view(state: &AppState, headers: &HeaderMap) -> impl Serialize {
    let runtime = state.runtime_settings();
    let oidc = state.oidc_config();
    let source = if state.oidc_env.is_some() {
        Some("environment")
    } else {
        oidc.as_ref().map(|_| "settings")
    };
    let mut view = SettingsView {
        oidc_enabled: runtime.oidc_enabled && oidc.is_some(),
        oidc_provider_name: runtime.oidc_provider_name,
        refresh_interval_hours: runtime.refresh_interval_hours as u32,
        snapshot_enabled: runtime.snapshot.enabled,
        snapshot_time: runtime.snapshot.time,
        snapshot_tz: runtime.snapshot.timezone,
        oidc_configured: oidc.is_some(),
        oidc_source: source,
        oidc_callback_url: callback_redirect_uri(headers).ok(),
        issuer_url: None,
        internal_issuer_url: None,
        client_id: None,
        oidc_admin_groups: Vec::new(),
        oidc_member_groups: Vec::new(),
        oidc_allowed_emails: Vec::new(),
        oidc_group_mapping: false,
    };
    if let Some(oidc) = oidc {
        view.oidc_group_mapping = oidc.group_mapping_enabled();
        view.internal_issuer_url =
            (oidc.internal_issuer_url != oidc.issuer_url).then_some(oidc.internal_issuer_url);
        view.issuer_url = Some(oidc.issuer_url);
        view.client_id = Some(oidc.client_id);
        view.oidc_admin_groups = oidc.admin_groups;
        view.oidc_member_groups = oidc.member_groups;
        view.oidc_allowed_emails = oidc.allowed_emails;
    }
    view
}

pub(crate) fn admin_json(body: impl Serialize) -> Response {
    admin_json_status(StatusCode::OK, body)
}

fn admin_json_status(status: StatusCode, body: impl Serialize) -> Response {
    let mut response = (status, Json(body)).into_response();
    no_store(&mut response);
    response
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenBaoView {
    enabled: bool,
    address: String,
    mount: String,
    secret_path: String,
    auth_mode: String,
    role_id: Option<String>,
    has_secret: bool,
    auto_unlocked_on_boot: bool,
    status: String,
    status_message: String,
    vault_key_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery_key: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OpenBaoBody {
    address: Option<String>,
    mount: Option<String>,
    secret_path: Option<String>,
    auth_mode: Option<String>,
    role_id: Option<String>,
    secret_id: Option<String>,
    token: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OpenBaoDisableBody {
    force: Option<bool>,
    confirm: Option<bool>,
    password: Option<String>,
    password_confirm: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenBaoTestView {
    ok: bool,
    sealed: bool,
    initialized: bool,
    message: String,
}

pub(crate) async fn get_admin_openbao(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let view = tokio::task::spawn_blocking({
        let state = state.clone();
        move || openbao_view(&state)
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("OpenBao status task failed: {err}"),
        )
    })?;
    Ok(admin_json(view))
}

pub(crate) async fn test_admin_openbao(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<OpenBaoBody>,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let result = tokio::task::spawn_blocking({
        let state = state.clone();
        move || test_openbao(&state, body)
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("OpenBao test task failed: {err}"),
        )
    })?;
    Ok(admin_json(result))
}

pub(crate) async fn enable_admin_openbao(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<OpenBaoBody>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    if state.vault.status().state != VaultState::Unlocked {
        return Err(ApiError::locked(state_name_locked(&state)));
    }
    let view = tokio::task::spawn_blocking({
        let state = state.clone();
        move || {
            enable_openbao(&state, body).inspect(|_| {
                Event::new(AuditAction::OpenBaoEnabled)
                    .via(client)
                    .by(&actor)
                    .record(&state);
            })
        }
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("OpenBao enable task failed: {err}"),
        )
    })??;
    Ok(admin_json(view))
}

pub(crate) async fn disable_admin_openbao(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    body: Option<Json<OpenBaoDisableBody>>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let body = body.map(|Json(value)| value).unwrap_or_default();
    let view = tokio::task::spawn_blocking({
        let state = state.clone();
        move || {
            disable_openbao(&state, body).inspect(|_| {
                Event::new(AuditAction::OpenBaoDisabled)
                    .via(client)
                    .by(&actor)
                    .record(&state);
            })
        }
    })
    .await
    .map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("OpenBao disable task failed: {err}"),
        )
    })??;
    Ok(admin_json(view))
}

fn openbao_view(state: &AppState) -> OpenBaoView {
    let config = load_config(state.vault.db_path());
    let (status, status_message) = probe_status(&config);
    OpenBaoView {
        enabled: config.enabled,
        address: config.address.clone(),
        mount: if config.mount.is_empty() {
            crate::openbao::DEFAULT_MOUNT.to_string()
        } else {
            config.mount.clone()
        },
        secret_path: if config.secret_path.is_empty() {
            crate::openbao::DEFAULT_SECRET_PATH.to_string()
        } else {
            config.secret_path.clone()
        },
        auth_mode: config.auth_mode.as_str().to_string(),
        role_id: config.role_id.clone().filter(|value| !value.is_empty()),
        has_secret: config.has_secret(),
        auto_unlocked_on_boot: state.openbao.auto_unlocked_on_boot(),
        status,
        status_message,
        vault_key_mode: crate::vault_key_mode(state.vault.db_path()).to_string(),
        recovery_key: None,
    }
}

fn probe_status(config: &OpenBaoConfig) -> (String, String) {
    if !config.enabled && config.address.trim().is_empty() {
        return (
            "unconfigured".to_string(),
            "OpenBao is not configured".to_string(),
        );
    }
    if config.address.trim().is_empty() {
        return (
            "unconfigured".to_string(),
            "OpenBao is not configured".to_string(),
        );
    }
    let client = match OpenBaoClient::from_config(config) {
        Ok(client) => client,
        Err(err) => {
            return ("unconfigured".to_string(), err.message());
        }
    };
    match client.health() {
        Ok(_) if config.enabled => (
            "connected".to_string(),
            "OpenBao is reachable and unsealed".to_string(),
        ),
        Ok(_) => (
            "connected".to_string(),
            "OpenBao is reachable; auto-unlock is disabled".to_string(),
        ),
        Err(OpenBaoError::Sealed) => ("sealed".to_string(), "OpenBao is sealed".to_string()),
        Err(_) => (
            "unreachable".to_string(),
            "OpenBao is unreachable".to_string(),
        ),
    }
}

fn test_openbao(state: &AppState, body: OpenBaoBody) -> OpenBaoTestView {
    let config = match merge_config(state, body) {
        Ok(config) => config,
        Err(err) => {
            return OpenBaoTestView {
                ok: false,
                sealed: false,
                initialized: false,
                message: err.message(),
            };
        }
    };
    let client = match OpenBaoClient::from_config(&config) {
        Ok(client) => client,
        Err(err) => {
            return OpenBaoTestView {
                ok: false,
                sealed: false,
                initialized: false,
                message: err.message(),
            };
        }
    };
    match client.health() {
        Ok(health) => match client.authenticate() {
            Ok(_) => OpenBaoTestView {
                ok: true,
                sealed: false,
                initialized: health.initialized,
                message: "OpenBao connection succeeded".to_string(),
            },
            Err(err) => OpenBaoTestView {
                ok: false,
                sealed: false,
                initialized: health.initialized,
                message: err.message(),
            },
        },
        Err(OpenBaoError::Sealed) => OpenBaoTestView {
            ok: false,
            sealed: true,
            initialized: true,
            message: OpenBaoError::Sealed.message(),
        },
        Err(OpenBaoError::NotInitialized) => OpenBaoTestView {
            ok: false,
            sealed: false,
            initialized: false,
            message: OpenBaoError::NotInitialized.message(),
        },
        Err(err) => OpenBaoTestView {
            ok: false,
            sealed: false,
            initialized: false,
            message: err.message(),
        },
    }
}

fn enable_openbao(state: &AppState, body: OpenBaoBody) -> ApiResult<OpenBaoView> {
    let _guard = state.openbao.lock_writes();
    if state.vault.status().state != VaultState::Unlocked {
        return Err(ApiError::locked("locked"));
    }
    let mut config = merge_config(state, body).map_err(map_openbao_error)?;
    let client = OpenBaoClient::from_config(&config).map_err(map_openbao_error)?;
    client.health().map_err(map_openbao_error)?;
    client.authenticate().map_err(map_openbao_error)?;
    let dek = state
        .vault
        .export_active_dek()
        .map_err(|err| ApiError::new(StatusCode::CONFLICT, "locked", err.to_string()))?;
    store_vault_key(&client, &dek).map_err(map_openbao_error)?;
    config.enabled = true;
    save_config(state.vault.db_path(), &config).map_err(map_openbao_error)?;
    Ok(openbao_view(state))
}

fn disable_openbao(state: &AppState, body: OpenBaoDisableBody) -> ApiResult<OpenBaoView> {
    let _guard = state.openbao.lock_writes();
    if body.confirm != Some(true) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "switching to local password mode requires explicit confirmation",
        ));
    }
    let password = body.password.unwrap_or_default();
    if let Some(confirm) = body.password_confirm.as_deref() {
        if confirm != password {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "password_mismatch",
                "password confirmation does not match",
            ));
        }
    }
    if state.vault.status().state != VaultState::Unlocked {
        return Err(ApiError::locked("locked"));
    }
    if let Err(kinworth_core::Error::PasswordTooShort) = kinworth_core::validate_password(&password)
    {
        return Err(ApiError::password_too_short());
    }
    let force = body.force.unwrap_or(false);
    let db_path = state.vault.db_path();
    let config = load_config(db_path);
    let recovery = state.vault.replace_password_wrap(&password, || {
        remove_config(db_path).map_err(map_openbao_error)?;
        if !config.is_ready() && (config.address.trim().is_empty() || !config.has_secret()) {
            return Ok(());
        }
        match OpenBaoClient::from_config(&config).and_then(|client| client.delete_vault_key()) {
            Ok(()) | Err(OpenBaoError::NotFound) => Ok(()),
            Err(_) if force => Ok(()),
            Err(OpenBaoError::Unreachable | OpenBaoError::Sealed) => Ok(()),
            Err(err) => {
                // The key is still in OpenBao, so stay in this mode.
                save_config(db_path, &config).map_err(map_openbao_error)?;
                Err(map_openbao_error(err))
            }
        }
    })?;
    let mut view = openbao_view(state);
    view.recovery_key = Some(recovery);
    Ok(view)
}

fn merge_config(state: &AppState, body: OpenBaoBody) -> Result<OpenBaoConfig, OpenBaoError> {
    let saved = load_config(state.vault.db_path());
    let mut config = saved.clone();
    if let Some(address) = nonempty_opt(body.address) {
        if address.trim_end_matches('/') != saved.address.trim_end_matches('/') {
            // Saved credentials belong to the saved server. Sending them to a
            // new address would hand them to whoever runs it.
            config.secret_id = None;
            config.token = None;
        }
        config.address = address;
    }
    if let Some(mount) = nonempty_opt(body.mount) {
        config.mount = mount;
    }
    if let Some(secret_path) = nonempty_opt(body.secret_path) {
        config.secret_path = secret_path;
    }
    if let Some(auth_mode) = nonempty_opt(body.auth_mode) {
        config.auth_mode = AuthMode::parse(&auth_mode)?;
    }
    if let Some(role_id) = nonempty_opt(body.role_id) {
        config.role_id = Some(role_id);
    }
    if let Some(secret_id) = nonempty_opt(body.secret_id) {
        config.secret_id = Some(secret_id);
    }
    if let Some(token) = nonempty_opt(body.token) {
        config.token = Some(token);
    }
    if config.mount.trim().is_empty() {
        config.mount = crate::openbao::DEFAULT_MOUNT.to_string();
    }
    if config.secret_path.trim().is_empty() {
        config.secret_path = crate::openbao::DEFAULT_SECRET_PATH.to_string();
    }
    Ok(config)
}

fn map_openbao_error(err: OpenBaoError) -> ApiError {
    let status = match err {
        OpenBaoError::InvalidConfig(_) => StatusCode::BAD_REQUEST,
        OpenBaoError::AuthFailed => StatusCode::UNAUTHORIZED,
        OpenBaoError::Sealed | OpenBaoError::Unreachable | OpenBaoError::NotInitialized => {
            StatusCode::BAD_GATEWAY
        }
        OpenBaoError::NotFound => StatusCode::NOT_FOUND,
        OpenBaoError::Unexpected(_) => StatusCode::BAD_GATEWAY,
    };
    ApiError::new(status, err.outcome(), err.message())
}

fn nonempty_opt(value: Option<String>) -> Option<String> {
    value
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
}

fn state_name_locked(state: &AppState) -> &'static str {
    match state.vault.status().state {
        VaultState::NeedsSetup => "needs_setup",
        VaultState::Locked => "locked",
        VaultState::Unlocked => "unlocked",
    }
}

pub(crate) fn map_user_error(err: kinworth_core::Error) -> kinworth_app::CommandError {
    match err {
        kinworth_core::Error::UnknownUser(id) => {
            kinworth_app::CommandError::new("unknown_user", format!("user '{id}' was not found"))
        }
        kinworth_core::Error::DuplicateUsername(name) => kinworth_app::CommandError::new(
            "duplicate_username",
            format!("username '{name}' already exists"),
        ),
        kinworth_core::Error::DuplicateOidcSubject(subject) => kinworth_app::CommandError::new(
            "duplicate_oidc_subject",
            format!("OIDC subject '{subject}' already exists"),
        ),
        kinworth_core::Error::LastAdmin => kinworth_app::CommandError::new(
            "last_admin",
            "the last active admin cannot be removed or demoted",
        ),
        kinworth_core::Error::PasswordTooShort => kinworth_app::CommandError::new(
            "password_too_short",
            "password must be at least 10 characters",
        ),
        kinworth_core::Error::InvalidUser(detail)
        | kinworth_core::Error::InvalidSettings(detail) => {
            kinworth_app::CommandError::new("invalid_request", detail)
        }
        kinworth_core::Error::InvalidTimezone(tz) => {
            kinworth_app::CommandError::new("invalid_timezone", format!("invalid time zone '{tz}'"))
        }
        other => kinworth_app::CommandError::new("database", other.to_string()),
    }
}
