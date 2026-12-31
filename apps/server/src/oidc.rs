//! Optional OpenID Connect login with PKCE, state, group mapping, and an allowlist.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::{header, HeaderMap, HeaderValue};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use rand::Rng;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::auth::{cookie_secure, RefreshToken};
use crate::config::{scope_contains, OidcConfig};

/// How long a pending OIDC login stays valid.
pub const OIDC_PENDING_TTL: Duration = Duration::from_secs(10 * 60);
/// Pending logins that are kept. Anyone can start one, so the oldest goes first.
const MAX_PENDING: usize = 1000;
/// Cookie that binds the browser to a pending OIDC `state` value.
pub const OIDC_STATE_COOKIE: &str = "kinworth_oidc_state";

const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

/// Scope that asks for a refresh token.
const OFFLINE_ACCESS: &str = "offline_access";

/// In-memory, single-use OIDC login attempts.
#[derive(Debug, Default)]
pub struct OidcPendingStore {
    pending: Mutex<HashMap<String, PendingLogin>>,
}

#[derive(Debug, Clone)]
struct PendingLogin {
    nonce: String,
    code_verifier: String,
    redirect_uri: String,
    offline_access: bool,
    created_at: Instant,
}

/// Values created at `/api/auth/oidc/start` and consumed at callback.
#[derive(Debug, Clone)]
pub struct StartedLogin {
    pub state: String,
    pub nonce: String,
    pub code_verifier: String,
    pub code_challenge: String,
    pub redirect_uri: String,
    /// Ask for `offline_access` on top of the configured scopes.
    pub offline_access: bool,
}

/// What the callback needs to finish a [`StartedLogin`].
#[derive(Debug, Clone)]
pub struct TakenLogin {
    pub nonce: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub offline_access: bool,
}

/// Identity extracted from a validated ID token and optional userinfo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcIdentity {
    pub subject: String,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub name: Option<String>,
    pub preferred_username: Option<String>,
    pub groups: Vec<String>,
}

impl OidcIdentity {
    /// Email the provider has confirmed. Only this one may identify a person,
    /// because many providers let users type any address into their profile.
    pub fn verified_email(&self) -> Option<&str> {
        self.email
            .as_deref()
            .map(str::trim)
            .filter(|email| !email.is_empty() && self.email_verified == Some(true))
    }
}

#[derive(Debug, Clone, Deserialize)]
struct DiscoveryDocument {
    issuer: Option<String>,
    authorization_endpoint: String,
    token_endpoint: String,
    userinfo_endpoint: Option<String>,
    jwks_uri: Option<String>,
    scopes_supported: Option<Vec<String>>,
}

/// Answer of the token endpoint. It holds secrets, so it has no `Debug`.
#[derive(Deserialize)]
pub struct TokenResponse {
    access_token: Option<String>,
    id_token: Option<String>,
    refresh_token: Option<RefreshToken>,
}

impl TokenResponse {
    /// The refresh token, if the provider gave one.
    pub fn take_refresh_token(&mut self) -> Option<RefreshToken> {
        self.refresh_token
            .take()
            .filter(|token| !token.expose().is_empty())
    }
}

/// Why a check of an open session did not confirm the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshFailure {
    /// The provider does not let this person in any more.
    Refused(String),
    /// The refresh token does not work any more. The person may be locked out, or
    /// only this one sign-in has ended.
    TokenInvalid(String),
    /// The provider rejects the client, which only an administrator can repair.
    ClientRejected(String),
    /// The provider could not be reached or gave no usable answer.
    Unanswered(String),
}

#[derive(Debug, Deserialize)]
struct JwkSet {
    keys: Vec<Jwk>,
}

#[derive(Debug, Deserialize)]
struct Jwk {
    kty: String,
    kid: Option<String>,
    n: Option<String>,
    e: Option<String>,
    alg: Option<String>,
}

#[derive(Debug, Deserialize)]
struct IdTokenClaims {
    iss: String,
    aud: Audience,
    exp: i64,
    nonce: Option<String>,
    sub: String,
    email: Option<String>,
    email_verified: Option<bool>,
    name: Option<String>,
    preferred_username: Option<String>,
    groups: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn contains(&self, client_id: &str) -> bool {
        match self {
            Self::One(value) => value == client_id,
            Self::Many(values) => values.iter().any(|value| value == client_id),
        }
    }
}

