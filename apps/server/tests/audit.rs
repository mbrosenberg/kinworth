//! Audit log: what is recorded, what stays out, and who may read it.

mod common;

use std::io::Write;
use std::net::SocketAddr;
use std::sync::{Mutex, OnceLock};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Request, StatusCode};
use common::*;
use kinworth_server::{app, AppState, LOGIN_MAX_FAILURES};
use serde_json::{json, Value};
use tower::ServiceExt;

const MEMBER_PASSWORD: &str = "member-secret-1";

/// Everything the server logs in this test binary, as the JSON lines of
/// `KINWORTH_LOG_FORMAT=json`.
fn server_log() -> &'static Mutex<Vec<u8>> {
    static LOG: OnceLock<Mutex<Vec<u8>>> = OnceLock::new();
    LOG.get_or_init(|| {
        tracing_subscriber::fmt()
            .json()
            .with_max_level(tracing_subscriber::filter::LevelFilter::DEBUG)
            .with_writer(|| LogWriter)
            .init();
        Mutex::default()
    })
}

struct LogWriter;

impl Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        server_log().lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn logged_text() -> String {
    String::from_utf8(server_log().lock().unwrap().clone()).unwrap()
}

/// The audit lines of the server log.
fn logged_events() -> Vec<Value> {
    logged_text()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| line["target"] == "audit")
        .map(|mut line| line["fields"].take())
        .collect()
}

