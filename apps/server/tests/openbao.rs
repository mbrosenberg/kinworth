//! OpenBao KV v2 client, auto-unlock, and admin RBAC tests.

mod common;

use axum::http::StatusCode;
use common::openbao::*;
use common::*;
use kinworth_server::{try_auto_unlock, Vault, VaultState};
use serde_json::{json, Value};

const MEMBER_PASSWORD: &str = "member-secret-1";
fn disable_body() -> Value {
    json!({
        "force": true,
        "confirm": true,
        "password": TEST_PASSWORD,
        "passwordConfirm": TEST_PASSWORD
    })
}

fn enable_body(address: &str, auth_mode: &str) -> Value {
    if auth_mode == "token" {
        json!({
            "address": address,
            "mount": "secret",
            "secretPath": "kinworth/vault-key",
            "authMode": "token",
            "token": ROOT_TOKEN
        })
    } else {
        json!({
            "address": address,
            "mount": "secret",
            "secretPath": "kinworth/vault-key",
            "authMode": "approle",
            "roleId": ROLE_ID,
            "secretId": SECRET_ID
        })
    }
}

#[tokio::test]
async fn approle_login_writes_reads_and_deletes_kv_v2() {
    let (address, mock) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;

    let (status, tested, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/test",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_eq!(tested["ok"], true);

    let (status, enabled, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enabled}");
    assert_eq!(enabled["enabled"], true);
    assert_eq!(enabled["hasSecret"], true);
    assert!(enabled.get("secretId").is_none());
    assert!(enabled.get("token").is_none());
    assert!(mock
        .inner
        .lock()
        .unwrap()
        .secrets
        .contains_key("kinworth/vault-key"));

    // The recovery key has to come back even if the administrator's account
    // cannot take the new password.
    block_user_updates(&state.vault);
    let (status, disabled, _) = json_request(
        state,
        "POST",
        "/api/admin/openbao/disable",
        Some(disable_body()),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{disabled}");
    assert_eq!(disabled["enabled"], false);
    assert_eq!(disabled["vaultKeyMode"], "local_password");
    assert!(disabled["recoveryKey"].as_str().unwrap_or("").contains('-'));
    assert!(mock.inner.lock().unwrap().secrets.is_empty());
}

#[tokio::test]
async fn other_secrets_at_the_same_path_stay() {
    let (address, mock) = start_mock(false).await;
    let platform = json!({ "OIDC_CLIENT_SECRET": "from-the-platform", "version": "theirs" });
    let platform = platform.as_object().unwrap().clone();
    {
        let mut state = mock.inner.lock().unwrap();
        // The platform keeps the history, so nobody may delete the whole path.
        state.refuse_delete = true;
        state.secrets.insert(
            "kinworth/vault-key".to_string(),
            StoredSecret {
                fields: platform.clone(),
                version: 3,
            },
        );
    }
    let stored = || mock.inner.lock().unwrap().secrets["kinworth/vault-key"].clone();
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;

    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut fields = stored().fields;
    assert!(fields.remove("vault_key").is_some());
    assert_eq!(fields, platform);

    let mut body = disable_body();
    body["force"] = json!(false);
    let (status, body, _) = json_request(
        state,
        "POST",
        "/api/admin/openbao/disable",
        Some(body),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(stored().fields, platform);
    assert_eq!(stored().version, 5);
}

#[tokio::test]
async fn the_key_of_another_server_stays_unless_the_user_confirms() {
    let (address, mock) = start_mock(false).await;
    let stored = || {
        let state = mock.inner.lock().unwrap();
        state.secrets["kinworth/vault-key"].fields["vault_key"].clone()
    };
    let switch = |state: &kinworth_server::AppState, cookie: &str, overwrite: bool| {
        let (state, cookie) = (state.clone(), cookie.to_string());
        let mut body = enable_body(&address, "approle");
        body["overwriteKey"] = json!(overwrite);
        async move {
            let uri = "/api/admin/openbao/enable";
            json_request(state, "POST", uri, Some(body), Some(&cookie)).await
        }
    };
    let first_dir = tempfile::tempdir().unwrap();
    let first = started_in(first_dir.path());
    let first_cookie = setup_admin(&first).await;
    let (status, body, _) = switch(&first, &first_cookie, false).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let first_key = stored();

    let second_dir = tempfile::tempdir().unwrap();
    let second = started_in(second_dir.path());
    let second_cookie = setup_admin(&second).await;
    let (status, body, _) = switch(&second, &second_cookie, false).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "openbao_key_exists");
    assert_eq!(stored(), first_key);
    assert!(!kinworth_server::kms_mode_active(second.vault.db_path()));

    // The own key is no reason to ask.
    let (status, body, _) = switch(&first, &first_cookie, false).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(stored(), first_key);

    let (status, body, _) = switch(&second, &second_cookie, true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let second_key = stored();
    assert_ne!(second_key, first_key);

    // Going back to a password takes no key away from the other server.
    let (status, body, _) = json_request(
        first,
        "POST",
        "/api/admin/openbao/disable",
        Some(disable_body()),
        Some(&first_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(stored(), second_key);
}

#[tokio::test]
async fn token_auth_writes_reads_and_deletes_kv_v2() {
    let (address, mock) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;

    let (status, enabled, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "token")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enabled}");
    assert_eq!(enabled["authMode"], "token");
    assert!(mock
        .inner
        .lock()
        .unwrap()
        .secrets
        .contains_key("kinworth/vault-key"));

    let (status, _, _) = json_request(
        state,
        "POST",
        "/api/admin/openbao/disable",
        Some(disable_body()),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(mock.inner.lock().unwrap().secrets.is_empty());
}

#[tokio::test]
async fn startup_auto_unlock_opens_the_encrypted_ledger() {
    let (address, _) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let (status, enabled, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enabled}");
    drop(state);

    let restarted = started_in(dir.path());
    assert_eq!(restarted.vault.status().state, VaultState::Locked);
    try_auto_unlock(&restarted).await;
    assert_eq!(restarted.vault.status().state, VaultState::Unlocked);
    assert!(restarted.openbao.auto_unlocked_on_boot());
    assert!(kinworth_server::kms_mode_active(restarted.vault.db_path()));
    restarted.vault.lock().unwrap();
    let locked = restarted.vault.status().state;
    assert_eq!(locked, VaultState::Locked);
    try_auto_unlock(&restarted).await;
    assert_eq!(restarted.vault.status().state, VaultState::Unlocked);
}

#[tokio::test]
async fn sealed_or_unreachable_openbao_leaves_the_vault_locked() {
    let (address, mock) = start_mock(true).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    mock.inner.lock().unwrap().sealed = false;
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    mock.inner.lock().unwrap().sealed = true;
    drop(state);

    let sealed_state = started_in(dir.path());
    assert_eq!(sealed_state.vault.status().state, VaultState::Locked);
    try_auto_unlock(&sealed_state).await;
    assert_eq!(sealed_state.vault.status().state, VaultState::Locked);
    let (status, body, _) = json_request(
        sealed_state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::LOCKED, "{body}");
    assert_eq!(body["code"], "openbao_locked");
    assert_eq!(sealed_state.vault.status().state, VaultState::Locked);

    let config_path = dir.path().join("kinworth.openbao.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
    config["address"] = json!("http://127.0.0.1:1");
    std::fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
    let unreachable = started_in(dir.path());
    assert_eq!(unreachable.vault.status().state, VaultState::Locked);
    try_auto_unlock(&unreachable).await;
    assert_eq!(unreachable.vault.status().state, VaultState::Locked);
    assert!(kinworth_server::kms_mode_active(
        unreachable.vault.db_path()
    ));
}

#[tokio::test]
async fn members_cannot_read_openbao_and_get_never_leaks_secrets() {
    let (address, _) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let admin_cookie = setup_admin(&state).await;
    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/users",
        Some(json!({
            "username": "member",
            "displayName": "Member",
            "role": "member",
            "authMode": "local",
            "password": MEMBER_PASSWORD
        })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");

    let (status, enabled, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enabled}");

    let (status, view, _) = json_request(
        state.clone(),
        "GET",
        "/api/admin/openbao",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let rendered = view.to_string();
    assert!(!rendered.contains(SECRET_ID), "{rendered}");
    assert!(!rendered.contains(ROOT_TOKEN), "{rendered}");
    assert!(!rendered.contains(CLIENT_TOKEN), "{rendered}");
    assert!(view.get("secretId").is_none());
    assert!(view.get("secret_id").is_none());
    assert!(view.get("token").is_none());
    assert_eq!(view["hasSecret"], true);
    assert_eq!(view["status"], "connected");

    let (status, _, member_cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "member", "password": MEMBER_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let member_cookie = cookie_header(&member_cookie.expect("cookie"));
    for path in [
        "/api/admin/openbao",
        "/api/admin/openbao/test",
        "/api/admin/openbao/enable",
        "/api/admin/openbao/disable",
    ] {
        let method = if path.ends_with("openbao") {
            "GET"
        } else {
            "POST"
        };
        let body = if method == "POST" {
            Some(json!({}))
        } else {
            None
        };
        let (status, body, _) =
            json_request(state.clone(), method, path, body, Some(&member_cookie)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path} {body}");
        assert_eq!(body["code"], "forbidden");
    }
}

#[tokio::test]
async fn openbao_kms_mode_rejects_household_password_actions() {
    let (address, _) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let (status, enabled, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enabled}");
    assert_eq!(enabled["vaultKeyMode"], "openbao_kms");

    let (status, health, _) =
        json_request(state.clone(), "GET", "/api/health", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{health}");
    assert_eq!(health["vaultKeyMode"], "openbao_kms");

    let (status, backup, _) = raw_request(
        state.clone(),
        "GET",
        "/api/admin/backup",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let new_server = tempfile::tempdir().unwrap();
    tar::Archive::new(backup.as_ref() as &[u8])
        .unpack(new_server.path())
        .unwrap();
    let settings_path = new_server.path().join("kinworth.openbao.json");
    let settings = std::fs::read_to_string(&settings_path).unwrap();
    assert!(!settings.contains(SECRET_ID), "no credentials inside");
    let mut settings: serde_json::Value = serde_json::from_str(&settings).unwrap();
    settings["secret_id"] = json!(SECRET_ID);
    std::fs::write(&settings_path, settings.to_string()).unwrap();
    let restored = started_in(new_server.path());
    try_auto_unlock(&restored).await;
    assert_eq!(restored.vault.status().state, VaultState::Unlocked);

    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/change-password",
        Some(json!({
            "currentPassword": TEST_PASSWORD,
            "newPassword": "another-secret"
        })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "vault_kms_mode");

    let (status, body, _) =
        json_request(state.clone(), "POST", "/api/auth/lock", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "vault_kms_mode");
    assert_eq!(state.vault.status().state, VaultState::Unlocked);

    let (status, disabled, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/disable",
        Some(disable_body()),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{disabled}");
    assert_eq!(disabled["vaultKeyMode"], "local_password");
    state.vault.lock().unwrap();
    state
        .vault
        .unlock_with_password(TEST_PASSWORD, "Europe/Zurich")
        .unwrap();
}

#[tokio::test]
async fn the_last_household_password_opens_a_backup_from_after_the_switch() {
    let (address, _) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, backup, _) = raw_request(state, "GET", "/api/admin/backup", None, Some(&cookie)).await;
    let new_server = tempfile::tempdir().unwrap();
    tar::Archive::new(backup.as_slice())
        .unpack(new_server.path())
        .unwrap();
    // As RESTORE.txt says.
    let notes = std::fs::read_to_string(new_server.path().join("RESTORE.txt")).unwrap();
    assert!(notes.contains("leave kinworth.openbao.json out"), "{notes}");
    assert!(
        notes.contains("delete the one in the data directory"),
        "{notes}"
    );
    std::fs::remove_file(new_server.path().join("kinworth.openbao.json")).unwrap();
    started_in(new_server.path())
        .vault
        .unlock_with_password(TEST_PASSWORD, "Europe/Zurich")
        .unwrap();
}

#[tokio::test]
async fn single_sign_on_stays_while_no_administrator_has_a_password() {
    let (address, _) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let send = |method: &'static str, uri: String, body: Option<Value>| {
        let (state, cookie) = (state.clone(), cookie.clone());
        async move {
            let (status, body, _) =
                json_request(state, method, &uri, body, Some(cookie.as_str())).await;
            (status, body)
        }
    };
    let sso = |enabled: bool| {
        let body = json!({
            "enabled": enabled,
            "providerName": "Example IdP",
            "issuerUrl": "https://idp.example.com",
            "clientId": "kinworth",
            "clientSecret": "client-secret",
            "adminGroups": ["admins"]
        });
        send("PUT", "/api/admin/sso".to_string(), Some(body))
    };
    let enable = Some(enable_body(&address, "approle"));
    let (status, body) = send("POST", "/api/admin/openbao/enable".to_string(), enable).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (_, users) = send("GET", "/api/admin/users".to_string(), None).await;
    let admin = format!(
        "/api/admin/users/{}",
        users["users"][0]["id"].as_str().unwrap()
    );
    let sso_only = json!({ "authMode": "oidc", "oidcEmail": "person@example.com" });

    // Without SSO, the last password stays.
    let (status, body) = send("PATCH", admin.clone(), Some(sso_only.clone())).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "admin_lockout");
    let (_, users) = send("GET", "/api/admin/users".to_string(), None).await;
    assert_eq!(users["users"][0]["authMode"], "local");

    // With SSO it may go, and then SSO stays.
    let (status, body) = sso(true).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = send("PATCH", admin.clone(), Some(sso_only)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for (status, body) in [
        sso(false).await,
        send("DELETE", "/api/admin/sso".to_string(), None).await,
    ] {
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["code"], "admin_lockout");
    }

    let local = json!({ "authMode": "local" });
    let (status, body) = send("PATCH", admin, Some(local)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = send("DELETE", "/api/admin/sso".to_string(), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn the_switch_waits_until_an_administrator_can_still_sign_in() {
    let (address, mock) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    setup_admin(&state).await;
    execute(
        &state.vault,
        "UPDATE users SET auth_mode = 'oidc', oidc_email = 'person@example.com',
             password_hash = NULL",
    );
    // The household password still opens a session of the administrator.
    let (status, body, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cookie = cookie_header(&cookie.unwrap());
    let enable = || {
        json_request(
            state.clone(),
            "POST",
            "/api/admin/openbao/enable",
            Some(enable_body(&address, "approle")),
            Some(&cookie),
        )
    };
    let (status, body, _) = enable().await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "admin_lockout");
    assert!(mock.inner.lock().unwrap().secrets.is_empty());
    assert!(!kinworth_server::kms_mode_active(state.vault.db_path()));

    // With single sign-on there is a way in.
    let sso = json!({
        "enabled": true,
        "providerName": "Example IdP",
        "issuerUrl": "https://idp.example.com",
        "clientId": "kinworth",
        "clientSecret": "client-secret",
        "allowedEmails": ["person@example.com"]
    });
    let (status, body, _) = json_request(
        state.clone(),
        "PUT",
        "/api/admin/sso",
        Some(sso),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body, _) = enable().await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn existing_openbao_database_keeps_its_key_file() {
    let (address, mock) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("ledger.db");
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    drop(state);

    assert!(db_path.exists());
    assert!(dir.path().join("kinworth.key.json").exists());
    assert!(dir.path().join("kinworth.openbao.json").exists());
    assert!(mock
        .inner
        .lock()
        .unwrap()
        .secrets
        .contains_key("kinworth/vault-key"));

    let restarted = started_in(dir.path());
    assert_eq!(restarted.vault.status().state, VaultState::Locked);
    try_auto_unlock(&restarted).await;
    assert_eq!(restarted.vault.status().state, VaultState::Unlocked);
    assert!(dir.path().join("kinworth.key.json").exists());
}

#[tokio::test]
async fn saved_credentials_are_not_sent_to_a_new_address() {
    let (address, _) = start_mock(false).await;
    let (other_address, _) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "token")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for (target, expected) in [(&address, true), (&other_address, false)] {
        let (_, tested, _) = json_request(
            state.clone(),
            "POST",
            "/api/admin/openbao/test",
            Some(json!({ "address": target })),
            Some(&cookie),
        )
        .await;
        assert_eq!(tested["ok"], expected, "{tested}");
    }
}

#[tokio::test]
async fn failed_switch_to_a_password_keeps_the_openbao_setup() {
    let (address, mock) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let key_path = dir.path().join("kinworth.key.json");
    let key_file = std::fs::read(&key_path).unwrap();

    mock.inner.lock().unwrap().refuse_delete = true;
    let mut body = disable_body();
    body["force"] = json!(false);
    let (status, answer, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/disable",
        Some(body.clone()),
        Some(&cookie),
    )
    .await;
    assert!(!status.is_success(), "{answer}");
    assert_eq!(std::fs::read(&key_path).unwrap(), key_file);
    assert!(dir.path().join("kinworth.openbao.json").exists());
    let (_, health, _) =
        json_request(state.clone(), "GET", "/api/health", None, Some(&cookie)).await;
    assert_eq!(health["vaultKeyMode"], "openbao_kms");

    mock.inner.lock().unwrap().refuse_delete = false;
    let (status, answer, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/disable",
        Some(body),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(answer["recoveryKey"].is_string());
    assert!(!dir.path().join("kinworth.openbao.json").exists());
}

#[tokio::test]
async fn the_switch_to_a_password_ends_the_other_sessions() {
    let (address, mock) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let own = setup_admin(&state).await;
    let (status, body, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "admin", "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let other = cookie_header(&cookie.unwrap());
    let send = |uri: &'static str, body: Value| {
        json_request(state.clone(), "POST", uri, Some(body), Some(&own))
    };
    let signed_in = |cookie: String| {
        let state = state.clone();
        async move {
            let (status, _, _) =
                json_request(state, "GET", "/api/admin/users", None, Some(&cookie)).await;
            status
        }
    };
    let (status, body, _) = send(
        "/api/admin/openbao/enable",
        enable_body(&address, "approle"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // A switch that fails signs nobody out.
    let mut switch = disable_body();
    switch["force"] = json!(false);
    mock.inner.lock().unwrap().refuse_delete = true;
    let (status, body, _) = send("/api/admin/openbao/disable", switch.clone()).await;
    assert!(!status.is_success(), "{body}");
    assert_eq!(signed_in(other.clone()).await, StatusCode::OK);

    mock.inner.lock().unwrap().refuse_delete = false;
    let (status, body, _) = send("/api/admin/openbao/disable", switch).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(signed_in(other).await, StatusCode::UNAUTHORIZED);
    assert_eq!(signed_in(own.clone()).await, StatusCode::OK);
}

#[test]
fn a_key_that_cannot_be_stored_leaves_the_ledger_readable() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("ledger.db");
    drop(kinworth_core::open_path(&db_path).unwrap());
    let vault = Vault::open(db_path.clone(), false).unwrap();

    let failed = vault.setup_kms("Europe/Zurich", |_| {
        Err(kinworth_core::Error::Encryption("no store".to_string()))
    });
    assert!(failed.is_err());
    assert_eq!(vault.status().state, VaultState::NeedsSetup);
    assert!(kinworth_core::is_plaintext_sqlite(&db_path).unwrap());
    assert!(!dir.path().join("kinworth.key.json").exists());

    let mut stored = Vec::new();
    vault
        .setup_kms("Europe/Zurich", |key| {
            assert!(kinworth_core::is_plaintext_sqlite(&db_path).unwrap());
            stored = key.to_vec();
            Ok::<(), kinworth_core::Error>(())
        })
        .unwrap();
    assert_eq!(vault.status().state, VaultState::Unlocked);
    assert!(vault.holds_encrypted_ledger().unwrap());
    assert_eq!(stored.len(), 32);
}

#[tokio::test]
async fn a_second_setup_leaves_the_openbao_mode_alone() {
    let (address, _) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let (status, enabled, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enabled}");
    let config = dir.path().join("kinworth.openbao.json");
    let before = std::fs::read(&config).unwrap();

    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/setup",
        Some(json!({ "password": TEST_PASSWORD, "passwordConfirm": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(std::fs::read(&config).unwrap(), before);
    let (_, health, _) = json_request(state, "GET", "/api/health", None, None).await;
    assert_eq!(health["vaultKeyMode"], "openbao_kms");
}

#[tokio::test]
async fn openbao_changes_and_unlocks_are_in_the_audit_log() {
    let (address, mock) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    drop(state);

    let state = started_in(dir.path());
    mock.inner.lock().unwrap().sealed = true;
    try_auto_unlock(&state).await;
    mock.inner.lock().unwrap().sealed = false;
    try_auto_unlock(&state).await;
    let (_, _, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "admin", "password": TEST_PASSWORD })),
        None,
    )
    .await;
    let cookie = cookie_header(&cookie.unwrap());
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/disable",
        Some(disable_body()),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, log, _) = json_request(state, "GET", "/api/admin/audit", None, Some(&cookie)).await;
    let recorded: Vec<String> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .map(|entry| {
            ["actor", "action", "outcome", "detail"]
                .map(|field| entry[field].as_str().unwrap_or("-"))
                .join(" ")
        })
        .collect();
    assert_eq!(
        recorded,
        [
            "admin setup_completed success mode=local_password",
            "admin openbao_enabled success -",
            "- ledger_unlocked failure method=openbao, reason=openbao_sealed",
            "- ledger_unlocked success method=openbao",
            "admin sign_in success method=password",
            "admin openbao_disabled success -",
        ]
    );
    assert!(!log.to_string().contains(SECRET_ID));
}

#[tokio::test]
async fn an_openbao_unlock_on_request_names_the_address() {
    let (address, mock) = start_mock(false).await;
    let dir = tempfile::tempdir().unwrap();
    let state = started_in(dir.path());
    let cookie = setup_admin(&state).await;
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/openbao/enable",
        Some(enable_body(&address, "approle")),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    drop(state);

    let state = started_in(dir.path());
    let unlock = || {
        let request = axum::http::Request::post("/api/auth/openbao-unlock")
            .header("x-forwarded-for", "203.0.113.9")
            .body(axum::body::Body::empty())
            .unwrap();
        tower::ServiceExt::oneshot(kinworth_server::app(state.clone()), request)
    };
    mock.inner.lock().unwrap().sealed = true;
    assert_eq!(unlock().await.unwrap().status(), StatusCode::LOCKED);
    mock.inner.lock().unwrap().sealed = false;
    assert_eq!(unlock().await.unwrap().status(), StatusCode::OK);
    let (_, _, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "admin", "password": TEST_PASSWORD })),
        None,
    )
    .await;
    let cookie = cookie_header(&cookie.unwrap());
    let (_, log, _) = json_request(state, "GET", "/api/admin/audit", None, Some(&cookie)).await;
    let unlocks: Vec<_> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["action"] == "ledger_unlocked")
        .map(|entry| {
            ["actor", "outcome", "forwardedFor"].map(|field| entry[field].as_str().unwrap_or("-"))
        })
        .collect();
    assert_eq!(
        unlocks,
        [
            ["unknown", "success", "203.0.113.9"],
            ["unknown", "failure", "203.0.113.9"],
        ]
    );
}
