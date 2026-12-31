//! SQLCipher encryption, envelope wraps, and in-place migration of a plaintext ledger.

use std::fs;
use std::path::{Path, PathBuf};

use kinworth_core::{
    abort_encrypted_copy, commit_encrypted_copy, create_account, create_envelope,
    create_kms_envelope, encrypting_tmp_path, is_plaintext_sqlite, key_file_exists,
    list_ledger_accounts, open_path, open_path_with_key, plaintext_backup_paths, pre_upgrade_path,
    prepare_encrypted_copy, save_key_file, unwrap_with_password, unwrap_with_recovery,
    AccountInput, CASH_ACCOUNT_KIND,
};
use rusqlite::Connection;

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("kinworth-encryption-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn populate_plaintext(path: &Path) {
    let conn = open_path(path).unwrap();
    create_account(
        &conn,
        AccountInput {
            name: "Cash Alpha".to_string(),
            kind: CASH_ACCOUNT_KIND.to_string(),
            category: Some("free_assets".to_string()),
            owner_id: None,
            institution: Some("Bank Alpha".to_string()),
        },
    )
    .unwrap();
    kinworth_core::set_account_cash(&conn, "Cash Alpha", "CHF", "12500.75".parse().unwrap())
        .unwrap();
}

#[test]
fn fresh_encrypted_database_is_unreadable_without_the_key() {
    let dir = temp_dir("fresh");
    let path = dir.join("ledger.db");
    let created = create_envelope("household-secret").unwrap();
    {
        let conn = open_path_with_key(&path, &created.master_key).unwrap();
        create_account(
            &conn,
            AccountInput {
                name: "Cash Alpha".to_string(),
                kind: CASH_ACCOUNT_KIND.to_string(),
                category: Some("free_assets".to_string()),
                owner_id: None,
                institution: Some("Bank Alpha".to_string()),
            },
        )
        .unwrap();
    }
    assert!(!is_plaintext_sqlite(&path).unwrap());
    let plain = Connection::open(&path).unwrap();
    let err = plain
        .query_row("SELECT count(*) FROM sqlite_master", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap_err();
    let message = err.to_string().to_ascii_lowercase();
    assert!(
        message.contains("not a database")
            || message.contains("encrypted")
            || message.contains("file is encrypted"),
        "{message}"
    );

    let reopened = open_path_with_key(&path, &created.master_key).unwrap();
    let accounts = list_ledger_accounts(&reopened).unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].display_name, "Cash Alpha");
}

#[test]
fn in_place_migration_keeps_rows_and_schema_version() {
    let dir = temp_dir("migrate");
    let path = dir.join("ledger.db");
    populate_plaintext(&path);
    assert!(is_plaintext_sqlite(&path).unwrap());
    let version_before: i64 = {
        let conn = Connection::open(&path).unwrap();
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(version_before, 24);

    let created = create_envelope("household-secret").unwrap();
    prepare_encrypted_copy(&path, &created.master_key).unwrap();
    assert!(is_plaintext_sqlite(&path).unwrap());
    save_key_file(&path, &created.key_file).unwrap();
    assert!(is_plaintext_sqlite(&path).unwrap());
    commit_encrypted_copy(&path, &created.master_key).unwrap();
    assert!(!is_plaintext_sqlite(&path).unwrap());
    assert!(plaintext_backup_paths(&path).unwrap().is_empty());
    assert!(!encrypting_tmp_path(&path).exists());

    let unlocked = unwrap_with_password(&created.key_file, "household-secret").unwrap();
    let conn = open_path_with_key(&path, &unlocked).unwrap();
    let version_after: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version_after, 24);
    let accounts = list_ledger_accounts(&conn).unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].display_name, "Cash Alpha");
    let cash = kinworth_core::list_account_cash(&conn, Some("Cash Alpha")).unwrap();
    assert_eq!(cash.len(), 1);
    assert_eq!(cash[0].amount.to_string(), "12500.75");

    let recovered = unwrap_with_recovery(&created.key_file, &created.recovery_key).unwrap();
    let again = open_path_with_key(&path, &recovered).unwrap();
    assert_eq!(list_ledger_accounts(&again).unwrap().len(), 1);
}

