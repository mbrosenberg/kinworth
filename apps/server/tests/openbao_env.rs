//! OpenBao environment fallbacks, credential rotation, and settings reuse.

mod common;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use common::*;
use kinworth_server::{try_auto_unlock, VaultState};
use serde_json::{json, Value};
use tokio::net::TcpListener;

const ROLE_ID: &str = "role-kinworth";
const SECRET_ID: &str = "approle-secret-id";
const STALE_SECRET_ID: &str = "stale-approle-secret";
const CLIENT_TOKEN: &str = "s.ephemeral-client";

static ENV_LOCK: Mutex<()> = Mutex::new(());

const OPENBAO_ENV_NAMES: [&str; 10] = [
    "KINWORTH_OPENBAO_ADDR",
    "KINWORTH_OPENBAO_ROLE_ID",
    "KINWORTH_OPENBAO_SECRET_ID",
    "KINWORTH_OPENBAO_TOKEN",
    "KINWORTH_OPENBAO_MOUNT",
    "KINWORTH_OPENBAO_SECRET_PATH",
    "OPENBAO_ADDR",
    "OPENBAO_ROLE_ID",
    "OPENBAO_SECRET_ID",
    "OPENBAO_TOKEN",
];

struct EnvGuard {
    saved: Vec<(&'static str, Option<String>)>,
    _lock: MutexGuard<'static, ()>,
}

impl EnvGuard {
    fn new() -> Self {
        let lock = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let saved = OPENBAO_ENV_NAMES
            .iter()
            .map(|name| {
                let previous = std::env::var(name).ok();
                std::env::remove_var(name);
                (*name, previous)
            })
            .collect();
        Self { saved, _lock: lock }
    }

    fn set(&self, name: &str, value: &str) {
        std::env::set_var(name, value);
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (name, previous) in &self.saved {
            match previous {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }
}

#[derive(Clone)]
struct MockBao {
    inner: Arc<Mutex<MockState>>,
}

struct MockState {
    secrets: HashMap<String, String>,
}

async fn start_mock() -> String {
    let mock = MockBao {
        inner: Arc::new(Mutex::new(MockState {
            secrets: HashMap::new(),
        })),
    };
    let router = Router::new()
        .route("/v1/sys/health", get(mock_health))
        .route("/v1/auth/approle/login", post(mock_approle))
        .route("/v1/auth/token/lookup-self", get(mock_lookup))
        .route(
            "/v1/secret/data/kinworth/vault-key",
            get(mock_read).post(mock_write),
        )
        .route(
            "/v1/secret/metadata/kinworth/vault-key",
            axum::routing::delete(mock_delete),
        )
        .with_state(mock);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{addr}")
}

async fn mock_health() -> (StatusCode, Json<Value>) {
    (
        StatusCode::OK,
        Json(json!({ "initialized": true, "sealed": false, "standby": false })),
    )
}

async fn mock_approle(Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    if body["role_id"] == ROLE_ID && body["secret_id"] == SECRET_ID {
        (
            StatusCode::OK,
            Json(json!({ "auth": { "client_token": CLIENT_TOKEN } })),
        )
    } else {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "errors": ["invalid role or secret"] })),
        )
    }
}

fn token_ok(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get("X-Vault-Token")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|token| token == CLIENT_TOKEN)
}

async fn mock_lookup(headers: axum::http::HeaderMap) -> StatusCode {
    if token_ok(&headers) {
        StatusCode::OK
    } else {
        StatusCode::FORBIDDEN
    }
}

async fn mock_read(
    State(mock): State<MockBao>,
    headers: axum::http::HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !token_ok(&headers) {
        return (StatusCode::FORBIDDEN, Json(json!({ "errors": ["denied"] })));
    }
    let state = mock.inner.lock().unwrap();
    match state.secrets.get("kinworth/vault-key") {
        Some(value) => (
            StatusCode::OK,
            Json(json!({ "data": { "data": { "vault_key": value, "version": 1 } } })),
        ),
        None => (StatusCode::NOT_FOUND, Json(json!({ "errors": [] }))),
    }
}

