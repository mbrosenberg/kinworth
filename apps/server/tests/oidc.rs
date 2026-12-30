//! OIDC login tests against a local mock identity provider.

mod common;
#[path = "oidc/session_check.rs"]
mod session_check;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use common::{setup_state, setup_state_with_oidc, started_in, TEST_PASSWORD};
use http_body_util::BodyExt;
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use kinworth_server::{app, AppState, OidcConfig};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tower::ServiceExt;

const CLIENT_ID: &str = "kinworth";
const CLIENT_SECRET: &str = "oidc-client-secret";
const ALLOWED_SUB: &str = "allowed-subject";
const ALLOWED_EMAIL: &str = "allowed@example.com";
const ADMIN_GROUP: &str = "kinworth-admins";
const MEMBER_GROUP: &str = "kinworth-users";
const VIEWER_GROUP: &str = "kinworth-viewers";
const RSA_PRIVATE_PEM: &str = include_str!("oidc_test_rsa.pem");
const RSA_N: &str = "m1O-EqpqDQuBDY_rFeFB6zwDQQ6iNeR5zUZ_VSeCst27k7otIQpPsyV8x-KhjQzpOlhfeJzIefjLNi4JBxukr4AGOTffxKfCbihU6FFuIvcpoVH_OnX8Nh0fLK6WlwIie6x8fiJi0kWeJI3tG9wh0u0Qi6SSZgSwSi_LNaoD2PsYPa21iuUjC4U6uvH3Q8M4pCJroG8k9APpoy3QGyacgFCTTnG2DdadelabFnggXtEv_NhUsO8-_BmjHPJ-a5lySDQvp8L7O1_nw314UDc2GjdsGF5gRhHkaK1HqCklanfBGNQMUmLReiOE1Uga9_88T69M18qs8JO5JKG6KLsKXw";
const RSA_E: &str = "AQAB";

#[derive(Clone)]
struct MockIdp {
    issuer: String,
    subject: String,
    email: String,
    email_verified: bool,
    name: String,
    preferred_username: String,
    groups: Arc<Mutex<Vec<String>>>,
    codes: Arc<Mutex<HashMap<String, IssuedCode>>>,
    issuer_suffix: Arc<Mutex<String>>,
    /// Tells a test that the server asks for tokens, and lets it hold back the answer.
    token_asked: Arc<tokio::sync::Notify>,
    token_gate: Arc<tokio::sync::RwLock<()>>,
    refresh: Arc<Mutex<RefreshRules>>,
}

/// How the mock provider treats refresh tokens.
#[derive(Clone, Default)]
struct RefreshRules {
    /// Hand out refresh tokens, a new one with every answer.
    enabled: bool,
    /// The refresh tokens that still work, one for each sign-in.
    live: Vec<String>,
    issued: usize,
    /// Let a sign-in use up the refresh token of the one before, and name the
    /// endpoints like Dex does.
    like_dex: bool,
    /// Answer every refresh with this status and error.
    failure: Option<(u16, &'static str)>,
    /// Subject in the refreshed ID token, if it differs.
    other_subject: Option<&'static str>,
    /// Leave the groups out of a refreshed ID token, so only userinfo has them.
    groups_only_in_userinfo: bool,
    userinfo_down: bool,
    /// Answer a refresh without an ID token.
    no_id_token: bool,
    userinfo_without_groups: bool,
    /// Only hand out a refresh token for the scope `offline_access`.
    needs_offline_access: bool,
    scopes_supported: Vec<&'static str>,
    /// Refuse the scope `offline_access`, although it is listed.
    refuses_offline_access: bool,
    /// Scopes of every sign-in so far.
    asked_scopes: Vec<String>,
}

impl RefreshRules {
    /// A new token, in place of the one that was `used` for a refresh.
    fn next_token(&mut self, used: Option<&str>) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let replaces_all = self.like_dex && used.is_none();
        self.live
            .retain(|token| !replaces_all && Some(token.as_str()) != used);
        self.issued += 1;
        let token = format!("refresh-token-{}", self.issued);
        self.live.push(token.clone());
        Some(token)
    }
}

#[derive(Clone)]
struct IssuedCode {
    nonce: String,
    challenge: String,
    redirect_uri: String,
    scope: String,
}

#[derive(Debug, Deserialize)]
struct AuthorizeQuery {
    redirect_uri: String,
    state: String,
    nonce: String,
    code_challenge: String,
    scope: String,
}

#[derive(Debug, Deserialize)]
struct TokenForm {
    grant_type: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    redirect_uri: String,
    client_id: String,
    client_secret: String,
    #[serde(default)]
    code_verifier: String,
    #[serde(default)]
    refresh_token: String,
}

fn oidc_config(issuer: &str, subjects: &str, emails: &str) -> OidcConfig {
    OidcConfig::parse(
        Some(issuer),
        None,
        Some(CLIENT_ID),
        Some(CLIENT_SECRET),
        Some("Example IdP"),
        Some(subjects),
        Some(emails),
        None,
        None,
        None,
        None,
    )
    .unwrap()
    .unwrap()
}

fn oidc_group_config(issuer: &str, admin_groups: &str, member_groups: &str) -> OidcConfig {
    OidcConfig::parse(
        Some(issuer),
        None,
        Some(CLIENT_ID),
        Some(CLIENT_SECRET),
        Some("Example IdP"),
        None,
        None,
        Some(admin_groups),
        Some(member_groups),
        Some(VIEWER_GROUP),
        None,
    )
    .unwrap()
    .unwrap()
}

async fn start_mock_idp(subject: &str, email: &str, email_verified: bool) -> (String, MockIdp) {
    start_mock_idp_with_groups(subject, email, email_verified, Vec::new()).await
}

async fn start_mock_idp_with_groups(
    subject: &str,
    email: &str,
    email_verified: bool,
    groups: Vec<String>,
) -> (String, MockIdp) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let issuer = format!("http://{addr}");
    let idp = MockIdp {
        issuer: issuer.clone(),
        subject: subject.to_string(),
        email: email.to_string(),
        email_verified,
        name: "Example User".to_string(),
        preferred_username: "example.user".to_string(),
        groups: Arc::new(Mutex::new(groups)),
        codes: Arc::new(Mutex::new(HashMap::new())),
        issuer_suffix: Arc::default(),
        token_asked: Arc::default(),
        token_gate: Arc::default(),
        refresh: Arc::default(),
    };
    let app = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/jwks", get(jwks))
        .route("/keys", get(jwks))
        .route("/authorize", get(authorize))
        .route("/auth", get(authorize))
        .route("/token", post(token))
        .route("/userinfo", get(userinfo))
        .with_state(idp.clone());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (issuer, idp)
}