#[derive(Debug, Deserialize)]
struct UserInfo {
    sub: Option<String>,
    email: Option<String>,
    email_verified: Option<bool>,
    name: Option<String>,
    preferred_username: Option<String>,
    groups: Option<Value>,
}

/// Resolved endpoints for one login or callback.
#[derive(Debug, Clone)]
pub struct ResolvedEndpoints {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: Option<String>,
    pub jwks_uri: String,
    /// The sign-in should ask for `offline_access` on top of the configured scopes.
    pub add_offline_access: bool,
    /// A sign-in uses up the refresh token of an earlier one by the same person.
    pub keeps_one_refresh_token: bool,
}

impl OidcPendingStore {
    pub fn insert(&self, started: &StartedLogin) {
        if let Ok(mut pending) = self.pending.lock() {
            prune_pending(&mut pending, Instant::now());
            if pending.len() >= MAX_PENDING {
                let oldest = pending
                    .iter()
                    .min_by_key(|(_, entry)| entry.created_at)
                    .map(|(state, _)| state.clone());
                if let Some(oldest) = oldest {
                    pending.remove(&oldest);
                }
            }
            pending.insert(
                started.state.clone(),
                PendingLogin {
                    nonce: started.nonce.clone(),
                    code_verifier: started.code_verifier.clone(),
                    redirect_uri: started.redirect_uri.clone(),
                    offline_access: started.offline_access,
                    created_at: Instant::now(),
                },
            );
        }
    }

    /// Forget every pending login, because it belongs to another provider now.
    pub fn clear(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.clear();
        }
    }

    /// Consume a pending login. Returns `None` when the state is unknown, expired, or reused.
    pub fn take(&self, state: &str) -> Option<TakenLogin> {
        let Ok(mut pending) = self.pending.lock() else {
            return None;
        };
        prune_pending(&mut pending, Instant::now());
        pending.remove(state).map(|entry| TakenLogin {
            nonce: entry.nonce,
            code_verifier: entry.code_verifier,
            redirect_uri: entry.redirect_uri,
            offline_access: entry.offline_access,
        })
    }
}

fn prune_pending(pending: &mut HashMap<String, PendingLogin>, now: Instant) {
    pending.retain(|_, entry| now.saturating_duration_since(entry.created_at) < OIDC_PENDING_TTL);
}

pub fn start_login(redirect_uri: String, offline_access: bool) -> StartedLogin {
    let state = random_token();
    let nonce = random_token();
    let code_verifier = random_token();
    let code_challenge = pkce_challenge(&code_verifier);
    StartedLogin {
        state,
        nonce,
        code_verifier,
        code_challenge,
        redirect_uri,
        offline_access,
    }
}

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn callback_redirect_uri(headers: &HeaderMap) -> Result<String, String> {
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "missing Host header".to_string())?;
    let scheme = if cookie_secure(headers) {
        "https"
    } else {
        "http"
    };
    Ok(format!("{scheme}://{host}/api/auth/oidc/callback"))
}

pub fn authorization_url(
    endpoints: &ResolvedEndpoints,
    config: &OidcConfig,
    started: &StartedLogin,
) -> String {
    let mut url = endpoints.authorization_endpoint.clone();
    let separator = if url.contains('?') { '&' } else { '?' };
    url.push(separator);
    let mut scopes = config.scopes.clone();
    if started.offline_access {
        scopes = format!("{scopes} {OFFLINE_ACCESS}");
    }
    let params = [
        ("response_type", "code"),
        ("client_id", config.client_id.as_str()),
        ("redirect_uri", started.redirect_uri.as_str()),
        ("scope", scopes.as_str()),
        ("state", started.state.as_str()),
        ("nonce", started.nonce.as_str()),
        ("code_challenge", started.code_challenge.as_str()),
        ("code_challenge_method", "S256"),
    ];
    url.push_str(
        &params
            .iter()
            .map(|(key, value)| format!("{key}={}", percent_encode(value)))
            .collect::<Vec<_>>()
            .join("&"),
    );
    url
}

