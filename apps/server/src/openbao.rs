//! OpenBao / Vault HTTP API v1 client and on-disk auto-unlock configuration.
//!
//! The SQLCipher data-encryption key can be stored in KV v2 so the server can
//! unlock on boot. OpenBao is then the only key manager: while it is sealed or
//! unreachable, the ledger stays locked, and no password opens it. Tokens,
//! AppRole secret IDs, and vault keys are never logged or returned.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use kinworth_core::{db_dir, restrict_db_permissions, restrict_permissions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

/// File name of the OpenBao coordinates next to the ledger and key file.
pub const OPENBAO_FILE_NAME: &str = "kinworth.openbao.json";
/// Default KV v2 mount.
pub const DEFAULT_MOUNT: &str = "secret";
/// Default KV v2 secret path that holds the vault key.
pub const DEFAULT_SECRET_PATH: &str = "kinworth/vault-key";
/// HTTP timeout for every OpenBao request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

const ENV_ADDR: &str = "KINWORTH_OPENBAO_ADDR";
const ENV_ROLE_ID: &str = "KINWORTH_OPENBAO_ROLE_ID";
const ENV_SECRET_ID: &str = "KINWORTH_OPENBAO_SECRET_ID";
const ENV_TOKEN: &str = "KINWORTH_OPENBAO_TOKEN";
const ENV_MOUNT: &str = "KINWORTH_OPENBAO_MOUNT";
const ENV_SECRET_PATH: &str = "KINWORTH_OPENBAO_SECRET_PATH";
const ENV_ADDR_FALLBACK: &str = "OPENBAO_ADDR";
const ENV_ROLE_ID_FALLBACK: &str = "OPENBAO_ROLE_ID";
const ENV_SECRET_ID_FALLBACK: &str = "OPENBAO_SECRET_ID";
const ENV_TOKEN_FALLBACK: &str = "OPENBAO_TOKEN";

/// Authentication method used against OpenBao.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    Approle,
    Token,
}

impl AuthMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approle => "approle",
            Self::Token => "token",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, OpenBaoError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "approle" => Ok(Self::Approle),
            "token" => Ok(Self::Token),
            _ => Err(OpenBaoError::InvalidConfig(
                "auth_mode must be approle or token".to_string(),
            )),
        }
    }
}

/// Server-side OpenBao settings. Secret fields stay in this struct only.
#[derive(Clone, Serialize, Deserialize)]
pub struct OpenBaoConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub address: String,
    #[serde(default = "default_mount")]
    pub mount: String,
    #[serde(default = "default_secret_path")]
    pub secret_path: String,
    #[serde(default = "default_auth_mode")]
    pub auth_mode: AuthMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

impl Default for OpenBaoConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            address: String::new(),
            mount: default_mount(),
            secret_path: default_secret_path(),
            auth_mode: AuthMode::Approle,
            role_id: None,
            secret_id: None,
            token: None,
        }
    }
}

impl std::fmt::Debug for OpenBaoConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenBaoConfig")
            .field("enabled", &self.enabled)
            .field("address", &self.address)
            .field("mount", &self.mount)
            .field("secret_path", &self.secret_path)
            .field("auth_mode", &self.auth_mode)
            .field("role_id", &self.role_id.as_ref().map(|_| "set"))
            .field("secret_id", &self.secret_id.as_ref().map(|_| "redacted"))
            .field("token", &self.token.as_ref().map(|_| "redacted"))
            .finish()
    }
}

impl OpenBaoConfig {
    /// True when a secret is stored for the active auth mode.
    pub fn has_secret(&self) -> bool {
        match self.auth_mode {
            AuthMode::Approle => nonempty(self.secret_id.as_deref()).is_some(),
            AuthMode::Token => nonempty(self.token.as_deref()).is_some(),
        }
    }

    /// True when auto-unlock can be attempted.
    pub fn is_ready(&self) -> bool {
        self.enabled
            && !self.address.trim().is_empty()
            && match self.auth_mode {
                AuthMode::Approle => {
                    nonempty(self.role_id.as_deref()).is_some()
                        && nonempty(self.secret_id.as_deref()).is_some()
                }
                AuthMode::Token => nonempty(self.token.as_deref()).is_some(),
            }
    }
}

fn default_mount() -> String {
    DEFAULT_MOUNT.to_string()
}

fn default_secret_path() -> String {
    DEFAULT_SECRET_PATH.to_string()
}

fn default_auth_mode() -> AuthMode {
    AuthMode::Approle
}

/// Process flags for OpenBao auto-unlock.
pub struct OpenBaoRuntime {
    auto_unlocked: AtomicBool,
    write_lock: Mutex<()>,
}

impl Default for OpenBaoRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl OpenBaoRuntime {
    pub fn new() -> Self {
        Self {
            auto_unlocked: AtomicBool::new(false),
            write_lock: Mutex::new(()),
        }
    }

    pub fn auto_unlocked_on_boot(&self) -> bool {
        self.auto_unlocked.load(Ordering::SeqCst)
    }

