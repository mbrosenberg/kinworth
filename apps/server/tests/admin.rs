//! Admin console, multi-user login, and runtime settings tests.

mod common;

use std::time::Duration;

use axum::http::{header, StatusCode};
use common::*;
use kinworth_server::{AppState, VaultState, LOGIN_MAX_FAILURES};
use serde_json::json;

const MEMBER_PASSWORD: &str = "member-secret-1";

#[tokio::test]
async fn setup_bootstraps_break_glass_admin_and_status_includes_user() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let (status, body, _) = json_request(
        state.clone(),
        "GET",
        "/api/auth/status",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["authenticated"], true);
    assert_eq!(body["user"]["username"], "admin");
    assert_eq!(body["user"]["displayName"], "Administrator");
    assert_eq!(body["user"]["role"], "admin");
    assert_eq!(body["user"]["authMode"], "local");

    let (status, users, _) =
        json_request(state, "GET", "/api/admin/users", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    let rows = users["users"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["username"], "admin");
    assert_eq!(rows[0]["isBreakGlass"], true);
    assert!(rows[0].get("passwordHash").is_none());
    assert!(rows[0].get("password_hash").is_none());
}

#[tokio::test]
async fn locked_vault_still_unlocks_with_the_household_password() {
    let (_dir, state) = setup_state();
    let _ = setup_admin(&state).await;
    state.vault.lock().unwrap();
    state.sessions.clear_all();

    let (status, body, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"], "unlocked");
    assert_eq!(body["user"]["username"], "admin");
    let cookie = cookie_header(&cookie.expect("cookie"));
    let (status, _, _) = json_request(state, "GET", "/api/portfolio", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn local_login_accepts_username_and_password_when_unlocked() {
    let (_dir, state) = setup_state();
    let admin_cookie = setup_admin(&state).await;
    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/users",
        Some(json!({
            "username": "person-a",
            "displayName": "Person A",
            "role": "member",
            "authMode": "local",
            "password": MEMBER_PASSWORD
        })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");

    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "person-a", "password": MEMBER_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["user"]["username"], "person-a");
    assert_eq!(body["user"]["role"], "member");
    let cookie = cookie_header(&cookie.expect("cookie"));
    let (status, body, _) = json_request(
        state.clone(),
        "GET",
        "/api/admin/users",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "forbidden");
    let (status, _, _) = json_request(state, "GET", "/api/portfolio", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn user_crud_protects_the_last_admin_and_the_signed_in_user() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let (status, users, _) = json_request(
        state.clone(),
        "GET",
        "/api/admin/users",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let admin_id = users["users"][0]["id"].as_str().unwrap().to_string();

    let (status, body, _) = json_request(
        state.clone(),
        "PATCH",
        &format!("/api/admin/users/{admin_id}"),
        Some(json!({ "role": "member" })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "last_admin");

    let (status, body, _) = json_request(
        state.clone(),
        "DELETE",
        &format!("/api/admin/users/{admin_id}"),
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/users",
        Some(json!({
            "username": "person-b",
            "displayName": "Member",
            "role": "admin",
            "authMode": "local",
            "password": "person-b-secret-12"
        })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let member_id = created["id"].as_str().unwrap().to_string();

    let (status, updated, _) = json_request(
        state.clone(),
        "PATCH",
        &format!("/api/admin/users/{member_id}"),
        Some(json!({ "displayName": "Member One", "role": "member" })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["role"], "member");

    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        &format!("/api/admin/users/{member_id}/password"),
        Some(json!({ "password": "person-b-secret-99" })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = json_request(
        state,
        "DELETE",
        &format!("/api/admin/users/{member_id}"),
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn runtime_settings_persist_and_reject_invalid_values() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let (status, settings, _) = json_request(
        state.clone(),
        "GET",
        "/api/admin/settings",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    assert_eq!(settings["snapshotTime"], "22:30");
    assert_eq!(settings["oidcConfigured"], false);

    let (status, saved, _) = json_request(
        state.clone(),
        "PUT",
        "/api/admin/settings",
        Some(json!({
            "oidcEnabled": false,
            "oidcProviderName": "Example IdP",
            "refreshIntervalHours": 6,
            "snapshotEnabled": true,
            "snapshotTime": "21:15",
            "snapshotTz": "Europe/Zurich"
        })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["refreshIntervalHours"], 6);
    assert_eq!(saved["snapshotTime"], "21:15");
    assert_eq!(state.refresh_interval_hours(), 6);
    assert_eq!(state.runtime_snapshot().time, "21:15");

    let (status, body, _) = json_request(
        state.clone(),
        "PUT",
        "/api/admin/settings",
        Some(json!({
            "oidcEnabled": false,
            "oidcProviderName": "Example IdP",
            "refreshIntervalHours": 200,
            "snapshotEnabled": true,
            "snapshotTime": "21:15",
            "snapshotTz": "Europe/Zurich"
        })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, history, _) =
        json_request(state, "GET", "/api/history/status", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history["scheduleTime"], "21:15");
}

#[tokio::test]
async fn a_downloaded_backup_restores_on_a_new_server() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let (status, _, _) = json_request(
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
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, bytes, headers) =
        raw_request(state, "GET", "/api/admin/backup", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
    assert_eq!(header(header::CONTENT_TYPE), Some("application/x-tar"));
    assert_eq!(header(header::CACHE_CONTROL), Some("no-store"));
    let disposition = header(header::CONTENT_DISPOSITION).unwrap();
    assert!(disposition.starts_with("attachment; filename=\"kinworth-backup-"));
    assert!(disposition.ends_with(".tar\""), "{disposition}");

    let restored = tempfile::tempdir().unwrap();
    tar::Archive::new(bytes.as_ref() as &[u8])
        .unpack(restored.path())
        .unwrap();
    assert!(restored.path().join("RESTORE.txt").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let key_file = std::fs::metadata(restored.path().join("kinworth.key.json")).unwrap();
        assert_eq!(key_file.permissions().mode() & 0o777, 0o600);
    }
    let ledger = std::fs::read(restored.path().join("ledger.db")).unwrap();
    assert!(!ledger.starts_with(b"SQLite format 3"), "stays encrypted");

    let state = started_in(restored.path());
    assert_eq!(state.vault.status().state, VaultState::Locked);
    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "admin", "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _, _) = json_request(
        state,
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "member", "password": MEMBER_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "users come back with the backup");
}

async fn portfolio_status(state: &AppState, cookie: &str) -> StatusCode {
    json_request(state.clone(), "GET", "/api/portfolio", None, Some(cookie))
        .await
        .0
}

#[tokio::test]
async fn a_user_who_loses_access_is_signed_out_at_once() {
    let changes = [
        ("PATCH", "", Some(json!({ "isActive": false }))),
        (
            "PATCH",
            "",
            Some(json!({ "oidcEmail": "someone-else@example.com" })),
        ),
        (
            "POST",
            "/password",
            Some(json!({ "password": "replaced-secret" })),
        ),
        ("DELETE", "", None),
    ];
    for (method, suffix, body) in changes {
        let (_dir, state) = setup_state();
        let admin = setup_admin(&state).await;
        let (id, member) = member_session(&state, &admin).await;
        assert_eq!(portfolio_status(&state, &member).await, StatusCode::OK);
        let (status, response, _) = json_request(
            state.clone(),
            method,
            &format!("/api/admin/users/{id}{suffix}"),
            body,
            Some(&admin),
        )
        .await;
        assert!(status.is_success(), "{method}{suffix}: {response}");
        assert_eq!(
            portfolio_status(&state, &member).await,
            StatusCode::UNAUTHORIZED,
            "{method}{suffix}"
        );
        assert_eq!(portfolio_status(&state, &admin).await, StatusCode::OK);
    }
}

#[tokio::test]
async fn renaming_a_user_keeps_them_signed_in() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    let (id, member) = member_session(&state, &admin).await;
    let (status, body, _) = json_request(
        state.clone(),
        "PATCH",
        &format!("/api/admin/users/{id}"),
        Some(json!({ "displayName": "Renamed", "authMode": "local" })),
        Some(&admin),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(portfolio_status(&state, &member).await, StatusCode::OK);
}

#[tokio::test]
async fn a_changed_household_password_ends_other_sessions_and_the_old_admin_login() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    let (_, member) = member_session(&state, &admin).await;
    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/change-password",
        Some(json!({ "currentPassword": TEST_PASSWORD, "newPassword": "another-secret" })),
        Some(&admin),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(portfolio_status(&state, &admin).await, StatusCode::OK);
    assert_eq!(
        portfolio_status(&state, &member).await,
        StatusCode::UNAUTHORIZED
    );
    for (password, expected) in [
        (TEST_PASSWORD, StatusCode::UNAUTHORIZED),
        ("another-secret", StatusCode::OK),
    ] {
        let (status, body, _) = json_request(
            state.clone(),
            "POST",
            "/api/auth/login",
            Some(json!({ "username": "admin", "password": password })),
            None,
        )
        .await;
        assert_eq!(status, expected, "{body}");
    }
}

#[tokio::test]
async fn guessing_the_household_password_is_throttled_for_members() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    let (_, member) = member_session(&state, &admin).await;
    let mut last = StatusCode::OK;
    for _ in 0..5 {
        last = json_request(
            state.clone(),
            "POST",
            "/api/auth/change-password",
            Some(json!({ "currentPassword": "wrong-password", "newPassword": "another-secret" })),
            Some(&member),
        )
        .await
        .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn setup_needs_the_code_from_the_server_log() {
    let (_dir, state) = setup_state();
    for code in [None, Some("AAAA-AAAA-AAAA")] {
        let (status, body, _) = json_request(
            state.clone(),
            "POST",
            "/api/auth/setup",
            Some(json!({
                "setupCode": code,
                "password": TEST_PASSWORD,
                "passwordConfirm": TEST_PASSWORD
            })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["code"], "invalid_setup_code");
    }
    let (_, health, _) = json_request(state.clone(), "GET", "/api/health", None, None).await;
    assert_eq!(health["state"], "needs_setup");
    assert!(!health.to_string().contains(state.vault.setup_code()));
    // Typed without separators and in lower case.
    let typed = state.vault.setup_code().replace('-', "").to_lowercase();
    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/setup",
        Some(json!({
            "setupCode": typed,
            "password": TEST_PASSWORD,
            "passwordConfirm": TEST_PASSWORD
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn setup_refuses_a_short_administrator_password_in_openbao_mode() {
    let (_dir, state) = setup_state();
    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/setup",
        Some(json!({
            "setupCode": state.vault.setup_code(),
            "mode": "openbao_kms",
            "password": "short",
            "passwordConfirm": "short"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "password_too_short");
    assert_eq!(state.vault.status().state, VaultState::NeedsSetup);
}

#[tokio::test]
async fn a_guess_counts_even_when_the_client_hangs_up() {
    let (_dir, state) = setup_state();
    setup_admin(&state).await;
    state.vault.lock().unwrap();
    let login = |password: &'static str| {
        json_request(
            state.clone(),
            "POST",
            "/api/auth/login",
            Some(json!({ "password": password })),
            None,
        )
    };
    for _ in 0..LOGIN_MAX_FAILURES {
        let hung_up = tokio::time::timeout(Duration::from_millis(5), login("wrong-password")).await;
        assert!(
            hung_up.is_err(),
            "the check ended before the client hung up"
        );
    }
    let (status, body, _) = login(TEST_PASSWORD).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
}

#[tokio::test]
async fn responses_carry_security_headers() {
    let (_dir, state) = setup_state();
    let (_, _, headers) = raw_request(state, "GET", "/api/health", None, None).await;
    assert!(headers["content-security-policy"]
        .to_str()
        .unwrap()
        .contains("frame-ancestors 'none'"));
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(headers["x-frame-options"], "DENY");
}

#[tokio::test]
async fn the_time_zone_from_the_settings_dates_the_rows_also_after_a_restart() {
    let zone = |state: &kinworth_server::AppState| {
        let ledger = state.vault.ledger().unwrap();
        let conn = ledger.lock().unwrap();
        kinworth_core::get_snapshot_timezone(&conn).unwrap().name()
    };
    // Without a login, the server opens the ledger in another way.
    let (dir, state) = insecure_state();
    assert_eq!(zone(&state), "Europe/Zurich");
    let body = json!({
        "refreshIntervalHours": 0,
        "snapshotEnabled": true,
        "snapshotTime": "22:30",
        "snapshotTz": "Asia/Tokyo"
    });
    let (status, body, _) = json_request(
        state.clone(),
        "PUT",
        "/api/admin/settings",
        Some(body),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(zone(&state), "Asia/Tokyo");
    drop(state);
    assert_eq!(zone(&insecure_started_in(dir.path())), "Asia/Tokyo");
}