async fn mock_write(
    State(mock): State<MockBao>,
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> StatusCode {
    if !token_ok(&headers) {
        return StatusCode::FORBIDDEN;
    }
    let Some(value) = body.pointer("/data/vault_key").and_then(Value::as_str) else {
        return StatusCode::BAD_REQUEST;
    };
    mock.inner
        .lock()
        .unwrap()
        .secrets
        .insert("kinworth/vault-key".to_string(), value.to_string());
    StatusCode::NO_CONTENT
}

async fn mock_delete(State(mock): State<MockBao>, headers: axum::http::HeaderMap) -> StatusCode {
    if !token_ok(&headers) {
        return StatusCode::FORBIDDEN;
    }
    mock.inner
        .lock()
        .unwrap()
        .secrets
        .remove("kinworth/vault-key");
    StatusCode::NO_CONTENT
}

fn env_credentials_body() -> Value {
    json!({
        "mount": "secret",
        "secretPath": "kinworth/vault-key",
        "authMode": "approle"
    })
}

#[tokio::test]
async fn settings_can_test_and_enable_openbao_from_environment_credentials() {
    let env = EnvGuard::new();
    let address = start_mock().await;
    env.set("OPENBAO_ADDR", &address);
    env.set("OPENBAO_ROLE_ID", ROLE_ID);
    env.set("OPENBAO_SECRET_ID", SECRET_ID);

    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;

    let (status, view, _) = json_request(
        state.clone(),
        "GET",
        "/api/admin/openbao",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let rendered = view.to_string();
    assert!(!rendered.contains(SECRET_ID), "{rendered}");
    assert!(view.get("secretId").is_none());
    assert!(view.get("token").is_none());
    assert_eq!(view["address"], address);
    assert_eq!(view["roleId"], ROLE_ID);
    assert_eq!(view["hasSecret"], true);
    assert_eq!(view["enabled"], false);

    let (status, tested, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/test",
        Some(env_credentials_body()),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_eq!(tested["ok"], true);
    assert!(!tested.to_string().contains(SECRET_ID));

    let (status, enabled, _) = json_request(
        state,
        "POST",
        "/api/admin/openbao/enable",
        Some(env_credentials_body()),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enabled}");
    assert_eq!(enabled["enabled"], true);
    assert_eq!(enabled["hasSecret"], true);
    assert_eq!(enabled["vaultKeyMode"], "openbao_kms");
    assert!(!enabled.to_string().contains(SECRET_ID));
}

#[tokio::test]
async fn restart_auto_unlock_uses_rotated_environment_secret() {
    let env = EnvGuard::new();
    let address = start_mock().await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;

    let (status, enabled, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(json!({
            "address": address,
            "mount": "secret",
            "secretPath": "kinworth/vault-key",
            "authMode": "approle",
            "roleId": ROLE_ID,
            "secretId": SECRET_ID
        })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enabled}");
    drop(state);

    let config_path = dir.path().join("kinworth.openbao.json");
    let mut stored: Value = serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
    stored["secret_id"] = json!(STALE_SECRET_ID);
    stored["address"] = json!("http://127.0.0.1:1");
    std::fs::write(&config_path, serde_json::to_vec_pretty(&stored).unwrap()).unwrap();

    env.set("OPENBAO_ADDR", &address);
    env.set("OPENBAO_ROLE_ID", ROLE_ID);
    env.set("OPENBAO_SECRET_ID", SECRET_ID);

    let restarted = started_in(dir.path());
    assert_eq!(restarted.vault.status().state, VaultState::Locked);
    try_auto_unlock(&restarted).await;
    assert_eq!(restarted.vault.status().state, VaultState::Unlocked);
    assert!(restarted.openbao.auto_unlocked_on_boot());
}
