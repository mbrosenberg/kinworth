//! Schema version 24 accepts the read-only role `viewer`.
//!
//! A version 23 ledger upgrades in place. SQLite cannot change a `CHECK`, so
//! the `users` table is rebuilt, and every stored value has to survive that.

use std::path::{Path, PathBuf};

use kinworth_core::{
    authenticate_local, create_envelope, find_oidc_account, hash_password, open_path_with_key,
    pre_upgrade_path, update_user, MasterKey, UserUpdate, ROLE_VIEWER,
};
use rusqlite::{types::Value, Connection};

/// The table as version 20 to 23 created it.
const USERS_V23: &str = "
DROP TABLE users;
CREATE TABLE users (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('admin', 'member')),
    auth_mode TEXT NOT NULL CHECK (auth_mode IN ('local', 'oidc', 'both')),
    password_hash TEXT,
    oidc_subject TEXT UNIQUE,
    oidc_email TEXT,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    is_break_glass INTEGER NOT NULL DEFAULT 0 CHECK (is_break_glass IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    last_login_at TEXT
);
CREATE INDEX idx_users_oidc_email ON users(oidc_email);
PRAGMA user_version = 23;";

#[test]
fn migrates_the_users_of_schema_v23_unchanged() {
    let path = temp_dir().join("ledger-v23.db");
    let key = create_envelope("household-secret").unwrap().master_key;
    let before = write_v23(&path, &key);

    // The second round opens the upgraded ledger again.
    for _ in 0..2 {
        let conn = open_path_with_key(&path, &key).unwrap();
        assert_eq!(schema_version(&conn), 24);
        assert_eq!(users(&conn), before);
    }

    let conn = open_path_with_key(&path, &key).unwrap();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE name LIKE '%users%' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(tables, ["idx_users_oidc_email", "users"]);
    let person = authenticate_local(&conn, "Person.A", "person-a-secret").unwrap();
    assert_eq!(person.id, "id-2");
    let linked = find_oidc_account(&conn, "subject-a", None).unwrap();
    assert_eq!(linked.unwrap().id, "id-2");

    // The copy from before the upgrade is what an earlier version reads.
    let copy = Connection::open(pre_upgrade_path(&path)).unwrap();
    copy.execute_batch(&format!("PRAGMA key = \"x'{}'\";", *key.to_hex()))
        .unwrap();
    assert_eq!(schema_version(&copy), 23);
    assert_eq!(users(&copy), before);
}

#[test]
fn the_rebuilt_table_takes_a_viewer_and_keeps_its_rules() {
    let path = temp_dir().join("ledger-v23.db");
    let key = create_envelope("household-secret").unwrap().master_key;
    write_v23(&path, &key);
    let conn = open_path_with_key(&path, &key).unwrap();

    let viewer = update_user(
        &conn,
        "id-2",
        UserUpdate {
            role: Some(ROLE_VIEWER.to_string()),
            ..UserUpdate::default()
        },
    )
    .unwrap();
    assert_eq!(viewer.role, ROLE_VIEWER);

    for refused in [
        "UPDATE users SET role = 'owner' WHERE id = 'id-2'",
        "UPDATE users SET username = 'ADMIN' WHERE id = 'id-2'",
        "UPDATE users SET oidc_subject = 'subject-b' WHERE id = 'id-2'",
        "UPDATE users SET auth_mode = 'none' WHERE id = 'id-2'",
        "UPDATE users SET is_active = 2 WHERE id = 'id-2'",
    ] {
        assert!(conn.execute(refused, []).is_err(), "{refused}");
    }
}

/// Write a version 23 ledger with three users. Returns their rows.
fn write_v23(path: &Path, key: &MasterKey) -> Vec<Vec<Value>> {
    let hash = hash_password("person-a-secret").unwrap();
    let conn = open_path_with_key(path, key).unwrap();
    conn.execute_batch(USERS_V23).unwrap();
    conn.execute_batch(&format!(
        "INSERT INTO users VALUES
            ('id-1', 'admin', 'Administrator', 'admin', 'local', '{hash}', NULL, NULL, 1, 1,
             '2024-01-01T00:00:00Z', '2024-02-01T00:00:00Z', '2024-03-01T00:00:00Z'),
            ('id-2', 'person.a', 'Person A', 'member', 'both', '{hash}', 'subject-a',
             'a@example.com', 1, 0, '2024-01-02T00:00:00Z', '2024-02-02T00:00:00Z', NULL),
            ('id-3', 'person.b', 'Person B', 'member', 'oidc', NULL, 'subject-b', NULL, 0, 0,
             '2024-01-03T00:00:00Z', '2024-02-03T00:00:00Z', NULL);"
    ))
    .unwrap();
    users(&conn)
}

fn users(conn: &Connection) -> Vec<Vec<Value>> {
    let mut stmt = conn.prepare("SELECT * FROM users ORDER BY id").unwrap();
    let columns = stmt.column_count();
    stmt.query_map([], |row| (0..columns).map(|index| row.get(index)).collect())
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn schema_version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-schema-v24-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