    pub fn mark_auto_unlocked(&self) {
        self.auto_unlocked.store(true, Ordering::SeqCst);
    }

    pub fn lock_writes(&self) -> std::sync::MutexGuard<'_, ()> {
        self.write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Health snapshot from `GET /v1/sys/health`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthStatus {
    pub initialized: bool,
    pub sealed: bool,
    pub standby: bool,
    pub status_code: u16,
}

/// Classified OpenBao failure. Display never includes tokens or keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenBaoError {
    InvalidConfig(String),
    Unreachable,
    Sealed,
    NotInitialized,
    AuthFailed,
    NotFound,
    /// The path holds the key of another ledger.
    KeyExists,
    Unexpected(String),
}

impl OpenBaoError {
    /// Stable outcome label for redacted logs.
    pub fn outcome(&self) -> &'static str {
        match self {
            Self::Sealed => "openbao_sealed",
            Self::AuthFailed => "openbao_auth_failed",
            Self::KeyExists => "openbao_key_exists",
            Self::InvalidConfig(_)
            | Self::Unreachable
            | Self::NotInitialized
            | Self::NotFound
            | Self::Unexpected(_) => "openbao_unavailable",
        }
    }

    /// Safe operator-facing message with no secret material.
    pub fn message(&self) -> String {
        match self {
            Self::InvalidConfig(detail) => detail.clone(),
            Self::Unreachable => "OpenBao is unreachable".to_string(),
            Self::Sealed => "OpenBao is sealed".to_string(),
            Self::NotInitialized => "OpenBao is not initialized".to_string(),
            Self::AuthFailed => "OpenBao authentication failed".to_string(),
            Self::NotFound => "OpenBao secret was not found".to_string(),
            Self::KeyExists => {
                "OpenBao holds another vault key at this path, which another server may need"
                    .to_string()
            }
            Self::Unexpected(detail) => detail.clone(),
        }
    }
}

impl std::fmt::Display for OpenBaoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

const FIELD_VAULT_KEY: &str = "vault_key";
/// Format of the stored key, next to it.
const FIELD_VERSION: &str = "version";
const FORMAT_VERSION: u64 = 1;

/// A KV v2 secret with the version it was read at. Version 0 is a new secret.
#[derive(Default)]
struct StoredSecret {
    fields: serde_json::Map<String, Value>,
    version: u64,
}

impl StoredSecret {
    /// True when the path holds a vault key, or something unreadable in its
    /// place, that is not `dek`.
    fn holds_other_key(&self, dek: &[u8]) -> bool {
        match self.fields.get(FIELD_VAULT_KEY) {
            None | Some(Value::Null) => false,
            Some(Value::String(stored)) if stored.trim().is_empty() => false,
            Some(_) => !self.holds_key(dek),
        }
    }

    fn holds_key(&self, dek: &[u8]) -> bool {
        self.fields
            .get(FIELD_VAULT_KEY)
            .and_then(Value::as_str)
            .and_then(|stored| decode_dek(stored).ok())
            .is_some_and(|stored| dek_eq(dek, &stored))
    }

    /// Take the vault key out. Returns whether there was one.
    fn remove_key(&mut self) -> bool {
        let had_key = self.fields.remove(FIELD_VAULT_KEY).is_some();
        if self.fields.get(FIELD_VERSION) == Some(&FORMAT_VERSION.into()) {
            self.fields.remove(FIELD_VERSION);
        }
        had_key
    }
}

fn expect_success(status: u16, action: &str) -> Result<(), OpenBaoError> {
    match status {
        200..=299 => Ok(()),
        403 => Err(OpenBaoError::AuthFailed),
        _ => Err(OpenBaoError::Unexpected(format!(
            "OpenBao KV {action} failed with HTTP {status}"
        ))),
    }
}

/// Minimal OpenBao HTTP client.
#[derive(Clone)]
pub struct OpenBaoClient {
    address: String,
    mount: String,
    secret_path: String,
    auth_mode: AuthMode,
    role_id: Option<String>,
    secret_id: Option<String>,
    token: Option<String>,
}

impl std::fmt::Debug for OpenBaoClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenBaoClient")
            .field("address", &self.address)
            .field("mount", &self.mount)
            .field("secret_path", &self.secret_path)
            .field("auth_mode", &self.auth_mode)
            .field("role_id", &self.role_id.as_ref().map(|_| "set"))
            .field("secret_id", &self.secret_id.as_ref().map(|_| "redacted"))
            .field("token", &self.token.as_ref().map(|_| "redacted"))
            .finish()
    }
}

impl OpenBaoClient {
    /// Build a client from validated configuration.
    pub fn from_config(config: &OpenBaoConfig) -> Result<Self, OpenBaoError> {
        let address = validate_address(&config.address)?;
        let mount = validate_path_segment(&config.mount, "mount")?;
        let secret_path = validate_secret_path(&config.secret_path)?;
        Ok(Self {
            address,
            mount,
            secret_path,
            auth_mode: config.auth_mode,
            role_id: nonempty(config.role_id.as_deref()).map(str::to_string),
            secret_id: nonempty(config.secret_id.as_deref()).map(str::to_string),
            token: nonempty(config.token.as_deref()).map(str::to_string),
        })
    }

