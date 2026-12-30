//! Envelope encryption for the SQLCipher master key.
//!
//! A random 256-bit master key encrypts the ledger. The master key is wrapped
//! twice with Argon2id and AES-256-GCM: once with the household password and
//! once with a one-time recovery key. The wraps live in `kinworth.key.json`.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{Error, Result};

/// File name of the envelope next to the ledger.
pub const KEY_FILE_NAME: &str = "kinworth.key.json";

/// Minimum household password length.
pub const MIN_PASSWORD_LEN: usize = 10;

const KEY_FILE_VERSION: u32 = 1;
const MASTER_KEY_LEN: usize = 32;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const ARGON2_M_KIB: u32 = 65_536;
const ARGON2_T: u32 = 3;
const ARGON2_P: u32 = 1;

/// Crockford Base32 alphabet without I, L, O, or U.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 256-bit SQLCipher master key. Dropping the value clears the bytes.
#[derive(Clone)]
pub struct MasterKey(Zeroizing<[u8; MASTER_KEY_LEN]>);

impl MasterKey {
    /// Generate a new master key from the operating system CSPRNG.
    pub fn generate() -> Self {
        let mut bytes = Zeroizing::new([0u8; MASTER_KEY_LEN]);
        rand::rng().fill_bytes(bytes.as_mut());
        Self(bytes)
    }

    /// Reconstruct a master key from raw bytes.
    pub fn from_bytes(bytes: [u8; MASTER_KEY_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// Borrow the raw key bytes.
    pub fn as_bytes(&self) -> &[u8; MASTER_KEY_LEN] {
        &self.0
    }

    /// Lowercase hex encoding used in the SQLCipher raw-key pragma.
    pub fn to_hex(&self) -> Zeroizing<String> {
        Zeroizing::new(hex::encode(self.as_bytes()))
    }
}

impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MasterKey(..)")
    }
}

/// High-entropy recovery key shown once after setup or rotation.
#[derive(Clone)]
pub struct RecoveryKey(Zeroizing<[u8; MASTER_KEY_LEN]>);

impl RecoveryKey {
    /// Generate a new recovery key from the operating system CSPRNG.
    pub fn generate() -> Self {
        let mut bytes = Zeroizing::new([0u8; MASTER_KEY_LEN]);
        rand::rng().fill_bytes(bytes.as_mut());
        Self(bytes)
    }

    /// Parse a recovery key from grouped Crockford Base32.
    pub fn parse(input: &str) -> Result<Self> {
        let cleaned: String = input
            .chars()
            .filter(|ch| *ch != '-' && !ch.is_whitespace())
            .map(|ch| ch.to_ascii_uppercase())
            .collect();
        let bytes = crockford_decode(&cleaned).map_err(|_| Error::InvalidRecoveryKey)?;
        if bytes.len() != MASTER_KEY_LEN {
            return Err(Error::InvalidRecoveryKey);
        }
        let mut key = [0u8; MASTER_KEY_LEN];
        key.copy_from_slice(&bytes);
        Ok(Self(Zeroizing::new(key)))
    }

    /// Grouped Crockford Base32 form, for example `XXXX-XXXX-...`.
    pub fn display(&self) -> String {
        let encoded = crockford_encode(self.0.as_ref());
        encoded
            .as_bytes()
            .chunks(4)
            .map(|chunk| std::str::from_utf8(chunk).unwrap_or(""))
            .collect::<Vec<_>>()
            .join("-")
    }

    fn as_secret(&self) -> Zeroizing<String> {
        Zeroizing::new(hex::encode(self.0.as_ref()))
    }
}

impl std::fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryKey(..)")
    }
}

/// Argon2id cost stored with each wrap so a later unlock uses the same work.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            m_kib: ARGON2_M_KIB,
            t: ARGON2_T,
            p: ARGON2_P,
        }
    }
}

/// One AES-256-GCM wrap of the master key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KeyWrap {
    pub salt: String,
    pub nonce: String,
    pub ciphertext: String,
}

/// On-disk envelope. The master key itself is never stored in the clear.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KeyFile {
    pub version: u32,
    pub kdf: String,
    pub kdf_params: KdfParams,
    pub password_wrap: KeyWrap,
    pub recovery_wrap: KeyWrap,
}

/// Result of creating a new envelope.
pub struct CreatedEnvelope {
    pub key_file: KeyFile,
    pub master_key: MasterKey,
    pub recovery_key: RecoveryKey,
}

