//! Sessions, passwords, and the gate in front of the API.

mod common;

use std::sync::mpsc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use common::{
    cookie_header, execute, json_request, member_session, setup_admin, setup_and_unlock,
    setup_state, started_in, TEST_PASSWORD,
};
use kinworth_core::{AppSettings, OidcClientSettings};
use kinworth_server::{app, AppState, OidcConfig};
use serde_json::{json, Value};
use tower::ServiceExt;

/// Send a request and hang up while the server is still working on it.
async fn hang_up(state: &AppState, uri: &str, body: Value, cookie: Option<&str>) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let request = builder.body(Body::from(body.to_string())).unwrap();
    let answer = app(state.clone()).oneshot(request);
    let answered = tokio::time::timeout(Duration::from_millis(1), answer).await;
    assert!(answered.is_err(), "{uri} answered before the client left");
}

/// Wait for work that goes on without its client.
async fn eventually(mut done: impl FnMut() -> bool) {
    for _ in 0..600 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the server did not finish the work");
}

async fn login(state: &AppState, body: Value) -> (StatusCode, Value, Option<String>) {
    json_request(state.clone(), "POST", "/api/auth/login", Some(body), None).await
}

/// Value of a session cookie.
fn token(cookie: &str) -> &str {
    cookie.split_once('=').unwrap().1
}

