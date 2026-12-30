//! Kinworth home-network server.

use std::net::SocketAddr;

use clap::Parser;
use kinworth_server::{
    app, run_healthcheck, spawn_daily_backup, spawn_daily_snapshot, spawn_notifications,
    spawn_refresh, spawn_sso_check, state_from_config, try_auto_unlock, Cli, Config, LogFormat,
    VaultState,
};
use tokio::net::TcpListener;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    start_log(cli.log_format);
    if cli.healthcheck {
        std::process::exit(run_healthcheck(&cli.bind));
    }

    let config = match Config::from_cli(cli) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };

    if let Err(err) = run(config).await {
        error!("{err}");
        std::process::exit(1);
    }
}

/// `RUST_LOG` sets the detail. Audit events are written in any case.
fn start_log(format: LogFormat) {
    let mut filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    if let Ok(audit) = "audit=info".parse() {
        filter = filter.add_directive(audit);
    }
    let log = tracing_subscriber::fmt().with_env_filter(filter);
    match format {
        LogFormat::Text => log.init(),
        LogFormat::Json => log.json().init(),
    }
}

async fn run(config: Config) -> Result<(), String> {
    let state = state_from_config(&config).map_err(|err| err.to_string())?;
    try_auto_unlock(&state).await;
    spawn_refresh(state.clone());
    spawn_daily_snapshot(state.clone());
    spawn_daily_backup(state.clone());
    spawn_notifications(state.clone());
    spawn_sso_check(state.clone());
    let listener = TcpListener::bind(config.bind)
        .await
        .map_err(|err| format!("failed to bind {}: {err}", config.bind))?;
    info!(
        "listening on http://{} with ledger {}",
        config.bind,
        config.db_path.display()
    );
    if state.vault.status().state == VaultState::NeedsSetup {
        info!("setup code: {}", state.vault.setup_code());
    }
    let service = app(state).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|err| err.to_string())
}

/// Wait for Ctrl+C or for the SIGTERM that `docker stop` and systemd send.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