pub fn resolve_endpoints(config: &OidcConfig) -> Result<ResolvedEndpoints, String> {
    let discovery_url = format!(
        "{}/.well-known/openid-configuration",
        config.internal_issuer_url
    );
    let document: DiscoveryDocument = get_json(&discovery_url)?;
    if let Some(issuer) = document.issuer.as_deref() {
        let issuer = issuer.trim_end_matches('/');
        if issuer != config.issuer_url && issuer != config.internal_issuer_url {
            return Err(format!(
                "OIDC discovery issuer '{issuer}' does not match the configured issuer"
            ));
        }
    }
    let keeps_one_refresh_token = is_dex(&document);
    let authorization_endpoint = rewrite_public_url(
        &document.authorization_endpoint,
        &config.internal_issuer_url,
        &config.issuer_url,
    );
    let jwks_uri = document
        .jwks_uri
        .unwrap_or_else(|| format!("{}/.well-known/jwks.json", config.internal_issuer_url));
    Ok(ResolvedEndpoints {
        authorization_endpoint,
        token_endpoint: document.token_endpoint,
        userinfo_endpoint: document.userinfo_endpoint,
        jwks_uri,
        add_offline_access: adds_offline_access(
            config,
            &document.scopes_supported.unwrap_or_default(),
        ),
        keeps_one_refresh_token,
    })
}

/// Whether a sign-in asks for `offline_access`, although the configuration does
/// not name it.
///
/// Some providers give no refresh token without it. At Pocket ID, the token would
/// end with the browser session there. Keycloak needs no scope, and with it would
/// leave an offline session behind that outlives the sign-out.
fn adds_offline_access(config: &OidcConfig, supported: &[String]) -> bool {
    let keycloak = config.issuer_url.contains("/realms/");
    !keycloak
        && !scope_contains(&config.scopes, OFFLINE_ACCESS)
        && supported.iter().any(|scope| scope == OFFLINE_ACCESS)
}

/// Whether the provider is Dex, going by the paths of its endpoints.
///
/// Dex keeps one refresh token for each person and client, and answers for a
/// replaced one like for a revoked one. Only here may a session outlive its token.
fn is_dex(document: &DiscoveryDocument) -> bool {
    document
        .authorization_endpoint
        .strip_suffix("/auth")
        .is_some_and(|base| {
            document.token_endpoint == format!("{base}/token")
                && document.jwks_uri.as_deref() == Some(format!("{base}/keys").as_str())
        })
}

/// What a test of the provider found out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderProbe {
    /// The provider knows the client and its secret.
    Accepted,
    /// The provider answers, but does not say whether the secret is right.
    Reachable,
    CredentialsRejected,
    Unusable(String),
}

/// Test everything of a sign-in that works without a person: the discovery
/// document, the signing keys, and the client with its secret.
pub fn probe_provider(config: &OidcConfig, redirect_uri: &str) -> ProviderProbe {
    let endpoints = match resolve_endpoints(config) {
        Ok(endpoints) => endpoints,
        Err(err) => return ProviderProbe::Unusable(err),
    };
    let signing_key = get_json::<JwkSet>(&endpoints.jwks_uri)
        .and_then(|jwks| select_jwk(&jwks, None).map(|_| ()));
    if let Err(err) = signing_key {
        return ProviderProbe::Unusable(err);
    }
    // A provider checks the client before the code. So a made-up code tells a
    // wrong secret (`invalid_client`) from a right one (`invalid_grant`).
    let answer = ureq::Agent::from(http_config().http_status_as_error(false).build())
        .post(&endpoints.token_endpoint)
        .header("Accept", "application/json")
        .send_form([
            ("grant_type", "authorization_code"),
            ("code", "connection-test"),
            ("redirect_uri", redirect_uri),
            ("client_id", config.client_id.as_str()),
            ("client_secret", config.client_secret.as_str()),
            ("code_verifier", random_token().as_str()),
        ]);
    let mut response = match answer {
        Ok(response) => response,
        Err(err) => {
            return ProviderProbe::Unusable(format!(
                "OIDC request to {} failed: {err}",
                endpoints.token_endpoint
            ))
        }
    };
    let body: Value = response.body_mut().read_json().unwrap_or(Value::Null);
    match body.get("error").and_then(Value::as_str) {
        Some("invalid_grant") => ProviderProbe::Accepted,
        Some("invalid_client" | "unauthorized_client") => ProviderProbe::CredentialsRejected,
        _ => ProviderProbe::Reachable,
    }
}

pub fn rewrite_public_url(url: &str, internal_issuer: &str, public_issuer: &str) -> String {
    if internal_issuer == public_issuer {
        return url.to_string();
    }
    if let Some(rest) = url.strip_prefix(internal_issuer) {
        format!("{public_issuer}{rest}")
    } else {
        url.to_string()
    }
}