/// Directory that holds the ledger and the key file.
pub fn db_dir(db_path: &Path) -> PathBuf {
    match db_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Path of `kinworth.key.json` next to the ledger.
pub fn key_file_path(db_path: &Path) -> PathBuf {
    db_dir(db_path).join(KEY_FILE_NAME)
}

/// True when the envelope file is present.
pub fn key_file_exists(db_path: &Path) -> bool {
    key_file_path(db_path).is_file()
}

/// Validate a new household password.
pub fn validate_password(password: &str) -> Result<()> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(Error::PasswordTooShort);
    }
    Ok(())
}

/// Create a master key, wrap it with the password and a fresh recovery key.
pub fn create_envelope(password: &str) -> Result<CreatedEnvelope> {
    validate_password(password)?;
    create_envelope_with_secret(password)
}

/// Create a key file whose password wrap uses a random unused secret.
///
/// OpenBao KMS mode still writes the same on-disk envelope as password mode so
/// existing SQLCipher databases stay readable. The random wrap is never shown
/// and is not accepted as a household vault password while KMS mode is active.
pub fn create_kms_envelope() -> Result<CreatedEnvelope> {
    let mut secret = Zeroizing::new([0u8; MASTER_KEY_LEN]);
    rand::rng().fill_bytes(secret.as_mut());
    let password = Zeroizing::new(BASE64.encode(secret.as_ref()));
    create_envelope_with_secret(password.as_str())
}

fn create_envelope_with_secret(password: &str) -> Result<CreatedEnvelope> {
    let master_key = MasterKey::generate();
    let recovery_key = RecoveryKey::generate();
    let params = KdfParams::default();
    let key_file = KeyFile {
        version: KEY_FILE_VERSION,
        kdf: "argon2id".to_string(),
        kdf_params: params.clone(),
        password_wrap: wrap_key(&master_key, password.as_bytes(), &params)?,
        recovery_wrap: wrap_key(&master_key, recovery_key.as_secret().as_bytes(), &params)?,
    };
    Ok(CreatedEnvelope {
        key_file,
        master_key,
        recovery_key,
    })
}

/// Unwrap the master key with the household password.
pub fn unwrap_with_password(key_file: &KeyFile, password: &str) -> Result<MasterKey> {
    unwrap_key(
        &key_file.password_wrap,
        password.as_bytes(),
        &key_file.kdf_params,
    )
    .map_err(|_| Error::InvalidPassword)
}

/// Unwrap the master key with the recovery key.
pub fn unwrap_with_recovery(key_file: &KeyFile, recovery_key: &RecoveryKey) -> Result<MasterKey> {
    unwrap_key(
        &key_file.recovery_wrap,
        recovery_key.as_secret().as_bytes(),
        &key_file.kdf_params,
    )
    .map_err(|_| Error::InvalidRecoveryKey)
}

/// Replace the password wrap. The database itself is not re-encrypted.
pub fn rewrap_password(
    key_file: &KeyFile,
    master_key: &MasterKey,
    new_password: &str,
) -> Result<KeyFile> {
    validate_password(new_password)?;
    let mut next = key_file.clone();
    next.password_wrap = wrap_key(master_key, new_password.as_bytes(), &key_file.kdf_params)?;
    Ok(next)
}

/// Replace the recovery wrap and return the new recovery key.
pub fn rotate_recovery(
    key_file: &KeyFile,
    master_key: &MasterKey,
) -> Result<(KeyFile, RecoveryKey)> {
    let recovery_key = RecoveryKey::generate();
    let mut next = key_file.clone();
    next.recovery_wrap = wrap_key(
        master_key,
        recovery_key.as_secret().as_bytes(),
        &key_file.kdf_params,
    )?;
    Ok((next, recovery_key))
}

/// Read and parse the envelope file.
pub fn load_key_file(db_path: &Path) -> Result<KeyFile> {
    let path = key_file_path(db_path);
    let mut file = File::open(&path)?;
    let mut raw = String::new();
    file.read_to_string(&mut raw)?;
    let key_file: KeyFile = serde_json::from_str(&raw)
        .map_err(|err| Error::Data(format!("key file is not valid JSON: {err}")))?;
    if key_file.version != KEY_FILE_VERSION || key_file.kdf != "argon2id" {
        return Err(Error::Data("unsupported key file version".to_string()));
    }
    Ok(key_file)
}