    /// Probe `GET /v1/sys/health` and map OpenBao status codes.
    pub fn health(&self) -> Result<HealthStatus, OpenBaoError> {
        let url = format!("{}/v1/sys/health", self.address);
        let (status, body) = send(agent().get(&url).call())?;
        parse_health(status, &body)
    }

    /// Authenticate and confirm the resulting client token works.
    pub fn authenticate(&self) -> Result<Zeroizing<String>, OpenBaoError> {
        let token = self.client_token()?;
        self.lookup_self(&token)?;
        Ok(token)
    }

    /// Read the encoded vault key from KV v2.
    pub fn read_vault_key(&self) -> Result<Zeroizing<String>, OpenBaoError> {
        let token = self.client_token()?;
        let secret = self.read_secret(&token)?.ok_or(OpenBaoError::NotFound)?;
        let encoded = secret
            .fields
            .get(FIELD_VAULT_KEY)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                OpenBaoError::Unexpected("OpenBao secret is missing vault_key".to_string())
            })?;
        Ok(Zeroizing::new(encoded.to_string()))
    }

    /// Write the vault key to KV v2. Other fields at the path stay, as a
    /// platform may keep further secrets of the same app there. The key of
    /// another ledger stays as well, unless `overwrite` is set.
    pub fn write_vault_key(&self, dek: &[u8], overwrite: bool) -> Result<(), OpenBaoError> {
        let encoded = encode_dek(dek)?;
        let token = self.client_token()?;
        let mut secret = self.read_secret(&token)?.unwrap_or_default();
        if !overwrite && secret.holds_other_key(dek) {
            return Err(OpenBaoError::KeyExists);
        }
        secret
            .fields
            .insert(FIELD_VAULT_KEY.to_string(), encoded.as_str().into());
        secret
            .fields
            .entry(FIELD_VERSION)
            .or_insert_with(|| FORMAT_VERSION.into());
        self.write_secret(&token, secret)
    }

    /// Remove the vault key. Without other fields at the path, every version of
    /// the secret goes. Otherwise a new version without the key replaces it, and
    /// the older versions stay with OpenBao. The key of another ledger stays.
    pub fn delete_vault_key(&self, dek: &[u8]) -> Result<(), OpenBaoError> {
        let token = self.client_token()?;
        let mut secret = self.read_secret(&token)?.unwrap_or_default();
        if secret.holds_other_key(dek) {
            tracing::warn!("OpenBao holds the key of another ledger, so it was not removed");
            return Ok(());
        }
        let had_key = secret.remove_key();
        if !secret.fields.is_empty() {
            return if had_key {
                self.write_secret(&token, secret)
            } else {
                Ok(())
            };
        }
        self.delete_secret(&token)
    }

    /// Take back the key of a setup that failed. The older versions of the
    /// secret stay, because they may hold the key of another ledger.
    pub fn discard_vault_key(&self, dek: &[u8]) -> Result<(), OpenBaoError> {
        let token = self.client_token()?;
        let mut secret = self.read_secret(&token)?.unwrap_or_default();
        if !secret.holds_key(dek) {
            return Ok(());
        }
        secret.remove_key();
        if secret.version == 1 {
            return self.delete_secret(&token);
        }
        self.write_secret(&token, secret)
    }

    /// Remove every version of the secret.
    fn delete_secret(&self, token: &str) -> Result<(), OpenBaoError> {
        let (status, _) = send(
            agent()
                .delete(self.secret_url("metadata"))
                .header("X-Vault-Token", token)
                .call(),
        )?;
        if status == 404 {
            return Ok(());
        }
        expect_success(status, "delete")
    }

    fn secret_url(&self, kind: &str) -> String {
        format!(
            "{}/v1/{}/{kind}/{}",
            self.address, self.mount, self.secret_path
        )
    }

    /// The latest version of the secret, or nothing if there never was one.
    fn read_secret(&self, token: &str) -> Result<Option<StoredSecret>, OpenBaoError> {
        let (status, body) = send(
            agent()
                .get(self.secret_url("data"))
                .header("X-Vault-Token", token)
                .call(),
        )?;
        if status != 404 {
            expect_success(status, "read")?;
        }
        let parsed: Value = match serde_json::from_str(&body) {
            Ok(parsed) => parsed,
            Err(_) if status == 404 => return Ok(None),
            Err(_) => {
                return Err(OpenBaoError::Unexpected(
                    "OpenBao KV read returned invalid JSON".to_string(),
                ))
            }
        };
        let version = parsed
            .pointer("/data/metadata/version")
            .and_then(Value::as_u64);
        // OpenBao also answers 404 when the latest version was deleted. The next
        // write has to name that version then.
        if status == 404 && version.is_none() {
            return Ok(None);
        }
        let fields = parsed
            .pointer("/data/data")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        Ok(Some(StoredSecret {
            fields,
            version: version.unwrap_or(0),
        }))
    }

    /// Replace the secret, unless somebody else changed it since it was read.
    fn write_secret(&self, token: &str, secret: StoredSecret) -> Result<(), OpenBaoError> {
        let payload = Zeroizing::new(
            json!({ "options": { "cas": secret.version }, "data": secret.fields }).to_string(),
        );
        let (status, body) = send(
            agent()
                .post(self.secret_url("data"))
                .header("X-Vault-Token", token)
                .header("Content-Type", "application/json")
                .send(payload.as_str()),
        )?;
        if status == 400 && body.contains("check-and-set") {
            return Err(OpenBaoError::Unexpected(
                "the secret in OpenBao changed at the same moment; try again".to_string(),
            ));
        }
        expect_success(status, "write")
    }

    fn client_token(&self) -> Result<Zeroizing<String>, OpenBaoError> {
        match self.auth_mode {
            AuthMode::Token => {
                let token = self.token.as_deref().ok_or(OpenBaoError::AuthFailed)?;
                Ok(Zeroizing::new(token.to_string()))
            }
            AuthMode::Approle => self.approle_login(),
        }
    }

    fn approle_login(&self) -> Result<Zeroizing<String>, OpenBaoError> {
        let role_id = self.role_id.as_deref().ok_or(OpenBaoError::AuthFailed)?;
        let secret_id = self.secret_id.as_deref().ok_or(OpenBaoError::AuthFailed)?;
        let url = format!("{}/v1/auth/approle/login", self.address);
        let payload = json!({
            "role_id": role_id,
            "secret_id": secret_id
        });
        let (status, body) = send(
            agent()
                .post(&url)
                .header("Content-Type", "application/json")
                .send(payload.to_string()),
        )?;
        if status == 400 || status == 403 {
            return Err(OpenBaoError::AuthFailed);
        }
        if !(200..300).contains(&status) {
            return Err(OpenBaoError::Unexpected(format!(
                "OpenBao AppRole login failed with HTTP {status}"
            )));
        }
        let parsed: Value = serde_json::from_str(&body).map_err(|_| {
            OpenBaoError::Unexpected("OpenBao AppRole login returned invalid JSON".to_string())
        })?;
        let token = parsed
            .pointer("/auth/client_token")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or(OpenBaoError::AuthFailed)?;
        Ok(Zeroizing::new(token.to_string()))
    }

    fn lookup_self(&self, token: &str) -> Result<(), OpenBaoError> {
        let url = format!("{}/v1/auth/token/lookup-self", self.address);
        let (status, _) = send(agent().get(&url).header("X-Vault-Token", token).call())?;
        if status == 403 {
            return Err(OpenBaoError::AuthFailed);
        }
        if !(200..300).contains(&status) {
            return Err(OpenBaoError::Unexpected(format!(
                "OpenBao token lookup failed with HTTP {status}"
            )));
        }
        Ok(())
    }
}