pub fn exchange_code(
    config: &OidcConfig,
    endpoints: &ResolvedEndpoints,
    code: &str,
    code_verifier: &str,
    redirect_uri: &str,
) -> Result<TokenResponse, String> {
    let agent = http_agent();
    let response = agent
        .post(&endpoints.token_endpoint)
        .header("Accept", "application/json")
        .send_form([
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("client_id", config.client_id.as_str()),
            ("client_secret", config.client_secret.as_str()),
            ("code_verifier", code_verifier),
        ])
        .map_err(|err| format!("OIDC token exchange failed: {err}"))?;
    response
        .into_body()
        .read_json()
        .map_err(|err| format!("OIDC token response was not JSON: {err}"))
}

/// Exchange a refresh token for new tokens.
pub fn refresh_tokens(
    config: &OidcConfig,
    endpoints: &ResolvedEndpoints,
    refresh_token: &RefreshToken,
) -> Result<TokenResponse, RefreshFailure> {
    let mut response = ureq::Agent::from(http_config().http_status_as_error(false).build())
        .post(&endpoints.token_endpoint)
        .header("Accept", "application/json")
        .send_form([
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.expose()),
            ("client_id", config.client_id.as_str()),
            ("client_secret", config.client_secret.as_str()),
        ])
        .map_err(|err| RefreshFailure::Unanswered(format!("OIDC refresh failed: {err}")))?;
    let status = response.status().as_u16();
    if status == 200 {
        return response.body_mut().read_json().map_err(|err| {
            RefreshFailure::Unanswered(format!("OIDC refresh response was not JSON: {err}"))
        });
    }
    let body: Value = response.body_mut().read_json().unwrap_or(Value::Null);
    Err(refresh_error(
        status,
        body.get("error").and_then(Value::as_str),
    ))
}

/// Sort an error answer to a refresh. Only one that clearly speaks about the
/// person may end a session at once.
fn refresh_error(status: u16, error: Option<&str>) -> RefreshFailure {
    let text = format!(
        "the provider answered {status} {}",
        error.unwrap_or_default()
    );
    if status >= 500 {
        return RefreshFailure::Unanswered(text);
    }
    match error {
        Some("invalid_grant") => RefreshFailure::TokenInvalid(text),
        Some("access_denied" | "login_required" | "interaction_required" | "consent_required") => {
            RefreshFailure::Refused(text)
        }
        Some("invalid_client" | "unauthorized_client" | "unsupported_grant_type") => {
            RefreshFailure::ClientRejected(text)
        }
        _ => RefreshFailure::Unanswered(text),
    }
}

/// The groups of `subject` after a refresh, from the ID token and userinfo like
/// at a sign-in. Empty when a list decides, because then no group counts.
///
/// Missing groups end a session. So the answer is unknown and not empty when
/// userinfo fails and the ID token names no groups, or when there is no ID token
/// and userinfo does not mention groups either.
pub fn refreshed_groups(
    config: &OidcConfig,
    endpoints: &ResolvedEndpoints,
    tokens: &TokenResponse,
    subject: &str,
) -> Result<Vec<String>, RefreshFailure> {
    let same_person = |found: &str| {
        if found == subject {
            return Ok(());
        }
        Err(RefreshFailure::Refused(
            "the provider answered for another subject".to_string(),
        ))
    };
    let claims = tokens
        .id_token
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(|id_token| decode_id_token(config, endpoints, id_token))
        .transpose()
        .map_err(RefreshFailure::Unanswered)?;
    if let Some(claims) = &claims {
        same_person(&claims.sub)?;
    }
    if !config.group_mapping_enabled() {
        return Ok(Vec::new());
    }
    let from_token = claims.as_ref().and_then(|claims| claims.groups.as_ref());
    let mut groups = parse_groups_claim(from_token);
    let userinfo = match (
        endpoints.userinfo_endpoint.as_deref(),
        tokens.access_token.as_deref(),
    ) {
        (Some(url), Some(access_token)) => Some(fetch_userinfo(url, access_token)),
        _ => None,
    };
    match userinfo {
        Some(Ok(userinfo)) => {
            match userinfo.sub.as_deref() {
                Some(sub) => same_person(sub)?,
                None if claims.is_none() => {
                    return Err(RefreshFailure::Unanswered(
                        "OIDC userinfo did not name a subject".to_string(),
                    ))
                }
                None => {}
            }
            if claims.is_none() && userinfo.groups.is_none() {
                return Err(RefreshFailure::Unanswered(
                    "the refresh returned no id_token and userinfo names no groups".to_string(),
                ));
            }
            merge_groups(&mut groups, parse_groups_claim(userinfo.groups.as_ref()));
        }
        Some(Err(err)) if from_token.is_none() => return Err(RefreshFailure::Unanswered(err)),
        None if claims.is_none() => {
            return Err(RefreshFailure::Unanswered(
                "the refresh returned neither an id_token nor userinfo".to_string(),
            ))
        }
        _ => {}
    }
    Ok(groups)
}

