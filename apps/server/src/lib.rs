//! Home-network HTTP server for the Kinworth ledger.

#![forbid(unsafe_code)]

mod admin;
mod audit;
mod auth;
mod backup;
mod backup_admin;
mod config;
mod error;
mod healthcheck;
mod notify;
mod notify_admin;
mod oidc;
pub(crate) mod openbao;
mod problems;
mod routes;
mod scheduler;
mod sso;
mod sso_check;
mod vault;

pub use routes::{refresh_market, refresh_market_with};
pub use scheduler::{
    duration_until_next, spawn_daily_backup, spawn_daily_snapshot, spawn_notifications,
    spawn_refresh, spawn_sso_check,
};
pub use sso_check::check_sso_sessions;

use std::sync::Arc;

use kinworth_core::AuditAction;

pub use audit::AuditTrail;
pub use auth::{
    LoginAttempt, LoginLimiter, SessionStore, LOGIN_MAX_FAILURES, SSO_CHECK_INTERVAL,
    SSO_UNCHECKED_TTL, SSO_UNCONFIRMED_TTL,
};
pub use config::{
    BackupConfig, Cli, Config, LogFormat, OidcConfig, RuntimeSettings, SnapshotSchedule,
};
pub use healthcheck::run_healthcheck;
pub use oidc::OidcPendingStore;
pub use openbao::{env_configured, kms_mode_active, vault_key_mode, OpenBaoRuntime};
pub use routes::{app, AppState};
pub use vault::{Vault, VaultState, VaultStatus};

/// Build shared server state from a resolved configuration.
///
/// The ledger stays closed until setup or login unwraps the master key,
/// unless `KINWORTH_INSECURE_NO_AUTH=1` is set for offline tests.
pub fn state_from_config(config: &Config) -> Result<AppState, kinworth_core::Error> {
    let mut vault = Vault::open(config.db_path.clone(), config.insecure_no_auth)?;
    if let Some(code) = config.setup_code.as_deref() {
        vault = vault.with_setup_code(code);
    }
    backup::remove_leftovers(&config.db_path);
    if vault.is_unlocked() {
        if let Ok(refresh) = vault.refresh_ledger() {
            if let Ok(conn) = refresh.lock() {
                kinworth_core::set_snapshot_timezone(&conn, &config.snapshot.timezone)?;
            }
        }
    }
    let state = AppState {
        vault: Arc::new(vault),
        sessions: Arc::new(auth::SessionStore::default()),
        login_limiter: Arc::new(auth::LoginLimiter::default()),
        static_dir: config.static_dir.clone(),
        snapshot: config.snapshot.clone(),
        oidc_env: config.oidc.clone(),
        oidc_pending: Arc::new(oidc::OidcPendingStore::default()),
        runtime: Arc::new(std::sync::Mutex::new(RuntimeSettings::from_config(config))),
        openbao: Arc::new(OpenBaoRuntime::new()),
        audit: Arc::default(),
        backup: Arc::new(backup::BackupRuntime::new(&config.backup)),
        problems: Arc::default(),
        notifier: Arc::default(),
    };
    if state.vault.is_unlocked() {
        routes::ensure_runtime_ready(&state, None);
    }
    Ok(state)
}

/// Fetch the SQLCipher DEK from OpenBao and unlock the vault when configured.
///
/// Failures leave the vault locked. In OpenBao KMS mode the household password
/// is not accepted as a fallback.
pub async fn try_auto_unlock(state: &AppState) {
    unlock_with_openbao(state, None).await;
}

/// Like [`try_auto_unlock`]. `client` is who asked for it, if it was a request.
pub(crate) async fn unlock_with_openbao(state: &AppState, client: Option<audit::Client>) {
    if state.vault.insecure() || state.vault.status().state != VaultState::Locked {
        return;
    }
    let db_path = state.vault.db_path().to_path_buf();
    let timezone = state.snapshot.timezone.clone();
    if !openbao::kms_mode_active(&db_path) {
        return;
    }
    let config = openbao::load_config(&db_path);
    if !config.is_ready() {
        return;
    }
    let result = tokio::task::spawn_blocking({
        let config = config.clone();
        move || {
            let client = openbao::OpenBaoClient::from_config(&config)?;
            match client.health() {
                Ok(_) => {}
                Err(err) => return Err(err),
            }
            let encoded = client.read_vault_key()?;
            let dek = openbao::decode_dek(&encoded)?;
            Ok::<_, openbao::OpenBaoError>(dek)
        }
    })
    .await;
    match result {
        Ok(Ok(dek)) => match state.vault.unlock_with_dek_tz(&dek, &timezone) {
            Ok(()) => {
                state.openbao.mark_auto_unlocked();
                routes::ensure_runtime_ready(state, None);
                tracing::info!("vault auto-unlocked via OpenBao");
                requested_by(audit::Event::new(AuditAction::LedgerUnlocked), client)
                    .detail("method=openbao")
                    .record(state);
            }
            Err(err) => {
                tracing::warn!(
                    "OpenBao returned a key, but the ledger did not open; vault remains locked: {err}"
                );
                auto_unlock_failed(state, client, "ledger_not_opened");
            }
        },
        Ok(Err(err)) => {
            auto_unlock_failed(state, client, err.outcome());
            tracing::warn!(
                outcome = err.outcome(),
                "OpenBao auto-unlock failed; vault remains locked"
            );
        }
        Err(_) => {
            auto_unlock_failed(state, client, "openbao_unavailable");
            tracing::warn!(
                outcome = "openbao_unavailable",
                "OpenBao auto-unlock failed; vault remains locked"
            );
        }
    }
}

fn auto_unlock_failed(state: &AppState, client: Option<audit::Client>, reason: &str) {
    requested_by(audit::Event::failed(AuditAction::LedgerUnlocked), client)
        .detail(format!("method=openbao, reason={reason}"))
        .record(state);
}

/// Nobody is signed in while the ledger is locked, so only the address is known.
fn requested_by(event: audit::Event, client: Option<audit::Client>) -> audit::Event {
    match client {
        Some(client) => event.via(client).by_claimed(None),
        None => event,
    }
}

/// State of a server without a login on a new ledger in `dir`.
#[cfg(test)]
pub(crate) fn open_test_state(dir: &std::path::Path) -> AppState {
    let db_path = dir.join("ledger.db");
    state_from_config(&Config {
        backup: BackupConfig::beside(&db_path),
        db_path,
        bind: "127.0.0.1:0".parse().unwrap(),
        static_dir: dir.join("static"),
        setup_code: None,
        refresh_interval: None,
        snapshot: SnapshotSchedule {
            enabled: true,
            time: "22:30".to_string(),
            timezone: "Europe/Zurich".to_string(),
        },
        insecure_no_auth: true,
        oidc: None,
    })
    .unwrap()
}
