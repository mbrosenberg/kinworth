//! Process-wide lock around the SQLCipher ledger and envelope key file.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use kinworth_core::{
    abort_encrypted_copy, commit_encrypted_copy, copy_ledger, create_envelope, create_kms_envelope,
    finish_interrupted_encryption, is_plaintext_sqlite, key_file_exists, load_key_file, open_path,
    open_path_to_copy, open_path_with_key, prepare_encrypted_copy, remove_key_file,
    replace_household_password, rewrap_password, rotate_recovery, save_key_file,
    set_snapshot_timezone, unwrap_with_password, unwrap_with_recovery, validate_password,
    Connection, CreatedEnvelope, Error, KeyFile, MasterKey, RecoveryKey, Result,
};
use rand::Rng;
use serde::Serialize;
use zeroize::Zeroizing;

/// Visible lifecycle of the encrypted ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultState {
    NeedsSetup,
    Locked,
    Unlocked,
}

/// Snapshot of vault state for health and auth endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultStatus {
    pub state: VaultState,
    pub has_existing_data: bool,
    pub insecure: bool,
}

struct UnlockedLedger {
    master_key: Option<MasterKey>,
    ledger: Arc<Mutex<Connection>>,
    refresh_ledger: Arc<Mutex<Connection>>,
}

enum VaultInner {
    NeedsSetup { has_existing_data: bool },
    Locked { has_existing_data: bool },
    Unlocked(UnlockedLedger),
}

/// Holds the master key and SQLite handles while the server is unlocked.
pub struct Vault {
    db_path: PathBuf,
    insecure: bool,
    setup_code: String,
    /// Held while the key file changes. Such a change can wait on the network or
    /// on the key derivation, and `inner` must stay free for other requests.
    key_change: Mutex<()>,
    inner: Mutex<VaultInner>,
}

/// Letters and digits that are hard to confuse when typed from a log.
const SETUP_CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Random setup code of 60 bits, such as `K7QF-2MXP-9RTA`.
fn random_setup_code() -> String {
    let mut bytes = [0u8; 12];
    rand::rng().fill_bytes(&mut bytes);
    let mut code = String::new();
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 && index % 4 == 0 {
            code.push('-');
        }
        code.push(char::from(SETUP_CODE_ALPHABET[usize::from(byte % 32)]));
    }
    code
}

/// Compare codes without separators and without regard to case.
fn normalize_setup_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|ch| ch.to_ascii_uppercase())
        .collect()
}