/// Path of `kinworth.openbao.json` next to the ledger.
pub fn config_path(db_path: &Path) -> PathBuf {
    db_dir(db_path).join(OPENBAO_FILE_NAME)
}

/// Load file configuration and apply optional environment overrides.
///
/// Live environment values win over `kinworth.openbao.json`, so a rotated
/// AppRole `secret_id` or address can take effect on restart.
pub fn load_config(db_path: &Path) -> OpenBaoConfig {
    let mut config = read_config_file(db_path).unwrap_or_default();
    apply_env_overrides(&mut config);
    config
}

/// Name of the environment variable that fixes another address, mount, or path
/// than `config` has. A key stored there would not be found at the next start,
/// because [`load_config`] puts the value of the environment back.
pub fn env_pinned_mismatch(config: &OpenBaoConfig) -> Option<&'static str> {
    let differs = |name: &str, value: &str| {
        env_nonempty(name).is_some_and(|fixed| fixed.trim_matches('/') != value.trim_matches('/'))
    };
    let addr_name = if env_nonempty(ENV_ADDR).is_some() {
        ENV_ADDR
    } else {
        ENV_ADDR_FALLBACK
    };
    [
        (addr_name, &config.address),
        (ENV_MOUNT, &config.mount),
        (ENV_SECRET_PATH, &config.secret_path),
    ]
    .into_iter()
    .find(|(name, value)| differs(name, value.trim()))
    .map(|(name, _)| name)
}

/// True when OpenBao address and credentials are present in the environment.
pub fn env_configured() -> bool {
    env_addr().is_some() && credentials_present_in_env()
}

/// True when OpenBao is the active vault key manager.
///
/// Existing databases that already enabled auto-unlock stay in this mode.
/// Environment variables can supply credentials, but they do not re-enable KMS
/// after an administrator switched back to local-password mode.
pub fn kms_mode_active(db_path: &Path) -> bool {
    let Some(saved) = read_config_file(db_path) else {
        return false;
    };
    if !saved.enabled {
        return false;
    }
    load_config(db_path).is_ready()
}

