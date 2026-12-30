//! Upgrades that run on every open without a schema version bump.
//!
//! Each test writes a ledger file in the shape an earlier build left behind,
//! reopens it through `open_path`, and checks that every row survived.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use kinworth_core::{
    create_crypto_holding, import_bytes, list_crypto_holdings, list_family_members, list_positions,
    list_transactions, open_path, CryptoHoldingInput, DepotCsvParser, Error, CONTENT_HASH_PREFIX,
};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;

const LEGACY_CRYPTO_TABLE: &str = "
CREATE TABLE crypto_holdings (
    id INTEGER PRIMARY KEY,
    symbol TEXT NOT NULL,
    name TEXT NOT NULL,
    quantity TEXT NOT NULL,
    avg_buy_price TEXT,
    cost_currency TEXT,
    wallet_label TEXT NOT NULL,
    coingecko_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    owner_id INTEGER REFERENCES family_members(id),
    institution TEXT,
    UNIQUE (wallet_label, symbol)
);
";

fn fixture_bytes() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic_depot.csv");
    std::fs::read(path).unwrap()
}

fn temp_ledger(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-upgrade-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("ledger.db")
}

fn cleanup(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn holding(symbol: &str, owner_id: Option<i64>) -> CryptoHoldingInput {
    CryptoHoldingInput {
        symbol: symbol.to_string(),
        name: None,
        quantity: Decimal::from_str("0.5").unwrap(),
        avg_buy_price: Some(Decimal::from_str("40000").unwrap()),
        cost_currency: Some("USD".to_string()),
        account_key: None,
        wallet_label: None,
        coingecko_id: None,
        owner_id,
        institution: Some("Sample Exchange".to_string()),
    }
}

#[test]
fn a_file_ledger_uses_write_ahead_logging() {
    let path = temp_ledger("wal");
    {
        let conn = Connection::open(&path).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "delete");
    }
    let conn = open_path(&path).unwrap();
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");

    // A second connection reads while the first holds an open write transaction.
    let reader = open_path(&path).unwrap();
    conn.execute_batch(
        "BEGIN IMMEDIATE;
         INSERT INTO settings (key, value) VALUES ('probe', 'pending');",
    )
    .unwrap();
    let visible: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key = 'probe'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(visible, 0, "the reader sees the last committed state");
    conn.execute_batch("COMMIT;").unwrap();
    let visible: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key = 'probe'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(visible, 1);
    drop(reader);
    drop(conn);
    cleanup(&path);
}

#[test]
fn crypto_rows_survive_the_move_to_per_owner_uniqueness() {
    let path = temp_ledger("crypto");
    let (person_a, person_b) = {
        let conn = open_path(&path).unwrap();
        let members = list_family_members(&conn).unwrap();
        create_crypto_holding(&conn, holding("BTC", Some(members[0].id))).unwrap();
        create_crypto_holding(&conn, holding("ETH", Some(members[0].id))).unwrap();
        (members[0].id, members[1].id)
    };
    {
        // Put the table back into the shape written before this upgrade.
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(&format!(
            "ALTER TABLE crypto_holdings RENAME TO crypto_current;
             {LEGACY_CRYPTO_TABLE}
             INSERT INTO crypto_holdings SELECT
                id, symbol, name, quantity, avg_buy_price, cost_currency, wallet_label,
                coingecko_id, created_at, updated_at, owner_id, institution
             FROM crypto_current;
             DROP TABLE crypto_current;"
        ))
        .unwrap();
        let blocked = conn.execute(
            "INSERT INTO crypto_holdings (
                symbol, name, quantity, wallet_label, created_at, updated_at, owner_id
             ) VALUES ('BTC', 'Bitcoin', '1', 'Crypto', 'now', 'now', ?1)",
            params![person_b],
        );
        assert!(
            blocked.is_err(),
            "the legacy table allows one BTC per wallet"
        );
    }
    let before = {
        let conn = Connection::open(&path).unwrap();
        dump_crypto(&conn)
    };
    assert_eq!(before.len(), 2);

    let conn = open_path(&path).unwrap();
    assert_eq!(
        dump_crypto(&conn),
        before,
        "no row or column value may change"
    );
    let second = create_crypto_holding(&conn, holding("BTC", Some(person_b))).unwrap();
    assert_eq!(second.owner_id, Some(person_b));
    assert_eq!(second.wallet_label, "Crypto");
    let duplicate = create_crypto_holding(&conn, holding("BTC", Some(person_a)));
    assert!(matches!(duplicate, Err(Error::DuplicateCrypto { .. })));
    assert_eq!(list_crypto_holdings(&conn).unwrap().len(), 3);
    drop(conn);

    let reopened = open_path(&path).unwrap();
    assert_eq!(list_crypto_holdings(&reopened).unwrap().len(), 3);
    drop(reopened);
    cleanup(&path);
}