impl Vault {
    /// Inspect the data directory and start locked or waiting for setup.
    pub fn open(db_path: PathBuf, insecure: bool) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let inner = if insecure {
            VaultInner::Unlocked(open_insecure(&db_path)?)
        } else if key_file_exists(&db_path) {
            VaultInner::Locked {
                has_existing_data: db_path.exists(),
            }
        } else {
            VaultInner::NeedsSetup {
                has_existing_data: plaintext_ledger_present(&db_path)?,
            }
        };
        Ok(Self {
            db_path,
            insecure,
            setup_code: random_setup_code(),
            key_change: Mutex::new(()),
            inner: Mutex::new(inner),
        })
    }

    /// Use a chosen setup code instead of the random one.
    pub fn with_setup_code(mut self, code: &str) -> Self {
        self.setup_code = code.to_string();
        self
    }

    /// Code that proves the first visitor can read the server log.
    ///
    /// Without it, any device in the network could claim a new server.
    pub fn setup_code(&self) -> &str {
        &self.setup_code
    }

    pub fn setup_code_matches(&self, candidate: &str) -> bool {
        normalize_setup_code(candidate) == normalize_setup_code(&self.setup_code)
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn insecure(&self) -> bool {
        self.insecure
    }

    pub fn status(&self) -> VaultStatus {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match &*inner {
            VaultInner::NeedsSetup { has_existing_data } => VaultStatus {
                state: VaultState::NeedsSetup,
                has_existing_data: *has_existing_data,
                insecure: self.insecure,
            },
            VaultInner::Locked { has_existing_data } => VaultStatus {
                state: VaultState::Locked,
                has_existing_data: *has_existing_data,
                insecure: self.insecure,
            },
            VaultInner::Unlocked(_) => VaultStatus {
                state: VaultState::Unlocked,
                has_existing_data: true,
                insecure: self.insecure,
            },
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.status().state == VaultState::Unlocked
    }

    /// Create the envelope, migrate a plaintext ledger if needed, and unlock.
    pub fn setup(&self, password: &str, timezone: &str) -> Result<String> {
        validate_password(password)?;
        let _change = self.begin_setup()?;
        // An OpenBao setup that broke off must not claim this ledger later.
        crate::openbao::remove_config(&self.db_path)
            .map_err(|err| Error::Encryption(err.message()))?;
        let created = create_envelope(password)?;
        let recovery = created.recovery_key.display();
        let unlocked = self.create_ledger(created, timezone)?;
        *self.lock_inner()? = VaultInner::Unlocked(unlocked);
        Ok(recovery)
    }

    /// Create a SQLCipher ledger for OpenBao KMS mode and unlock it.
    ///
    /// `store_key` has to put the key where it can be read again. It runs before
    /// the ledger is touched, so a key that cannot be stored never encrypts
    /// anything. The envelope format stays identical to password-mode files.
    /// The unused password wrap is never returned.
    pub fn setup_kms<E: From<Error>>(
        &self,
        timezone: &str,
        store_key: impl FnOnce(&[u8]) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        let _change = self.begin_setup()?;
        let created = create_kms_envelope()?;
        store_key(created.master_key.as_bytes())?;
        let unlocked = self.create_ledger(created, timezone)?;
        *self.lock_inner()? = VaultInner::Unlocked(unlocked);
        Ok(())
    }

    /// True when a ledger exists that only its master key can open.
    pub fn holds_encrypted_ledger(&self) -> Result<bool> {
        Ok(self.db_path.exists() && !is_plaintext_sqlite(&self.db_path)?)
    }

    fn begin_key_change(&self) -> Result<MutexGuard<'_, ()>> {
        self.key_change
            .lock()
            .map_err(|_| Error::Encryption("a key change failed earlier".to_string()))
    }

    /// Only a setup leaves the state [`VaultState::NeedsSetup`], and the guard
    /// keeps a second setup out.
    fn begin_setup(&self) -> Result<MutexGuard<'_, ()>> {
        let change = self.begin_key_change()?;
        if self.status().state != VaultState::NeedsSetup {
            return Err(Error::Encryption(
                "setup is only available before a household password is set".to_string(),
            ));
        }
        if self.holds_encrypted_ledger()? {
            return Err(Error::Encryption(
                "an encrypted ledger exists without a key file".to_string(),
            ));
        }
        Ok(change)
    }

    /// Save `next`, then run `then`. If that fails, the previous key file comes
    /// back, so nobody is left with a password or a recovery key they were told
    /// did not take effect.
    fn swap_key_file<E: From<Error>>(
        &self,
        previous: &KeyFile,
        next: &KeyFile,
        then: impl FnOnce() -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        save_key_file(&self.db_path, next)?;
        then().inspect_err(|_| {
            if let Err(err) = save_key_file(&self.db_path, previous) {
                tracing::error!("could not restore the previous key file: {err}");
            }
        })
    }

    /// Master key and ledger of the unlocked vault.
    fn unlocked_parts(&self) -> Result<(MasterKey, Arc<Mutex<Connection>>)> {
        let inner = self.lock_inner()?;
        let VaultInner::Unlocked(unlocked) = &*inner else {
            return Err(Error::Encryption("the ledger is locked".to_string()));
        };
        let Some(master) = unlocked.master_key.clone() else {
            return Err(Error::Encryption(
                "the vault key is unavailable while authentication is bypassed".to_string(),
            ));
        };
        Ok((master, Arc::clone(&unlocked.ledger)))
    }

    /// Write the key file, encrypt an existing plaintext ledger, and open it.
    fn create_ledger(&self, created: CreatedEnvelope, timezone: &str) -> Result<UnlockedLedger> {
        let migrating = plaintext_ledger_present(&self.db_path)?;
        if migrating {
            prepare_encrypted_copy(&self.db_path, &created.master_key)?;
        }
        if let Err(err) = save_key_file(&self.db_path, &created.key_file) {
            if migrating {
                let _ = abort_encrypted_copy(&self.db_path);
            }
            let _ = remove_key_file(&self.db_path);
            return Err(err);
        }
        if migrating {
            if let Err(err) = commit_encrypted_copy(&self.db_path, &created.master_key) {
                let _ = abort_encrypted_copy(&self.db_path);
                let _ = remove_key_file(&self.db_path);
                return Err(err);
            }
        }
        open_unlocked(&self.db_path, created.master_key, timezone).inspect_err(|_| {
            if !migrating {
                // Nothing existed before, so a half-made ledger can go.
                let _ = remove_key_file(&self.db_path);
                for suffix in ["", "-wal", "-shm"] {
                    let _ = std::fs::remove_file(format!("{}{suffix}", self.db_path.display()));
                }
            }
        })
    }

    /// Unwrap the master key with the household password and open the ledger.
    pub fn unlock_with_password(&self, password: &str, timezone: &str) -> Result<()> {
        let mut inner = self.lock_inner()?;
        match &*inner {
            VaultInner::NeedsSetup { .. } => {
                return Err(Error::Encryption(
                    "the ledger still needs a household password".to_string(),
                ));
            }
            VaultInner::Unlocked(unlocked) => {
                if self.insecure {
                    return Ok(());
                }
                let key_file = load_key_file(&self.db_path)?;
                let master = unwrap_with_password(&key_file, password)?;
                if unlocked
                    .master_key
                    .as_ref()
                    .is_some_and(|held| held.as_bytes() != master.as_bytes())
                {
                    return Err(Error::InvalidPassword);
                }
                return Ok(());
            }
            VaultInner::Locked { .. } => {}
        }
        let key_file = load_key_file(&self.db_path)?;
        let master = unwrap_with_password(&key_file, password)?;
        let unlocked = open_unlocked(&self.db_path, master, timezone)?;
        *inner = VaultInner::Unlocked(unlocked);
        Ok(())
    }

    /// Copy the raw 32-byte SQLCipher DEK while the vault is unlocked.
    ///
    /// This never returns the household password. Insecure test mode has no DEK.
    pub fn export_active_dek(&self) -> Result<Zeroizing<Vec<u8>>> {
        let (master, _) = self.unlocked_parts()?;
        Ok(Zeroizing::new(master.as_bytes().to_vec()))
    }

    /// Open the ledger with a raw SQLCipher DEK and mark the vault unlocked.
    ///
    /// The household password is not required. A wrong key leaves the vault
    /// locked. `timezone` is the configured snapshot time zone.
    pub fn unlock_with_dek_tz(&self, dek: &[u8], timezone: &str) -> Result<()> {
        if dek.len() != 32 {
            return Err(Error::Encryption(
                "SQLCipher rejected the master key".to_string(),
            ));
        }
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(dek);
        let master = MasterKey::from_bytes(bytes);
        bytes.fill(0);
        let mut inner = self.lock_inner()?;
        match &*inner {
            VaultInner::NeedsSetup { .. } => {
                return Err(Error::Encryption(
                    "the ledger still needs a household password".to_string(),
                ));
            }
            VaultInner::Unlocked(unlocked) => {
                if self.insecure {
                    return Ok(());
                }
                if unlocked
                    .master_key
                    .as_ref()
                    .is_some_and(|held| held.as_bytes() != master.as_bytes())
                {
                    return Err(Error::Encryption(
                        "SQLCipher rejected the master key".to_string(),
                    ));
                }
                return Ok(());
            }
            VaultInner::Locked { .. } => {}
        }
        let unlocked = open_unlocked(&self.db_path, master, timezone)?;
        *inner = VaultInner::Unlocked(unlocked);
        Ok(())
    }

    /// Reset the household password with the recovery key and unlock.
    pub fn recover(
        &self,
        recovery_key: &str,
        new_password: &str,
        timezone: &str,
    ) -> Result<String> {
        validate_password(new_password)?;
        let parsed = RecoveryKey::parse(recovery_key)?;
        let _change = self.begin_key_change()?;
        if self.status().state == VaultState::NeedsSetup {
            return Err(Error::Encryption(
                "the ledger still needs a household password".to_string(),
            ));
        }
        let key_file = load_key_file(&self.db_path)?;
        let master = unwrap_with_recovery(&key_file, &parsed)?;
        let rewrapped = rewrap_password(&key_file, &master, new_password)?;
        let (rotated, new_recovery) = rotate_recovery(&rewrapped, &master)?;
        let (opened, ledger) = match self.ledger() {
            Ok(ledger) => (None, ledger),
            Err(_) => {
                let opened = open_unlocked(&self.db_path, master, timezone)?;
                let ledger = Arc::clone(&opened.ledger);
                (Some(opened), ledger)
            }
        };
        self.swap_key_file(&key_file, &rotated, || {
            replace_household_password(&lock_ledger(&ledger), None, new_password)
        })?;
        if let Some(opened) = opened {
            let mut inner = self.lock_inner()?;
            if !matches!(&*inner, VaultInner::Unlocked(_)) {
                *inner = VaultInner::Unlocked(opened);
            }
        }
        Ok(new_recovery.display())
    }

    /// Re-wrap the password without re-encrypting the database.
    ///
    /// The built-in administrator signs in with the household password, so its
    /// account changes along.
    pub fn change_password(&self, current_password: &str, new_password: &str) -> Result<()> {
        validate_password(new_password)?;
        let _change = self.begin_key_change()?;
        let (held, ledger) = self.unlocked_parts()?;
        let key_file = load_key_file(&self.db_path)?;
        let master = unwrap_with_password(&key_file, current_password)?;
        if held.as_bytes() != master.as_bytes() {
            return Err(Error::InvalidPassword);
        }
        let next = rewrap_password(&key_file, &master, new_password)?;
        self.swap_key_file(&key_file, &next, || {
            replace_household_password(&lock_ledger(&ledger), Some(current_password), new_password)
        })
    }

    /// Replace the password wrap using the unlocked master key.
    ///
    /// Used when leaving OpenBao KMS mode. The previous wrap secret is not required.
    /// `then` removes the previous key manager. If it fails, everything stays as
    /// it was.
    pub fn replace_password_wrap<E: From<Error>>(
        &self,
        new_password: &str,
        then: impl FnOnce() -> std::result::Result<(), E>,
    ) -> std::result::Result<String, E> {
        validate_password(new_password)?;
        let _change = self.begin_key_change()?;
        let (master, ledger) = self.unlocked_parts()?;
        let key_file = load_key_file(&self.db_path)?;
        let rewrapped = rewrap_password(&key_file, &master, new_password)?;
        let (rotated, recovery) = rotate_recovery(&rewrapped, &master)?;
        self.swap_key_file(&key_file, &rotated, then)?;
        // The new password is in force now, so a failure here must not hide the
        // recovery key.
        if let Err(err) = replace_household_password(&lock_ledger(&ledger), None, new_password) {
            tracing::error!("the administrator kept the previous password: {err}");
        }
        Ok(recovery.display())
    }

    /// Drop the master key and both database handles from RAM.
    pub fn lock(&self) -> Result<()> {
        if self.insecure {
            return Ok(());
        }
        let mut inner = self.lock_inner()?;
        if matches!(&*inner, VaultInner::NeedsSetup { .. }) {
            return Ok(());
        }
        *inner = VaultInner::Locked {
            has_existing_data: self.db_path.exists(),
        };
        Ok(())
    }

    pub fn ledger(&self) -> Result<Arc<Mutex<Connection>>> {
        let inner = self.lock_inner()?;
        match &*inner {
            VaultInner::Unlocked(unlocked) => Ok(Arc::clone(&unlocked.ledger)),
            VaultInner::NeedsSetup { .. } | VaultInner::Locked { .. } => {
                Err(Error::Encryption("the ledger is locked".to_string()))
            }
        }
    }

    /// Write a consistent copy of the ledger to the new file `dest`.
    ///
    /// The copy keeps SQLCipher encryption when the live file is encrypted. It
    /// can take seconds, so it has a connection of its own, and requests go on.
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        let master_key = match &*self.lock_inner()? {
            VaultInner::Unlocked(unlocked) => unlocked.master_key.clone(),
            VaultInner::NeedsSetup { .. } | VaultInner::Locked { .. } => {
                return Err(Error::Encryption("the ledger is locked".to_string()));
            }
        };
        let conn = open_path_to_copy(&self.db_path, master_key.as_ref())?;
        copy_ledger(&conn, dest)
    }

    pub fn refresh_ledger(&self) -> Result<Arc<Mutex<Connection>>> {
        let inner = self.lock_inner()?;
        match &*inner {
            VaultInner::Unlocked(unlocked) => Ok(Arc::clone(&unlocked.refresh_ledger)),
            VaultInner::NeedsSetup { .. } | VaultInner::Locked { .. } => {
                Err(Error::Encryption("the ledger is locked".to_string()))
            }
        }
    }

    fn lock_inner(&self) -> Result<std::sync::MutexGuard<'_, VaultInner>> {
        self.inner
            .lock()
            .map_err(|_| Error::Encryption("vault lock poisoned".to_string()))
    }
}