async fn discovery(State(idp): State<MockIdp>) -> Json<Value> {
    let rules = idp.refresh.lock().unwrap();
    let (authorize, keys) = if rules.like_dex {
        ("auth", "keys")
    } else {
        ("authorize", "jwks")
    };
    Json(json!({
        "issuer": idp.issuer,
        "authorization_endpoint": format!("{}/{authorize}", idp.issuer),
        "token_endpoint": format!("{}/token", idp.issuer),
        "userinfo_endpoint": format!("{}/userinfo", idp.issuer),
        "jwks_uri": format!("{}/{keys}", idp.issuer),
        "scopes_supported": rules.scopes_supported,
    }))
}

async fn jwks() -> Json<Value> {
    Json(json!({
        "keys": [{
            "kty": "RSA",
            "kid": "test-key",
            "alg": "RS256",
            "use": "sig",
            "n": RSA_N,
            "e": RSA_E,
        }]
    }))
}

async fn authorize(State(idp): State<MockIdp>, Query(query): Query<AuthorizeQuery>) -> Response {
    let mut refresh = idp.refresh.lock().unwrap();
    refresh.asked_scopes.push(query.scope.clone());
    if refresh.refuses_offline_access && query.scope.contains("offline_access") {
        let location = format!(
            "{}?error=invalid_scope&state={}",
            query.redirect_uri, query.state
        );
        return Redirect::temporary(&location).into_response();
    }
    drop(refresh);
    let code = format!("code-{}", query.state);
    idp.codes.lock().unwrap().insert(
        code.clone(),
        IssuedCode {
            nonce: query.nonce,
            challenge: query.code_challenge,
            redirect_uri: query.redirect_uri.clone(),
            scope: query.scope,
        },
    );
    let location = format!("{}?code={}&state={}", query.redirect_uri, code, query.state);
    Redirect::temporary(&location).into_response()
}

async fn token(State(idp): State<MockIdp>, Form(form): Form<TokenForm>) -> Response {
    idp.token_asked.notify_one();
    let _open = idp.token_gate.read().await;
    if form.client_id != CLIENT_ID || form.client_secret != CLIENT_SECRET {
        let error = Json(json!({ "error": "invalid_client" }));
        return (StatusCode::UNAUTHORIZED, error).into_response();
    }
    if form.grant_type == "refresh_token" {
        return refresh(&idp, &form.refresh_token);
    }
    let issued = idp.codes.lock().unwrap().remove(&form.code);
    let Some(issued) = issued else {
        let error = Json(json!({ "error": "invalid_grant" }));
        return (StatusCode::BAD_REQUEST, error).into_response();
    };
    if issued.redirect_uri != form.redirect_uri {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let challenge = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        Sha256::digest(form.code_verifier.as_bytes()),
    );
    if challenge != issued.challenge {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let groups = idp.groups.lock().unwrap().clone();
    let claims = json!({
        "email": idp.email,
        "email_verified": idp.email_verified,
        "name": idp.name,
        "preferred_username": idp.preferred_username,
        "groups": groups,
        "nonce": issued.nonce,
    });
    let mut rules = idp.refresh.lock().unwrap();
    let gives_token = !rules.needs_offline_access || issued.scope.contains("offline_access");
    let refresh_token = gives_token.then(|| rules.next_token(None)).flatten();
    let id_token = id_token(&idp, &idp.subject, claims);
    token_answer(Some(id_token), refresh_token)
}

/// Answer to a refresh. A refreshed ID token has no nonce.
fn refresh(idp: &MockIdp, refresh_token: &str) -> Response {
    let rules = idp.refresh.lock().unwrap().clone();
    let failure = rules.failure.or_else(|| {
        let works = rules.enabled && rules.live.iter().any(|live| live == refresh_token);
        (!works).then_some((400, "invalid_grant"))
    });
    if let Some((status, error)) = failure {
        let status = StatusCode::from_u16(status).unwrap();
        return (status, Json(json!({ "error": error }))).into_response();
    }
    let claims = if rules.groups_only_in_userinfo {
        json!({})
    } else {
        json!({ "groups": *idp.groups.lock().unwrap() })
    };
    let subject = rules.other_subject.unwrap_or(&idp.subject);
    let id_token = (!rules.no_id_token).then(|| id_token(idp, subject, claims));
    let next = idp.refresh.lock().unwrap().next_token(Some(refresh_token));
    token_answer(id_token, next)
}

/// ID token for `subject` that also holds `claims`.
fn id_token(idp: &MockIdp, subject: &str, mut claims: Value) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".to_string());
    let base = json!({
        "iss": format!("{}{}", idp.issuer, idp.issuer_suffix.lock().unwrap()),
        "aud": CLIENT_ID,
        "sub": subject,
        "iat": now,
        "exp": now + 300,
    });
    for (key, value) in base.as_object().unwrap() {
        claims[key] = value.clone();
    }
    encode(
        &header,
        &claims,
        &EncodingKey::from_rsa_pem(RSA_PRIVATE_PEM.as_bytes()).unwrap(),
    )
    .unwrap()
}

fn token_answer(id_token: Option<String>, refresh_token: Option<String>) -> Response {
    Json(json!({
        "access_token": "access-token",
        "token_type": "Bearer",
        "id_token": id_token,
        "refresh_token": refresh_token,
    }))
    .into_response()
}

async fn userinfo(State(idp): State<MockIdp>, headers: HeaderMap) -> Response {
    let authorized = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        == Some("Bearer access-token");
    if !authorized {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if idp.refresh.lock().unwrap().userinfo_down {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let mut claims = json!({
        "sub": idp.subject,
        "email": idp.email,
        "email_verified": idp.email_verified,
        "name": idp.name,
        "preferred_username": idp.preferred_username,
    });
    if !idp.refresh.lock().unwrap().userinfo_without_groups {
        claims["groups"] = json!(*idp.groups.lock().unwrap());
    }
    Json(claims).into_response()
}

struct HttpResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl HttpResponse {
    fn location(&self) -> String {
        self.headers
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string()
    }

    fn set_cookies(&self) -> Vec<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok().map(str::to_string))
            .collect()
    }

    fn cookie_header(&self) -> String {
        self.set_cookies()
            .iter()
            .filter_map(|cookie| cookie.split(';').next().map(str::to_string))
            .filter(|cookie| !cookie.ends_with('='))
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn cache_control(&self) -> &str {
        self.headers
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    }
}

async fn request(
    state: AppState,
    method: &str,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> HttpResponse {
    let mut builder = axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:8080");
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let request = builder
        .body(match body {
            Some(value) => axum::body::Body::from(serde_json::to_vec(&value).unwrap()),
            None => axum::body::Body::empty(),
        })
        .unwrap();
    let response = app(state).oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    HttpResponse {
        status,
        headers,
        body: json,
    }
}

async fn setup_unlock_and_logout(state: &AppState) {
    let setup = request(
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
    assert_eq!(setup.status, StatusCode::OK, "{}", setup.body);
    let cookie = setup.cookie_header();
    let logout = request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(logout.status, StatusCode::NO_CONTENT);
}

async fn follow_idp_redirect(location: &str) -> String {
    let location = location.to_string();
    tokio::task::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .proxy(None)
            .timeout_global(Some(std::time::Duration::from_secs(5)))
            .build()
            .into();
        let response = agent
            .get(&location)
            .call()
            .unwrap_or_else(|err| panic!("mock IdP authorize failed: {err}"));
        response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_else(|| panic!("mock IdP did not redirect, status {}", response.status()))
            .to_string()
    })
    .await
    .unwrap()
}

fn callback_path(location: &str) -> String {
    let url = location
        .strip_prefix("http://127.0.0.1:8080")
        .unwrap_or(location);
    url.to_string()
}

#[tokio::test]
async fn oidc_status_reports_provider_when_enabled() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    let status = request(state, "GET", "/api/auth/status", None, None).await;
    assert_eq!(status.status, StatusCode::OK);
    assert_eq!(status.body["oidcEnabled"], true);
    assert_eq!(status.body["oidcProviderName"], "Example IdP");
}