#[test]
fn legacy_hashes_are_rewritten_so_a_reimport_stays_idempotent() {
    let path = temp_ledger("hash");
    let bytes = fixture_bytes();
    {
        let mut conn = open_path(&path).unwrap();
        let first = import_bytes(&mut conn, &DepotCsvParser, "Sample", None, &bytes).unwrap();
        assert_eq!(first.inserted, 9);
    }
    {
        // Older builds stored a bare digest that also covered the display name.
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "UPDATE transactions SET content_hash = 'legacy-digest-' || id",
            [],
        )
        .unwrap();
        // The same trade imported twice because the broker reworded the fund name.
        conn.execute(
            "INSERT INTO transactions (
                account_id, content_hash, trade_date, kind, currency, price, shares, amount,
                taxes, fees, isin, value, value_currency, security_name, raw_type, source_name,
                imported_at
             )
             SELECT account_id, 'legacy-digest-renamed', trade_date, kind, currency, price, shares,
                    amount, taxes, fees, isin, value, value_currency,
                    security_name || ' (renamed)', raw_type, source_name, imported_at
             FROM transactions
             WHERE isin = 'IE00SYNTH002'",
            [],
        )
        .unwrap();
    }

    let mut conn = open_path(&path).unwrap();
    let transactions = list_transactions(&conn).unwrap();
    assert_eq!(transactions.len(), 10, "the rehash keeps every stored row");
    assert!(transactions
        .iter()
        .all(|tx| tx.content_hash.starts_with(CONTENT_HASH_PREFIX)));
    let mut hashes: Vec<&str> = transactions
        .iter()
        .map(|tx| tx.content_hash.as_str())
        .collect();
    hashes.sort_unstable();
    hashes.dedup();
    assert_eq!(hashes.len(), 10);

    let again = import_bytes(&mut conn, &DepotCsvParser, "Sample", None, &bytes).unwrap();
    assert_eq!(again.inserted, 0, "stored trades must match the new hashes");
    assert_eq!(again.duplicates_skipped, 9);
    assert_eq!(list_transactions(&conn).unwrap().len(), 10);

    let renamed = "\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-06-01,Buy,CHF,8,1.50,12,0,0.00,IE00SYNTH002,12,CHF,Sample Bond Fund (new share class name)
";
    let cosmetic = import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        None,
        renamed.as_bytes(),
    )
    .unwrap();
    assert_eq!(cosmetic.inserted, 0);
    assert_eq!(cosmetic.duplicates_skipped, 1);
    drop(conn);

    let reopened = open_path(&path).unwrap();
    assert_eq!(list_transactions(&reopened).unwrap(), transactions);
    drop(reopened);
    cleanup(&path);
}

#[test]
fn an_import_reports_skipped_rows_and_keeps_the_rest() {
    let path = temp_ledger("skipped");
    let mut conn = open_path(&path).unwrap();
    let csv = "\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-02,Buy,CHF,100.00,100,10'000.00,,,IE00SYNTH001,10'000.00,CHF,Sample Equity ETF
2024-01-03,Transfer,CHF,,,500,,,,500,CHF,Deposit
";
    let outcome = import_bytes(&mut conn, &DepotCsvParser, "Sample", None, csv.as_bytes()).unwrap();
    assert_eq!(outcome.parsed, 1);
    assert_eq!(outcome.inserted, 1);
    assert_eq!(outcome.skipped_rows.len(), 1);
    assert_eq!(outcome.skipped_rows[0].line, 3);
    assert_eq!(outcome.skipped_rows[0].row_type, "Transfer");
    assert!(outcome.skipped_rows[0].reason.contains("Transfer"));
    let positions = list_positions(&conn).unwrap();
    assert_eq!(positions.len(), 1);
    assert_eq!(
        positions[0].cost_basis_chf,
        Decimal::from_str("10000").unwrap()
    );
    drop(conn);
    cleanup(&path);
}

type CryptoDump = Vec<(
    i64,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
    String,
    String,
    Option<i64>,
    Option<String>,
)>;

fn dump_crypto(conn: &Connection) -> CryptoDump {
    let mut stmt = conn
        .prepare(
            "SELECT id, symbol, name, quantity, avg_buy_price, cost_currency, wallet_label,
                    coingecko_id, created_at, updated_at, owner_id, institution
             FROM crypto_holdings
             ORDER BY id",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
                row.get(11)?,
            ))
        })
        .unwrap();
    rows.map(|row| row.unwrap()).collect()
}

#[test]
fn a_failed_upgrade_leaves_the_old_ledger_untouched() {
    let path = temp_ledger("failed-upgrade");
    drop(open_path(&path).unwrap());
    {
        // An early step has work to do, and a later one cannot succeed.
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE app_settings;
             DROP TABLE account_cash_history;
             CREATE VIEW account_cash_history AS SELECT 1 AS broken;
             PRAGMA user_version = 19;",
        )
        .unwrap();
    }
    assert!(open_path(&path).is_err());

    let conn = Connection::open(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    let recreated: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'app_settings'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!((version, recreated), (19, 0));
    drop(conn);
    cleanup(&path);
}