/// Lock a connection to the ledger, also when an earlier request panicked with it.
///
/// Such a panic can leave a savepoint open. Everything written after it would only
/// be stored when somebody releases it, so it is rolled back.
pub(crate) fn lock_ledger(ledger: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    ledger.lock().unwrap_or_else(|poisoned| {
        let conn = poisoned.into_inner();
        if !conn.is_autocommit() {
            if let Err(err) = conn.execute_batch("ROLLBACK") {
                tracing::error!("could not roll back an unfinished change: {err}");
            }
        }
        ledger.clear_poison();
        conn
    })
}

fn plaintext_ledger_present(path: &Path) -> Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    let metadata = std::fs::metadata(path)?;
    if metadata.len() == 0 {
        return Ok(false);
    }
    is_plaintext_sqlite(path)
}

fn open_unlocked(path: &Path, master_key: MasterKey, timezone: &str) -> Result<UnlockedLedger> {
    finish_interrupted_encryption(path, &master_key)?;
    let ledger = open_path_with_key(path, &master_key)?;
    set_snapshot_timezone(&ledger, timezone)?;
    let refresh = open_path_with_key(path, &master_key)?;
    Ok(UnlockedLedger {
        master_key: Some(master_key),
        ledger: Arc::new(Mutex::new(ledger)),
        refresh_ledger: Arc::new(Mutex::new(refresh)),
    })
}

fn open_insecure(path: &Path) -> Result<UnlockedLedger> {
    let ledger = open_path(path)?;
    let refresh = open_path(path)?;
    Ok(UnlockedLedger {
        master_key: None,
        ledger: Arc::new(Mutex::new(ledger)),
        refresh_ledger: Arc::new(Mutex::new(refresh)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_neither_blocks_the_ledger_nor_leaves_a_change_open() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("ledger.db"), true).unwrap();
        let ledger = vault.ledger().unwrap();
        lock_ledger(&ledger)
            .execute_batch("CREATE TABLE notes (text TEXT)")
            .unwrap();
        let panicked = std::panic::catch_unwind(|| {
            let conn = lock_ledger(&ledger);
            conn.execute_batch("SAVEPOINT change; INSERT INTO notes VALUES ('half');")
                .unwrap();
            panic!("a request fails");
        });
        assert!(panicked.is_err());

        lock_ledger(&ledger)
            .execute_batch("INSERT INTO notes VALUES ('next')")
            .unwrap();
        assert!(!ledger.is_poisoned());
        let other = vault.refresh_ledger().unwrap();
        let stored: String = lock_ledger(&other)
            .query_row("SELECT group_concat(text) FROM notes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, "next");
    }
}
