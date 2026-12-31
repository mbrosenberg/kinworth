//! A small OpenBao server with an AppRole, a token, and one KV v2 secret.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;

pub const ROLE_ID: &str = "role-kinworth";
pub const SECRET_ID: &str = "approle-secret-id";
pub const ROOT_TOKEN: &str = "s.kinworth-token";
pub const CLIENT_TOKEN: &str = "s.ephemeral-client";

#[derive(Clone)]
pub struct MockBao {
    pub inner: Arc<Mutex<MockState>>,
}

pub struct MockState {
    pub sealed: bool,
    pub initialized: bool,
    pub refuse_delete: bool,
    pub secrets: HashMap<String, StoredSecret>,
}

/// Fields and version of a KV v2 secret.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredSecret {
    pub fields: serde_json::Map<String, Value>,
    pub version: u64,
}

/// Start a server with an empty KV v2 engine. Returns its address and its state.
pub async fn start_mock(sealed: bool) -> (String, MockBao) {
    let mock = MockBao {
        inner: Arc::new(Mutex::new(MockState {
            sealed,
            initialized: true,
            refuse_delete: false,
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
        .with_state(mock.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (format!("http://{addr}"), mock)
}

async fn mock_health(State(mock): State<MockBao>) -> (StatusCode, Json<Value>) {
    let state = mock.inner.lock().unwrap();
    if !state.initialized {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "initialized": false, "sealed": true })),
        );
    }
    if state.sealed {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "initialized": true, "sealed": true })),
        );
    }
    (
        StatusCode::OK,
        Json(json!({ "initialized": true, "sealed": false, "standby": false })),
    )
}

async fn mock_approle(
    State(_mock): State<MockBao>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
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
        .is_some_and(|token| token == CLIENT_TOKEN || token == ROOT_TOKEN)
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
            Json(json!({ "data": {
                "data": value.fields,
                "metadata": { "version": value.version }
            } })),
        ),
        None => (StatusCode::NOT_FOUND, Json(json!({ "errors": [] }))),
    }
}

async fn mock_write(
    State(mock): State<MockBao>,
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !token_ok(&headers) {
        return (StatusCode::FORBIDDEN, Json(json!({ "errors": ["denied"] })));
    }
    let Some(fields) = body["data"].as_object().cloned() else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "errors": [] })));
    };
    let mut state = mock.inner.lock().unwrap();
    let secret = state
        .secrets
        .entry("kinworth/vault-key".to_string())
        .or_default();
    if body.pointer("/options/cas") != Some(&json!(secret.version)) {
        let reason = "check-and-set parameter did not match the current version";
        return (StatusCode::BAD_REQUEST, Json(json!({ "errors": [reason] })));
    }
    secret.fields = fields;
    secret.version += 1;
    (StatusCode::OK, Json(json!({ "data": {} })))
}

async fn mock_delete(State(mock): State<MockBao>, headers: axum::http::HeaderMap) -> StatusCode {
    if !token_ok(&headers) {
        return StatusCode::FORBIDDEN;
    }
    let mut state = mock.inner.lock().unwrap();
    if state.refuse_delete {
        return StatusCode::FORBIDDEN;
    }
    state.secrets.remove("kinworth/vault-key");
    StatusCode::NO_CONTENT
}