/// Check the signature, issuer, audience, and lifetime of an ID token.
fn decode_id_token(
    config: &OidcConfig,
    endpoints: &ResolvedEndpoints,
    id_token: &str,
) -> Result<IdTokenClaims, String> {
    let header =
        decode_header(id_token).map_err(|err| format!("invalid id_token header: {err}"))?;
    if header.alg != Algorithm::RS256 {
        return Err(format!("unsupported id_token algorithm {:?}", header.alg));
    }
    let jwks: JwkSet = get_json(&endpoints.jwks_uri)?;
    let jwk = select_jwk(&jwks, header.kid.as_deref())?;
    let decoding_key = DecodingKey::from_rsa_components(
        jwk.n.as_deref().ok_or("JWKS RSA key is missing n")?,
        jwk.e.as_deref().ok_or("JWKS RSA key is missing e")?,
    )
    .map_err(|err| format!("invalid JWKS RSA key: {err}"))?;
    let mut validation = Validation::new(Algorithm::RS256);
    // Some providers end their issuer with a slash. The configured URL has none.
    let issuer_with_slash = format!("{}/", config.issuer_url);
    validation.set_issuer(&[config.issuer_url.as_str(), issuer_with_slash.as_str()]);
    validation.set_audience(&[config.client_id.as_str()]);
    validation.validate_exp = true;
    let claims = decode::<IdTokenClaims>(id_token, &decoding_key, &validation)
        .map_err(|err| format!("id_token validation failed: {err}"))?
        .claims;
    if claims.iss.trim_end_matches('/') != config.issuer_url {
        return Err("id_token issuer does not match the configured issuer".to_string());
    }
    if !claims.aud.contains(&config.client_id) {
        return Err("id_token audience does not include the client id".to_string());
    }
    if claims.exp <= chrono::Utc::now().timestamp() {
        return Err("id_token is expired".to_string());
    }
    Ok(claims)
}

pub fn validate_identity(
    config: &OidcConfig,
    endpoints: &ResolvedEndpoints,
    tokens: &TokenResponse,
    nonce: &str,
) -> Result<OidcIdentity, String> {
    let id_token = tokens
        .id_token
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "OIDC token response did not include an id_token".to_string())?;
    let claims = decode_id_token(config, endpoints, id_token)?;
    if claims.nonce.as_deref() != Some(nonce) {
        return Err("id_token nonce does not match the login request".to_string());
    }
    let mut identity = OidcIdentity {
        subject: claims.sub,
        email: claims.email,
        email_verified: claims.email_verified,
        name: nonempty_claim(claims.name),
        preferred_username: nonempty_claim(claims.preferred_username),
        groups: parse_groups_claim(claims.groups.as_ref()),
    };
    if let (Some(userinfo_endpoint), Some(access_token)) = (
        endpoints.userinfo_endpoint.as_deref(),
        tokens.access_token.as_deref(),
    ) {
        if let Ok(userinfo) = fetch_userinfo(userinfo_endpoint, access_token) {
            if let Some(sub) = userinfo.sub.as_deref() {
                if sub != identity.subject {
                    return Err("userinfo subject does not match the id_token".to_string());
                }
            }
            // The verified flag only counts for the address it came with.
            if identity.email.is_none() {
                identity.email = userinfo.email;
                identity.email_verified = userinfo.email_verified;
            } else if identity.email_verified.is_none() && identity.email == userinfo.email {
                identity.email_verified = userinfo.email_verified;
            }
            if identity.name.is_none() {
                identity.name = nonempty_claim(userinfo.name);
            }
            if identity.preferred_username.is_none() {
                identity.preferred_username = nonempty_claim(userinfo.preferred_username);
            }
            merge_groups(
                &mut identity.groups,
                parse_groups_claim(userinfo.groups.as_ref()),
            );
        }
    }
    Ok(identity)
}

