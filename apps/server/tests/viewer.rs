//! The read-only role: what a viewer may do, and that everything else is refused.

mod common;

use axum::http::StatusCode;
use common::*;
use kinworth_server::{AppState, VaultState};
use serde_json::{json, Value};

const PASSWORD: &str = "person-a-secret";

/// The router itself, so that a route added later is part of these tests.
const ROUTES: &str = include_str!("../src/routes/mod.rs");

/// Paths that need no session, as the access check lists them. They are the
/// same for everyone.
const PUBLIC: [&str; 9] = [
    "/health",
    "/auth/status",
    "/auth/setup",
    "/auth/login",
    "/auth/oidc/start",
    "/auth/oidc/callback",
    "/auth/recover",
    "/auth/logout",
    "/auth/openbao-unlock",
];

/// Requests other than `GET` that a viewer may send.
const READS_BY_POST: [(&str, &str); 1] = [("POST", "/positions/detail")];

/// Every method and path of the router.
fn routes() -> Vec<(&'static str, &'static str)> {
    let mut found = Vec::new();
    for entry in ROUTES.split(".route(").skip(1) {
        let mut parts = entry.splitn(3, '"');
        let path = parts.nth(1).unwrap();
        let handlers = parts.next().unwrap().split(".layer(").next().unwrap();
        for (method, call) in [
            ("GET", "get("),
            ("POST", "post("),
            ("PUT", "put("),
            ("PATCH", "patch("),
            ("DELETE", "delete("),
        ] {
            let called = handlers.match_indices(call).any(|(at, _)| {
                !handlers[..at].ends_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_')
            });
            if called {
                found.push((method, path));
            }
        }
    }
    found
}

fn uri(path: &str) -> String {
    let path = path
        .replace("{currency}", "CHF")
        .replace("{valid_from}", "2024-01-01")
        .replace("{year}", "2024");
    let segments = path.split('/').map(|segment| {
        if segment.starts_with('{') {
            "1"
        } else {
            segment
        }
    });
    format!("/api{}", segments.collect::<Vec<_>>().join("/"))
}

/// Create a user and sign it in. Returns its cookie.
async fn sign_in_as(state: &AppState, admin: &str, role: &str) -> String {
    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/admin/users",
        Some(json!({
            "username": role,
            "displayName": "Person A",
            "role": role,
            "authMode": "local",
            "password": PASSWORD
        })),
        Some(admin),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "username": role, "password": PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["user"]["role"], role);
    cookie_header(&cookie.unwrap())
}

