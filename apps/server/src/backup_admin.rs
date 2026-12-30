//! Admin endpoints for the automatic backups.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, Request, StatusCode};
use axum::response::Response;
use axum::Json;
use chrono::SecondsFormat;
use kinworth_core::{AuditAction, BackupResult, BackupSettings};
use serde::{Deserialize, Serialize};
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::admin::{admin_json, map_user_error};
use crate::audit::{Changes, Client, Event};
use crate::backup::{is_overdue, list_backups, parse_name, run_backup};
use crate::error::{ApiError, ApiResult};
use crate::routes::{no_store, require_admin, with_ledger, AppState};

#[derive(Deserialize)]
pub(crate) struct BackupSettingsBody {
    enabled: bool,
    time: String,
    keep: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BackupsView {
    enabled: bool,
    time: String,
    timezone: String,
    keep: u32,
    folder: String,
    /// False without a login, because the ledger itself is not encrypted then.
    encrypted: bool,
    last_result: Option<BackupResult>,
    /// There are backups, but none from the last 48 hours.
    overdue: bool,
    backups: Vec<BackupFileView>,
}

#[derive(Serialize)]
struct BackupFileView {
    name: String,
    at: String,
    size: u64,
}

/// Settings, last result, and the backups in the folder, the newest first.
pub(crate) async fn get_admin_backups(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let view = blocking(move || Ok(backups_view(&state))).await?;
    Ok(admin_json(view))
}

pub(crate) async fn put_admin_backups(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<BackupSettingsBody>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let settings = kinworth_core::validate_backup_settings(&BackupSettings {
        enabled: body.enabled,
        time: body.time,
        keep: body.keep,
    })
    .map_err(map_user_error)?;
    let view = blocking(move || {
        let changes = with_ledger(&state, |conn| {
            kinworth_core::save_backup_settings(conn, &settings).map_err(map_user_error)?;
            let changes = settings_changes(&state.backup.settings(), &settings);
            // Still under the ledger lock, so two saves cannot swap their order here.
            state.backup.apply(settings);
            Ok(changes)
        })?;
        if !changes.is_empty() {
            Event::new(AuditAction::SettingsChanged)
                .via(client)
                .by(&actor)
                .detail(changes.into_detail())
                .record(&state);
        }
        Ok(backups_view(&state))
    })
    .await?;
    Ok(admin_json(view))
}

fn settings_changes(before: &BackupSettings, after: &BackupSettings) -> Changes {
    let mut changes = Changes::default();
    changes.value("backup_enabled", before.enabled, after.enabled);
    changes.value("backup_time", &before.time, &after.time);
    changes.value("backup_keep", before.keep, after.keep);
    changes
}

/// Write a backup now. The answer says under `lastResult` whether it worked.
pub(crate) async fn run_admin_backup(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let view = blocking(move || {
        let outcome = run_backup(&state, |event| event.via(client).by(&actor));
        if outcome.is_err() && !state.vault.is_unlocked() {
            return Err(ApiError::locked("locked"));
        }
        Ok(backups_view(&state))
    })
    .await?;
    Ok(admin_json(view))
}

/// Send one backup from the folder. Only names that the server gives are looked up.
pub(crate) async fn download_backup(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let missing = || {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "unknown_backup",
            "this backup does not exist",
        )
    };
    parse_name(&name).ok_or_else(missing)?;
    let dir = state.backup.dir().to_path_buf();
    let known = list_backups(&dir).is_ok_and(|files| files.iter().any(|file| file.name == name));
    if !known {
        return Err(missing());
    }
    let served = ServeFile::new(dir.join(&name))
        .oneshot(Request::new(Body::empty()))
        .await
        .unwrap_or_else(|never| match never {});
    if served.status() != StatusCode::OK {
        return Err(missing());
    }
    Event::new(AuditAction::BackupDownloaded)
        .via(client)
        .by(&actor)
        .on(&name)
        .record(&state);
    let mut response = served.map(Body::new);
    let disposition = HeaderValue::from_str(&format!("attachment; filename=\"{name}\""));
    if let Ok(value) = disposition {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
    no_store(&mut response);
    Ok(response)
}

fn backups_view(state: &AppState) -> BackupsView {
    let settings = state.backup.settings();
    let dir = state.backup.dir();
    let files = list_backups(dir).unwrap_or_else(|err| {
        tracing::warn!("could not list the backups: {err}");
        Vec::new()
    });
    BackupsView {
        enabled: settings.enabled,
        time: settings.time,
        timezone: state.runtime_snapshot().timezone,
        keep: settings.keep,
        folder: dir.display().to_string(),
        encrypted: !state.vault.insecure(),
        last_result: state.backup.last_result(),
        overdue: is_overdue(dir),
        backups: files
            .into_iter()
            .map(|file| BackupFileView {
                name: file.name,
                at: file.at.to_rfc3339_opts(SecondsFormat::Secs, true),
                size: file.size,
            })
            .collect(),
    }
}

/// Run a job that waits on the disk or the network on the blocking pool.
pub(crate) async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    tokio::task::spawn_blocking(job).await.map_err(|err| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            format!("background task failed: {err}"),
        )
    })?
}