#[tokio::test]
async fn oidc_status_is_disabled_by_default() {
    let (_dir, state) = setup_state_with_oidc(None);
    let status = request(state.clone(), "GET", "/api/auth/status", None, None).await;
    assert_eq!(status.body["oidcEnabled"], false);
    assert!(status.body["oidcProviderName"].is_null());
    let start = request(state, "GET", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn oidc_start_redirects_when_vault_is_locked() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    state.vault.lock().unwrap();
    let start = request(state, "GET", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.status, StatusCode::FOUND);
    assert_eq!(start.location(), "/?oidc_error=vault_locked");
}

#[tokio::test]
async fn oidc_authorization_code_flow_issues_a_session() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;

    let start = request(state.clone(), "GET", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.status, StatusCode::FOUND, "{}", start.location());
    assert_eq!(start.cache_control(), "no-store");
    assert!(start.location().starts_with(&format!("{issuer}/authorize")));
    assert!(start.location().contains("code_challenge_method=S256"));
    assert!(start.location().contains("groups"));
    let oidc_cookie = start.cookie_header();
    assert!(oidc_cookie.contains("kinworth_oidc_state="));
    let start_cookie = start
        .set_cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("kinworth_oidc_state="))
        .expect("oidc state cookie");
    assert!(start_cookie.contains("HttpOnly"));
    assert!(start_cookie.contains("SameSite=Lax"));
    assert!(start_cookie.contains("Path=/"));
    assert!(start_cookie.contains("Max-Age=600"));
    assert!(!start_cookie.contains("Secure"));

    let callback = callback_path(&follow_idp_redirect(&start.location()).await);
    let finish = request(state.clone(), "GET", &callback, None, Some(&oidc_cookie)).await;
    assert_eq!(finish.status, StatusCode::FOUND, "{}", finish.location());
    assert_eq!(finish.cache_control(), "no-store");
    assert_eq!(finish.location(), "/");
    let session = finish
        .set_cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("kinworth_session="))
        .expect("session cookie");
    assert!(session.contains("HttpOnly"));
    let session_cookie = session.split(';').next().unwrap();

    let portfolio = request(
        state.clone(),
        "GET",
        "/api/portfolio",
        None,
        Some(session_cookie),
    )
    .await;
    assert_eq!(portfolio.status, StatusCode::OK);

    let reused = request(state, "GET", &callback, None, Some(&oidc_cookie)).await;
    assert_eq!(reused.status, StatusCode::FOUND);
    assert_eq!(reused.location(), "/?oidc_error=invalid_state");
}

#[tokio::test]
async fn oidc_rejects_unauthorized_subject_and_email() {
    let (issuer, _) = start_mock_idp("other-subject", "other@example.com", true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    let start = request(state.clone(), "GET", "/api/auth/oidc/start", None, None).await;
    let callback = callback_path(&follow_idp_redirect(&start.location()).await);
    let finish = request(state, "GET", &callback, None, Some(&start.cookie_header())).await;
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");
}

#[tokio::test]
async fn oidc_callback_rejects_mismatched_state_cookie() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    let start = request(state.clone(), "GET", "/api/auth/oidc/start", None, None).await;
    let callback = callback_path(&follow_idp_redirect(&start.location()).await);
    let finish = request(
        state,
        "GET",
        &callback,
        None,
        Some("kinworth_oidc_state=wrong"),
    )
    .await;
    assert_eq!(finish.location(), "/?oidc_error=invalid_state");
}

#[tokio::test]
async fn oidc_post_start_returns_authorization_url_and_completes_login() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;

    let start = request(state.clone(), "POST", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.status, StatusCode::OK, "{}", start.body);
    assert_eq!(start.cache_control(), "no-store");
    let authorization_url = start.body["authorizationUrl"]
        .as_str()
        .expect("authorizationUrl");
    assert!(authorization_url.starts_with(&format!("{issuer}/authorize")));
    assert!(authorization_url.contains("code_challenge_method=S256"));
    let oidc_cookie = start.cookie_header();
    assert!(oidc_cookie.contains("kinworth_oidc_state="));
    let start_cookie = start
        .set_cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("kinworth_oidc_state="))
        .expect("oidc state cookie");
    assert!(start_cookie.contains("HttpOnly"));
    assert!(start_cookie.contains("SameSite=Lax"));
    assert!(start_cookie.contains("Path=/"));
    assert!(start_cookie.contains("Max-Age=600"));
    assert!(!start_cookie.contains("Secure"));

    let callback = callback_path(&follow_idp_redirect(authorization_url).await);
    let finish = request(state.clone(), "GET", &callback, None, Some(&oidc_cookie)).await;
    assert_eq!(finish.status, StatusCode::FOUND, "{}", finish.location());
    assert_eq!(finish.cache_control(), "no-store");
    assert_eq!(finish.location(), "/");
    let session = finish
        .set_cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("kinworth_session="))
        .expect("session cookie");
    let session_cookie = session.split(';').next().unwrap();
    let portfolio = request(state, "GET", "/api/portfolio", None, Some(session_cookie)).await;
    assert_eq!(portfolio.status, StatusCode::OK);
}

#[tokio::test]
async fn oidc_post_start_returns_json_when_vault_is_locked() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    state.vault.lock().unwrap();
    let start = request(state, "POST", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.status, StatusCode::LOCKED);
    assert_eq!(start.cache_control(), "no-store");
    assert_eq!(start.body["code"], "vault_locked");
}