/// Map OIDC groups to a role. The strongest match wins: admin, member, viewer.
pub fn resolve_group_role(config: &OidcConfig, groups: &[String]) -> Option<&'static str> {
    if group_list_matches(groups, &config.admin_groups) {
        return Some(kinworth_core::ROLE_ADMIN);
    }
    if group_list_matches(groups, &config.member_groups) {
        return Some(kinworth_core::ROLE_MEMBER);
    }
    if group_list_matches(groups, &config.viewer_groups) {
        return Some(kinworth_core::ROLE_VIEWER);
    }
    None
}

/// Parse a `groups` claim that may be an array of strings or a single string.
///
/// Array items are whole names. Splitting them would turn the group
/// `Print Admins` into the group `Admins`.
pub fn parse_groups_claim(value: Option<&Value>) -> Vec<String> {
    let Some(value) = value else {
        return Vec::new();
    };
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|group| !group.is_empty())
            .map(str::to_string)
            .collect(),
        Value::String(raw) => split_group_tokens(raw),
        _ => Vec::new(),
    }
}

fn split_group_tokens(raw: &str) -> Vec<String> {
    raw.split(|ch: char| ch == ',' || ch.is_whitespace())
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

fn merge_groups(existing: &mut Vec<String>, extra: Vec<String>) {
    for group in extra {
        if !existing
            .iter()
            .any(|current| current.eq_ignore_ascii_case(&group))
        {
            existing.push(group);
        }
    }
}

fn group_list_matches(user_groups: &[String], configured: &[String]) -> bool {
    if configured.is_empty() {
        return false;
    }
    user_groups.iter().any(|group| {
        let group = group.trim();
        configured
            .iter()
            .any(|allowed| allowed.trim().eq_ignore_ascii_case(group))
    })
}

fn nonempty_claim(value: Option<String>) -> Option<String> {
    value
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
}

pub fn identity_allowed(config: &OidcConfig, identity: &OidcIdentity) -> bool {
    if config
        .allowed_subjects
        .iter()
        .any(|subject| subject == &identity.subject)
    {
        return true;
    }
    if config.allowed_emails.is_empty() {
        return false;
    }
    identity.verified_email().is_some_and(|email| {
        let email = email.to_ascii_lowercase();
        config
            .allowed_emails
            .iter()
            .any(|allowed| allowed == &email)
    })
}

pub fn oidc_state_cookie(headers: &HeaderMap) -> Option<String> {
    cookie_value(headers, OIDC_STATE_COOKIE)
}

pub fn set_oidc_state_cookie(state: &str, secure: bool) -> HeaderValue {
    let secure_flag = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{OIDC_STATE_COOKIE}={state}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{secure_flag}",
        OIDC_PENDING_TTL.as_secs()
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("kinworth_oidc_state=; Path=/"))
}

pub fn clear_oidc_state_cookie() -> HeaderValue {
    HeaderValue::from_static("kinworth_oidc_state=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0")
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    cookie.split(';').find_map(|part| {
        let part = part.trim();
        part.strip_prefix(&format!("{name}="))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    })
}

fn fetch_userinfo(url: &str, access_token: &str) -> Result<UserInfo, String> {
    let response = http_agent()
        .get(url)
        .header("Authorization", &format!("Bearer {access_token}"))
        .header("Accept", "application/json")
        .call()
        .map_err(|err| format!("OIDC userinfo request failed: {err}"))?;
    response
        .into_body()
        .read_json()
        .map_err(|err| format!("OIDC userinfo response was not JSON: {err}"))
}

fn get_json<T: for<'de> Deserialize<'de>>(url: &str) -> Result<T, String> {
    let response = http_agent()
        .get(url)
        .header("Accept", "application/json")
        .call()
        .map_err(|err| format!("OIDC request to {url} failed: {err}"))?;
    response
        .into_body()
        .read_json()
        .map_err(|err| format!("OIDC response from {url} was not JSON: {err}"))
}

fn http_agent() -> ureq::Agent {
    http_config().build().into()
}

fn http_config() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder()
        .timeout_global(Some(HTTP_TIMEOUT))
        .user_agent("kinworth-server")
        .max_redirects(0)
        .proxy(None)
}

