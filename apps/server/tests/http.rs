//! HTTP integration tests against a temporary SQLite ledger.

mod common;

use std::path::PathBuf;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use common::*;
use http_body_util::BodyExt;
use kinworth_server::{app, AppState};
use serde_json::{json, Value};
use tower::ServiceExt;

fn fixture_csv() -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/kinworth-core/tests/fixtures/synthetic_depot.csv"),
    )
    .unwrap()
}

#[tokio::test]
async fn health_reports_setup_before_a_password_exists() {
    let (_dir, state) = setup_state();
    let (status, body, _) = json_request(state, "GET", "/api/health", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], true);
    assert_eq!(body["state"], "needs_setup");
    assert_eq!(body["authenticated"], false);
}

#[tokio::test]
async fn auth_gate_blocks_portfolio_until_login() {
    let (_dir, state) = setup_state();
    let (_cookie, _) = setup_and_unlock(&state).await;
    state.vault.lock().unwrap();
    state.sessions.clear_all();

    let (status, body, _) = json_request(state.clone(), "GET", "/api/health", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "locked");
    assert_eq!(body["authenticated"], false);

    let (status, body, _) = json_request(state.clone(), "GET", "/api/portfolio", None, None).await;
    assert_eq!(status, StatusCode::LOCKED);
    assert_eq!(body["code"], "locked");

    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": "wrong-password" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "invalid_password");

    let (status, body, set_cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["authenticated"], true);
    let set_cookie = set_cookie.expect("session cookie");
    assert!(set_cookie.contains("HttpOnly"));
    let cookie = cookie_header(&set_cookie);
    assert!(cookie.starts_with("kinworth_session="));

    let (status, body, _) =
        json_request(state.clone(), "GET", "/api/portfolio", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["headline"]["baseCurrency"], "CHF");

    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, _) = json_request(state, "GET", "/api/portfolio", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_rate_limit_blocks_repeated_failures() {
    let (_dir, state) = setup_state();
    let _ = setup_and_unlock(&state).await;
    state.vault.lock().unwrap();
    state.sessions.clear_all();
    for _ in 0..4 {
        let (status, body, _) = json_request(
            state.clone(),
            "POST",
            "/api/auth/login",
            Some(json!({ "password": "wrong-password" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["code"], "invalid_password");
    }
    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": "wrong-password" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["code"], "too_many_attempts");
    let (status, body, _) = json_request(
        state,
        "POST",
        "/api/auth/login",
        Some(json!({ "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["code"], "too_many_attempts");
}

fn transaction_count(dir: &tempfile::TempDir) -> usize {
    let conn = kinworth_core::open_path(&dir.path().join("ledger.db")).unwrap();
    kinworth_core::list_transactions(&conn).unwrap().len()
}

#[tokio::test]
async fn csv_preview_is_read_only_and_matches_the_following_import() {
    let (dir, state) = insecure_state();
    let csv = fixture_csv();
    let before = transaction_count(&dir);

    let (status, preview, _) = json_request(
        state.clone(),
        "POST",
        "/api/import/preview",
        Some(json!({
            "accountKey": "Freies",
            "csv": csv,
            "filename": "sample.csv"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["brokerProfile"], "Kinworth CSV");
    assert_eq!(preview["accountName"], "Freies");
    assert_eq!(preview["newRows"], 9);
    assert_eq!(preview["duplicateRows"], 0);
    assert_eq!(preview["skippedRows"], 0);
    assert_eq!(preview["totalRows"], 9);
    assert_eq!(preview["dateFrom"], "2024-01-02");
    assert_eq!(preview["dateTo"], "2024-06-01");
    assert!(preview["sampleNewRows"].as_array().unwrap().len() <= 5);
    assert_eq!(transaction_count(&dir), before);

    let (status, report, _) = json_request(
        state.clone(),
        "POST",
        "/api/import/csv",
        Some(json!({
            "accountKey": "Freies",
            "csv": csv,
            "filename": "sample.csv"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(report["inserted"], preview["newRows"]);
    assert_eq!(transaction_count(&dir), before + 9);

    let after_import = transaction_count(&dir);
    let (status, again, _) = json_request(
        state.clone(),
        "POST",
        "/api/import/preview",
        Some(json!({
            "accountKey": "Freies",
            "csv": csv,
            "filename": "sample.csv"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["newRows"], 0);
    assert_eq!(again["duplicateRows"], 9);
    assert_eq!(transaction_count(&dir), after_import);
}

#[tokio::test]
async fn csv_import_cash_crypto_and_valuation_over_http() {
    let (dir, state) = insecure_state();
    let csv = fixture_csv();
    let (status, report, _) = json_request(
        state.clone(),
        "POST",
        "/api/import/csv",
        Some(json!({
            "accountKey": "Freies",
            "csv": csv,
            "filename": "sample.csv"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(report["inserted"].as_u64().unwrap() > 0);
    assert_eq!(report["accountKey"], "Freies");

    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        "/api/cash-accounts",
        Some(json!({ "name": "Joint Savings" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["key"], "Joint Savings");

    let (status, renamed, _) = json_request(
        state.clone(),
        "PATCH",
        "/api/cash-accounts/Joint%20Savings",
        Some(json!({ "name": "Travel Account" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["key"], "Travel Account");

    let (status, cash, _) = json_request(
        state.clone(),
        "PUT",
        "/api/cash-balances",
        Some(json!({
            "accountKey": "Travel Account",
            "currency": "CHF",
            "amount": "200"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cash["amount"], "200");

    let (status, holding, _) = json_request(
        state.clone(),
        "POST",
        "/api/crypto",
        Some(json!({
            "symbol": "BTC",
            "quantity": "0.1",
            "avgBuyPrice": "40000",
            "costCurrency": "USD"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(holding["symbol"], "BTC");
    let crypto_id = holding["id"].as_i64().unwrap();

    let (status, listed, _) = json_request(state.clone(), "GET", "/api/crypto", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed.as_array().unwrap().len(), 1);

    let (status, updated, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/crypto/{crypto_id}"),
        Some(json!({
            "symbol": "BTC",
            "quantity": "0.2",
            "avgBuyPrice": "40000",
            "costCurrency": "USD",
            "walletLabel": "Vault"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["quantity"], "0.2");
    assert_eq!(updated["walletLabel"], "Vault");

    for payload in [
        json!({
            "isin": "IE00SYNTH001",
            "date": "2024-06-01",
            "price": "10",
            "currency": "CHF"
        }),
        json!({
            "isin": "IE00SYNTH002",
            "date": "2024-06-01",
            "price": "10",
            "currency": "CHF"
        }),
        json!({
            "symbol": "BTC",
            "date": "2024-06-01",
            "price": "50000",
            "currency": "USD"
        }),
    ] {
        let (status, _, _) = json_request(
            state.clone(),
            "PUT",
            "/api/prices/manual",
            Some(payload),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    {
        let conn = kinworth_core::open_path(&dir.path().join("ledger.db")).unwrap();
        kinworth_core::set_manual_fx_rate(
            &conn,
            "USD",
            "CHF",
            "2024-06-01",
            "0.90".parse().unwrap(),
            None,
        )
        .unwrap();
    }

    let (status, dashboard, _) =
        json_request(state.clone(), "GET", "/api/portfolio", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(dashboard["headline"]["baseCurrency"], "CHF");
    assert!(dashboard["headline"]["marketValue"].is_string());
    assert!(dashboard["unpricedOpenCount"].is_number());
    assert!(dashboard["unpricedPositionCount"].is_number());
    assert!(dashboard["missingPriceCount"].is_number());
    assert!(dashboard["missingFxCount"].is_number());
    assert!(dashboard["holdings"].as_array().unwrap().len() >= 2);
    assert_eq!(dashboard["crypto"].as_array().unwrap().len(), 1);
    assert!(dashboard["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .any(|account| account["key"] == "Travel Account"));

    let (status, detail, _) = json_request(
        state.clone(),
        "GET",
        "/api/positions/detail?kind=security&accountKey=Freies&instrument=IE00SYNTH001",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["instrument"], "IE00SYNTH001");

    let (status, listing, _) = json_request(
        state.clone(),
        "PUT",
        "/api/instruments/ticker",
        Some(json!({
            "isin": "IE00SYNTH001",
            "symbol": "SAMP",
            "exchange": "SW",
            "currency": "CHF"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listing["symbol"], "SAMP");
    assert_eq!(listing["source"], "manual");

    let (status, snapshot, _) =
        json_request(state.clone(), "POST", "/api/history/snapshot", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(snapshot["totalNetWorth"].is_string());

    let (status, history, _) = json_request(state.clone(), "GET", "/api/history", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history.as_array().unwrap().len(), 1);

    let (status, _, _) = json_request(
        state.clone(),
        "DELETE",
        &format!("/api/crypto/{crypto_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, _) = json_request(
        state,
        "DELETE",
        "/api/cash-accounts/Travel%20Account",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn family_members_and_manual_items_over_http() {
    let (_dir, state) = insecure_state();
    let (status, members, _) =
        json_request(state.clone(), "GET", "/api/family-members", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let members = members.as_array().unwrap();
    assert_eq!(members.len(), 3);
    assert_eq!(members[0]["name"], "Person A");
    assert_eq!(members[1]["name"], "Person B");
    assert_eq!(members[2]["name"], "Joint");
    let person_a = members[0]["id"].as_i64().unwrap();

    let (status, renamed, _) = json_request(
        state.clone(),
        "PATCH",
        &format!("/api/family-members/{person_a}"),
        Some(json!({ "name": "Household lead" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["name"], "Household lead");

    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        "/api/accounts",
        Some(json!({
            "name": "Household brokerage",
            "kind": "broker",
            "category": "free_assets",
            "ownerId": person_a
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let account_key = created["key"].as_str().unwrap().to_string();

    let (status, _, _) = json_request(
        state.clone(),
        "PUT",
        "/api/accounts/owner",
        Some(json!({ "accountKey": account_key, "ownerId": person_a })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, pension, _) = json_request(
        state.clone(),
        "POST",
        "/api/manual-items",
        Some(json!({
            "name": "Sample Pension (Pillar 2)",
            "category": "pillar2",
            "amount": "5000",
            "currency": "CHF",
            "ownerId": person_a
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(pension["name"], "Sample Pension (Pillar 2)");

    let (status, mortgage, _) = json_request(
        state.clone(),
        "POST",
        "/api/manual-items",
        Some(json!({
            "name": "Sample Mortgage",
            "category": "mortgage",
            "amount": "2000",
            "currency": "CHF"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(mortgage["isLiability"], true);

    let (status, dashboard, _) =
        json_request(state.clone(), "GET", "/api/portfolio", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(dashboard["headline"]["manualAssetsTotal"], "5000");
    assert_eq!(dashboard["headline"]["liabilitiesTotal"], "2000");
    assert_eq!(dashboard["manuals"].as_array().unwrap().len(), 2);
    assert!(dashboard["owners"].as_array().unwrap().len() >= 3);

    let pension_id = pension["id"].as_i64().unwrap();
    let (status, detail, _) = json_request(
        state.clone(),
        "GET",
        &format!("/api/positions/detail?kind=manual&accountKey=manual:{pension_id}&instrument={pension_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["kind"], "manual");
    assert_eq!(detail["editable"], true);

    let (status, _, _) = json_request(
        state,
        "DELETE",
        &format!("/api/manual-items/{pension_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn accounts_can_be_created_and_edited_over_http() {
    let (_dir, state) = insecure_state();
    let (status, members, _) =
        json_request(state.clone(), "GET", "/api/family-members", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let person_a = members.as_array().unwrap()[0]["id"].as_i64().unwrap();

    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        "/api/accounts",
        Some(json!({
            "name": "Person A brokerage",
            "kind": "broker",
            "category": "free_assets",
            "ownerId": person_a,
            "institution": "Broker Beta"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["name"], "Person A brokerage");
    assert_eq!(created["institution"], "Broker Beta");
    assert_eq!(created["ownerId"], person_a);
    let key = created["key"].as_str().unwrap().to_string();

    let (status, updated, _) = json_request(
        state.clone(),
        "PATCH",
        &format!("/api/accounts/{}", key.replace(' ', "%20")),
        Some(json!({
            "displayName": "Person A free assets",
            "category": "pillar3a",
            "ownerId": person_a,
            "institution": "Bank Alpha"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "Person A free assets");
    assert_eq!(updated["category"], "pillar3a");
    assert_eq!(updated["institution"], "Bank Alpha");

    let (status, listed, _) = json_request(state.clone(), "GET", "/api/accounts", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(listed
        .as_array()
        .unwrap()
        .iter()
        .any(|account| account["key"] == key && account["institution"] == "Bank Alpha"));

    let csv = fixture_csv();
    let (status, report, _) = json_request(
        state,
        "POST",
        "/api/import/csv",
        Some(json!({
            "accountKey": key,
            "csv": csv,
            "filename": "sample.csv"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(report["accountKey"], key);
    assert!(report["inserted"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn cashflow_incomes_and_expenses_over_http() {
    let (_dir, state) = insecure_state();
    let (status, members, _) =
        json_request(state.clone(), "GET", "/api/family-members", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let members = members.as_array().unwrap();
    let person_a = members[0]["id"].as_i64().unwrap();
    let person_b = members[1]["id"].as_i64().unwrap();
    let joint = members[2]["id"].as_i64().unwrap();

    let (status, income, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/cashflow/incomes/{person_a}"),
        Some(json!({
            "monthlyGross": "8500",
            "monthlyNet": "6800",
            "salaryMonths": 13,
            "annualBonusGross": "4000",
            "annualBonusNet": "3200",
            "currency": "CHF"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(income["salaryMonths"], 13);

    let (status, _, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/cashflow/incomes/{person_b}"),
        Some(json!({
            "monthlyGross": "6200",
            "monthlyNet": "5100",
            "salaryMonths": 12,
            "annualBonusGross": "1500",
            "annualBonusNet": "1200",
            "currency": "CHF"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, rent, _) = json_request(
        state.clone(),
        "POST",
        "/api/cashflow/expenses",
        Some(json!({
            "name": "Rent",
            "category": "housing",
            "amount": "2400",
            "currency": "CHF",
            "frequency": "monthly",
            "ownerId": joint
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rent["monthlyBase"], "2400");

    let (status, transit, _) = json_request(
        state.clone(),
        "POST",
        "/api/cashflow/expenses",
        Some(json!({
            "name": "Transit Pass",
            "category": "mobility",
            "amount": "860",
            "currency": "CHF",
            "frequency": "yearly",
            "ownerId": person_a
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let transit_id = transit["id"].as_i64().unwrap();

    let (status, cashflow, _) =
        json_request(state.clone(), "GET", "/api/cashflow", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cashflow["baseCurrency"], "CHF");
    assert_eq!(cashflow["people"].as_array().unwrap().len(), 2);
    assert_eq!(cashflow["householdBase"]["monthlyNetIncome"], "11900");
    assert_eq!(cashflow["householdMonthly"]["income"], "11900");
    assert_eq!(cashflow["householdMonthly"]["yearEndExtraBase"], "11200");
    assert_eq!(cashflow["householdAnnual"]["income"], "154000");
    assert_eq!(cashflow["people"][0]["regularMonthlyIncome"], "6800");
    assert_eq!(cashflow["people"][0]["thirteenthSalaryBase"], "6800");
    assert_eq!(cashflow["expenses"].as_array().unwrap().len(), 2);

    let (status, updated, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/cashflow/expenses/{transit_id}"),
        Some(json!({
            "name": "Transit Pass",
            "category": "mobility",
            "amount": "900",
            "currency": "CHF",
            "frequency": "yearly",
            "ownerId": person_a
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["amount"], "900");

    let (status, _, _) = json_request(
        state,
        "DELETE",
        &format!("/api/cashflow/expenses/{transit_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn cashflow_categories_savings_and_allowance_over_http() {
    let (_dir, state) = insecure_state();
    let (status, members, _) =
        json_request(state.clone(), "GET", "/api/family-members", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let members = members.as_array().unwrap();
    let person_a = members[0]["id"].as_i64().unwrap();
    let person_b = members[1]["id"].as_i64().unwrap();

    let (status, income, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/cashflow/incomes/{person_a}"),
        Some(json!({
            "monthlyGross": "8000",
            "monthlyNet": "6000",
            "monthlyAllowance": "200",
            "salaryMonths": 13,
            "annualBonusGross": "0",
            "annualBonusNet": "0",
            "currency": "CHF"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(income["monthlyAllowance"], "200");

    let (status, _, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/cashflow/incomes/{person_b}"),
        Some(json!({
            "monthlyGross": "4000",
            "monthlyNet": "3000",
            "monthlyAllowance": "100",
            "salaryMonths": 12,
            "annualBonusGross": "0",
            "annualBonusNet": "0",
            "currency": "CHF"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, category, _) = json_request(
        state.clone(),
        "POST",
        "/api/cashflow/categories",
        Some(json!({
            "kind": "expense",
            "name": "Pets",
            "color": "#6b8a86"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(category["slug"], "pets");
    assert_eq!(category["isDefault"], false);

    let (status, expense, _) = json_request(
        state.clone(),
        "POST",
        "/api/cashflow/expenses",
        Some(json!({
            "name": "Vet",
            "category": "pets",
            "amount": "80",
            "currency": "CHF",
            "frequency": "monthly",
            "ownerId": person_a
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(expense["category"], "pets");

    let (status, renamed, _) = json_request(
        state.clone(),
        "PUT",
        "/api/cashflow/categories/pets",
        Some(json!({
            "name": "Animals",
            "color": "#7a8f7a"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["name"], "Animals");

    let (status, saving_category, _) = json_request(
        state.clone(),
        "POST",
        "/api/cashflow/categories",
        Some(json!({
            "kind": "saving",
            "name": "Travel pot",
            "color": "#6b8a86"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let saving_slug = saving_category["slug"].as_str().unwrap().to_string();

    let (status, saving, _) = json_request(
        state.clone(),
        "POST",
        "/api/cashflow/savings",
        Some(json!({
            "name": "Holiday fund",
            "category": "cash_reserves",
            "amount": "600",
            "currency": "CHF",
            "frequency": "monthly",
            "ownerId": person_a,
            "splits": [
                { "memberId": person_a, "amount": "300" },
                { "memberId": person_b, "amount": "300" }
            ]
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let saving_id = saving["id"].as_i64().unwrap();
    assert_eq!(saving["splits"].as_array().unwrap().len(), 2);

    let (status, cashflow, _) =
        json_request(state.clone(), "GET", "/api/cashflow", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cashflow["allowanceMonthly"], "300");
    assert_eq!(cashflow["householdBase"]["monthlyNetIncome"], "9300");
    assert_eq!(cashflow["householdMonthly"]["income"], "9300");
    assert_eq!(cashflow["householdMonthly"]["yearEndExtraBase"], "6000");
    assert_eq!(cashflow["householdMonthly"]["savings"], "600");
    assert_eq!(cashflow["people"].as_array().unwrap().len(), 2);
    assert_eq!(cashflow["people"][0]["savingsMonthly"], "300");
    assert_eq!(cashflow["people"][1]["savingsMonthly"], "300");
    assert!(cashflow["expenseCategories"].as_array().unwrap().len() >= 9);
    assert!(!cashflow["taxCategories"].as_array().unwrap().is_empty());
    assert!(cashflow["savingCategories"].as_array().unwrap().len() >= 5);

    let (status, _, _) = json_request(
        state.clone(),
        "DELETE",
        "/api/cashflow/categories/pets?reassignTo=other",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, cashflow, _) =
        json_request(state.clone(), "GET", "/api/cashflow", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cashflow["expenses"][0]["category"], "other");

    let (status, _, _) = json_request(
        state.clone(),
        "DELETE",
        &format!("/api/cashflow/categories/{saving_slug}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, updated, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/cashflow/savings/{saving_id}"),
        Some(json!({
            "name": "Holiday fund",
            "category": "etf_investments",
            "amount": "400",
            "currency": "CHF",
            "frequency": "monthly",
            "ownerId": person_a
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["amount"], "400");

    let (status, _, _) = json_request(
        state,
        "DELETE",
        &format!("/api/cashflow/savings/{saving_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn cashflow_tax_crud_and_after_tax_summary_over_http() {
    let (_dir, state) = insecure_state();
    let (status, members, _) =
        json_request(state.clone(), "GET", "/api/family-members", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let members = members.as_array().unwrap();
    let person_a = members[0]["id"].as_i64().unwrap();
    let person_b = members[1]["id"].as_i64().unwrap();

    let (status, _, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/cashflow/incomes/{person_a}"),
        Some(json!({
            "monthlyGross": "8000",
            "monthlyNet": "6000",
            "monthlyAllowance": "0",
            "salaryMonths": 13,
            "annualBonusGross": "0",
            "annualBonusNet": "0",
            "currency": "CHF"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/cashflow/incomes/{person_b}"),
        Some(json!({
            "monthlyGross": "5000",
            "monthlyNet": "4000",
            "monthlyAllowance": "0",
            "salaryMonths": 12,
            "annualBonusGross": "0",
            "annualBonusNet": "0",
            "currency": "CHF"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, tax, _) = json_request(
        state.clone(),
        "POST",
        "/api/cashflow/taxes",
        Some(json!({
            "name": "Income tax",
            "category": "taxes",
            "amount": "1000",
            "currency": "CHF",
            "frequency": "monthly",
            "ownerId": person_a,
            "splits": [
                { "memberId": person_a, "amount": "700" },
                { "memberId": person_b, "amount": "300" }
            ]
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tax_id = tax["id"].as_i64().unwrap();
    assert_eq!(tax["splits"].as_array().unwrap().len(), 2);

    let (status, cashflow, _) =
        json_request(state.clone(), "GET", "/api/cashflow", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cashflow["householdMonthly"]["incomeAfterTax"], "9000");
    assert_eq!(cashflow["people"][0]["taxesMonthly"], "700");
    assert_eq!(cashflow["people"][1]["taxesMonthly"], "300");
    assert_eq!(cashflow["householdMonthly"]["taxes"], "1000");
    assert_eq!(cashflow["householdAnnual"]["taxes"], "12000");
    assert_eq!(cashflow["taxCategories"][0]["slug"], "taxes");

    let (status, updated, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/cashflow/taxes/{tax_id}"),
        Some(json!({
            "name": "Income tax",
            "category": "taxes",
            "amount": "800",
            "currency": "CHF",
            "frequency": "monthly",
            "ownerId": person_a
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["amount"], "800");

    let (status, _, _) = json_request(
        state,
        "DELETE",
        &format!("/api/cashflow/taxes/{tax_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn isin_alias_endpoints_round_trip() {
    let (_dir, state) = insecure_state();
    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        "/api/isin-aliases",
        Some(json!({
            "from_isin": "IE00SYNTH001",
            "to_isin": "IE00SYNTH002",
            "note": "fund merger"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["fromIsin"], "IE00SYNTH001");
    assert_eq!(created["toIsin"], "IE00SYNTH002");
    assert_eq!(created["note"], "fund merger");

    let (status, listed, _) =
        json_request(state.clone(), "GET", "/api/isin-aliases", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed.as_array().unwrap().len(), 1);

    let (status, updated, _) = json_request(
        state.clone(),
        "PUT",
        "/api/isin-aliases",
        Some(json!({
            "fromIsin": "IE00SYNTH001",
            "toIsin": "IE00SYNTH003",
            "note": "successor"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["toIsin"], "IE00SYNTH003");

    let (status, _, _) = json_request(
        state,
        "DELETE",
        "/api/isin-aliases/IE00SYNTH001",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn history_can_be_filtered_by_owner() {
    let (_dir, state) = insecure_state();
    let (status, members, _) =
        json_request(state.clone(), "GET", "/api/family-members", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let members = members.as_array().unwrap();
    let person_a = members[0]["id"].as_i64().unwrap();
    let person_b = members[1]["id"].as_i64().unwrap();

    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        "/api/accounts",
        Some(json!({
            "name": "Person A cash",
            "kind": "cash",
            "category": "cash",
            "ownerId": person_a
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let account_key = created["key"].as_str().unwrap().to_string();

    let (status, _, _) = json_request(
        state.clone(),
        "PUT",
        "/api/cash-balances",
        Some(json!({
            "accountKey": account_key,
            "currency": "CHF",
            "amount": "400"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, snapshot, _) =
        json_request(state.clone(), "POST", "/api/history/snapshot", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snapshot["totalNetWorth"], "400");
    assert!(snapshot["ownerId"].is_null());

    let (status, household, _) =
        json_request(state.clone(), "GET", "/api/history", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(household.as_array().unwrap().len(), 1);
    assert_eq!(household[0]["totalNetWorth"], "400");
    assert!(household[0]["ownerId"].is_null());

    let (status, person_a_history, _) = json_request(
        state.clone(),
        "GET",
        &format!("/api/history?ownerId={person_a}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(person_a_history.as_array().unwrap().len(), 1);
    assert_eq!(person_a_history[0]["ownerId"], person_a);
    assert_eq!(person_a_history[0]["totalNetWorth"], "400");

    let (status, person_b_history, _) = json_request(
        state.clone(),
        "GET",
        &format!("/api/history?owner={person_b}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(person_b_history.as_array().unwrap().len(), 1);
    assert_eq!(person_b_history[0]["ownerId"], person_b);
    assert_eq!(person_b_history[0]["totalNetWorth"], "0");

    let (status, all_history, _) =
        json_request(state.clone(), "GET", "/api/history?owner=all", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(all_history.as_array().unwrap().len(), 1);
    assert!(all_history[0]["ownerId"].is_null());

    let (status, marked, _) = json_request(
        state.clone(),
        "POST",
        "/api/history/snapshot",
        Some(json!({ "monthlyCheckin": true, "note": "Month close" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(marked["isMonthlyCheckin"], true);
    assert_eq!(marked["checkinNote"], "Month close");
    assert_eq!(marked["source"], "manual");
    assert!(marked["freeAssets"].is_string());

    let (status, imported, _) = json_request(
        state.clone(),
        "POST",
        "/api/history/import",
        Some(json!({
            "csv": "date,free_assets,pillar_3a,pillar_2\n31.01.2024,12'345.67,1200,8000\n"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(imported["imported"], 1);
    assert_eq!(imported["skipped"], 0);

    let (status, again, _) = json_request(
        state.clone(),
        "POST",
        "/api/history/import",
        Some(json!({
            "csv": "date,free_assets,pillar_3a,pillar_2\n31.01.2024,12'345.67,1200,8000\n"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["imported"], 1);

    let (status, history_status, _) =
        json_request(state, "GET", "/api/history/status", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history_status["autoSnapshotEnabled"], true);
    assert_eq!(history_status["scheduleTime"], "22:30");
    assert_eq!(history_status["scheduleTimezone"], "Europe/Zurich");
    assert!(history_status["lastSnapshotDate"].is_string());
}

#[tokio::test]
async fn disabled_auth_allows_portfolio_without_a_cookie() {
    let (_dir, state) = insecure_state();
    let (status, body, _) = json_request(state, "GET", "/api/portfolio", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["accounts"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn fresh_ledger_starts_without_accounts_or_institutions() {
    let (_dir, state) = insecure_state();
    let (status, accounts, _) =
        json_request(state.clone(), "GET", "/api/accounts", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(accounts.as_array().unwrap().is_empty());
    let (status, institutions, _) =
        json_request(state.clone(), "GET", "/api/institutions", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(institutions.as_array().unwrap().is_empty());
    let (status, dashboard, _) = json_request(state, "GET", "/api/portfolio", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(dashboard["accounts"].as_array().unwrap().is_empty());
    assert_eq!(dashboard["headline"]["cashBalanceChf"], "0");
    assert_eq!(dashboard["cachedQuoteCount"], 0);
    assert_eq!(dashboard["fallbackQuoteCount"], 0);
    assert_eq!(dashboard["missingHistoricalCount"], 0);
    assert!(dashboard["lastMarketRefreshAt"].is_null());
}

#[tokio::test]
async fn institutions_and_cascading_deletes_over_http() {
    let (_dir, state) = insecure_state();
    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        "/api/institutions",
        Some(json!({ "name": "Broker Beta" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["name"], "Broker Beta");
    let institution_id = created["id"].as_i64().unwrap();

    let (status, renamed, _) = json_request(
        state.clone(),
        "PATCH",
        &format!("/api/institutions/{institution_id}"),
        Some(json!({ "name": "Bank Alpha" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["name"], "Bank Alpha");

    let (status, depot, _) = json_request(
        state.clone(),
        "POST",
        "/api/accounts",
        Some(json!({
            "name": "Household depot",
            "kind": "broker",
            "category": "free_assets",
            "institution": "Bank Alpha"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let depot_key = depot["key"].as_str().unwrap().to_string();

    let csv = fixture_csv();
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/import/csv",
        Some(json!({
            "accountKey": depot_key,
            "csv": csv,
            "filename": "sample.csv"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, preview, _) = json_request(
        state.clone(),
        "GET",
        &format!("/api/institutions/{institution_id}/delete-preview"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["accountCount"], 1);
    assert!(preview["transactionCount"].as_i64().unwrap() > 0);

    let (status, deleted, _) = json_request(
        state.clone(),
        "DELETE",
        &format!("/api/institutions/{institution_id}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deleted["accountCount"], 1);

    let (status, accounts, _) =
        json_request(state.clone(), "GET", "/api/accounts", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(accounts.as_array().unwrap().is_empty());
    let (status, institutions, _) =
        json_request(state, "GET", "/api/institutions", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(institutions.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn rejected_input_is_a_client_error_with_a_stable_code() {
    let (_dir, state) = insecure_state();

    let (status, body, _) = json_request(
        state.clone(),
        "GET",
        "/api/positions/detail?kind=bond&accountKey=Freies&instrument=IE00SYNTH001",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_position_kind");

    let (status, body, _) = json_request(
        state.clone(),
        "GET",
        "/api/positions/detail?kind=security&accountKey=Freies&instrument=IE00SYNTH001",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "unknown_security");

    for (payload, code) in [
        (
            json!({ "isin": "SHORT", "date": "2024-06-01", "price": "10", "currency": "CHF" }),
            "invalid_isin",
        ),
        (
            json!({ "isin": "IE00SYNTH001", "date": "01.06.2024", "price": "10", "currency": "CHF" }),
            "invalid_date",
        ),
        (
            json!({ "isin": "IE00SYNTH001", "date": "2024-06-01", "price": "0", "currency": "CHF" }),
            "invalid_price",
        ),
    ] {
        let (status, body, _) = json_request(
            state.clone(),
            "PUT",
            "/api/prices/manual",
            Some(payload),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{code}");
        assert_eq!(body["code"], code);
    }

    let request = Request::builder()
        .method("POST")
        .uri("/api/history/snapshot")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{not json"))
        .unwrap();
    let response = app(state).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["code"], "invalid_request");
}

#[tokio::test]
async fn amounts_that_are_too_large_are_refused_and_stored_ones_are_an_error() {
    let (_dir, state) = insecure_state();
    let get = |uri| json_request(state.clone(), "GET", uri, None, None);
    let (_, members, _) = get("/api/family-members").await;
    for (index, person) in members.as_array().unwrap().iter().take(2).enumerate() {
        let id = person["id"].as_i64().unwrap();
        let save = |net: &str| {
            let income = json!({
                "monthlyGross": net, "monthlyNet": net, "salaryMonths": 12,
                "annualBonusGross": "0", "annualBonusNet": "0", "currency": "CHF"
            });
            let uri = format!("/api/cashflow/incomes/{id}");
            let state = state.clone();
            async move { json_request(state, "PUT", &uri, Some(income), None).await }
        };
        let (status, body, _) = save("70000000000000000000000000000").await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{index}: {body}");
        assert_eq!(body["code"], "invalid_amount");
        let (status, body, _) = save("6000").await;
        assert_eq!(status, StatusCode::OK, "{index}: {body}");
    }

    // An older server has stored such amounts.
    execute(
        &state.vault,
        "UPDATE member_incomes SET monthly_net = '70000000000000000000000000000'",
    );
    let (status, body, _) = get("/api/cashflow").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["code"], "database");
    let (status, _, _) = get("/api/portfolio").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn two_people_hold_the_same_coin_in_the_default_wallet_over_http() {
    let (_dir, state) = insecure_state();
    let (_, members, _) =
        json_request(state.clone(), "GET", "/api/family-members", None, None).await;
    let person_a = members[0]["id"].as_i64().unwrap();
    let person_b = members[1]["id"].as_i64().unwrap();

    let mut ids = Vec::new();
    for owner in [person_a, person_b] {
        let (status, holding, _) = json_request(
            state.clone(),
            "POST",
            "/api/crypto",
            Some(json!({ "symbol": "BTC", "quantity": "0.1", "ownerId": owner })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "owner {owner}");
        assert_eq!(holding["walletLabel"], "Crypto");
        assert_eq!(holding["ownerId"], owner);
        ids.push(holding["id"].as_i64().unwrap());
    }
    assert_ne!(ids[0], ids[1]);

    let (status, body, _) = json_request(
        state.clone(),
        "POST",
        "/api/crypto",
        Some(json!({ "symbol": "BTC", "quantity": "0.3", "ownerId": person_a })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "duplicate_crypto");

    let (status, body, _) = json_request(
        state.clone(),
        "PUT",
        "/api/crypto/owner",
        Some(json!({ "id": ids[1], "ownerId": person_a })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "duplicate_crypto");

    let (status, dashboard, _) = json_request(state, "GET", "/api/portfolio", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let crypto = dashboard["crypto"].as_array().unwrap();
    assert_eq!(crypto.len(), 2);
    let owners: Vec<i64> = crypto
        .iter()
        .map(|row| row["ownerId"].as_i64().unwrap())
        .collect();
    assert!(owners.contains(&person_a) && owners.contains(&person_b));
}

#[tokio::test]
async fn a_position_detail_keeps_its_json_keys() {
    let (_dir, state) = insecure_state();
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/import/csv",
        Some(json!({ "accountKey": "Freies", "csv": fixture_csv(), "filename": "sample.csv" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let uri = "/api/positions/detail?kind=security&accountKey=Freies&instrument=IE00SYNTH002";
    let (_, detail, _) = json_request(state, "GET", uri, None, None).await;
    let keys = |value: &Value| -> Vec<String> {
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(
        keys(&detail),
        [
            "accountKey",
            "accountName",
            "avgCostBase",
            "avgCostNative",
            "costBasisBase",
            "costBasisNative",
            "dividends",
            "editable",
            "figuresIncomplete",
            "fxPair",
            "fxRate",
            "instrument",
            "kind",
            "listingCurrency",
            "listingExchange",
            "listingSource",
            "marketValueBase",
            "marketValueNative",
            "missingFx",
            "missingPrice",
            "name",
            "nativeCurrency",
            "portfolioWeightPct",
            "price",
            "priceDate",
            "priceSource",
            "quantity",
            "realizedPnl",
            "ticker",
            "transactions",
            "unrealizedPnl",
            "unrealizedPnlPct",
        ]
    );
    assert_eq!(
        keys(&detail["transactions"][0]),
        [
            "amount",
            "currency",
            "fees",
            "kind",
            "price",
            "quantity",
            "tradeDate",
        ]
    );
}

#[tokio::test]
async fn a_manual_price_override_can_be_cleared_over_http() {
    let (_dir, state) = insecure_state();
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/import/csv",
        Some(json!({ "accountKey": "Freies", "csv": fixture_csv(), "filename": "sample.csv" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail_uri =
        "/api/positions/detail?kind=security&accountKey=Freies&instrument=IE00SYNTH002";

    let (status, _, _) = json_request(
        state.clone(),
        "PUT",
        "/api/prices/manual",
        Some(json!({ "isin": "IE00SYNTH002", "date": "2024-06-01", "price": "9", "currency": "CHF" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, detail, _) = json_request(state.clone(), "GET", detail_uri, None, None).await;
    assert_eq!(detail["price"], "9");
    assert_eq!(detail["priceSource"], "manual");

    let (status, _, _) = json_request(
        state.clone(),
        "DELETE",
        "/api/prices/manual?isin=IE00SYNTH002",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, detail, _) = json_request(state.clone(), "GET", detail_uri, None, None).await;
    assert!(detail["price"].is_null());
    assert_eq!(detail["missingPrice"], true);

    let (status, body, _) = json_request(state, "DELETE", "/api/prices/manual", None, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_isin");
}

#[tokio::test]
async fn an_import_reports_skipped_rows_over_http() {
    let (_dir, state) = insecure_state();
    let csv = "\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-02,Buy,CHF,100.00,100,10'000.00,,,IE00SYNTH001,10'000.00,CHF,Sample Equity ETF
2024-01-03,Transfer,CHF,,,500,,,,500,CHF,Deposit
";
    let (status, report, _) = json_request(
        state,
        "POST",
        "/api/import/csv",
        Some(json!({ "accountKey": "Freies", "csv": csv, "filename": "sample.csv" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(report["inserted"], 1);
    let skipped = report["skippedRows"].as_array().unwrap();
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0]["line"], 3);
    assert_eq!(skipped[0]["rowType"], "Transfer");
    assert!(skipped[0]["reason"].as_str().unwrap().contains("Transfer"));
}

/// HTTP client that parks inside its first request until the test releases it.
struct GatedHttp {
    entered: std::sync::mpsc::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
    announced: std::cell::Cell<bool>,
}

impl GatedHttp {
    fn wait(&self) {
        if !self.announced.replace(true) {
            self.entered.send(()).unwrap();
            self.release
                .recv_timeout(std::time::Duration::from_secs(30))
                .unwrap();
        }
    }

    fn offline<T>() -> kinworth_core::Result<T> {
        Err(kinworth_core::Error::Provider {
            provider: "test",
            message: "offline".to_string(),
        })
    }
}

impl kinworth_core::MarketHttp for GatedHttp {
    fn get(&self, _url: &str) -> kinworth_core::Result<kinworth_core::HttpResponse> {
        self.wait();
        Self::offline()
    }

    fn post_json(
        &self,
        _url: &str,
        _body: &str,
    ) -> kinworth_core::Result<kinworth_core::HttpResponse> {
        self.wait();
        Self::offline()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_are_served_while_a_refresh_waits_on_the_network() {
    let (_dir, state) = insecure_state();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();

    let refresh_state = state.clone();
    let refresh = std::thread::spawn(move || {
        let http = GatedHttp {
            entered: entered_tx,
            release: release_rx,
            announced: std::cell::Cell::new(false),
        };
        kinworth_server::refresh_market_with(
            &refresh_state,
            &http,
            kinworth_core::RefreshMode::Explicit,
        )
    });
    entered_rx
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the refresh reaches its first network call");

    assert!(
        state.vault.ledger().unwrap().try_lock().is_ok(),
        "a refresh in flight must not hold the request connection"
    );
    assert!(
        state.vault.refresh_ledger().unwrap().try_lock().is_err(),
        "the refresh runs on its own connection"
    );

    let served = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let (status, account, _) = json_request(
            state.clone(),
            "POST",
            "/api/cash-accounts",
            Some(json!({ "name": "Joint Savings" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, cash, _) = json_request(
            state.clone(),
            "PUT",
            "/api/cash-balances",
            Some(json!({ "accountKey": account["key"], "currency": "CHF", "amount": "250" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(cash["amount"], "250");
        let (status, dashboard, _) =
            json_request(state.clone(), "GET", "/api/portfolio", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(dashboard["headline"]["cashTotalBase"], "250");
    })
    .await;
    assert!(
        served.is_ok(),
        "reads and writes must not wait for the refresh to finish"
    );

    release_tx.send(()).unwrap();
    let report = refresh.join().unwrap().unwrap();
    assert_eq!(report.prices_updated, 0);
    assert!(!report.fx_ok);
    assert!(state.vault.refresh_ledger().unwrap().try_lock().is_ok());
}

async fn post_account(state: &AppState, body: Value) -> String {
    let (status, created, _) =
        json_request(state.clone(), "POST", "/api/accounts", Some(body), None).await;
    assert_eq!(status, StatusCode::OK);
    created["key"].as_str().unwrap().to_string()
}

async fn put_cash(state: &AppState, account_key: &str, currency: &str, amount: &str) -> StatusCode {
    let (status, _, _) = json_request(
        state.clone(),
        "PUT",
        "/api/cash-balances",
        Some(json!({ "accountKey": account_key, "currency": currency, "amount": amount })),
        None,
    )
    .await;
    status
}

#[tokio::test]
async fn pillars_and_multi_currency_cash_over_http() {
    let (dir, state) = insecure_state();
    let bank_3a = post_account(
        &state,
        json!({ "name": "3a account", "kind": "cash", "category": "pillar3a", "institution": "Bank Alpha" }),
    )
    .await;
    let bank_2 = post_account(
        &state,
        json!({ "name": "Vested benefits", "kind": "cash", "category": "pillar2", "institution": "Bank Alpha" }),
    )
    .await;
    let depot_3a = post_account(
        &state,
        json!({ "name": "3a depot", "kind": "broker", "category": "pillar3a", "institution": "Bank Alpha" }),
    )
    .await;
    // Older clients still send the legacy category of a bank account.
    let legacy = post_account(
        &state,
        json!({ "name": "Everyday account", "kind": "cash", "category": "cash" }),
    )
    .await;

    assert_eq!(
        put_cash(&state, &bank_3a, "CHF", "7000").await,
        StatusCode::OK
    );
    assert_eq!(
        put_cash(&state, &bank_2, "CHF", "30000").await,
        StatusCode::OK
    );
    assert_eq!(
        put_cash(&state, &legacy, "CHF", "500").await,
        StatusCode::OK
    );
    for (currency, amount) in [
        ("CHF", "1000"),
        ("USD", "200"),
        ("EUR", "300"),
        ("GBP", "400"),
    ] {
        assert_eq!(
            put_cash(&state, &depot_3a, currency, amount).await,
            StatusCode::OK
        );
    }
    {
        let conn = kinworth_core::open_path(&dir.path().join("ledger.db")).unwrap();
        for (currency, rate) in [("USD", "0.9"), ("EUR", "0.95"), ("GBP", "1.1")] {
            kinworth_core::set_manual_fx_rate(
                &conn,
                currency,
                "CHF",
                "2024-06-01",
                rate.parse().unwrap(),
                None,
            )
            .unwrap();
        }
    }
    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/manual-items",
        Some(json!({ "name": "Sample pension fund", "category": "pillar2", "amount": "5000", "currency": "CHF" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, dashboard, _) =
        json_request(state.clone(), "GET", "/api/portfolio", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let accounts = dashboard["accounts"].as_array().unwrap();
    let find = |key: &str| {
        accounts
            .iter()
            .find(|account| account["key"] == key)
            .unwrap()
    };
    assert_eq!(find(&bank_3a)["kind"], "cash");
    assert_eq!(find(&bank_3a)["category"], "pillar3a");
    assert_eq!(find(&bank_2)["category"], "pillar2");
    assert_eq!(find(&legacy)["category"], "free_assets");
    assert_eq!(find(&depot_3a)["kind"], "broker");
    assert_eq!(find(&depot_3a)["category"], "pillar3a");
    let currencies: Vec<&str> = find(&depot_3a)["cashLines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["currency"].as_str().unwrap())
        .collect();
    assert_eq!(currencies, vec!["CHF", "EUR", "GBP", "USD"]);
    // 1000 + 200 * 0.9 + 300 * 0.95 + 400 * 1.1
    assert_eq!(find(&depot_3a)["cashTotalBase"], "1905");

    let (status, snapshot, _) =
        json_request(state.clone(), "POST", "/api/history/snapshot", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snapshot["freeAssets"], "500");
    assert_eq!(snapshot["pillar3a"], "8905");
    assert_eq!(snapshot["pillar2"], "35000");
    assert_eq!(snapshot["totalNetWorth"], "44405");

    // Saving zero removes one currency line and leaves the others.
    assert_eq!(
        put_cash(&state, &depot_3a, "GBP", "0").await,
        StatusCode::OK
    );
    let (status, moved, _) = json_request(
        state.clone(),
        "PATCH",
        &format!("/api/accounts/{}", bank_3a.replace(' ', "%20")),
        Some(json!({ "category": "pillar2" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(moved["kind"], "cash");
    assert_eq!(moved["category"], "pillar2");
    let (status, snapshot, _) =
        json_request(state, "POST", "/api/history/snapshot", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snapshot["pillar3a"], "1465");
    assert_eq!(snapshot["pillar2"], "42000");
    assert_eq!(snapshot["totalNetWorth"], "43965");
}

#[tokio::test]
async fn crypto_wallets_live_in_the_account_hub_over_http() {
    let (_dir, state) = insecure_state();
    let (status, members, _) =
        json_request(state.clone(), "GET", "/api/family-members", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let person_a = members[0]["id"].as_i64().unwrap();
    let person_b = members[1]["id"].as_i64().unwrap();

    let (status, wallet, _) = json_request(
        state.clone(),
        "POST",
        "/api/accounts",
        Some(json!({
            "name": "Cold wallet",
            "kind": "crypto",
            "category": "pillar3a",
            "ownerId": person_a,
            "institution": "Hardware Vault"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(wallet["kind"], "crypto");
    assert_eq!(wallet["category"], "free_assets");
    assert_eq!(wallet["institution"], "Hardware Vault");
    let wallet_key = wallet["key"].as_str().unwrap().to_string();

    for (symbol, quantity) in [("BTC", "0.5"), ("ETH", "4")] {
        let (status, coin, _) = json_request(
            state.clone(),
            "POST",
            "/api/crypto",
            Some(json!({
                "symbol": symbol,
                "quantity": quantity,
                "avgBuyPrice": "100",
                "costCurrency": "CHF",
                "accountKey": wallet_key
            })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(coin["accountKey"], wallet_key.as_str());
        assert_eq!(coin["walletLabel"], "Cold wallet");
        assert_eq!(coin["ownerId"], person_a);
        assert_eq!(coin["institution"], "Hardware Vault");
    }
    let (status, duplicate, _) = json_request(
        state.clone(),
        "POST",
        "/api/crypto",
        Some(json!({ "symbol": "BTC", "quantity": "1", "accountKey": wallet_key })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(duplicate["code"], "duplicate_crypto");
    assert_eq!(
        put_cash(&state, &wallet_key, "CHF", "10").await,
        StatusCode::BAD_REQUEST
    );

    for (symbol, price) in [("BTC", "50000"), ("ETH", "3000")] {
        let (status, _, _) = json_request(
            state.clone(),
            "PUT",
            "/api/prices/manual",
            Some(json!({ "symbol": symbol, "date": "2024-06-01", "price": price, "currency": "CHF" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    let (status, dashboard, _) =
        json_request(state.clone(), "GET", "/api/portfolio", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let account = dashboard["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|account| account["key"] == wallet_key.as_str())
        .unwrap();
    assert_eq!(account["kind"], "crypto");
    assert_eq!(account["ownerId"], person_a);
    assert_eq!(account["marketValue"], "37000");
    assert!(account["institutionId"].is_number());
    assert_eq!(dashboard["crypto"].as_array().unwrap().len(), 2);

    // Renaming the wallet and handing it to another person moves every coin with it.
    let wallet_path = format!("/api/accounts/{}", wallet_key.replace(' ', "%20"));
    let (status, updated, _) = json_request(
        state.clone(),
        "PATCH",
        &wallet_path,
        Some(json!({ "displayName": "Travel wallet", "ownerId": person_b, "institution": "Exchange Gamma" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["key"], wallet_key.as_str());
    assert_eq!(updated["name"], "Travel wallet");
    assert_eq!(updated["category"], "free_assets");
    let (status, coins, _) = json_request(state.clone(), "GET", "/api/crypto", None, None).await;
    assert_eq!(status, StatusCode::OK);
    for coin in coins.as_array().unwrap() {
        assert_eq!(coin["walletLabel"], "Travel wallet");
        assert_eq!(coin["ownerId"], person_b);
        assert_eq!(coin["institution"], "Exchange Gamma");
    }

    let (status, preview, _) = json_request(
        state.clone(),
        "GET",
        &format!("{wallet_path}/delete-preview"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["name"], "Travel wallet");
    assert_eq!(preview["accountCount"], 1);
    assert_eq!(preview["cryptoHoldingCount"], 2);
    let (status, coins, _) = json_request(state.clone(), "GET", "/api/crypto", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(coins.as_array().unwrap().len(), 2);

    let (status, deleted, _) =
        json_request(state.clone(), "DELETE", &wallet_path, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deleted["cryptoHoldingCount"], 2);
    let (status, coins, _) = json_request(state.clone(), "GET", "/api/crypto", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(coins.as_array().unwrap().is_empty());
    let (status, accounts, _) = json_request(state, "GET", "/api/accounts", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(accounts.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn pillar2_annual_entries_drive_valuation_over_http() {
    let (_dir, state) = insecure_state();
    let account = post_account(
        &state,
        json!({ "name": "Vested benefits", "kind": "cash", "category": "pillar2", "institution": "Bank Alpha" }),
    )
    .await;
    assert_eq!(
        put_cash(&state, &account, "CHF", "30000").await,
        StatusCode::OK
    );

    let encoded = account.replace(' ', "%20");
    let (status, created, _) = json_request(
        state.clone(),
        "POST",
        &format!("/api/accounts/{encoded}/pillar2-entries"),
        Some(json!({ "year": 2024, "valueChf": "25000" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["year"], 2024);
    assert_eq!(created["valueChf"], "25000");

    for (year, value) in [(2025, "28000"), (2026, "32000")] {
        let (status, _, _) = json_request(
            state.clone(),
            "PUT",
            &format!("/api/accounts/{encoded}/pillar2-entries/{year}"),
            Some(json!({ "valueChf": value })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    let (status, overwritten, _) = json_request(
        state.clone(),
        "PUT",
        &format!("/api/accounts/{encoded}/pillar2-entries/2026"),
        Some(json!({ "valueChf": "35100.50" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(overwritten["valueChf"], "35100.5");

    let (status, listed, _) = json_request(
        state.clone(),
        "GET",
        &format!("/api/accounts/{encoded}/pillar2-entries"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let years: Vec<i64> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["year"].as_i64().unwrap())
        .collect();
    assert_eq!(years, vec![2026, 2025, 2024]);

    let (status, dashboard, _) =
        json_request(state.clone(), "GET", "/api/portfolio", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let row = dashboard["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["key"] == account)
        .unwrap();
    assert_eq!(row["cashTotalBase"], "35100.5");
    assert_eq!(row["latestPillar2Year"], 2026);
    assert_eq!(row["pillar2Entries"].as_array().unwrap().len(), 3);
    assert_eq!(dashboard["headline"]["portfolioValue"], "35100.5");

    let (status, preview, _) = json_request(
        state.clone(),
        "GET",
        &format!("/api/accounts/{encoded}/delete-preview"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["pillar2EntryCount"], 3);

    let (status, history, _) = json_request(state.clone(), "GET", "/api/history", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let dates: Vec<&str> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["snapshotDate"].as_str().unwrap())
        .collect();
    assert!(dates.contains(&"2024-12-31"));
    assert!(dates.contains(&"2025-12-31"));

    let (status, _, _) = json_request(
        state.clone(),
        "DELETE",
        &format!("/api/accounts/{encoded}/pillar2-entries/2024"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, snapshot, _) =
        json_request(state, "POST", "/api/history/snapshot", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snapshot["pillar2"], "35100.5");
}

#[tokio::test]
async fn depot_history_reads_from_sqlite_without_a_refresh() {
    let (_dir, state) = insecure_state();
    let (status, body, _) = json_request(
        state,
        "GET",
        "/api/history/depots?range=1Y&category=all",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["range"], "1Y");
    assert_eq!(body["category"], "all");
    assert_eq!(body["points"], json!([]));
    assert_eq!(body["coverage"]["historicalFetched"], false);
    assert_eq!(body["coverage"]["fallbackCount"], 0);
    assert_eq!(body["summary"]["marketValueChf"], "0");
    assert_eq!(body["summary"]["realizedGainChf"], "0");
    assert_eq!(body["summary"]["dividendsChf"], "0");
}

#[tokio::test]
async fn depot_history_household_lists_every_members_depot() {
    let (_dir, state) = insecure_state();
    let (status, members, _) =
        json_request(state.clone(), "GET", "/api/family-members", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let person_a = members[0]["id"].as_i64().unwrap();
    let person_b = members[1]["id"].as_i64().unwrap();

    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/accounts",
        Some(json!({
            "name": "Sample Depot",
            "kind": "broker",
            "category": "free_assets",
            "ownerId": person_a,
            "institution": "Broker Alpha"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/accounts",
        Some(json!({
            "name": "Pension Depot",
            "kind": "broker",
            "category": "pillar3a",
            "ownerId": person_b,
            "institution": "Broker Alpha"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, household, _) = json_request(
        state.clone(),
        "GET",
        "/api/history/depots?range=MAX",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(household["accounts"].as_array().unwrap().len(), 2);
    assert!(household["ownerId"].is_null());

    let (status, scoped, _) = json_request(
        state,
        "GET",
        &format!("/api/history/depots?range=MAX&ownerId={person_a}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(scoped["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(scoped["accounts"][0]["ownerId"], person_a);
}

#[tokio::test]
async fn setup_encrypts_an_existing_plaintext_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("ledger.db");
    {
        let conn = kinworth_core::open_path(&db_path).unwrap();
        kinworth_core::create_account(
            &conn,
            kinworth_core::AccountInput {
                name: "Cash Alpha".to_string(),
                kind: kinworth_core::CASH_ACCOUNT_KIND.to_string(),
                category: Some("free_assets".to_string()),
                owner_id: None,
                institution: Some("Bank Alpha".to_string()),
            },
        )
        .unwrap();
        kinworth_core::set_account_cash(&conn, "Cash Alpha", "CHF", "12500.75".parse().unwrap())
            .unwrap();
    }
    assert!(kinworth_core::is_plaintext_sqlite(&db_path).unwrap());

    let state = started_in(dir.path());
    let (status, body, _) =
        json_request(state.clone(), "GET", "/api/auth/status", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "needs_setup");
    assert_eq!(body["hasExistingData"], true);

    let (cookie, _) = setup_and_unlock(&state).await;
    assert!(!kinworth_core::is_plaintext_sqlite(&db_path).unwrap());
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.contains("pre-encryption") || name.ends_with(".encrypting.tmp")
        })
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    let (status, accounts, _) =
        json_request(state.clone(), "GET", "/api/accounts", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<_> = accounts
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["name"].as_str())
        .collect();
    assert!(names.contains(&"Cash Alpha"));

    let key_file = kinworth_core::load_key_file(&db_path).unwrap();
    let master = kinworth_core::unwrap_with_password(&key_file, TEST_PASSWORD).unwrap();
    let conn = kinworth_core::open_path_with_key(&db_path, &master).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 27);
}

#[tokio::test]
async fn password_change_recovery_and_lock_round_trip() {
    let (_dir, state) = setup_state();
    let (cookie, recovery) = setup_and_unlock(&state).await;

    let (status, _, _) = json_request(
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
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, _) =
        json_request(state.clone(), "POST", "/api/auth/lock", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body, _) =
        json_request(state.clone(), "GET", "/api/portfolio", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::LOCKED);
    assert_eq!(body["code"], "locked");

    let (status, _, _) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body, set_cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": "another-secret" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cookie = cookie_header(&set_cookie.expect("session cookie"));

    let (status, _, _) =
        json_request(state.clone(), "POST", "/api/auth/lock", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body, set_cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/recover",
        Some(json!({
            "recoveryKey": recovery,
            "newPassword": "recovered-secret"
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["recoveryKey"].as_str().unwrap().len() > 10);
    let cookie = cookie_header(&set_cookie.expect("session cookie"));
    let (status, _, _) = json_request(state, "GET", "/api/portfolio", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn projection_horizon_defaults_to_five_and_accepts_one_through_twenty() {
    let (_dir, state) = insecure_state();

    let (status, body, _) =
        json_request(state.clone(), "GET", "/api/projection/horizon", None, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["horizonYears"], 5);
    assert_eq!(body["persisted"], false);

    let (status, body, _) = json_request(
        state.clone(),
        "PUT",
        "/api/projection/horizon",
        Some(json!({ "horizonYears": 10 })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["horizonYears"], 10);
    assert_eq!(body["persisted"], true);

    let (status, body, _) = json_request(
        state.clone(),
        "PUT",
        "/api/projection/horizon",
        Some(json!({ "horizonYears": 20 })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["horizonYears"], 20);

    let (status, body, _) =
        json_request(state.clone(), "GET", "/api/projection/horizon", None, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["horizonYears"], 20);
    assert_eq!(body["persisted"], true);

    let (status, body, _) = json_request(
        state.clone(),
        "PUT",
        "/api/projection/horizon",
        Some(json!({ "horizonYears": 21 })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "invalid_projection_horizon");

    let (status, body, _) = json_request(
        state,
        "PUT",
        "/api/projection/horizon",
        Some(json!({ "horizonYears": 0 })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "invalid_projection_horizon");
}

#[tokio::test]
async fn earlier_balances_extend_the_wealth_history_over_http() {
    let (_dir, state) = insecure_state();
    let account = post_account(
        &state,
        json!({ "name": "Savings", "kind": "cash", "institution": "Bank Alpha" }),
    )
    .await;
    assert_eq!(
        put_cash(&state, &account, "CHF", "300").await,
        StatusCode::OK
    );
    let entry = |date: &str| format!("/api/accounts/{account}/cash-history/CHF/{date}");
    let put = |date: &str, amount: &str| {
        let (state, path) = (state.clone(), entry(date));
        let body = json!({ "amount": amount });
        async move { json_request(state, "PUT", &path, Some(body), None).await }
    };

    let (status, saved, _) = put("2024-01-31", "120.50").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved["amount"], "120.5");
    for (date, code) in [
        ("2999-01-01", "invalid_balance_date"),
        ("31.01.2024", "invalid_date"),
    ] {
        let (status, body, _) = put(date, "1").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], code);
    }

    let (status, wealth, _) =
        json_request(state.clone(), "GET", "/api/history/wealth", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let points = wealth["points"].as_array().unwrap();
    assert_eq!(points[0]["snapshotDate"], "2024-01-31");
    assert_eq!(points[0]["totalNetWorth"], "120.5");
    assert_eq!(points[0]["complete"], true);
    assert_eq!(points.last().unwrap()["totalNetWorth"], "300");
    assert!(wealth["gaps"].as_array().unwrap().is_empty());

    let (_, dashboard, _) = json_request(state.clone(), "GET", "/api/portfolio", None, None).await;
    let row = &dashboard["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == account.as_str())
        .unwrap();
    assert_eq!(row["cashBalanceChf"], "300");
    assert_eq!(row["cashHistory"][0]["validFrom"], "2024-01-31");

    let delete = || {
        let (state, path) = (state.clone(), entry("2024-01-31"));
        async move { json_request(state, "DELETE", &path, None, None).await }
    };
    assert_eq!(delete().await.0, StatusCode::NO_CONTENT);
    let (status, body, _) = delete().await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "unknown_cash_entry");
}

#[tokio::test]
async fn a_failed_password_change_or_recovery_leaves_the_old_secrets_in_force() {
    let (_dir, state) = setup_state();
    let (cookie, recovery) = setup_and_unlock(&state).await;
    block_user_updates(&state.vault);
    let change = json!({ "currentPassword": TEST_PASSWORD, "newPassword": "another-secret" });
    let recover = json!({ "recoveryKey": recovery, "newPassword": "another-secret" });
    for (path, body) in [("change-password", &change), ("recover", &recover)] {
        let uri = format!("/api/auth/{path}");
        let (status, answer, _) = json_request(
            state.clone(),
            "POST",
            &uri,
            Some(body.clone()),
            Some(&cookie),
        )
        .await;
        assert!(
            status.is_server_error() || status.is_client_error(),
            "{path}: {answer}"
        );
        let old = kinworth_core::load_key_file(state.vault.db_path()).unwrap();
        assert!(kinworth_core::unwrap_with_password(&old, TEST_PASSWORD).is_ok());
        assert!(kinworth_core::unwrap_with_password(&old, "another-secret").is_err());
    }
    allow_user_updates(&state.vault);
    let (status, body, _) =
        json_request(state, "POST", "/api/auth/recover", Some(recover), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn hashed_assets_are_compressed_and_cached_but_pages_are_not() {
    let (dir, state) = setup_state();
    let assets = dir.path().join("static/assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(dir.path().join("static/index.html"), "<!doctype html>").unwrap();
    std::fs::write(assets.join("index-abc.js"), "plain").unwrap();
    std::fs::write(assets.join("index-abc.js.gz"), "packed").unwrap();
    let get = |uri: &'static str, encoding: &'static str| {
        let router = kinworth_server::app(state.clone());
        async move {
            let request = axum::http::Request::builder()
                .uri(uri)
                .header("accept-encoding", encoding)
                .body(axum::body::Body::empty())
                .unwrap();
            tower::ServiceExt::oneshot(router, request).await.unwrap()
        }
    };
    let cached = |response: &axum::response::Response| {
        response
            .headers()
            .get("cache-control")
            .map(|value| value.to_str().unwrap().to_string())
    };

    let packed = get("/assets/index-abc.js", "gzip").await;
    assert_eq!(packed.headers()["content-encoding"], "gzip");
    assert_eq!(packed.headers()["vary"], "accept-encoding");
    assert_eq!(
        cached(&packed).as_deref(),
        Some("public, max-age=31536000, immutable")
    );
    let plain = get("/assets/index-abc.js", "identity").await;
    assert!(!plain.headers().contains_key("content-encoding"));

    // A page and a missing asset must be asked for again after an update.
    let page = get("/", "gzip").await;
    assert_eq!(cached(&page).as_deref(), Some("no-store"));
    let missing = get("/assets/index-old.js", "gzip").await;
    assert_eq!(cached(&missing).as_deref(), Some("no-store"));
}

#[tokio::test]
async fn saving_goals_and_pension_details_over_http() {
    let (_dir, state) = insecure_state();
    let send = |method: &'static str, path: String, body: Option<Value>| {
        let state = state.clone();
        async move { json_request(state, method, &path, body, None).await }
    };
    let (_, planning, _) = send("GET", "/api/planning".into(), None).await;
    assert_eq!(planning["goals"], json!([]));
    let people = planning["people"].as_array().unwrap();
    assert_eq!(people.len(), 2, "one entry per person, none for Joint");
    let person = people[0]["memberId"].as_i64().unwrap();
    assert_eq!(people[0]["ahvMonthlyChf"], Value::Null);

    let goal = json!({
        "name": "Journey",
        "targetChf": "45'000",
        "monthlyChf": "900",
        "dueMonth": "2028-12",
        "accountKey": null,
        "savedChf": "",
        "ownerId": null
    });
    let (status, stored, _) = send("POST", "/api/planning/goals".into(), Some(goal.clone())).await;
    assert_eq!(status, StatusCode::OK, "{stored}");
    assert_eq!(stored["targetChf"], "45000");
    assert_eq!(stored["savedChf"], "0");
    assert_eq!(stored["dueMonth"], "2028-12");
    let path = format!("/api/planning/goals/{}", stored["id"]);
    let mut changed = goal.clone();
    changed["dueMonth"] = Value::Null;
    let (status, stored, _) = send("PUT", path.clone(), Some(changed)).await;
    assert_eq!(status, StatusCode::OK, "{stored}");
    assert_eq!(stored["dueMonth"], Value::Null);

    for (field, value, code) in [
        ("name", " ", "invalid_goal"),
        ("targetChf", "0", "invalid_goal"),
        ("targetChf", "", "invalid_amount"),
        ("dueMonth", "soon", "invalid_date"),
        ("accountKey", "nowhere", "unknown_account"),
    ] {
        let mut wrong = goal.clone();
        wrong[field] = json!(value);
        let (status, answer, _) = send("POST", "/api/planning/goals".into(), Some(wrong)).await;
        assert!(status.is_client_error(), "{field}: {status}");
        assert_eq!(answer["code"], code, "{field}");
    }

    let plan = json!({
        "birthYear": 1988,
        "ahvMonthlyChf": "2300",
        "fundMonthlyChf": "",
        "buyInChf": null,
        "pillar3aPayments": [{ "year": 2025, "amountChf": "5000" }]
    });
    let people = format!("/api/planning/people/{person}");
    let (status, stored, _) = send("PUT", people.clone(), Some(plan.clone())).await;
    assert_eq!(status, StatusCode::OK, "{stored}");
    assert_eq!(stored["fundMonthlyChf"], Value::Null);
    assert_eq!(stored["pillar3aPayments"], plan["pillar3aPayments"]);
    let mut early = plan;
    early["pillar3aPayments"][0]["year"] = json!(2024);
    let (status, answer, _) = send("PUT", people, Some(early)).await;
    assert!(status.is_client_error());
    assert_eq!(answer["code"], "invalid_pension_plan");

    let (status, _, _) = send("DELETE", path.clone(), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, answer, _) = send("DELETE", path, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(answer["code"], "unknown_goal");
}

#[tokio::test]
async fn investment_analysis_over_http() {
    let (_dir, state) = insecure_state();
    let send = |method: &'static str, path: &'static str, body: Option<Value>| {
        let state = state.clone();
        async move { json_request(state, method, path, body, None).await }
    };
    let (status, analysis, _) = send("GET", "/api/analysis?range=3Y&ownerId=all", None).await;
    assert_eq!(status, StatusCode::OK, "{analysis}");
    assert_eq!(analysis["range"], "3Y");
    assert_eq!(analysis["from"], Value::Null);
    assert_eq!(analysis["depotReturn"], Value::Null);
    assert_eq!(analysis["dividendsChf"], "0");
    let (status, _, _) = send("GET", "/api/analysis?range=2W", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let target = |class: &str, pct: &str| json!({ "assetClass": class, "pct": pct });
    let targets = json!([target("stocks_world", "80"), target("bonds", "20")]);
    let (status, stored, _) = send(
        "PUT",
        "/api/analysis/targets",
        Some(json!({ "targets": targets })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stored}");
    assert_eq!(stored, targets);
    for wrong in [target("stocks_world", "90"), target("art", "100")] {
        let (status, answer, _) = send(
            "PUT",
            "/api/analysis/targets",
            Some(json!({ "targets": [wrong] })),
        )
        .await;
        assert!(status.is_client_error());
        assert_eq!(answer["code"], "invalid_allocation_targets");
    }
    let (_, analysis, _) = send("GET", "/api/analysis", None).await;
    assert_eq!(analysis["targets"], targets);

    let (status, answer, _) = send(
        "PUT",
        "/api/analysis/securities/IE00SYNTH001",
        Some(json!({ "assetClass": "bonds", "terPct": "0.2" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(answer["code"], "unknown_security");
}