#[tokio::test]
async fn auth_health_and_oidc_responses_are_not_cached() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    std::fs::create_dir_all(dir.path().join("static")).unwrap();
    std::fs::write(
        dir.path().join("static").join("index.html"),
        "<!doctype html><title>Kinworth</title>",
    )
    .unwrap();

    let health = request(state.clone(), "GET", "/api/health", None, None).await;
    assert_eq!(health.status, StatusCode::OK);
    assert_eq!(health.cache_control(), "no-store");

    let status = request(state.clone(), "GET", "/api/auth/status", None, None).await;
    assert_eq!(status.status, StatusCode::OK);
    assert_eq!(status.cache_control(), "no-store");

    let start = request(state.clone(), "GET", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.status, StatusCode::FOUND);
    assert_eq!(start.cache_control(), "no-store");

    let post = request(state.clone(), "POST", "/api/auth/oidc/start", None, None).await;
    assert_eq!(post.status, StatusCode::OK, "{}", post.body);
    assert_eq!(post.cache_control(), "no-store");

    let callback = request(
        state.clone(),
        "GET",
        "/api/auth/oidc/callback?error=access_denied",
        None,
        None,
    )
    .await;
    assert_eq!(callback.status, StatusCode::FOUND);
    assert_eq!(callback.cache_control(), "no-store");
    assert_eq!(callback.location(), "/?oidc_error=provider");

    let index = request(state, "GET", "/", None, None).await;
    assert_eq!(index.status, StatusCode::OK);
    assert_eq!(index.cache_control(), "no-store");
}

#[tokio::test]
async fn password_login_still_works_when_oidc_is_enabled() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    state.vault.lock().unwrap();
    state.sessions.clear_all();

    let denied = request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": "wrong-password" })),
        None,
    )
    .await;
    assert_eq!(denied.status, StatusCode::UNAUTHORIZED);

    let login = request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(login.status, StatusCode::OK, "{}", login.body);
    assert_eq!(login.body["authenticated"], true);
    assert_eq!(login.body["oidcEnabled"], true);
    let cookie = login.cookie_header();
    let portfolio = request(state, "GET", "/api/portfolio", None, Some(&cookie)).await;
    assert_eq!(portfolio.status, StatusCode::OK);
}

#[tokio::test]
async fn oidc_login_provisions_and_matches_the_users_table() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;

    let start = request(state.clone(), "GET", "/api/auth/oidc/start", None, None).await;
    let callback = callback_path(&follow_idp_redirect(&start.location()).await);
    let finish = request(
        state.clone(),
        "GET",
        &callback,
        None,
        Some(&start.cookie_header()),
    )
    .await;
    assert_eq!(finish.location(), "/");
    let session = finish
        .set_cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("kinworth_session="))
        .expect("session cookie");
    let session_cookie = session.split(';').next().unwrap();

    let status = request(
        state.clone(),
        "GET",
        "/api/auth/status",
        None,
        Some(session_cookie),
    )
    .await;
    assert_eq!(status.status, StatusCode::OK);
    assert_eq!(status.body["user"]["role"], "admin");
    assert_eq!(status.body["user"]["authMode"], "oidc");

    let users = request(
        state.clone(),
        "GET",
        "/api/admin/users",
        None,
        Some(session_cookie),
    )
    .await;
    assert_eq!(users.status, StatusCode::OK, "{}", users.body);
    let rows = users.body["users"].as_array().unwrap();
    assert!(rows.iter().any(|row| row["oidcSubject"] == ALLOWED_SUB));

    let logout = request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(session_cookie),
    )
    .await;
    assert_eq!(logout.status, StatusCode::NO_CONTENT);

    let start = request(state.clone(), "GET", "/api/auth/oidc/start", None, None).await;
    let callback = callback_path(&follow_idp_redirect(&start.location()).await);
    let finish = request(state, "GET", &callback, None, Some(&start.cookie_header())).await;
    assert_eq!(finish.location(), "/");
}

async fn complete_oidc_login(state: &AppState) -> HttpResponse {
    let start = request(state.clone(), "GET", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.status, StatusCode::FOUND, "{}", start.location());
    follow_to_provider(state, &start).await
}

/// Let the provider answer a redirect of the server, and return to the callback.
async fn follow_to_provider(state: &AppState, redirect: &HttpResponse) -> HttpResponse {
    let callback = callback_path(&follow_idp_redirect(&redirect.location()).await);
    request(
        state.clone(),
        "GET",
        &callback,
        None,
        Some(&redirect.cookie_header()),
    )
    .await
}

