//! OpenBao environment fallbacks, credential rotation, and settings reuse.

mod common;

use std::sync::{Mutex, MutexGuard};

use axum::http::StatusCode;
use common::openbao::{start_mock, StoredSecret, ROLE_ID, SECRET_ID};
use common::*;
use kinworth_server::{kms_mode_active, try_auto_unlock, AppState, VaultState};
use serde_json::{json, Value};

const STALE_SECRET_ID: &str = "stale-approle-secret";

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
    let (address, _) = start_mock(false).await;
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
    let (address, _) = start_mock(false).await;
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

async fn set_up(state: &AppState, overwrite: bool) -> (StatusCode, Value, Option<String>) {
    let body = json!({
        "mode": "openbao_kms",
        "setupCode": state.vault.setup_code(),
        "password": TEST_PASSWORD,
        "passwordConfirm": TEST_PASSWORD,
        "overwriteKey": overwrite
    });
    json_request(state.clone(), "POST", "/api/auth/setup", Some(body), None).await
}

#[tokio::test]
async fn a_new_server_asks_before_it_replaces_the_key_of_another_one() {
    let env = EnvGuard::new();
    let (address, _) = start_mock(false).await;
    env.set("OPENBAO_ADDR", &address);
    env.set("OPENBAO_ROLE_ID", ROLE_ID);
    env.set("OPENBAO_SECRET_ID", SECRET_ID);
    let first_dir = tempfile::tempdir().unwrap();
    let (status, body, _) = set_up(&started_in(first_dir.path()), false).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let second_dir = tempfile::tempdir().unwrap();
    let second = started_in(second_dir.path());
    let (status, body, _) = set_up(&second, false).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "openbao_key_exists");
    assert_eq!(second.vault.status().state, VaultState::NeedsSetup);
    let restarted = started_in(first_dir.path());
    try_auto_unlock(&restarted).await;
    assert_eq!(restarted.vault.status().state, VaultState::Unlocked);

    let (status, body, _) = set_up(&second, true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(second.vault.status().state, VaultState::Unlocked);
}

#[tokio::test]
async fn a_failed_setup_takes_back_its_key_and_keeps_older_versions() {
    let env = EnvGuard::new();
    let (address, mock) = start_mock(false).await;
    env.set("OPENBAO_ADDR", &address);
    env.set("OPENBAO_ROLE_ID", ROLE_ID);
    env.set("OPENBAO_SECRET_ID", SECRET_ID);
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    // A folder in the way of the settings file fails the step after the key.
    let in_the_way = dir.path().join("kinworth.openbao.json.tmp");
    std::fs::create_dir(&in_the_way).unwrap();

    let (status, body, _) = set_up(&state, false).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    assert_eq!(state.vault.status().state, VaultState::NeedsSetup);
    assert!(mock.inner.lock().unwrap().secrets.is_empty());

    // The older versions may hold the key of another server, whether somebody
    // deleted the latest one or this setup replaced it.
    let replaced = json!({ "vault_key": "the key of another server" });
    for (fields, overwrite) in [(json!({}), false), (replaced, true)] {
        mock.inner.lock().unwrap().secrets.insert(
            "kinworth/vault-key".to_string(),
            StoredSecret {
                fields: fields.as_object().unwrap().clone(),
                version: 3,
            },
        );
        let (status, body, _) = set_up(&state, overwrite).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
        let after = mock.inner.lock().unwrap().secrets["kinworth/vault-key"].clone();
        assert!(after.fields.is_empty(), "{after:?}");
        assert_eq!(after.version, 5);
    }

    // The next attempt does not take its own leftovers for a foreign key.
    std::fs::remove_dir(&in_the_way).unwrap();
    let (status, body, _) = set_up(&state, false).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(state.vault.status().state, VaultState::Unlocked);
}

#[tokio::test]
async fn the_switch_refuses_a_value_that_the_environment_replaces_later() {
    let env = EnvGuard::new();
    let (address, mock) = start_mock(false).await;
    env.set("OPENBAO_ADDR", &address);
    env.set("OPENBAO_ROLE_ID", ROLE_ID);
    env.set("OPENBAO_SECRET_ID", SECRET_ID);
    env.set("KINWORTH_OPENBAO_MOUNT", "secret");
    env.set("KINWORTH_OPENBAO_SECRET_PATH", "kinworth/vault-key");
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let enable = |field: &str, value: &str| {
        let (state, cookie) = (state.clone(), cookie.clone());
        let mut body = env_credentials_body();
        body["roleId"] = json!(ROLE_ID);
        body["secretId"] = json!(SECRET_ID);
        body[field] = json!(value);
        async move {
            let uri = "/api/admin/openbao/enable";
            json_request(state, "POST", uri, Some(body), Some(&cookie)).await
        }
    };

    for (field, value, name) in [
        (
            "secretPath",
            "kinworth/second",
            "KINWORTH_OPENBAO_SECRET_PATH",
        ),
        ("mount", "other", "KINWORTH_OPENBAO_MOUNT"),
        ("address", "http://127.0.0.1:1", "OPENBAO_ADDR"),
    ] {
        let (status, body, _) = enable(field, value).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        let detail = body["detail"].as_str().unwrap();
        assert!(detail.starts_with(&format!("{name} ")), "{detail}");
        assert!(!dir.path().join("kinworth.openbao.json").exists());
        assert!(!kms_mode_active(state.vault.db_path()));
        assert!(mock.inner.lock().unwrap().secrets.is_empty());
    }

    // The same values in another spelling are fine, and a restart finds the key.
    let (status, body, _) = enable("address", &format!("{address}/")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body, _) = enable("secretPath", "/kinworth/vault-key/").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    drop(state);
    let restarted = started_in(dir.path());
    try_auto_unlock(&restarted).await;
    assert_eq!(restarted.vault.status().state, VaultState::Unlocked);
}