/// Rows written through the connection that every request uses, apart from the
/// audit log. That only grows in these tests.
fn writes(state: &AppState) -> i64 {
    let ledger = state.vault.ledger().unwrap();
    let conn = ledger.lock().unwrap();
    conn.query_row(
        "SELECT total_changes() - (SELECT count(*) FROM audit_log)",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

/// Give the ledger one record of each kind.
async fn fill_ledger(state: &AppState, admin: &str) {
    for (method, path, body) in [
        (
            "POST",
            "/api/accounts",
            json!({ "name": "Depot", "kind": "broker" }),
        ),
        (
            "POST",
            "/api/accounts",
            json!({ "name": "Savings", "kind": "cash" }),
        ),
        (
            "POST",
            "/api/accounts",
            json!({ "name": "Pension", "kind": "cash", "category": "pillar2" }),
        ),
        (
            "PUT",
            "/api/accounts/Pension/pillar2-entries/2023",
            json!({ "valueChf": "50000" }),
        ),
        (
            "PUT",
            "/api/cash-balances",
            json!({ "accountKey": "Savings", "currency": "CHF", "amount": "100" }),
        ),
        (
            "POST",
            "/api/import/csv",
            json!({ "accountKey": "Depot", "csv": "date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n2024-01-15,Buy,CHF,100,10,1000,,,XX0000000001,1000,CHF,Example ETF\n" }),
        ),
        (
            "POST",
            "/api/crypto",
            json!({ "symbol": "BTC", "quantity": "0.5", "walletLabel": "Wallet" }),
        ),
    ] {
        let (status, answer, _) =
            json_request(state.clone(), method, path, Some(body), Some(admin)).await;
        assert_eq!(status, StatusCode::OK, "{path}: {answer}");
    }
}

#[test]
fn the_router_is_read_completely() {
    let routes = routes();
    assert!(routes.len() > 80, "{}", routes.len());
    for known in [
        ("GET", "/portfolio"),
        ("POST", "/isin-aliases"),
        ("PUT", "/cash-balances"),
        ("PATCH", "/cash-accounts/{id}"),
        ("DELETE", "/isin-aliases/{from_isin}"),
        ("DELETE", "/admin/sso"),
        ("POST", "/admin/openbao/disable"),
    ] {
        assert!(routes.contains(&known), "{known:?}");
    }
}

#[tokio::test]
async fn a_viewer_is_refused_every_request_that_changes_something() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    let viewer = sign_in_as(&state, &admin, "viewer").await;
    let before = writes(&state);
    let mut refused = 0;
    for (method, path) in routes() {
        if method == "GET" || PUBLIC.contains(&path) || READS_BY_POST.contains(&(method, path)) {
            continue;
        }
        let (status, body, _) = json_request(
            state.clone(),
            method,
            &uri(path),
            Some(json!({})),
            Some(&viewer),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {body}");
        assert_eq!(body["code"], "read_only", "{method} {path}");
        refused += 1;
    }
    assert!(refused > 45, "{refused}");
    assert_eq!(writes(&state), before);
    assert_eq!(state.vault.status().state, VaultState::Unlocked);

    // The gate names what is allowed, so a method nobody has written yet is refused too.
    for method in ["POST", "OPTIONS"] {
        let (status, body, _) =
            json_request(state.clone(), method, "/api/portfolio", None, Some(&viewer)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method}");
        assert_eq!(body["code"], "read_only", "{method}");
    }
}

#[tokio::test]
async fn a_viewer_reads_everything_except_the_administration() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    fill_ledger(&state, &admin).await;
    let viewer = sign_in_as(&state, &admin, "viewer").await;
    let before = writes(&state);
    let mut paths: Vec<String> = routes()
        .into_iter()
        .filter(|(method, path)| *method == "GET" && !path.starts_with("/auth/oidc/"))
        .map(|(_, path)| uri(path))
        .collect();
    paths.extend(
        [
            "/api/accounts/Pension/pillar2-entries",
            "/api/accounts/Depot/delete-preview",
            "/api/portfolio?accountKey=Depot",
            "/api/history/wealth?ownerId=1",
            "/api/history/depots?range=MAX",
            "/api/positions/detail?kind=security&accountKey=Depot&instrument=XX0000000001",
        ]
        .map(str::to_string),
    );
    for path in paths {
        for method in ["GET", "HEAD"] {
            let (status, body, _) =
                json_request(state.clone(), method, &path, None, Some(&viewer)).await;
            if path.starts_with("/api/admin/") {
                assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
                if method == "GET" {
                    assert_eq!(body["code"], "forbidden", "{path}");
                }
            } else {
                assert_ne!(status, StatusCode::FORBIDDEN, "{path}: {body}");
            }
        }
    }
    assert_eq!(writes(&state), before, "a GET wrote to the ledger");

    let (status, detail, _) = json_request(
        state.clone(),
        "POST",
        "/api/positions/detail",
        Some(json!({ "kind": "security", "accountKey": "Depot", "instrument": "XX0000000001" })),
        Some(&viewer),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(writes(&state), before);
}

#[tokio::test]
async fn a_viewer_signs_out_without_ending_other_sessions() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    let viewer = sign_in_as(&state, &admin, "viewer").await;
    for (path, body) in [
        ("/api/auth/lock", None),
        (
            "/api/auth/change-password",
            Some(json!({ "currentPassword": TEST_PASSWORD, "newPassword": "another-secret" })),
        ),
    ] {
        let (status, answer, _) =
            json_request(state.clone(), "POST", path, body, Some(&viewer)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(answer["code"], "read_only");
    }

    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&viewer),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let portfolio = |cookie: String| {
        let state = state.clone();
        async move {
            json_request(state, "GET", "/api/portfolio", None, Some(&cookie))
                .await
                .0
        }
    };
    assert_eq!(portfolio(viewer).await, StatusCode::UNAUTHORIZED);
    assert_eq!(portfolio(admin).await, StatusCode::OK);
}

#[tokio::test]
async fn a_changed_role_counts_at_the_next_request() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    let member = sign_in_as(&state, &admin, "member").await;
    let save = || async {
        json_request(
            state.clone(),
            "PUT",
            "/api/projection/horizon",
            Some(json!({ "horizonYears": 8 })),
            Some(&member),
        )
        .await
    };
    assert_eq!(save().await.0, StatusCode::OK);

    let (_, users, _) =
        json_request(state.clone(), "GET", "/api/admin/users", None, Some(&admin)).await;
    let id_of = |role: &str| -> Value {
        let rows = users["users"].as_array().unwrap();
        rows.iter().find(|row| row["role"] == role).unwrap()["id"].clone()
    };
    let set_role = |id: Value, role: &'static str| {
        let (state, admin) = (state.clone(), admin.clone());
        async move {
            let path = format!("/api/admin/users/{}", id.as_str().unwrap());
            let body = json!({ "role": role });
            json_request(state, "PATCH", &path, Some(body), Some(&admin)).await
        }
    };
    let (status, changed, _) = set_role(id_of("member"), "viewer").await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["role"], "viewer");
    let (status, body, _) = save().await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "read_only");

    // The last administrator cannot become a viewer.
    let (status, body, _) = set_role(id_of("admin"), "viewer").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "last_admin");
}