fn session_cookie(response: &HttpResponse) -> String {
    response
        .set_cookies()
        .into_iter()
        .find(|cookie| cookie.starts_with("kinworth_session="))
        .expect("session cookie")
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

async fn password_login(state: &AppState) -> String {
    let login = request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(login.status, StatusCode::OK, "{}", login.body);
    login.cookie_header()
}

async fn session_role(state: &AppState, cookie: &str) -> String {
    let status = request(state.clone(), "GET", "/api/auth/status", None, Some(cookie)).await;
    assert_eq!(status.status, StatusCode::OK, "{}", status.body);
    status.body["user"]["role"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

#[tokio::test]
async fn oidc_group_mapping_provisions_admin_and_member_roles() {
    let (issuer, _) = start_mock_idp_with_groups(
        "admin-subject",
        "admin-user@example.com",
        true,
        vec![ADMIN_GROUP.to_string()],
    )
    .await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let cookie = session_cookie(&finish);
    assert_eq!(session_role(&state, &cookie).await, "admin");
    let users = request(state, "GET", "/api/admin/users", None, Some(&cookie)).await;
    assert_eq!(users.status, StatusCode::OK, "{}", users.body);
    let rows = users.body["users"].as_array().unwrap();
    let provisioned = rows
        .iter()
        .find(|row| row["oidcSubject"] == "admin-subject")
        .expect("provisioned admin");
    assert_eq!(provisioned["role"], "admin");
    assert_eq!(provisioned["authMode"], "oidc");
    assert_eq!(provisioned["username"], "example.user");
    assert_eq!(provisioned["displayName"], "Example User");

    let (issuer, _) = start_mock_idp_with_groups(
        "member-subject",
        "member-user@example.com",
        true,
        vec![MEMBER_GROUP.to_string()],
    )
    .await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let cookie = session_cookie(&finish);
    assert_eq!(session_role(&state, &cookie).await, "member");
    let admin = request(state, "GET", "/api/admin/users", None, Some(&cookie)).await;
    assert_eq!(admin.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn oidc_group_mapping_prefers_admin_when_user_is_in_both_groups() {
    let (issuer, _) = start_mock_idp_with_groups(
        "both-subject",
        "both-user@example.com",
        true,
        vec![MEMBER_GROUP.to_string(), ADMIN_GROUP.to_string()],
    )
    .await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    assert_eq!(
        session_role(&state, &session_cookie(&finish)).await,
        "admin"
    );
}

#[tokio::test]
async fn oidc_group_mapping_rejects_users_outside_configured_groups() {
    let (issuer, idp) = start_mock_idp_with_groups(
        "outsider-subject",
        "outsider@example.com",
        true,
        vec!["other-group".to_string()],
    )
    .await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");

    *idp.groups.lock().unwrap() = vec![MEMBER_GROUP.to_string()];
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let cookie = session_cookie(&finish);
    assert_eq!(session_role(&state, &cookie).await, "member");
    let logout = request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(logout.status, StatusCode::NO_CONTENT);

    idp.groups.lock().unwrap().clear();
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");
}

#[tokio::test]
async fn oidc_group_mapping_syncs_roles_and_protects_the_last_admin() {
    let (issuer, idp) = start_mock_idp_with_groups(
        "sync-subject",
        "sync-user@example.com",
        true,
        vec![MEMBER_GROUP.to_string()],
    )
    .await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;

    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let cookie = session_cookie(&finish);
    assert_eq!(session_role(&state, &cookie).await, "member");
    request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&cookie),
    )
    .await;

    *idp.groups.lock().unwrap() = vec![ADMIN_GROUP.to_string()];
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let cookie = session_cookie(&finish);
    assert_eq!(session_role(&state, &cookie).await, "admin");

    let users = request(
        state.clone(),
        "GET",
        "/api/admin/users",
        None,
        Some(&cookie),
    )
    .await;
    let rows = users.body["users"].as_array().unwrap();
    let bootstrap = rows
        .iter()
        .find(|row| row["username"] == "admin")
        .expect("bootstrap admin");
    assert_eq!(bootstrap["authMode"], "local");
    let bootstrap_id = bootstrap["id"].as_str().unwrap().to_string();
    let deactivated = request(
        state.clone(),
        "PATCH",
        &format!("/api/admin/users/{bootstrap_id}"),
        Some(json!({ "isActive": false })),
        Some(&cookie),
    )
    .await;
    assert_eq!(deactivated.status, StatusCode::OK, "{}", deactivated.body);

    request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&cookie),
    )
    .await;
    *idp.groups.lock().unwrap() = vec![MEMBER_GROUP.to_string()];
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let cookie = session_cookie(&finish);
    assert_eq!(session_role(&state, &cookie).await, "admin");

    let admin_cookie = cookie;
    let users = request(
        state.clone(),
        "GET",
        "/api/admin/users",
        None,
        Some(&admin_cookie),
    )
    .await;
    let rows = users.body["users"].as_array().unwrap();
    let bootstrap = rows
        .iter()
        .find(|row| row["username"] == "admin")
        .expect("bootstrap admin");
    let bootstrap_id = bootstrap["id"].as_str().unwrap();
    let reactivated = request(
        state.clone(),
        "PATCH",
        &format!("/api/admin/users/{bootstrap_id}"),
        Some(json!({ "isActive": true })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(reactivated.status, StatusCode::OK, "{}", reactivated.body);
    request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&admin_cookie),
    )
    .await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    assert_eq!(
        session_role(&state, &session_cookie(&finish)).await,
        "member"
    );
}

#[tokio::test]
async fn oidc_group_mapping_rejects_inactive_users_and_leaves_local_accounts() {
    let (issuer, _) = start_mock_idp_with_groups(
        "inactive-subject",
        "inactive-user@example.com",
        true,
        vec![MEMBER_GROUP.to_string()],
    )
    .await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let member_cookie = session_cookie(&finish);
    request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&member_cookie),
    )
    .await;

    let admin_cookie = password_login(&state).await;
    let users = request(
        state.clone(),
        "GET",
        "/api/admin/users",
        None,
        Some(&admin_cookie),
    )
    .await;
    let rows = users.body["users"].as_array().unwrap();
    let bootstrap = rows
        .iter()
        .find(|row| row["username"] == "admin")
        .expect("bootstrap admin");
    assert_eq!(bootstrap["role"], "admin");
    assert_eq!(bootstrap["authMode"], "local");
    assert_eq!(bootstrap["isBreakGlass"], true);
    let oidc_user = rows
        .iter()
        .find(|row| row["oidcSubject"] == "inactive-subject")
        .expect("oidc member");
    let oidc_id = oidc_user["id"].as_str().unwrap().to_string();
    let deactivated = request(
        state.clone(),
        "PATCH",
        &format!("/api/admin/users/{oidc_id}"),
        Some(json!({ "isActive": false })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(deactivated.status, StatusCode::OK, "{}", deactivated.body);
    request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&admin_cookie),
    )
    .await;

    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");
}

#[tokio::test]
async fn oidc_group_mapping_settings_are_visible_to_admins() {
    let (issuer, _) = start_mock_idp_with_groups(
        "settings-subject",
        "settings-user@example.com",
        true,
        vec![ADMIN_GROUP.to_string()],
    )
    .await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    let finish = complete_oidc_login(&state).await;
    let cookie = session_cookie(&finish);
    let settings = request(state, "GET", "/api/admin/settings", None, Some(&cookie)).await;
    assert_eq!(settings.status, StatusCode::OK, "{}", settings.body);
    assert_eq!(settings.body["oidcGroupMapping"], true);
    assert_eq!(settings.body["oidcAdminGroups"], json!([ADMIN_GROUP]));
    assert_eq!(settings.body["oidcMemberGroups"], json!([MEMBER_GROUP]));
    assert_eq!(settings.body["oidcViewerGroups"], json!([VIEWER_GROUP]));
}

#[tokio::test]
async fn oidc_legacy_allowlist_still_provisions_without_group_mapping() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    assert_eq!(
        session_role(&state, &session_cookie(&finish)).await,
        "admin"
    );
}

/// Give the bootstrap administrator an SSO address and return their cookie.
async fn link_admin_to_email(state: &AppState, email: &str) -> String {
    let cookie = password_login(state).await;
    let users = request(
        state.clone(),
        "GET",
        "/api/admin/users",
        None,
        Some(&cookie),
    )
    .await;
    let id = users.body["users"][0]["id"].as_str().unwrap().to_string();
    let linked = request(
        state.clone(),
        "PATCH",
        &format!("/api/admin/users/{id}"),
        Some(json!({ "authMode": "both", "oidcEmail": email })),
        Some(&cookie),
    )
    .await;
    assert_eq!(linked.status, StatusCode::OK, "{}", linked.body);
    cookie
}

#[tokio::test]
async fn an_unverified_email_does_not_open_someone_elses_account() {
    let (issuer, _) = start_mock_idp("attacker", "owner@example.com", false).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    link_admin_to_email(&state, "owner@example.com").await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");
}