/// Entries from old to new.
async fn entries(state: &AppState, cookie: &str) -> Vec<Value> {
    let uri = "/api/admin/audit?limit=200";
    let (status, body, _) = json_request(state.clone(), "GET", uri, None, Some(cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut entries = body["entries"].as_array().unwrap().clone();
    entries.reverse();
    entries
}

/// `actor action outcome target detail` of every entry, from old to new.
async fn summary(state: &AppState, cookie: &str) -> Vec<String> {
    let text = |value: &Value| value.as_str().unwrap_or("-").to_string();
    entries(state, cookie)
        .await
        .iter()
        .map(|entry| {
            ["actor", "action", "outcome", "target", "detail"]
                .map(|field| text(&entry[field]))
                .join(" ")
        })
        .collect()
}

async fn login(state: &AppState, username: Option<&str>, password: &str) -> (StatusCode, String) {
    let body = json!({ "username": username, "password": password });
    let (status, _, cookie) =
        json_request(state.clone(), "POST", "/api/auth/login", Some(body), None).await;
    let cookie = cookie.map(|value| cookie_header(&value));
    (status, cookie.unwrap_or_default())
}

/// A request without a session that a proxy forwarded for `address`.
async fn post_from(state: &AppState, address: &str, uri: &str, body: Value) -> StatusCode {
    let request = Request::post(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", address)
        .body(Body::from(body.to_string()))
        .unwrap();
    app(state.clone()).oneshot(request).await.unwrap().status()
}

async fn change(state: &AppState, method: &str, uri: &str, body: Value, cookie: &str) -> Value {
    let (status, answer, _) =
        json_request(state.clone(), method, uri, Some(body), Some(cookie)).await;
    assert!(status.is_success(), "{method} {uri}: {status} {answer}");
    answer
}

async fn create_member(state: &AppState, username: &str, cookie: &str) -> String {
    let body = json!({
        "username": username,
        "displayName": "Member",
        "role": "member",
        "authMode": "local",
        "password": MEMBER_PASSWORD,
        "oidcEmail": "member@example.com"
    });
    let user = change(state, "POST", "/api/admin/users", body, cookie).await;
    user["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn sign_ins_and_lock_changes_are_recorded() {
    let (_dir, state) = setup_state();
    let (cookie, _) = setup_and_unlock(&state).await;
    create_member(&state, "person-a", &cookie).await;
    let (status, member) = login(&state, Some("Person-A"), MEMBER_PASSWORD).await;
    assert_eq!(status, StatusCode::OK);
    change(&state, "POST", "/api/auth/logout", json!({}), &member).await;
    // Without a session there is nothing to sign out of.
    change(&state, "POST", "/api/auth/logout", json!({}), &member).await;
    change(&state, "POST", "/api/auth/lock", json!({}), &cookie).await;
    let (_, cookie) = login(&state, None, TEST_PASSWORD).await;
    assert_eq!(
        summary(&state, &cookie).await,
        [
            "admin setup_completed success - mode=local_password",
            "admin user_created success person-a role=member, auth_mode=local",
            "person-a sign_in success - method=password",
            "person-a sign_out success - -",
            "admin ledger_locked success - -",
            "admin ledger_unlocked success - method=household_password",
            "admin sign_in success - method=household_password",
        ]
    );
}

#[tokio::test]
async fn a_failed_sign_in_names_only_existing_users() {
    server_log();
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    create_member(&state, "person-named", &cookie).await;
    let (status, _) = login(&state, Some("person-named"), "wrong-password-typed").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // A password typed into the wrong field.
    login(&state, Some("typed-into-username"), "wrong-password-typed").await;
    login(&state, None, "wrong-password-typed").await;
    let failed = summary(&state, &cookie).await.split_off(2);
    assert_eq!(
        failed,
        [
            "person-named sign_in failure - method=password, reason=invalid_password",
            "unknown sign_in failure - method=password, reason=invalid_password",
            "unknown sign_in failure - method=household_password, reason=invalid_password",
        ]
    );
    assert_eq!(entries(&state, &cookie).await[2]["actorId"], Value::Null);
    let log = logged_text();
    assert!(log.contains("person-named"));
    for secret in ["typed-into-username", "wrong-password-typed", TEST_PASSWORD] {
        assert!(!log.contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn events_from_a_locked_ledger_are_stored_after_the_unlock() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    change(&state, "POST", "/api/auth/lock", json!({}), &cookie).await;
    // The name of an existing user cannot be checked while the ledger is locked.
    login(&state, Some("admin"), "wrong-password").await;
    let (status, cookie) = login(&state, None, TEST_PASSWORD).await;
    assert_eq!(status, StatusCode::OK);
    let recorded = summary(&state, &cookie).await;
    assert_eq!(
        recorded[2..4],
        [
            "unknown sign_in failure - method=household_password, reason=invalid_password",
            "admin ledger_unlocked success - method=household_password",
        ]
    );
}

#[tokio::test]
async fn blocked_attempts_are_logged_but_cannot_flood_the_ledger() {
    server_log();
    let address = "198.51.100.50";
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    for _ in 0..LOGIN_MAX_FAILURES {
        login(&state, None, "wrong-password").await;
    }
    for _ in 0..50 {
        let body = json!({ "password": "wrong-password" });
        let status = post_from(&state, address, "/api/auth/login", body).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    }
    let recorded = summary(&state, &cookie).await;
    let count = |action: &str| recorded.iter().filter(|line| line.contains(action)).count();
    assert_eq!(count(" sign_in failure"), LOGIN_MAX_FAILURES as usize);
    assert_eq!(count(" sign_in_blocked failure"), 10);
    // The server log has every one of them.
    let logged = logged_events();
    let logged = logged
        .iter()
        .filter(|event| event["forwarded_for"] == address && event["action"] == "sign_in_blocked");
    assert_eq!(logged.count(), 50);
}

#[tokio::test]
async fn admin_changes_name_the_fields_but_no_secrets() {
    server_log();
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let id = create_member(&state, "person-b", &cookie).await;
    let user = format!("/api/admin/users/{id}");
    let update =
        json!({ "role": "admin", "displayName": "Person B", "oidcEmail": "new@example.com" });
    change(&state, "PATCH", &user, update, &cookie).await;
    // Nothing changes, so nothing is recorded.
    change(&state, "PATCH", &user, json!({ "role": "admin" }), &cookie).await;
    let password = json!({ "password": "another-secret-1" });
    change(
        &state,
        "POST",
        &format!("{user}/password"),
        password,
        &cookie,
    )
    .await;
    change(&state, "DELETE", &user, json!({}), &cookie).await;
    let settings = json!({
        "refreshIntervalHours": 6,
        "snapshotEnabled": true,
        "snapshotTime": "21:15",
        "snapshotTz": "Europe/Zurich"
    });
    change(
        &state,
        "PUT",
        "/api/admin/settings",
        settings.clone(),
        &cookie,
    )
    .await;
    change(&state, "PUT", "/api/admin/settings", settings, &cookie).await;
    let provider = json!({
        "enabled": true,
        "providerName": "Example IdP",
        "issuerUrl": "https://idp.example.com",
        "clientId": "kinworth",
        "clientSecret": "sso-client-secret",
        "allowedEmails": ["allowed@example.com"]
    });
    change(&state, "PUT", "/api/admin/sso", provider, &cookie).await;
    change(&state, "DELETE", "/api/admin/sso", json!({}), &cookie).await;
    change(&state, "GET", "/api/admin/backup", json!({}), &cookie).await;
    let passwords = json!({
        "currentPassword": TEST_PASSWORD,
        "newPassword": "new-household-secret"
    });
    change(
        &state,
        "POST",
        "/api/auth/change-password",
        passwords,
        &cookie,
    )
    .await;
    let recorded = summary(&state, &cookie).await.split_off(2);
    assert_eq!(
        recorded,
        [
            "admin user_changed success person-b role=member->admin, display_name, sso_email",
            "admin password_reset success person-b -",
            "admin user_deleted success person-b role=admin, auth_mode=local",
            "admin settings_changed success - refresh_interval_hours=0->6, snapshot_time=22:30->21:15",
            "admin sso_provider_saved success - enabled=false->true, provider_name, issuer_url, \
             client_id, client_secret, allowed_emails",
            "admin sso_provider_removed success - -",
            "admin backup_downloaded success - -",
            "admin password_changed success - method=household_password",
        ]
    );
    let log = logged_text();
    for secret in [
        "another-secret-1",
        "sso-client-secret",
        "new-household-secret",
        "new@example.com",
        "allowed@example.com",
        MEMBER_PASSWORD,
    ] {
        assert!(!log.contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn backups_and_their_settings_are_recorded() {
    server_log();
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let settings = json!({ "enabled": true, "time": "03:30", "keep": 5 });
    change(&state, "PUT", "/api/admin/backups", settings, &cookie).await;
    let written = change(&state, "POST", "/api/admin/backups", json!({}), &cookie).await;
    let name = written["backups"][0]["name"].as_str().unwrap();
    let uri = format!("/api/admin/backups/{name}");
    change(&state, "GET", &uri, json!({}), &cookie).await;
    let receiver = json!({
        "enabled": true,
        "kind": "ntfy",
        "address": "https://ntfy.example.com/secret-topic",
        "token": "receiver-token"
    });
    change(&state, "PUT", "/api/admin/notifications", receiver, &cookie).await;
    assert_eq!(
        summary(&state, &cookie).await.split_off(1),
        [
            "admin settings_changed success - backup_time=02:15->03:30, backup_keep=14->5"
                .to_string(),
            format!("admin backup_created success {name} -"),
            format!("admin backup_downloaded success {name} -"),
            "admin settings_changed success - notifications_enabled=false->true, \
             notifications_address, notifications_token"
                .to_string(),
        ]
    );
    let log = logged_text();
    assert!(!log.contains("secret-topic"));
    assert!(!log.contains("receiver-token"));
}

#[tokio::test]
async fn exports_are_recorded() {
    server_log();
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let depot = json!({ "name": "Exported depot", "kind": "broker" });
    change(&state, "POST", "/api/accounts", depot, &cookie).await;
    for (file, expected) in [
        ("cash", StatusCode::OK),
        ("unknown", StatusCode::NOT_FOUND),
        ("transactions?accountKey=Exported%20depot", StatusCode::OK),
    ] {
        let request = Request::get(format!("/api/export/{file}"))
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        let answer = app(state.clone()).oneshot(request).await.unwrap();
        assert_eq!(answer.status(), expected, "{file}");
    }
    assert_eq!(
        summary(&state, &cookie).await.split_off(1),
        [
            "admin data_exported success - file=cash",
            "admin data_exported success Exported depot file=transactions",
        ]
    );
    assert!(!logged_text().contains("Exported depot"));
}

#[tokio::test]
async fn ledger_names_are_stored_but_not_written_to_the_server_log() {
    server_log();
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let account = json!({ "name": "Very Private Bank" });
    change(&state, "POST", "/api/cash-accounts", account, &cookie).await;
    let uri = "/api/cash-accounts/Very%20Private%20Bank";
    change(&state, "DELETE", uri, json!({}), &cookie).await;
    let history = json!({ "csv": "date,free_assets,pillar_3a,pillar_2\n31.01.2024,1000,0,0\n" });
    change(&state, "POST", "/api/history/import", history, &cookie).await;
    let statement =
        include_str!("../../../crates/kinworth-core/tests/fixtures/synthetic_depot.csv");
    let statement = json!({ "accountKey": "Private Depot", "csv": statement });
    change(&state, "POST", "/api/import/csv", statement, &cookie).await;
    let recorded = summary(&state, &cookie).await.split_off(1);
    assert_eq!(
        recorded,
        [
            "admin account_deleted success Very Private Bank with=account, accounts=1, transactions=0",
            "admin history_imported success - imported=1, skipped=0",
            "admin statement_imported success Private Depot imported=9, duplicates=0, skipped=0",
        ]
    );
    assert!(!logged_events()
        .iter()
        .any(|event| event.to_string().contains("Private")));
    let deleted: Vec<Value> = logged_events()
        .into_iter()
        .filter(|event| event["action"] == "account_deleted")
        .collect();
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].get("target"), None);
}

#[tokio::test]
async fn the_recovery_key_is_recorded_on_success_and_failure() {
    let (_dir, state) = setup_state();
    let (cookie, recovery) = setup_and_unlock(&state).await;
    change(&state, "POST", "/api/auth/lock", json!({}), &cookie).await;
    let recover = |key: &str| json!({ "recoveryKey": key, "newPassword": "recovered-secret" });
    let wrong = recover("AAAA-BBBB-CCCC-DDDD");
    let uri = "/api/auth/recover";
    let (status, _, _) = json_request(state.clone(), "POST", uri, Some(wrong), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let right = recover(&recovery);
    let (_, _, cookie) = json_request(state.clone(), "POST", uri, Some(right), None).await;
    let recorded = summary(&state, &cookie_header(&cookie.unwrap())).await;
    assert_eq!(
        recorded[2..],
        [
            "unknown recovery_key_used failure - method=recovery_key, reason=invalid_recovery_key",
            "admin ledger_unlocked success - method=recovery_key",
            "admin recovery_key_used success - method=recovery_key",
        ]
    );
}

#[tokio::test]
async fn a_short_new_password_is_no_failed_use_of_a_secret() {
    server_log();
    let address = "198.51.100.51";
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let recover = json!({ "recoveryKey": "AAAA-BBBB-CCCC-DDDD", "newPassword": "x" });
    let status = post_from(&state, address, "/api/auth/recover", recover).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let passwords = json!({ "currentPassword": "wrong-password", "newPassword": "x" });
    let uri = "/api/auth/change-password";
    let (status, body, _) =
        json_request(state.clone(), "POST", uri, Some(passwords), Some(&cookie)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "password_too_short");
    assert_eq!(summary(&state, &cookie).await.len(), 1);
    assert!(!logged_events()
        .iter()
        .any(|event| event["forwarded_for"] == address));
}

#[tokio::test]
async fn the_connection_and_the_forwarded_address_are_kept_apart() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let peer: SocketAddr = "[::ffff:192.0.2.1]:4711".parse().unwrap();
    let request = Request::post("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", "10.0.0.1, 203.0.113.9")
        .extension(ConnectInfo(peer))
        .body(Body::from(json!({ "password": TEST_PASSWORD }).to_string()))
        .unwrap();
    let response = app(state.clone()).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let last = entries(&state, &cookie).await.pop().unwrap();
    assert_eq!(last["client"], "192.0.2.1");
    assert_eq!(last["forwardedFor"], "203.0.113.9");
}

#[tokio::test]
async fn a_broken_audit_log_never_breaks_the_action() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    execute(
        &state.vault,
        "CREATE TRIGGER block_audit BEFORE INSERT ON audit_log
         BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
    );
    create_member(&state, "person-c", &cookie).await;
    let (status, _) = login(&state, Some("person-c"), MEMBER_PASSWORD).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(summary(&state, &cookie).await.len(), 1);
    // The events were kept and follow with the next one.
    execute(&state.vault, "DROP TRIGGER block_audit;");
    login(&state, Some("person-c"), MEMBER_PASSWORD).await;
    let recorded = summary(&state, &cookie).await;
    assert_eq!(recorded.len(), 4);
    assert!(recorded[1].starts_with("admin user_created"));
}

#[tokio::test]
async fn only_administrators_read_the_log_and_page_through_it() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    create_member(&state, "person-d", &cookie).await;
    let (_, member) = login(&state, Some("person-d"), MEMBER_PASSWORD).await;
    let get = |uri: &'static str, cookie: Option<String>| {
        let state = state.clone();
        async move { raw_request(state, "GET", uri, None, cookie.as_deref()).await }
    };
    let uri = "/api/admin/audit";
    assert_eq!(get(uri, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(get(uri, Some(member)).await.0, StatusCode::FORBIDDEN);

    let (status, bytes, headers) = get("/api/admin/audit?limit=2", Some(cookie.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let page: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(page["entries"][0]["action"], "sign_in");
    let before = page["nextBefore"].as_i64().unwrap();
    let uri = format!("/api/admin/audit?before={before}&limit=2");
    let (_, rest, _) = json_request(state.clone(), "GET", &uri, None, Some(&cookie)).await;
    assert_eq!(rest["entries"][0]["action"], "setup_completed");
    assert_eq!(rest["nextBefore"], Value::Null);
}
