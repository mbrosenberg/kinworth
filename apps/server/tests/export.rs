//! The CSV downloads: who gets them, and how they are sent.

mod common;

use axum::http::{header, StatusCode};
use common::*;
use serde_json::json;

const DEPOT: &str = "date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n2024-01-15,Buy,CHF,100,10,1000,,,XX0000000001,1000,CHF,Example ETF\n";

#[tokio::test]
async fn every_role_downloads_the_ledger_and_nobody_else_does() {
    let (_dir, state) = setup_state();
    let admin = setup_admin(&state).await;
    for (method, path, body) in [
        (
            "POST",
            "/api/accounts",
            json!({ "name": "Depot", "kind": "broker" }),
        ),
        (
            "POST",
            "/api/import/csv",
            json!({ "accountKey": "Depot", "csv": DEPOT }),
        ),
    ] {
        let (status, answer, _) =
            json_request(state.clone(), method, path, Some(body), Some(&admin)).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }
    let mut cookies = vec![admin.clone()];
    for role in ["member", "viewer"] {
        let password = "person-a-secret";
        let user = json!({
            "username": role, "displayName": "Person A", "role": role,
            "authMode": "local", "password": password
        });
        let created = json_request(
            state.clone(),
            "POST",
            "/api/admin/users",
            Some(user),
            Some(&admin),
        )
        .await;
        assert_eq!(created.0, StatusCode::CREATED, "{}", created.1);
        let login = json!({ "username": role, "password": password });
        let (_, _, cookie) =
            json_request(state.clone(), "POST", "/api/auth/login", Some(login), None).await;
        cookies.push(cookie_header(&cookie.unwrap()));
    }

    for (path, name) in [
        (
            "/api/export/transactions?accountKey=Depot",
            "transactions-depot-joint",
        ),
        ("/api/export/holdings", "holdings"),
        ("/api/export/cash", "cash"),
        ("/api/export/net-worth", "net-worth"),
        ("/api/export/cash-flow", "cash-flow"),
        ("/api/export/other-assets", "other-assets"),
        ("/api/export/planning", "planning"),
        ("/api/export/allocation", "allocation"),
    ] {
        for cookie in &cookies {
            let (status, body, headers) =
                raw_request(state.clone(), "GET", path, None, Some(cookie)).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert!(body.starts_with("\u{feff}".as_bytes()), "{path}");
            assert_eq!(headers[header::CACHE_CONTROL], "no-store", "{path}");
            assert_eq!(headers[header::CONTENT_TYPE], "text/csv; charset=utf-8");
            let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
            let date = disposition
                .strip_prefix(&format!("attachment; filename=\"kinworth-{name}-"))
                .and_then(|rest| rest.strip_suffix(".csv\""))
                .unwrap_or_else(|| panic!("{disposition}"));
            assert!(
                chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok(),
                "{date}"
            );
            if name.starts_with("transactions") {
                assert_eq!(
                    std::str::from_utf8(&body[3..]).unwrap(),
                    DEPOT,
                    "the file is what the import reads"
                );
            }
        }
        let (status, answer, _) = json_request(state.clone(), "GET", path, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(answer["code"], "unauthorized");
    }

    for (path, code) in [
        ("/api/export/users", "unknown_export"),
        (
            "/api/export/transactions?accountKey=nobody",
            "unknown_account",
        ),
    ] {
        let (status, answer, _) =
            json_request(state.clone(), "GET", path, None, Some(&admin)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(answer["code"], code);
    }

    let (status, _, _) =
        json_request(state.clone(), "POST", "/api/auth/lock", None, Some(&admin)).await;
    assert!(status.is_success());
    let (status, _, _) = json_request(state, "GET", "/api/export/cash", None, Some(&admin)).await;
    assert_eq!(status, StatusCode::LOCKED);
}
