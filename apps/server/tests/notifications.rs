//! Receiver of the notifications: storing, testing, and keeping its token.

mod common;

use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::Router;
use kinworth_server::AppState;
use serde_json::{json, Value};
use tokio::net::TcpListener;

use common::{json_request, member_session, setup_admin, setup_state};

const PATH: &str = "/api/admin/notifications";
const TEST_PATH: &str = "/api/admin/notifications/test";

async fn send(
    state: &AppState,
    method: &str,
    path: &str,
    body: Value,
    cookie: &str,
) -> (StatusCode, Value) {
    let body = (method != "GET").then_some(body);
    let (status, view, _) = json_request(state.clone(), method, path, body, Some(cookie)).await;
    (status, view)
}

/// A receiver that notes the authorization of every request and wants `Bearer good`.
async fn start_receiver() -> (String, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let router = Router::new().route(
        "/{topic}",
        post(move |headers: HeaderMap| async move {
            let token = headers
                .get("authorization")
                .map(|value| value.to_str().unwrap().to_string())
                .unwrap_or_default();
            log.lock().unwrap().push(token.clone());
            if token == "Bearer good" {
                StatusCode::OK
            } else {
                StatusCode::FORBIDDEN
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (address, seen)
}

#[tokio::test]
async fn the_token_is_kept_but_never_shown_or_sent_to_another_address() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let (address, seen) = start_receiver().await;
    let topic = format!("{address}/kinworth");
    let (_, empty) = send(&state, "GET", PATH, Value::Null, &cookie).await;
    assert_eq!(
        empty,
        json!({ "enabled": false, "kind": "ntfy", "address": "", "hasToken": false, "failing": false })
    );

    let receiver = json!({ "enabled": true, "kind": "ntfy", "address": topic, "token": "good" });
    let (status, saved) = send(&state, "PUT", PATH, receiver, &cookie).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["hasToken"], true);
    assert!(!saved.to_string().contains("good"), "{saved}");

    // The stored token goes along, but only to its own address.
    let same = json!({ "kind": "ntfy", "address": topic });
    let (_, tested) = send(&state, "POST", TEST_PATH, same, &cookie).await;
    assert_eq!(tested, json!({ "ok": true, "status": "sent" }));
    let moved = json!({ "enabled": true, "kind": "ntfy", "address": format!("{address}/other") });
    for (method, path) in [("POST", TEST_PATH), ("PUT", PATH)] {
        let (status, body) = send(&state, method, path, moved.clone(), &cookie).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "notification_token_missing");
    }
    assert_eq!(*seen.lock().unwrap(), ["Bearer good"]);

    let without = json!({ "kind": "ntfy", "address": format!("{address}/other"), "token": "" });
    let (_, tested) = send(&state, "POST", TEST_PATH, without, &cookie).await;
    assert_eq!(
        tested,
        json!({ "ok": false, "status": "rejected", "httpStatus": 403 })
    );
    assert_eq!(*seen.lock().unwrap(), ["Bearer good", ""]);

    let nothing = json!({ "enabled": false, "kind": "ntfy", "address": "" });
    let (_, removed) = send(&state, "PUT", PATH, nothing, &cookie).await;
    assert_eq!(removed["address"], "");
    assert_eq!(removed["hasToken"], false);
}

#[tokio::test]
async fn unusable_receivers_are_refused() {
    let (_dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    for (kind, address, code) in [
        ("ntfy", "", "notification_address_invalid"),
        (
            "ntfy",
            "ntfy.example.com/topic",
            "notification_address_invalid",
        ),
        (
            "webhook",
            "ftp://example.com/x",
            "notification_address_invalid",
        ),
        (
            "webhook",
            "https://user:pass@example.com/x",
            "notification_address_invalid",
        ),
        (
            "webhook",
            "https://example.com/a b",
            "notification_address_invalid",
        ),
        (
            "ntfy",
            "https://ntfy.example.com/",
            "notification_topic_missing",
        ),
    ] {
        let body = json!({ "enabled": true, "kind": kind, "address": address });
        let (status, answer) = send(&state, "PUT", PATH, body, &cookie).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{address}");
        assert_eq!(answer["code"], code, "{address}");
    }
    let body = json!({
        "enabled": true, "kind": "webhook", "address": "https://example.com/x", "token": "a\r\nb"
    });
    let (_, answer) = send(&state, "PUT", PATH, body, &cookie).await;
    assert_eq!(answer["code"], "notification_token_invalid");

    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/x", closed.local_addr().unwrap());
    drop(closed);
    let body = json!({ "kind": "webhook", "address": address });
    let (_, answer) = send(&state, "POST", TEST_PATH, body, &cookie).await;
    assert_eq!(answer, json!({ "ok": false, "status": "unreachable" }));
}

#[tokio::test]
async fn members_do_not_reach_the_receiver() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    let (_, member) = member_session(&state, &admin).await;
    let body = json!({ "kind": "webhook", "address": "https://example.com/x" });
    for (method, path) in [("GET", PATH), ("PUT", PATH), ("POST", TEST_PATH)] {
        let (status, _) = send(&state, method, path, body.clone(), &member).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
}