/// Write the envelope atomically with mode `0600` on Unix.
pub fn save_key_file(db_path: &Path, key_file: &KeyFile) -> Result<()> {
    let dir = db_dir(db_path);
    fs::create_dir_all(&dir)?;
    let path = key_file_path(db_path);
    let tmp = dir.join(format!("{KEY_FILE_NAME}.tmp"));
    let json = serde_json::to_vec_pretty(key_file)
        .map_err(|err| Error::Data(format!("could not serialize key file: {err}")))?;
    {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        restrict_permissions(&tmp)?;
        file.write_all(&json)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }
    fs::rename(&tmp, &path)?;
    restrict_permissions(&path)?;
    sync_directory(&dir)?;
    Ok(())
}

/// Remove the envelope file if setup fails before the database swap.
pub fn remove_key_file(db_path: &Path) -> Result<()> {
    let path = key_file_path(db_path);
    if path.exists() {
        fs::remove_file(&path)?;
        sync_directory(&db_dir(db_path))?;
    }
    let tmp = db_dir(db_path).join(format!("{KEY_FILE_NAME}.tmp"));
    if tmp.exists() {
        fs::remove_file(tmp)?;
    }
    Ok(())
}

fn sync_directory(dir: &Path) -> Result<()> {
    let file = File::open(dir)?;
    file.sync_all()?;
    Ok(())
}

fn wrap_key(master_key: &MasterKey, secret: &[u8], params: &KdfParams) -> Result<KeyWrap> {
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::rng().fill_bytes(&mut salt);
    rand::rng().fill_bytes(&mut nonce_bytes);
    let wrapping_key = derive_wrapping_key(secret, &salt, params)?;
    let cipher = Aes256Gcm::new_from_slice(wrapping_key.as_ref())
        .map_err(|_| Error::Data("invalid wrapping key length".to_string()))?;
    let ciphertext = cipher
        .encrypt(&Nonce::from(nonce_bytes), master_key.as_bytes().as_ref())
        .map_err(|_| Error::Data("could not wrap the master key".to_string()))?;
    Ok(KeyWrap {
        salt: BASE64.encode(salt),
        nonce: BASE64.encode(nonce_bytes),
        ciphertext: BASE64.encode(ciphertext),
    })
}

fn unwrap_key(wrap: &KeyWrap, secret: &[u8], params: &KdfParams) -> Result<MasterKey> {
    let salt = BASE64
        .decode(&wrap.salt)
        .map_err(|_| Error::Data("key wrap salt is invalid".to_string()))?;
    let nonce_bytes = BASE64
        .decode(&wrap.nonce)
        .map_err(|_| Error::Data("key wrap nonce is invalid".to_string()))?;
    let ciphertext = BASE64
        .decode(&wrap.ciphertext)
        .map_err(|_| Error::Data("key wrap ciphertext is invalid".to_string()))?;
    let nonce_bytes: [u8; NONCE_LEN] = nonce_bytes
        .try_into()
        .map_err(|_| Error::Data("key wrap nonce has the wrong length".to_string()))?;
    let wrapping_key = derive_wrapping_key(secret, &salt, params)?;
    let cipher = Aes256Gcm::new_from_slice(wrapping_key.as_ref())
        .map_err(|_| Error::Data("invalid wrapping key length".to_string()))?;
    let mut plain = cipher
        .decrypt(&Nonce::from(nonce_bytes), ciphertext.as_ref())
        .map_err(|_| Error::InvalidPassword)?;
    if plain.len() != MASTER_KEY_LEN {
        plain.zeroize();
        return Err(Error::InvalidPassword);
    }
    let mut bytes = [0u8; MASTER_KEY_LEN];
    bytes.copy_from_slice(&plain);
    plain.zeroize();
    Ok(MasterKey::from_bytes(bytes))
}

fn derive_wrapping_key(
    secret: &[u8],
    salt: &[u8],
    params: &KdfParams,
) -> Result<Zeroizing<[u8; 32]>> {
    let argon_params = Params::new(params.m_kib, params.t, params.p, Some(32))
        .map_err(|err| Error::Data(format!("invalid Argon2 parameters: {err}")))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut output = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(secret, salt, output.as_mut())
        .map_err(|err| Error::Data(format!("Argon2 key derivation failed: {err}")))?;
    Ok(output)
}

fn crockford_encode(bytes: &[u8]) -> String {
    let mut bits: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut out = String::new();
    for byte in bytes {
        bits = (bits << 8) | u32::from(*byte);
        bit_count += 8;
        while bit_count >= 5 {
            bit_count -= 5;
            let index = ((bits >> bit_count) & 0x1f) as usize;
            out.push(CROCKFORD[index] as char);
        }
    }
    if bit_count > 0 {
        let index = ((bits << (5 - bit_count)) & 0x1f) as usize;
        out.push(CROCKFORD[index] as char);
    }
    out
}