fn select_jwk<'a>(jwks: &'a JwkSet, kid: Option<&str>) -> Result<&'a Jwk, String> {
    let rsa_keys: Vec<&Jwk> = jwks
        .keys
        .iter()
        .filter(|key| key.kty == "RSA" && key.n.is_some() && key.e.is_some())
        .collect();
    if let Some(kid) = kid {
        return rsa_keys
            .into_iter()
            .find(|key| key.kid.as_deref() == Some(kid))
            .ok_or_else(|| format!("JWKS does not contain kid '{kid}'"));
    }
    match rsa_keys.as_slice() {
        [only] => Ok(*only),
        [] => Err("JWKS does not contain an RSA signing key".to_string()),
        _ => rsa_keys
            .into_iter()
            .find(|key| key.alg.as_deref() == Some("RS256") || key.alg.is_none())
            .ok_or_else(|| "JWKS does not contain an RS256 signing key".to_string()),
    }
}

fn percent_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::OidcConfig;

    fn sample_config() -> OidcConfig {
        OidcConfig::parse(
            Some("https://idp.example.com"),
            Some("http://dex:5556"),
            Some("kinworth"),
            Some("secret"),
            Some("Dex"),
            Some("allowed-sub"),
            Some("allowed@example.com"),
            None,
            None,
            None,
            None,
        )
        .unwrap()
        .unwrap()
    }

    #[test]
    fn pkce_challenge_is_s256_base64url() {
        let challenge = pkce_challenge("verifier");
        assert!(!challenge.contains('+'));
        assert!(!challenge.contains('/'));
        assert!(!challenge.contains('='));
        assert_eq!(challenge, pkce_challenge("verifier"));
        assert_ne!(challenge, pkce_challenge("other"));
    }

    #[test]
    fn rewrite_swaps_the_internal_issuer_prefix() {
        assert_eq!(
            rewrite_public_url(
                "http://dex:5556/auth",
                "http://dex:5556",
                "https://idp.example.com"
            ),
            "https://idp.example.com/auth"
        );
        assert_eq!(
            rewrite_public_url(
                "https://idp.example.com/auth",
                "http://dex:5556",
                "https://idp.example.com"
            ),
            "https://idp.example.com/auth"
        );
    }

    #[test]
    fn allowlist_accepts_subject_or_verified_email() {
        let config = sample_config();
        assert!(identity_allowed(
            &config,
            &OidcIdentity {
                subject: "allowed-sub".into(),
                email: None,
                email_verified: None,
                name: None,
                preferred_username: None,
                groups: Vec::new(),
            }
        ));
        assert!(identity_allowed(
            &config,
            &OidcIdentity {
                subject: "other".into(),
                email: Some("Allowed@Example.COM".into()),
                email_verified: Some(true),
                name: None,
                preferred_username: None,
                groups: Vec::new(),
            }
        ));
        assert!(!identity_allowed(
            &config,
            &OidcIdentity {
                subject: "other".into(),
                email: Some("allowed@example.com".into()),
                email_verified: Some(false),
                name: None,
                preferred_username: None,
                groups: Vec::new(),
            }
        ));
        assert!(!identity_allowed(
            &config,
            &OidcIdentity {
                subject: "other".into(),
                email: Some("nobody@example.com".into()),
                email_verified: None,
                name: None,
                preferred_username: None,
                groups: Vec::new(),
            }
        ));
    }

    #[test]
    fn a_flood_of_sign_ins_only_pushes_out_the_oldest() {
        let store = OidcPendingStore::default();
        let started: Vec<_> = (0..MAX_PENDING + 2)
            .map(|_| start_login(String::new(), false))
            .collect();
        started.iter().for_each(|login| store.insert(login));
        assert_eq!(store.pending.lock().unwrap().len(), MAX_PENDING);
        assert!(store.take(&started[1].state).is_none());
        assert!(store.take(&started[2].state).is_some());
        assert!(store.take(&started[MAX_PENDING + 1].state).is_some());
    }

    #[test]
    fn pending_state_is_single_use() {
        let store = OidcPendingStore::default();
        let started = start_login("http://127.0.0.1:8080/api/auth/oidc/callback".into(), false);
        store.insert(&started);
        assert!(store.take(&started.state).is_some());
        assert!(store.take(&started.state).is_none());
    }

    #[test]
    fn offline_access_is_only_added_where_the_provider_lists_it() {
        let listed = ["openid".to_string(), OFFLINE_ACCESS.to_string()];
        let mut config = sample_config();
        assert!(adds_offline_access(&config, &listed));
        assert!(!adds_offline_access(&config, &listed[..1]));
        config.scopes = "openid offline_access".to_string();
        assert!(!adds_offline_access(&config, &listed));

        let mut keycloak = sample_config();
        keycloak.issuer_url = "https://idp.example.com/realms/home".to_string();
        assert!(!adds_offline_access(&keycloak, &listed));
    }

    #[test]
    fn dex_is_told_from_other_providers_by_its_endpoints() {
        let document = |auth: &str, token: &str, keys: &str| DiscoveryDocument {
            issuer: None,
            authorization_endpoint: format!("https://idp.example.com{auth}"),
            token_endpoint: format!("https://idp.example.com{token}"),
            userinfo_endpoint: None,
            jwks_uri: Some(format!("https://idp.example.com{keys}")),
            scopes_supported: None,
        };
        assert!(is_dex(&document("/auth", "/token", "/keys")));
        assert!(is_dex(&document("/dex/auth", "/dex/token", "/dex/keys")));
        for (auth, token, keys) in [
            ("/authorize", "/api/oidc/token", "/.well-known/jwks.json"),
            (
                "/realms/home/protocol/openid-connect/auth",
                "/realms/home/protocol/openid-connect/token",
                "/realms/home/protocol/openid-connect/certs",
            ),
            ("/auth", "/other/token", "/keys"),
        ] {
            assert!(!is_dex(&document(auth, token, keys)), "{auth}");
        }
    }

    #[test]
    fn only_an_answer_about_the_person_counts_as_refused() {
        for (status, error, refused) in [
            (400, Some("invalid_grant"), true),
            (400, Some("login_required"), true),
            (403, Some("access_denied"), true),
            (500, Some("invalid_grant"), false),
            (429, None, false),
            (404, None, false),
            (400, Some("invalid_request"), false),
            (401, Some("invalid_client"), false),
        ] {
            let failure = refresh_error(status, error);
            assert_eq!(
                matches!(
                    failure,
                    RefreshFailure::Refused(_) | RefreshFailure::TokenInvalid(_)
                ),
                refused,
                "{failure:?}"
            );
        }
        assert!(matches!(
            refresh_error(401, Some("invalid_client")),
            RefreshFailure::ClientRejected(_)
        ));
    }

    #[test]
    fn groups_claim_parses_arrays_and_strings() {
        assert_eq!(
            parse_groups_claim(Some(&serde_json::json!([" Admins ", "users"]))),
            vec!["Admins", "users"]
        );
        assert_eq!(
            parse_groups_claim(Some(&serde_json::json!(["Print Admins"]))),
            vec!["Print Admins"]
        );
        assert_eq!(
            parse_groups_claim(Some(&serde_json::json!("admins, users"))),
            vec!["admins", "users"]
        );
        assert!(parse_groups_claim(None).is_empty());
    }

    #[test]
    fn the_strongest_group_role_wins_and_case_does_not_matter() {
        let config = OidcConfig::parse(
            Some("https://idp.example.com"),
            None,
            Some("kinworth"),
            Some("secret"),
            None,
            None,
            None,
            Some("Kinworth-Admins"),
            Some("kinworth-users"),
            Some("kinworth-viewers"),
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            resolve_group_role(&config, &[" kinworth-admins ".into()]),
            Some(kinworth_core::ROLE_ADMIN)
        );
        assert_eq!(
            resolve_group_role(&config, &["KINWORTH-USERS".into()]),
            Some(kinworth_core::ROLE_MEMBER)
        );
        assert_eq!(
            resolve_group_role(
                &config,
                &["kinworth-users".into(), "kinworth-admins".into()]
            ),
            Some(kinworth_core::ROLE_ADMIN)
        );
        assert_eq!(
            resolve_group_role(&config, &["Kinworth-Viewers".into()]),
            Some(kinworth_core::ROLE_VIEWER)
        );
        assert_eq!(
            resolve_group_role(
                &config,
                &["kinworth-viewers".into(), "kinworth-users".into()]
            ),
            Some(kinworth_core::ROLE_MEMBER)
        );
        assert_eq!(resolve_group_role(&config, &["other".into()]), None);
    }
}
