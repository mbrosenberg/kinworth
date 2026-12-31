//! Server state and requests shared by the integration tests.

// Every test binary compiles this module and uses only a part of it.
#![allow(dead_code)]

pub mod openbao;

use std::path::Path;

use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use kinworth_core::AppSettings;
use kinworth_server::{app, state_from_config, AppState, BackupConfig, Config, OidcConfig, Vault};
use serde_json::{json, Value};
use tower::ServiceExt;

pub const TEST_PASSWORD: &str = "household-secret";

/// Start the server state the way the binary does, on the ledger in `dir`.
fn state_for(dir: &Path, insecure_no_auth: bool, oidc: Option<OidcConfig>) -> AppState {
    let mut settings = AppSettings::default();
    if let Some(oidc) = &oidc {
        settings.oidc_enabled = true;
        settings.oidc_provider_name = oidc.provider_name.clone();
    }
    state_from_config(&Config {
        db_path: dir.join("ledger.db"),
        bind: "127.0.0.1:0".parse().unwrap(),
        static_dir: dir.join("static"),
        setup_code: None,
        settings,
        backup: BackupConfig::beside(&dir.join("ledger.db")),
        insecure_no_auth,
        oidc,
    })
    .unwrap()
}

/// State of a server that (re)starts on the ledger in `dir`.
pub fn started_in(dir: &Path) -> AppState {
    state_for(dir, false, None)
}

/// State of a new server that still needs its setup.
pub fn setup_state() -> (tempfile::TempDir, AppState) {
    setup_state_with_oidc(None)
}

pub fn setup_state_with_oidc(oidc: Option<OidcConfig>) -> (tempfile::TempDir, AppState) {
    let dir = tempfile::tempdir().unwrap();
    let state = state_for(dir.path(), false, oidc);
    (dir, state)
}

/// State of a server without authentication and encryption.
pub fn insecure_state() -> (tempfile::TempDir, AppState) {
    let dir = tempfile::tempdir().unwrap();
    let state = insecure_started_in(dir.path());
    (dir, state)
}

pub fn insecure_started_in(dir: &Path) -> AppState {
    state_for(dir, true, None)
}

/// Run the setup. Returns the administrator's cookie and the recovery key.
pub async fn setup_and_unlock(state: &AppState) -> (String, String) {
    let (status, body, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/setup",
        Some(json!({
            "setupCode": state.vault.setup_code(),
            "password": TEST_PASSWORD,
            "passwordConfirm": TEST_PASSWORD
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let recovery = body["recoveryKey"].as_str().unwrap().to_string();
    (cookie_header(&cookie.expect("session cookie")), recovery)
}

pub async fn setup_admin(state: &AppState) -> String {
    setup_and_unlock(state).await.0
}

/// Create a member and return its id and session cookie.
pub async fn member_session(state: &AppState, admin: &str) -> (String, String) {
    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/users",
        Some(json!({
            "username": "member",
            "displayName": "Member",
            "role": "member",
            "authMode": "local",
            "password": "member-secret"
        })),
        Some(admin),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    let (status, body, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "member", "password": "member-secret" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (id, cookie_header(&cookie.expect("session cookie")))
}

/// Send a request. Returns the status, the JSON body, and `Set-Cookie`.
pub async fn json_request(
    state: AppState,
    method: &str,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> (StatusCode, Value, Option<String>) {
    let (status, bytes, headers) = raw_request(state, method, uri, body, cookie).await;
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let cookie = headers
        .get(header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    (status, value, cookie)
}

/// Send a request. Returns the status, the body, and the headers.
pub async fn raw_request(
    state: AppState,
    method: &str,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> (StatusCode, Vec<u8>, HeaderMap) {
    let mut builder = Request::builder().method(method).uri(uri);
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .unwrap();
    let response = app(state).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, bytes.to_vec(), headers)
}

/// The `name=value` part of a `Set-Cookie` header.
pub fn cookie_header(set_cookie: &str) -> String {
    set_cookie.split(';').next().unwrap().trim().to_string()
}

/// Make every change to a user fail, as a full disk would.
pub fn block_user_updates(vault: &Vault) {
    execute(
        vault,
        "CREATE TRIGGER block_user_updates BEFORE UPDATE ON users
         BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
    );
}

pub fn allow_user_updates(vault: &Vault) {
    execute(vault, "DROP TRIGGER block_user_updates;");
}

pub fn execute(vault: &Vault, sql: &str) {
    let ledger = vault.ledger().unwrap();
    let conn = ledger.lock().unwrap();
    conn.execute_batch(sql).unwrap();
}