#[tokio::test]
async fn a_password_change_ends_the_other_sessions_without_its_client() {
    let (_dir, state) = setup_state();
    let own = setup_admin(&state).await;
    let (status, body, stolen) = login(&state, json!({ "password": TEST_PASSWORD })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let stolen = cookie_header(&stolen.unwrap());

    let change = json!({ "currentPassword": TEST_PASSWORD, "newPassword": "another-secret" });
    hang_up(&state, "/api/auth/change-password", change, Some(&own)).await;
    eventually(|| !state.sessions.contains(token(&stolen))).await;
    assert!(state.sessions.contains(token(&own)));
}

#[tokio::test]
async fn a_recovery_finishes_without_its_client() {
    let (_dir, state) = setup_state();
    let (cookie, recovery) = setup_and_unlock(&state).await;
    state.vault.lock().unwrap();

    let recover = json!({ "recoveryKey": recovery, "newPassword": "another-secret" });
    hang_up(&state, "/api/auth/recover", recover, None).await;
    eventually(|| !state.sessions.contains(token(&cookie))).await;
    assert!(state.vault.is_unlocked());
}

#[tokio::test]
async fn a_setup_creates_the_administrator_without_its_client() {
    let (_dir, state) = setup_state();
    let setup = json!({ "setupCode": state.vault.setup_code(), "password": TEST_PASSWORD });
    hang_up(&state, "/api/auth/setup", setup, None).await;
    eventually(|| {
        state.vault.ledger().is_ok_and(|ledger| {
            let conn = ledger.lock().unwrap();
            kinworth_core::has_password_admin(&conn).unwrap()
        })
    })
    .await;
    let (status, body, _) = login(
        &state,
        json!({ "username": "admin", "password": TEST_PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// Send a request the way a browser does for a page. Returns the status.
async fn from_page(
    state: &AppState,
    method: &str,
    uri: &str,
    cookie: &str,
    headers: &[(&str, &str)],
) -> StatusCode {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "kinworth.example.com")
        .header(header::CONTENT_TYPE, "text/plain")
        .header(header::COOKIE, cookie);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let body = Body::from("date,total_net_worth\n2025-01-31,1000\n");
    let request = builder.body(body).unwrap();
    app(state.clone()).oneshot(request).await.unwrap().status()
}

#[tokio::test]
async fn a_page_from_another_address_cannot_change_anything() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let elsewhere: [&[(&str, &str)]; 7] = [
        &[("sec-fetch-site", "same-site")],
        &[("sec-fetch-site", "cross-site")],
        // The browser is sure, whatever the proxy made of the host.
        &[
            ("sec-fetch-site", "same-site"),
            ("origin", "https://kinworth.example.com"),
        ],
        &[("origin", "https://other.example.com")],
        &[("origin", "http://kinworth.example.com:3000")],
        &[("origin", "https://kinworth.example.com.example.org")],
        &[("origin", "null")],
    ];
    for headers in elsewhere {
        // The second one is public, so the gate has to come before the sign-in.
        for uri in ["/api/history/import", "/api/auth/logout", "/api/auth/lock"] {
            let status = from_page(&state, "POST", uri, &cookie, headers).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{uri} {headers:?}");
        }
        let status = from_page(&state, "GET", "/api/history", &cookie, headers).await;
        assert_eq!(status, StatusCode::OK, "{headers:?}");
    }
    assert!(state.vault.is_unlocked());
    assert!(state.sessions.contains(token(&cookie)));

    let own: [&[(&str, &str)]; 6] = [
        &[],
        &[("sec-fetch-site", "same-origin")],
        &[("sec-fetch-site", "none")],
        // A proxy that does not pass on the host.
        &[
            ("sec-fetch-site", "same-origin"),
            ("origin", "https://proxy.example.com"),
        ],
        &[("origin", "https://kinworth.example.com")],
        &[("origin", "http://kinworth.example.com:80")],
    ];
    for headers in own {
        let status = from_page(&state, "POST", "/api/history/import", &cookie, headers).await;
        assert_eq!(status, StatusCode::OK, "{headers:?}");
    }
}

/// Store an identity provider and a setting of its own, as the settings page does.
fn save_provider(state: &AppState, issuer: &str) {
    let ledger = state.vault.ledger().unwrap();
    let conn = ledger.lock().unwrap();
    let provider = OidcClientSettings {
        issuer_url: issuer.to_string(),
        client_id: "kinworth".to_string(),
        client_secret: "client-secret".to_string(),
        admin_groups: vec!["admins".to_string()],
        ..OidcClientSettings::default()
    };
    kinworth_core::save_oidc_client(&conn, Some(&provider), true, "Example IdP").unwrap();
    let settings = AppSettings {
        oidc_enabled: true,
        oidc_provider_name: "Example IdP".to_string(),
        refresh_interval_hours: 7,
        snapshot_enabled: true,
        snapshot_time: "22:30".to_string(),
        snapshot_tz: "Europe/Zurich".to_string(),
    };
    kinworth_core::save_app_settings(&conn, &settings).unwrap();
}

#[tokio::test]
async fn an_unlock_loads_the_settings_whatever_the_user_named_admin_is() {
    let (dir, state) = setup_state();
    setup_admin(&state).await;
    save_provider(&state, "https://idp.example.com");
    execute(
        &state.vault,
        "UPDATE users SET auth_mode = 'oidc', password_hash = NULL, oidc_subject = 'sub-a'",
    );
    drop(state);

    let state = started_in(dir.path());
    let (status, body, _) = login(&state, json!({ "password": TEST_PASSWORD })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["oidcEnabled"], true);
    assert_eq!(state.refresh_interval_hours(), 7);
    execute(
        &state.vault,
        "UPDATE users SET auth_mode = 'local';
         CREATE TRIGGER no_password BEFORE UPDATE OF password_hash ON users
         BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
    );
    drop(state);

    // Even if the user cannot be prepared at all.
    let state = started_in(dir.path());
    let (status, body, _) = login(&state, json!({ "password": TEST_PASSWORD })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["oidcEnabled"], true);
    assert_eq!(state.refresh_interval_hours(), 7);
}

#[tokio::test]
async fn links_do_not_survive_a_change_between_environment_and_settings() {
    let (dir, state) = setup_state();
    setup_admin(&state).await;
    save_provider(&state, "https://b.example.com");
    drop(state);
    let subject = |state: &AppState| {
        let ledger = state.vault.ledger().unwrap();
        let conn = ledger.lock().unwrap();
        let admin = kinworth_core::find_user_by_username(&conn, "admin").unwrap();
        admin.unwrap().oidc_subject
    };
    let link = "UPDATE users SET auth_mode = 'both', oidc_subject = 'sub-a'";

    // The provider from the settings alone keeps its links.
    let state = started_in(dir.path());
    login(&state, json!({ "password": TEST_PASSWORD })).await;
    execute(&state.vault, link);
    let stored = state.runtime.lock().unwrap().oidc_client.clone().unwrap();
    drop(state);
    let mut state = started_in(dir.path());
    state.oidc_env = Some(OidcConfig {
        issuer_url: "https://a.example.com".to_string(),
        ..stored
    });
    state
        .vault
        .unlock_with_password(TEST_PASSWORD, "UTC")
        .unwrap();
    assert_eq!(subject(&state).as_deref(), Some("sub-a"));
    state.vault.lock().unwrap();

    login(&state, json!({ "password": TEST_PASSWORD })).await;
    assert_eq!(subject(&state), None);
    execute(&state.vault, link);
    drop(state);

    let state = started_in(dir.path());
    login(&state, json!({ "password": TEST_PASSWORD })).await;
    assert_eq!(subject(&state), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_request_that_waits_for_the_ledger_does_not_stop_the_others() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let ledger = state.vault.ledger().unwrap();
    let get = |uri: &'static str, cookie: Option<String>| {
        let state = state.clone();
        tokio::spawn(async move {
            let answer = json_request(state, "GET", uri, None, cookie.as_deref()).await;
            answer.0
        })
    };
    let (locked, is_locked) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let busy = std::thread::spawn(move || {
        let _conn = ledger.lock().unwrap();
        locked.send(()).unwrap();
        released.recv().unwrap();
    });
    is_locked.recv().unwrap();
    let waiting: Vec<_> = (0..3)
        .map(|_| get("/api/portfolio", Some(cookie.clone())))
        .collect();
    let health = tokio::time::timeout(Duration::from_secs(20), get("/api/health", None)).await;
    release.send(()).unwrap();
    busy.join().unwrap();
    assert_eq!(health.expect("the server answers").unwrap(), StatusCode::OK);
    for request in waiting {
        assert_eq!(request.await.unwrap(), StatusCode::OK);
    }
}

#[tokio::test]
async fn the_gate_knows_the_public_and_the_admin_routes() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    let (_, member) = member_session(&state, &admin).await;
    let send = |method, uri, cookie| json_request(state.clone(), method, uri, None, cookie);

    for (method, uri) in [
        ("GET", "/api/health"),
        ("GET", "/api/auth/status"),
        ("POST", "/api/auth/setup"),
        ("POST", "/api/auth/login"),
        ("GET", "/api/auth/oidc/start"),
        ("GET", "/api/auth/oidc/callback"),
        ("POST", "/api/auth/recover"),
        ("POST", "/api/auth/logout"),
        ("POST", "/api/auth/openbao-unlock"),
    ] {
        let (status, body, _) = send(method, uri, None).await;
        assert_ne!(status, StatusCode::UNAUTHORIZED, "{uri}: {body}");
    }
    for uri in ["/api/admin/users", "/api/admin/settings", "/api/portfolio"] {
        let (status, _, _) = send("GET", uri, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
    }
    for uri in ["/api/admin/users", "/api/admin/settings"] {
        let (status, body, _) = send("GET", uri, Some(member.as_str())).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(body["code"], "forbidden");
        let (status, _, _) = send("GET", uri, Some(admin.as_str())).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
    }
}