#[test]
fn setup_writes_the_key_file_before_replacing_the_plaintext_ledger() {
    let dir = temp_dir("order");
    let path = dir.join("ledger.db");
    populate_plaintext(&path);
    let created = create_envelope("household-secret").unwrap();

    let tmp = prepare_encrypted_copy(&path, &created.master_key).unwrap();
    assert_eq!(tmp, encrypting_tmp_path(&path));
    assert!(tmp.exists());
    assert!(!is_plaintext_sqlite(&tmp).unwrap());
    assert!(is_plaintext_sqlite(&path).unwrap());
    assert!(!key_file_exists(&path));
    let backups = plaintext_backup_paths(&path).unwrap();
    assert_eq!(backups.len(), 1);
    assert!(is_plaintext_sqlite(&backups[0]).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&tmp).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    save_key_file(&path, &created.key_file).unwrap();
    assert!(key_file_exists(&path));
    assert!(is_plaintext_sqlite(&path).unwrap());
    assert!(tmp.exists());

    commit_encrypted_copy(&path, &created.master_key).unwrap();
    assert!(!is_plaintext_sqlite(&path).unwrap());
    assert!(!tmp.exists());
    assert!(plaintext_backup_paths(&path).unwrap().is_empty());
    let conn = open_path_with_key(&path, &created.master_key).unwrap();
    assert_eq!(
        list_ledger_accounts(&conn).unwrap()[0].display_name,
        "Cash Alpha"
    );
}

#[test]
fn failed_migration_keeps_the_plaintext_backup() {
    let dir = temp_dir("failed-migration");
    let path = dir.join("ledger.db");
    populate_plaintext(&path);
    let created = create_envelope("household-secret").unwrap();
    prepare_encrypted_copy(&path, &created.master_key).unwrap();
    abort_encrypted_copy(&path).unwrap();

    assert!(is_plaintext_sqlite(&path).unwrap());
    assert!(!encrypting_tmp_path(&path).exists());
    let backups = plaintext_backup_paths(&path).unwrap();
    assert_eq!(backups.len(), 1);
    assert!(is_plaintext_sqlite(&backups[0]).unwrap());
    let conn = Connection::open(&path).unwrap();
    let accounts: i64 = conn
        .query_row("SELECT count(*) FROM accounts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(accounts, 1);
}

#[test]
fn kms_envelope_keeps_the_same_on_disk_wraps() {
    let created = create_kms_envelope().unwrap();
    assert_eq!(created.key_file.version, 1);
    assert_eq!(created.key_file.kdf, "argon2id");
    assert!(!created.key_file.password_wrap.ciphertext.is_empty());
    assert!(!created.key_file.recovery_wrap.ciphertext.is_empty());
    let recovered = unwrap_with_recovery(&created.key_file, &created.recovery_key).unwrap();
    assert_eq!(recovered.as_bytes(), created.master_key.as_bytes());
}

#[test]
fn plaintext_open_rejects_an_encrypted_file() {
    let dir = temp_dir("reject");
    let path = dir.join("ledger.db");
    let created = create_envelope("household-secret").unwrap();
    open_path_with_key(&path, &created.master_key).unwrap();
    let err = open_path(&path).unwrap_err();
    assert!(err.to_string().contains("encrypted"));
}

#[test]
fn an_upgrade_keeps_an_encrypted_copy_of_the_old_ledger() {
    let dir = temp_dir("pre-upgrade");
    let path = dir.join("ledger.db");
    let key = create_envelope("household-secret").unwrap().master_key;
    let copy = pre_upgrade_path(&path);

    let conn = open_path_with_key(&path, &key).unwrap();
    drop(conn);
    drop(open_path_with_key(&path, &key).unwrap());
    assert!(!copy.exists(), "a current ledger needs no copy");

    let open_raw = |file: &Path| {
        let conn = Connection::open(file).unwrap();
        conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", *key.to_hex()))
            .unwrap();
        conn
    };
    let old = |version: i64| {
        let conn = open_raw(&path);
        conn.pragma_update(None, "user_version", version).unwrap();
    };
    for version in [21, 22] {
        old(version);
        drop(open_path_with_key(&path, &key).unwrap());
        assert!(!is_plaintext_sqlite(&copy).unwrap());
        let kept: i64 = open_raw(&copy)
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, version);
    }
}