#[tokio::test]
async fn a_verified_email_is_bound_to_the_first_subject() {
    let (issuer, _) = start_mock_idp("first-subject", "owner@example.com", true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    let cookie = link_admin_to_email(&state, "owner@example.com").await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let users = request(
        state.clone(),
        "GET",
        "/api/admin/users",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(users.body["users"][0]["oidcSubject"], "first-subject");

    let (other_issuer, _) = start_mock_idp("second-subject", "owner@example.com", true).await;
    let mut state = state;
    state.oidc_env = Some(oidc_config(&other_issuer, ALLOWED_SUB, ALLOWED_EMAIL));
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");
}

#[tokio::test]
async fn a_deactivated_allowlisted_member_does_not_return_as_admin() {
    let (issuer, _) = start_mock_idp("member-subject", ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    let cookie = password_login(&state).await;
    let created = request(
        state.clone(),
        "POST",
        "/api/admin/users",
        Some(json!({
            "username": "member",
            "displayName": "Member",
            "role": "member",
            "authMode": "oidc",
            "oidcEmail": ALLOWED_EMAIL
        })),
        Some(&cookie),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let id = created.body["id"].as_str().unwrap();
    let deactivated = request(
        state.clone(),
        "PATCH",
        &format!("/api/admin/users/{id}"),
        Some(json!({ "isActive": false })),
        Some(&cookie),
    )
    .await;
    assert_eq!(deactivated.status, StatusCode::OK, "{}", deactivated.body);
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");
    let users = request(state, "GET", "/api/admin/users", None, Some(&cookie)).await;
    assert_eq!(users.body["users"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn an_issuer_that_ends_with_a_slash_is_accepted() {
    let (issuer, idp) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    *idp.issuer_suffix.lock().unwrap() = "/".to_string();
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
}

/// What the settings page sends to save the mock provider.
fn provider_form(issuer: &str) -> Value {
    json!({
        "enabled": true,
        "providerName": "Example IdP",
        "issuerUrl": issuer,
        "clientId": CLIENT_ID,
        "clientSecret": CLIENT_SECRET,
        "adminGroups": [ADMIN_GROUP],
        "memberGroups": [MEMBER_GROUP],
        "allowedEmails": []
    })
}

#[tokio::test]
async fn a_provider_from_the_settings_works_at_once_and_after_a_restart() {
    let (issuer, _) = start_mock_idp_with_groups(
        "settings-subject",
        "settings-user@example.com",
        true,
        vec![MEMBER_GROUP.to_string()],
    )
    .await;
    let (dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;

    let saved = request(
        state.clone(),
        "PUT",
        "/api/admin/sso",
        Some(provider_form(&issuer)),
        Some(&admin),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["oidcSource"], "settings");
    assert_eq!(saved.body["oidcEnabled"], true);
    assert_eq!(saved.body["issuerUrl"], issuer.as_str());
    assert_eq!(
        saved.body["oidcCallbackUrl"],
        "http://127.0.0.1:8080/api/auth/oidc/callback"
    );
    assert!(!saved.body.to_string().contains(CLIENT_SECRET));

    let health = request(state.clone(), "GET", "/api/health", None, None).await;
    assert_eq!(health.body["oidcProviderName"], "Example IdP");
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let member = session_cookie(&finish);
    assert_eq!(session_role(&state, &member).await, "member");
    // Members cannot see or change the provider.
    for (method, uri) in [
        ("PUT", "/api/admin/sso"),
        ("DELETE", "/api/admin/sso"),
        ("POST", "/api/admin/sso/test"),
    ] {
        let body = (method != "DELETE").then(|| provider_form(&issuer));
        let refused = request(state.clone(), method, uri, body, Some(&member)).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{method} {uri}");
    }

    // The secret only sits in the encrypted ledger, so a locked one has no SSO.
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let content = std::fs::read(&path).unwrap();
            let found = content
                .windows(CLIENT_SECRET.len())
                .any(|part| part == CLIENT_SECRET.as_bytes());
            assert!(!found, "{}", path.display());
        }
    }
    let locked = request(state, "POST", "/api/auth/lock", None, Some(&admin)).await;
    assert_eq!(locked.status, StatusCode::NO_CONTENT);
    let state = started_in(dir.path());
    let health = request(state.clone(), "GET", "/api/health", None, None).await;
    assert_eq!(health.body["oidcEnabled"], false);
    // Someone who comes back from the provider learns why it does not work.
    for uri in [
        "/api/auth/oidc/start",
        "/api/auth/oidc/callback?code=x&state=y",
    ] {
        let answer = request(state.clone(), "GET", uri, None, None).await;
        assert_eq!(answer.location(), "/?oidc_error=vault_locked", "{uri}");
    }
    password_login(&state).await;
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
}

#[tokio::test]
async fn locking_the_ledger_forgets_the_provider_from_the_settings() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let form = provider_form(&issuer);
    request(
        state.clone(),
        "PUT",
        "/api/admin/sso",
        Some(form),
        Some(&admin),
    )
    .await;
    let health = request(state.clone(), "GET", "/api/health", None, None).await;
    assert_eq!(health.body["oidcEnabled"], true);
    request(state.clone(), "POST", "/api/auth/lock", None, Some(&admin)).await;
    let health = request(state.clone(), "GET", "/api/health", None, None).await;
    assert_eq!(health.body["oidcEnabled"], false);
    password_login(&state).await;
    let health = request(state, "GET", "/api/health", None, None).await;
    assert_eq!(health.body["oidcEnabled"], true);
}

#[tokio::test]
async fn an_incomplete_provider_is_refused_with_its_reason() {
    let (_dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    for (field, value, code) in [
        ("issuerUrl", json!("idp.example.com"), "oidc_issuer_invalid"),
        (
            "internalIssuerUrl",
            json!("dex:5556"),
            "oidc_internal_issuer_invalid",
        ),
        ("clientId", json!(" "), "oidc_client_id_missing"),
        ("clientSecret", json!(""), "oidc_secret_missing"),
        ("providerName", json!(""), "invalid_request"),
    ] {
        let mut form = provider_form("https://idp.example.com");
        form[field] = value;
        let refused = request(
            state.clone(),
            "PUT",
            "/api/admin/sso",
            Some(form),
            Some(&admin),
        )
        .await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{field}");
        assert_eq!(refused.body["code"], code);
    }
    let mut open_to_all = provider_form("https://idp.example.com");
    open_to_all["adminGroups"] = json!([" "]);
    open_to_all["memberGroups"] = json!([]);
    let refused = request(
        state.clone(),
        "PUT",
        "/api/admin/sso",
        Some(open_to_all),
        Some(&admin),
    )
    .await;
    assert_eq!(refused.body["code"], "oidc_access_missing");
    let settings = request(state, "GET", "/api/admin/settings", None, Some(&admin)).await;
    assert_eq!(settings.body["oidcSource"], Value::Null);
}

#[tokio::test]
async fn viewer_groups_alone_are_enough_to_store_a_provider() {
    let (_dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let mut form = provider_form("https://idp.example.com");
    form["adminGroups"] = json!([]);
    form["memberGroups"] = json!([]);
    form["viewerGroups"] = json!([VIEWER_GROUP]);
    let saved = request(state, "PUT", "/api/admin/sso", Some(form), Some(&admin)).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["oidcGroupMapping"], true);
    assert_eq!(saved.body["oidcViewerGroups"], json!([VIEWER_GROUP]));
}

#[tokio::test]
async fn the_stored_secret_is_kept_but_never_sent_to_another_provider() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (other, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let send = |method: &'static str, uri: &'static str, form: Value| {
        request(state.clone(), method, uri, Some(form), Some(&admin))
    };
    let saved = send("PUT", "/api/admin/sso", provider_form(&issuer)).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);

    let mut form = provider_form(&issuer);
    form["clientSecret"] = json!("");
    form["memberGroups"] = json!([]);
    let saved = send("PUT", "/api/admin/sso", form.clone()).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let tested = send("POST", "/api/admin/sso/test", form.clone()).await;
    assert_eq!(tested.body["status"], "ok", "{}", tested.body);

    for (field, value) in [
        ("issuerUrl", json!(other)),
        ("internalIssuerUrl", json!(other)),
        ("clientId", json!("another-client")),
    ] {
        let mut changed = form.clone();
        changed[field] = value;
        for (method, uri) in [("PUT", "/api/admin/sso"), ("POST", "/api/admin/sso/test")] {
            let refused = send(method, uri, changed.clone()).await;
            assert_eq!(refused.body["code"], "oidc_secret_missing", "{field} {uri}");
        }
    }
}

#[tokio::test]
async fn the_connection_test_says_what_is_wrong() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let test = |form: Value| {
        request(
            state.clone(),
            "POST",
            "/api/admin/sso/test",
            Some(form),
            Some(&admin),
        )
    };
    let tested = test(provider_form(&issuer)).await;
    assert_eq!(tested.body, json!({ "ok": true, "status": "ok" }));

    let mut wrong_secret = provider_form(&issuer);
    wrong_secret["clientSecret"] = json!("wrong-secret-value");
    let tested = test(wrong_secret).await;
    assert_eq!(tested.body["ok"], false);
    assert_eq!(tested.body["status"], "credentials_rejected");

    let tested = test(provider_form("http://127.0.0.1:1")).await;
    assert_eq!(tested.body["ok"], false);
    assert_eq!(tested.body["status"], "provider_unusable");
    assert!(!tested.body.to_string().contains(CLIENT_SECRET));

    let settings = request(
        state.clone(),
        "GET",
        "/api/admin/settings",
        None,
        Some(&admin),
    )
    .await;
    assert_eq!(settings.body["oidcConfigured"], false);
}

#[tokio::test]
async fn the_environment_wins_over_the_settings() {
    let (issuer, _) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let form = provider_form("https://other.example.com");
    let refused = request(
        state.clone(),
        "PUT",
        "/api/admin/sso",
        Some(form.clone()),
        Some(&admin),
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.body["code"], "oidc_env_managed");
    let refused = request(
        state.clone(),
        "DELETE",
        "/api/admin/sso",
        None,
        Some(&admin),
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    let settings = request(
        state.clone(),
        "GET",
        "/api/admin/settings",
        None,
        Some(&admin),
    )
    .await;
    assert_eq!(settings.body["oidcSource"], "environment");
    assert_eq!(settings.body["issuerUrl"], issuer.as_str());
    // The test then checks what is in effect, whatever the request says.
    let tested = request(
        state,
        "POST",
        "/api/admin/sso/test",
        Some(form),
        Some(&admin),
    )
    .await;
    assert_eq!(tested.body["status"], "ok", "{}", tested.body);
}

#[tokio::test]
async fn new_rules_and_a_removed_provider_end_sso_sessions() {
    let (issuer, _) = start_mock_idp_with_groups(
        "settings-subject",
        "settings-user@example.com",
        true,
        vec![MEMBER_GROUP.to_string()],
    )
    .await;
    let (_dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let save = |form: Value| {
        request(
            state.clone(),
            "PUT",
            "/api/admin/sso",
            Some(form),
            Some(&admin),
        )
    };
    save(provider_form(&issuer)).await;
    let member = session_cookie(&complete_oidc_login(&state).await);
    let mut renamed = provider_form(&issuer);
    renamed["providerName"] = json!("Another name");
    save(renamed).await;
    assert_eq!(session_role(&state, &member).await, "member");

    let mut admins_only = provider_form(&issuer);
    admins_only["memberGroups"] = json!([]);
    save(admins_only).await;
    assert_eq!(session_role(&state, &member).await, "");
    assert_eq!(session_role(&state, &admin).await, "admin");
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");

    let removed = request(
        state.clone(),
        "DELETE",
        "/api/admin/sso",
        None,
        Some(&admin),
    )
    .await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.body);
    assert_eq!(removed.body["oidcConfigured"], false);
    assert_eq!(removed.body["oidcEnabled"], false);
    let start = request(state, "GET", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_sign_in_that_began_under_old_rules_gets_no_session() {
    let (issuer, idp) = start_mock_idp_with_groups(
        "slow-subject",
        "slow@example.com",
        true,
        vec![MEMBER_GROUP.to_string()],
    )
    .await;
    let (_dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let saved = request(
        state.clone(),
        "PUT",
        "/api/admin/sso",
        Some(provider_form(&issuer)),
        Some(&admin),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);

    // The provider answers only after the administrator has changed the groups.
    let gate = idp.token_gate.clone();
    let closed = gate.write().await;
    let login = tokio::spawn({
        let state = state.clone();
        async move { complete_oidc_login(&state).await }
    });
    idp.token_asked.notified().await;
    let mut admins_only = provider_form(&issuer);
    admins_only["memberGroups"] = json!([]);
    let saved = request(
        state.clone(),
        "PUT",
        "/api/admin/sso",
        Some(admins_only),
        Some(&admin),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    drop(closed);
    let finish = login.await.unwrap();
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");
    let users = request(state, "GET", "/api/admin/users", None, Some(&admin)).await;
    assert_eq!(users.body["users"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn another_issuer_links_the_users_again() {
    let start = |subject| {
        start_mock_idp_with_groups(
            subject,
            "moving@example.com",
            true,
            vec![MEMBER_GROUP.to_string()],
        )
    };
    let (old_issuer, _) = start("old-subject").await;
    let (new_issuer, _) = start("new-subject").await;
    let (_dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let save = |issuer: String| {
        request(
            state.clone(),
            "PUT",
            "/api/admin/sso",
            Some(provider_form(&issuer)),
            Some(&admin),
        )
    };
    let subjects = || async {
        let users = request(state.clone(), "GET", "/api/admin/users", None, Some(&admin)).await;
        users.body["users"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|user| user["authMode"] == "oidc")
            .map(|user| user["oidcSubject"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(save(old_issuer.clone()).await.status, StatusCode::OK);
    complete_oidc_login(&state).await;
    // Saving the same provider again keeps the link.
    assert_eq!(save(old_issuer).await.status, StatusCode::OK);
    assert_eq!(subjects().await, [json!("old-subject")]);

    // A detour over "no provider" is still a move to another one.
    request(
        state.clone(),
        "DELETE",
        "/api/admin/sso",
        None,
        Some(&admin),
    )
    .await;
    assert_eq!(subjects().await, [json!("old-subject")]);
    assert_eq!(save(new_issuer).await.status, StatusCode::OK);
    assert_eq!(subjects().await, [Value::Null]);
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    assert_eq!(subjects().await, [json!("new-subject")]);
}

#[tokio::test]
async fn a_prepared_user_is_linked_by_username_without_a_subject() {
    let (issuer, _) = start_mock_idp_with_groups(
        "prepared-subject",
        "prepared@example.com",
        false,
        vec![MEMBER_GROUP.to_string()],
    )
    .await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let created = request(
        state.clone(),
        "POST",
        "/api/admin/users",
        Some(json!({
            "username": "example.user",
            "displayName": "Person A",
            "role": "member",
            "authMode": "oidc"
        })),
        Some(&admin),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);

    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/");
    let users = request(state, "GET", "/api/admin/users", None, Some(&admin)).await;
    let users = users.body["users"].as_array().unwrap();
    assert_eq!(users.len(), 2);
    let user = users
        .iter()
        .find(|user| user["id"] == created.body["id"])
        .unwrap();
    assert_eq!(user["oidcSubject"], "prepared-subject");
    assert_eq!(user["displayName"], "Person A");
}

#[tokio::test]
async fn a_viewer_group_gives_a_read_only_session_and_the_strongest_group_wins() {
    let (issuer, idp) = start_mock_idp_with_groups(
        "viewer-subject",
        "viewer@example.com",
        false,
        vec![VIEWER_GROUP.to_string()],
    )
    .await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    for (groups, role, may_write) in [
        (vec![VIEWER_GROUP], "viewer", false),
        (vec![VIEWER_GROUP, MEMBER_GROUP], "member", true),
        (vec![VIEWER_GROUP, ADMIN_GROUP], "admin", true),
        (vec![VIEWER_GROUP], "viewer", false),
    ] {
        *idp.groups.lock().unwrap() = groups.iter().map(|group| group.to_string()).collect();
        let cookie = session_cookie(&complete_oidc_login(&state).await);
        assert_eq!(session_role(&state, &cookie).await, role);
        let saved = request(
            state.clone(),
            "PUT",
            "/api/projection/horizon",
            Some(json!({ "horizonYears": 7 })),
            Some(&cookie),
        )
        .await;
        assert_eq!(saved.status == StatusCode::OK, may_write, "{role}");
    }
}

#[tokio::test]
async fn a_prepared_user_gets_the_role_of_the_groups_when_linked() {
    // A prepared administrator is not linked, so a viewer cannot take it over.
    for (prepared, linked) in [("member", true), ("viewer", true), ("admin", false)] {
        let (issuer, _) = start_mock_idp_with_groups(
            "prepared-subject",
            "prepared@example.com",
            false,
            vec![VIEWER_GROUP.to_string()],
        )
        .await;
        let (_dir, state) =
            setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
        setup_unlock_and_logout(&state).await;
        let admin = password_login(&state).await;
        let created = request(
            state.clone(),
            "POST",
            "/api/admin/users",
            Some(json!({
                "username": "example.user",
                "displayName": "Person A",
                "role": prepared,
                "authMode": "oidc"
            })),
            Some(&admin),
        )
        .await;
        assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);

        let cookie = session_cookie(&complete_oidc_login(&state).await);
        assert_eq!(session_role(&state, &cookie).await, "viewer");
        let users = request(state, "GET", "/api/admin/users", None, Some(&admin)).await;
        let user = users.body["users"]
            .as_array()
            .unwrap()
            .iter()
            .find(|user| user["id"] == created.body["id"])
            .unwrap()
            .clone();
        let expected = if linked { "viewer" } else { "admin" };
        assert_eq!(user["role"], expected);
        assert_eq!(user["oidcSubject"].is_string(), linked, "{prepared}");
    }
}

#[tokio::test]
async fn a_username_opens_no_prepared_user_when_a_list_decides() {
    let (issuer, _) = start_mock_idp("stranger", "stranger@example.com", true).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    let admin = password_login(&state).await;
    let created = request(
        state.clone(),
        "POST",
        "/api/admin/users",
        Some(json!({
            "username": "example.user",
            "displayName": "Person A",
            "role": "member",
            "authMode": "oidc"
        })),
        Some(&admin),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let finish = complete_oidc_login(&state).await;
    assert_eq!(finish.location(), "/?oidc_error=unauthorized");
}

/// `actor action outcome target detail` of every audit entry, from old to new.
async fn audit_lines(state: &AppState, cookie: &str) -> Vec<String> {
    let uri = "/api/admin/audit?limit=200";
    let log = request(state.clone(), "GET", uri, None, Some(cookie)).await;
    let text = |value: &Value| value.as_str().unwrap_or("-").to_string();
    let entries = log.body["entries"].as_array().unwrap();
    entries
        .iter()
        .rev()
        .map(|entry| {
            ["actor", "action", "outcome", "target", "detail"]
                .map(|field| text(&entry[field]))
                .join(" ")
        })
        .collect()
}

#[tokio::test]
async fn sso_sign_ins_and_what_they_change_are_in_the_audit_log() {
    let groups = vec![MEMBER_GROUP.to_string()];
    let (issuer, idp) =
        start_mock_idp_with_groups("audit-subject", "audited@example.com", true, groups).await;
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    complete_oidc_login(&state).await;
    *idp.groups.lock().unwrap() = vec![ADMIN_GROUP.to_string()];
    let cookie = session_cookie(&complete_oidc_login(&state).await);
    *idp.groups.lock().unwrap() = Vec::new();
    let refused = complete_oidc_login(&state).await;
    assert_eq!(refused.location(), "/?oidc_error=unauthorized");
    let forged = "/api/auth/oidc/callback?code=x&state=forged";
    request(state.clone(), "GET", forged, None, None).await;

    let recorded = audit_lines(&state, &cookie).await.split_off(2);
    assert_eq!(
        recorded,
        [
            "- user_created success example.user method=sso, role=member, auth_mode=oidc",
            "example.user sign_in success - method=sso",
            "- user_changed success example.user method=sso, role=member->admin",
            "example.user sign_in success - method=sso",
            "example.user sign_in failure - method=sso, reason=unauthorized",
            "unknown sign_in failure - method=sso, reason=invalid_state",
        ]
    );
    let log = request(state, "GET", "/api/admin/audit", None, Some(&cookie)).await;
    assert!(!log.body.to_string().contains("audited@example.com"));
}

#[tokio::test]
async fn sso_sign_ins_that_fail_at_the_start_are_in_the_audit_log() {
    // Nothing listens on this port, like a provider that is down.
    let (_dir, state) = setup_state_with_oidc(Some(oidc_config(
        "http://127.0.0.1:1",
        ALLOWED_SUB,
        ALLOWED_EMAIL,
    )));
    setup_unlock_and_logout(&state).await;
    let start = request(state.clone(), "GET", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.location(), "/?oidc_error=provider");
    state.vault.lock().unwrap();
    let start = request(state.clone(), "POST", "/api/auth/oidc/start", None, None).await;
    assert_eq!(start.status, StatusCode::LOCKED);

    let cookie = password_login(&state).await;
    let log = request(state, "GET", "/api/admin/audit", None, Some(&cookie)).await;
    let refused: Vec<_> = log.body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["outcome"] == "failure")
        .map(|entry| ["actor", "action", "detail"].map(|field| entry[field].as_str().unwrap()))
        .collect();
    assert_eq!(
        refused,
        [
            ["unknown", "sign_in", "method=sso, reason=vault_locked"],
            ["unknown", "sign_in", "method=sso, reason=provider"],
        ]
    );
}