/// Vault key-management mode exposed to health and admin views.
pub fn vault_key_mode(db_path: &Path) -> &'static str {
    if kms_mode_active(db_path) {
        "openbao_kms"
    } else {
        "local_password"
    }
}

/// Persist configuration with owner-only permissions.
pub fn save_config(db_path: &Path, config: &OpenBaoConfig) -> Result<(), OpenBaoError> {
    validate_address(&config.address)?;
    validate_path_segment(&config.mount, "mount")?;
    validate_secret_path(&config.secret_path)?;
    let path = config_path(db_path);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|_| {
                OpenBaoError::Unexpected(
                    "failed to create the OpenBao config directory".to_string(),
                )
            })?;
        }
    }
    let tmp = path.with_extension("json.tmp");
    let payload = serde_json::to_vec_pretty(config).map_err(|_| {
        OpenBaoError::Unexpected("failed to serialize OpenBao configuration".to_string())
    })?;
    write_restricted(&tmp, &payload)?;
    fs::rename(&tmp, &path).map_err(|_| {
        let _ = fs::remove_file(&tmp);
        OpenBaoError::Unexpected("failed to store OpenBao configuration".to_string())
    })?;
    restrict_permissions(&path).map_err(|_| {
        OpenBaoError::Unexpected("failed to restrict OpenBao configuration permissions".to_string())
    })?;
    restrict_db_permissions(&path).map_err(|_| {
        OpenBaoError::Unexpected("failed to restrict OpenBao configuration permissions".to_string())
    })?;
    Ok(())
}

/// The saved settings for a backup, without the credentials.
pub fn config_without_credentials(db_path: &Path) -> Result<Vec<u8>, OpenBaoError> {
    let mut config = load_config(db_path);
    config.secret_id = None;
    config.token = None;
    serde_json::to_vec_pretty(&config).map_err(|_| {
        OpenBaoError::Unexpected("failed to serialize OpenBao configuration".to_string())
    })
}

/// Remove the on-disk OpenBao configuration.
pub fn remove_config(db_path: &Path) -> Result<(), OpenBaoError> {
    let path = config_path(db_path);
    if path.exists() {
        fs::remove_file(&path).map_err(|_| {
            OpenBaoError::Unexpected("failed to remove OpenBao configuration".to_string())
        })?;
    }
    Ok(())
}

/// Encode a 32-byte SQLCipher DEK as standard base64.
pub fn encode_dek(dek: &[u8]) -> Result<Zeroizing<String>, OpenBaoError> {
    if dek.len() != 32 {
        return Err(OpenBaoError::Unexpected(
            "vault key must be 32 bytes".to_string(),
        ));
    }
    Ok(Zeroizing::new(BASE64.encode(dek)))
}

/// Decode a base64 or hex vault key into 32 raw bytes.
pub fn decode_dek(encoded: &str) -> Result<Zeroizing<Vec<u8>>, OpenBaoError> {
    let trimmed = encoded.trim();
    if trimmed.len() == 64 && trimmed.chars().all(|ch| ch.is_ascii_hexdigit()) {
        let bytes = hex::decode(trimmed)
            .map_err(|_| OpenBaoError::Unexpected("vault key is not valid hex".to_string()))?;
        if bytes.len() == 32 {
            return Ok(Zeroizing::new(bytes));
        }
    }
    let bytes = BASE64.decode(trimmed).map_err(|_| {
        OpenBaoError::Unexpected("vault key is not valid base64 or hex".to_string())
    })?;
    if bytes.len() != 32 {
        return Err(OpenBaoError::Unexpected(
            "vault key must decode to 32 bytes".to_string(),
        ));
    }
    Ok(Zeroizing::new(bytes))
}

/// Client for an OpenBao that answers, is unsealed, and accepts the credentials.
pub fn connect(config: &OpenBaoConfig) -> Result<OpenBaoClient, OpenBaoError> {
    let client = OpenBaoClient::from_config(config)?;
    client.health()?;
    client.authenticate()?;
    Ok(client)
}

/// Store the vault key, and only then save the settings that make the server
/// rely on it. See [`OpenBaoClient::write_vault_key`] for `overwrite`.
pub fn store_key_and_enable(
    client: &OpenBaoClient,
    db_path: &Path,
    config: &OpenBaoConfig,
    dek: &[u8],
    overwrite: bool,
) -> Result<(), OpenBaoError> {
    store_vault_key(client, dek, overwrite)?;
    let enabled = OpenBaoConfig {
        enabled: true,
        ..config.clone()
    };
    save_config(db_path, &enabled)
}

/// Write the vault key and read it back, so a key is never relied on before
/// it is known to be readable.
fn store_vault_key(
    client: &OpenBaoClient,
    dek: &[u8],
    overwrite: bool,
) -> Result<(), OpenBaoError> {
    client.write_vault_key(dek, overwrite)?;
    if dek_eq(dek, &decode_dek(&client.read_vault_key()?)?) {
        Ok(())
    } else {
        Err(OpenBaoError::Unexpected(
            "OpenBao read-back did not match the vault key".to_string(),
        ))
    }
}