fn crockford_decode(input: &str) -> std::result::Result<Vec<u8>, ()> {
    let mut bits: u32 = 0;
    let mut bit_count: u32 = 0;
    let mut out = Vec::new();
    for ch in input.chars() {
        let value = crockford_value(ch).ok_or(())?;
        bits = (bits << 5) | u32::from(value);
        bit_count += 5;
        if bit_count >= 8 {
            bit_count -= 8;
            out.push(((bits >> bit_count) & 0xff) as u8);
        }
    }
    Ok(out)
}

fn crockford_value(ch: char) -> Option<u8> {
    match ch {
        'O' => Some(0),
        'I' | 'L' => Some(1),
        other => CROCKFORD
            .iter()
            .position(|candidate| *candidate as char == other)
            .map(|index| index as u8),
    }
}

/// Restrict a file to owner read/write on Unix.
pub fn restrict_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(path)?.permissions();
        permissions.set_mode(0o600);
        fs::set_permissions(path, permissions)?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Restrict a ledger or backup, allowing group read when the file already had it.
pub fn restrict_db_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if !path.exists() {
            return Ok(());
        }
        let mut permissions = fs::metadata(path)?.permissions();
        let mode = permissions.mode() & 0o777;
        let next = if mode & 0o040 != 0 { 0o640 } else { 0o600 };
        permissions.set_mode(next);
        fs::set_permissions(path, permissions)?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast_params() -> KdfParams {
        KdfParams {
            m_kib: 8,
            t: 1,
            p: 1,
        }
    }

    /// Computed by argon2 0.5. Another result would lock every existing ledger.
    #[test]
    fn key_derivation_matches_an_earlier_argon2_release() {
        let params = KdfParams {
            m_kib: 1024,
            t: 2,
            p: 1,
        };
        let key = derive_wrapping_key(b"household-secret", &[7u8; 16], &params).unwrap();
        assert_eq!(
            hex::encode(key.as_ref()),
            "a603424acfe4df2805ad7263c98bcafe47e6d333404a4df27db083f102f216e2"
        );
    }

    fn envelope_with_fast_kdf(password: &str) -> CreatedEnvelope {
        let master_key = MasterKey::generate();
        let recovery_key = RecoveryKey::generate();
        let params = fast_params();
        let key_file = KeyFile {
            version: KEY_FILE_VERSION,
            kdf: "argon2id".to_string(),
            kdf_params: params.clone(),
            password_wrap: wrap_key(&master_key, password.as_bytes(), &params).unwrap(),
            recovery_wrap: wrap_key(&master_key, recovery_key.as_secret().as_bytes(), &params)
                .unwrap(),
        };
        CreatedEnvelope {
            key_file,
            master_key,
            recovery_key,
        }
    }

    #[test]
    fn password_and_recovery_wraps_round_trip() {
        let created = envelope_with_fast_kdf("household-secret");
        let from_password = unwrap_with_password(&created.key_file, "household-secret").unwrap();
        let from_recovery = unwrap_with_recovery(&created.key_file, &created.recovery_key).unwrap();
        assert_eq!(from_password.as_bytes(), created.master_key.as_bytes());
        assert_eq!(from_recovery.as_bytes(), created.master_key.as_bytes());
    }

    #[test]
    fn wrong_password_is_rejected() {
        let created = envelope_with_fast_kdf("household-secret");
        let err = unwrap_with_password(&created.key_file, "wrong-password").unwrap_err();
        assert!(matches!(err, Error::InvalidPassword));
    }

    #[test]
    fn recovery_key_display_round_trips() {
        let key = RecoveryKey::generate();
        let displayed = key.display();
        assert!(displayed.contains('-'));
        let parsed = RecoveryKey::parse(&displayed.to_ascii_lowercase()).unwrap();
        assert_eq!(parsed.0.as_ref(), key.0.as_ref());
    }

    #[test]
    fn password_rewrap_keeps_the_same_master_key() {
        let created = envelope_with_fast_kdf("household-secret");
        let next =
            rewrap_password(&created.key_file, &created.master_key, "another-secret").unwrap();
        let unlocked = unwrap_with_password(&next, "another-secret").unwrap();
        assert_eq!(unlocked.as_bytes(), created.master_key.as_bytes());
        assert!(unwrap_with_password(&next, "household-secret").is_err());
    }
}