/// Constant-time equality for decoded vault keys.
fn dek_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right.iter())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

fn read_config_file(db_path: &Path) -> Option<OpenBaoConfig> {
    let path = config_path(db_path);
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn apply_env_overrides(config: &mut OpenBaoConfig) {
    if let Some(value) = env_addr() {
        config.address = value;
    }
    if let Some(value) = env_nonempty(ENV_MOUNT) {
        config.mount = value;
    }
    if let Some(value) = env_nonempty(ENV_SECRET_PATH) {
        config.secret_path = value;
    }
    if let Some(value) = env_role_id() {
        config.role_id = Some(value);
        if env_token().is_none() {
            config.auth_mode = AuthMode::Approle;
        }
    }
    if let Some(value) = env_secret_id() {
        config.secret_id = Some(value);
    }
    if let Some(value) = env_token() {
        config.token = Some(value);
        if env_role_id().is_none() {
            config.auth_mode = AuthMode::Token;
        }
    }
}

fn credentials_present_in_env() -> bool {
    env_token().is_some() || (env_role_id().is_some() && env_secret_id().is_some())
}

fn env_addr() -> Option<String> {
    env_with_fallback(ENV_ADDR, ENV_ADDR_FALLBACK)
}

fn env_role_id() -> Option<String> {
    env_with_fallback(ENV_ROLE_ID, ENV_ROLE_ID_FALLBACK)
}

fn env_secret_id() -> Option<String> {
    env_with_fallback(ENV_SECRET_ID, ENV_SECRET_ID_FALLBACK)
}

fn env_token() -> Option<String> {
    env_with_fallback(ENV_TOKEN, ENV_TOKEN_FALLBACK)
}

/// Prefer the Kinworth-prefixed variable, then the standard OpenBao name.
fn env_with_fallback(primary: &str, fallback: &str) -> Option<String> {
    env_nonempty(primary).or_else(|| env_nonempty(fallback))
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn write_restricted(path: &Path, bytes: &[u8]) -> Result<(), OpenBaoError> {
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(|_| {
            OpenBaoError::Unexpected("failed to write OpenBao configuration".to_string())
        })?;
    restrict_permissions(path).map_err(|_| {
        OpenBaoError::Unexpected("failed to restrict OpenBao configuration permissions".to_string())
    })?;
    file.write_all(bytes).map_err(|_| {
        OpenBaoError::Unexpected("failed to write OpenBao configuration".to_string())
    })?;
    file.sync_all().map_err(|_| {
        OpenBaoError::Unexpected("failed to write OpenBao configuration".to_string())
    })?;
    drop(file);
    let _ = File::open(path);
    Ok(())
}

fn validate_address(raw: &str) -> Result<String, OpenBaoError> {
    let value = raw.trim().trim_end_matches('/');
    if !(value.starts_with("https://") || value.starts_with("http://")) {
        return Err(OpenBaoError::InvalidConfig(
            "OpenBao address must be an http(s) URL".to_string(),
        ));
    }
    let scheme_len = if value.starts_with("https://") { 8 } else { 7 };
    if value.len() <= scheme_len {
        return Err(OpenBaoError::InvalidConfig(
            "OpenBao address must be an http(s) URL".to_string(),
        ));
    }
    if value.contains('@') || value.contains(' ') {
        return Err(OpenBaoError::InvalidConfig(
            "OpenBao address must not include credentials or spaces".to_string(),
        ));
    }
    Ok(value.to_string())
}

fn validate_path_segment(raw: &str, name: &str) -> Result<String, OpenBaoError> {
    let value = raw.trim().trim_matches('/');
    if value.is_empty()
        || value.contains("..")
        || !value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '/')
    {
        return Err(OpenBaoError::InvalidConfig(format!(
            "OpenBao {name} contains invalid characters"
        )));
    }
    Ok(value.to_string())
}

fn validate_secret_path(raw: &str) -> Result<String, OpenBaoError> {
    validate_path_segment(raw, "secret path")
}

fn parse_health(status: u16, body: &str) -> Result<HealthStatus, OpenBaoError> {
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let initialized = parsed
        .get("initialized")
        .and_then(Value::as_bool)
        .unwrap_or(status != 501);
    let sealed = parsed
        .get("sealed")
        .and_then(Value::as_bool)
        .unwrap_or(status == 503);
    let standby = parsed
        .get("standby")
        .and_then(Value::as_bool)
        .unwrap_or(status == 429);
    match status {
        200 | 429 | 472 | 473 => Ok(HealthStatus {
            initialized: true,
            sealed: false,
            standby: standby || status == 429 || status == 473,
            status_code: status,
        }),
        501 => Err(OpenBaoError::NotInitialized),
        503 => Err(OpenBaoError::Sealed),
        _ if sealed => Err(OpenBaoError::Sealed),
        _ if !initialized => Err(OpenBaoError::NotInitialized),
        _ => Err(OpenBaoError::Unexpected(format!(
            "OpenBao health check failed with HTTP {status}"
        ))),
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .user_agent("kinworth-server")
        .max_redirects(0)
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .into()
}

fn send(
    request: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<(u16, String), OpenBaoError> {
    let mut response = request.map_err(|_| OpenBaoError::Unreachable)?;
    let body = response.body_mut().read_to_string().unwrap_or_default();
    Ok((response.status().as_u16(), body))
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_http_addresses() {
        let err = validate_address("openbao:8200").unwrap_err();
        assert!(matches!(err, OpenBaoError::InvalidConfig(_)));
        assert!(validate_address("http://openbao:8200").is_ok());
        assert!(validate_address("https://bao.example:8200/").is_ok());
    }

    #[test]
    fn debug_redacts_secrets() {
        let config = OpenBaoConfig {
            enabled: true,
            address: "http://127.0.0.1:8200".to_string(),
            secret_id: Some("super-secret".to_string()),
            token: Some("s.token".to_string()),
            ..OpenBaoConfig::default()
        };
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("super-secret"));
        assert!(!rendered.contains("s.token"));
    }

    #[test]
    fn round_trips_base64_and_hex_keys() {
        let dek = [7u8; 32];
        let encoded = encode_dek(&dek).unwrap();
        assert_eq!(&*decode_dek(&encoded).unwrap(), &dek);
        assert_eq!(&*decode_dek(&hex::encode(dek)).unwrap(), &dek);
    }

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    const OPENBAO_ENV_NAMES: [&str; 10] = [
        ENV_ADDR,
        ENV_ROLE_ID,
        ENV_SECRET_ID,
        ENV_TOKEN,
        ENV_MOUNT,
        ENV_SECRET_PATH,
        ENV_ADDR_FALLBACK,
        ENV_ROLE_ID_FALLBACK,
        ENV_SECRET_ID_FALLBACK,
        ENV_TOKEN_FALLBACK,
    ];

    struct EnvGuard {
        saved: Vec<(&'static str, Option<String>)>,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl EnvGuard {
        fn new() -> Self {
            let lock = ENV_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let saved = OPENBAO_ENV_NAMES
                .iter()
                .map(|name| {
                    let previous = std::env::var(name).ok();
                    std::env::remove_var(name);
                    (*name, previous)
                })
                .collect();
            Self { saved, _lock: lock }
        }

        fn set(&self, name: &str, value: &str) {
            std::env::set_var(name, value);
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (name, previous) in &self.saved {
                match previous {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }

    fn db_path_in(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("ledger.db")
    }

    fn persisted_approle(address: &str, role_id: &str, secret_id: &str) -> OpenBaoConfig {
        OpenBaoConfig {
            enabled: true,
            address: address.to_string(),
            role_id: Some(role_id.to_string()),
            secret_id: Some(secret_id.to_string()),
            ..OpenBaoConfig::default()
        }
    }

    #[test]
    fn kinworth_openbao_vars_take_precedence_over_standard_fallbacks() {
        let env = EnvGuard::new();
        env.set(ENV_ADDR, "http://kinworth-openbao:8200");
        env.set(ENV_ADDR_FALLBACK, "http://standard-openbao:8200");
        env.set(ENV_ROLE_ID, "kinworth-role");
        env.set(ENV_ROLE_ID_FALLBACK, "standard-role");
        env.set(ENV_SECRET_ID, "kinworth-secret");
        env.set(ENV_SECRET_ID_FALLBACK, "standard-secret");
        env.set(ENV_TOKEN, "kinworth-token");
        env.set(ENV_TOKEN_FALLBACK, "standard-token");

        let dir = tempfile::tempdir().unwrap();
        let config = load_config(&db_path_in(&dir));
        assert_eq!(config.address, "http://kinworth-openbao:8200");
        assert_eq!(config.role_id.as_deref(), Some("kinworth-role"));
        assert_eq!(config.secret_id.as_deref(), Some("kinworth-secret"));
        assert_eq!(config.token.as_deref(), Some("kinworth-token"));
        assert!(env_configured());
    }

    #[test]
    fn empty_kinworth_openbao_vars_fall_back_to_standard_names() {
        let env = EnvGuard::new();
        env.set(ENV_ADDR, "  ");
        env.set(ENV_ROLE_ID, "");
        env.set(ENV_SECRET_ID, " ");
        env.set(ENV_TOKEN, "");
        env.set(ENV_ADDR_FALLBACK, "http://standard-openbao:8200");
        env.set(ENV_ROLE_ID_FALLBACK, "standard-role");
        env.set(ENV_SECRET_ID_FALLBACK, "standard-secret");
        env.set(ENV_TOKEN_FALLBACK, "standard-token");

        let dir = tempfile::tempdir().unwrap();
        let config = load_config(&db_path_in(&dir));
        assert_eq!(config.address, "http://standard-openbao:8200");
        assert_eq!(config.role_id.as_deref(), Some("standard-role"));
        assert_eq!(config.secret_id.as_deref(), Some("standard-secret"));
        assert_eq!(config.token.as_deref(), Some("standard-token"));
        assert!(env_configured());
    }

    #[test]
    fn falls_back_to_standard_openbao_environment_variables() {
        let env = EnvGuard::new();
        env.set(ENV_ADDR_FALLBACK, "http://openbao:8200");
        env.set(ENV_ROLE_ID_FALLBACK, "fallback-role");
        env.set(ENV_SECRET_ID_FALLBACK, "fallback-secret");

        let dir = tempfile::tempdir().unwrap();
        let config = load_config(&db_path_in(&dir));
        assert_eq!(config.address, "http://openbao:8200");
        assert_eq!(config.role_id.as_deref(), Some("fallback-role"));
        assert_eq!(config.secret_id.as_deref(), Some("fallback-secret"));
        assert_eq!(config.auth_mode, AuthMode::Approle);
        assert!(config.has_secret());
        assert!(env_configured());

        env.set(ENV_TOKEN_FALLBACK, "fallback-token");
        std::env::remove_var(ENV_ROLE_ID_FALLBACK);
        std::env::remove_var(ENV_SECRET_ID_FALLBACK);
        let token_config = load_config(&db_path_in(&dir));
        assert_eq!(token_config.token.as_deref(), Some("fallback-token"));
        assert_eq!(token_config.auth_mode, AuthMode::Token);
        assert!(env_configured());
    }

    #[test]
    fn live_environment_overrides_stale_persisted_credentials_on_restart() {
        let env = EnvGuard::new();
        let dir = tempfile::tempdir().unwrap();
        let db_path = db_path_in(&dir);
        save_config(
            &db_path,
            &persisted_approle("http://stale-openbao:8200", "stale-role", "stale-secret"),
        )
        .unwrap();

        env.set(ENV_ADDR_FALLBACK, "http://live-openbao:8200");
        env.set(ENV_ROLE_ID_FALLBACK, "rotated-role");
        env.set(ENV_SECRET_ID_FALLBACK, "rotated-secret");
        env.set(ENV_MOUNT, "kv");
        env.set(ENV_SECRET_PATH, "kinworth/rotated-key");

        let config = load_config(&db_path);
        assert_eq!(config.address, "http://live-openbao:8200");
        assert_eq!(config.role_id.as_deref(), Some("rotated-role"));
        assert_eq!(config.secret_id.as_deref(), Some("rotated-secret"));
        assert_eq!(config.mount, "kv");
        assert_eq!(config.secret_path, "kinworth/rotated-key");
        assert!(config.enabled);
        assert!(config.is_ready());
        assert!(kms_mode_active(&db_path));

        env.set(ENV_ADDR, "http://prefixed-openbao:8200");
        env.set(ENV_SECRET_ID, "prefixed-secret");
        let prefixed = load_config(&db_path);
        assert_eq!(prefixed.address, "http://prefixed-openbao:8200");
        assert_eq!(prefixed.secret_id.as_deref(), Some("prefixed-secret"));
        assert_eq!(prefixed.role_id.as_deref(), Some("rotated-role"));
    }

    #[test]
    fn persisted_credentials_stay_in_use_when_no_environment_is_set() {
        let _env = EnvGuard::new();
        let dir = tempfile::tempdir().unwrap();
        let db_path = db_path_in(&dir);
        save_config(
            &db_path,
            &persisted_approle("http://saved-openbao:8200", "saved-role", "saved-secret"),
        )
        .unwrap();

        let config = load_config(&db_path);
        assert_eq!(config.address, "http://saved-openbao:8200");
        assert_eq!(config.role_id.as_deref(), Some("saved-role"));
        assert_eq!(config.secret_id.as_deref(), Some("saved-secret"));
        assert_eq!(config.mount, DEFAULT_MOUNT);
        assert_eq!(config.secret_path, DEFAULT_SECRET_PATH);
        assert!(config.is_ready());
        assert!(kms_mode_active(&db_path));
        assert!(!env_configured());
    }

    #[test]
    fn defaults_stay_unchanged_when_neither_file_nor_environment_is_set() {
        let _env = EnvGuard::new();
        let dir = tempfile::tempdir().unwrap();
        let config = load_config(&db_path_in(&dir));
        assert!(!config.enabled);
        assert!(config.address.is_empty());
        assert_eq!(config.mount, DEFAULT_MOUNT);
        assert_eq!(config.secret_path, DEFAULT_SECRET_PATH);
        assert_eq!(config.auth_mode, AuthMode::Approle);
        assert!(config.role_id.is_none());
        assert!(config.secret_id.is_none());
        assert!(config.token.is_none());
        assert!(!config.is_ready());
        assert!(!env_configured());
        assert!(!kms_mode_active(&db_path_in(&dir)));
    }
}
