//! Schema version 13 adds pillar amounts and monthly check-in columns in place.

use kinworth_core::{list_net_worth_history, open_path};
use rusqlite::Connection;

#[test]
fn migrates_schema_v12_snapshots_without_losing_rows() {
    let dir = tempfile_dir();
    let path = dir.join("ledger-v12.db");
    {
        let conn = Connection::open(&path).unwrap();
        seed_v12_book(&conn);
        conn.execute_batch("PRAGMA user_version = 12;").unwrap();
    }

    let conn = open_path(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 23);

    for column in [
        "free_assets",
        "pillar_3a",
        "pillar_2",
        "is_monthly_checkin",
        "checkin_note",
        "source",
    ] {
        let present: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('net_worth_snapshots') WHERE name = ?1",
                [column],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(present, 1, "missing column {column}");
    }

    let household = list_net_worth_history(&conn).unwrap();
    assert_eq!(household.len(), 1);
    assert_eq!(household[0].total_net_worth.to_string(), "125");
    assert_eq!(household[0].manual_assets.to_string(), "100");
    assert_eq!(household[0].free_assets, None);
    assert_eq!(household[0].pillar_3a, None);
    assert_eq!(household[0].pillar_2, None);
    assert!(!household[0].is_monthly_checkin);
    assert_eq!(household[0].source, "auto");

    let stored_total: String = conn
        .query_row(
            "SELECT total_net_worth FROM net_worth_snapshots WHERE snapshot_date = '2024-06-01' AND owner_id IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_total, "125");
}

fn seed_v12_book(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE accounts (
            id INTEGER PRIMARY KEY,
            label TEXT NOT NULL UNIQUE,
            broker TEXT NOT NULL,
            created_at TEXT NOT NULL,
            cash_balance_chf TEXT NOT NULL DEFAULT '0',
            cash_balance_updated_at TEXT,
            kind TEXT NOT NULL DEFAULT 'broker',
            owner_id INTEGER,
            display_name TEXT,
            category TEXT,
            institution TEXT
        );
        CREATE TABLE securities (
            isin TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            as_of TEXT NOT NULL
        );
        CREATE TABLE transactions (
            id INTEGER PRIMARY KEY,
            account_id INTEGER NOT NULL REFERENCES accounts(id),
            content_hash TEXT NOT NULL UNIQUE,
            trade_date TEXT NOT NULL,
            kind TEXT NOT NULL,
            currency TEXT NOT NULL,
            price TEXT NOT NULL,
            shares TEXT,
            amount TEXT NOT NULL,
            taxes TEXT,
            fees TEXT,
            isin TEXT,
            value TEXT NOT NULL,
            value_currency TEXT NOT NULL,
            security_name TEXT NOT NULL,
            raw_type TEXT NOT NULL,
            source_name TEXT,
            imported_at TEXT NOT NULL
        );
        CREATE TABLE positions (
            account_id INTEGER NOT NULL,
            isin TEXT NOT NULL,
            shares TEXT NOT NULL,
            cost_basis_chf TEXT NOT NULL,
            realized_pnl_chf TEXT NOT NULL,
            dividends_chf TEXT NOT NULL,
            figures_incomplete INTEGER NOT NULL,
            PRIMARY KEY (account_id, isin)
        );
        CREATE TABLE security_prices (
            isin TEXT PRIMARY KEY,
            price_chf TEXT NOT NULL,
            as_of TEXT NOT NULL,
            source TEXT NOT NULL
        );
        CREATE TABLE market_prices (
            isin TEXT NOT NULL,
            as_of_date TEXT NOT NULL,
            price TEXT NOT NULL,
            currency TEXT NOT NULL,
            source TEXT NOT NULL,
            fetched_at TEXT NOT NULL,
            PRIMARY KEY (isin, as_of_date, currency, source)
        );
        CREATE TABLE fx_rates (
            base_currency TEXT NOT NULL,
            quote_currency TEXT NOT NULL,
            as_of_date TEXT NOT NULL,
            rate TEXT NOT NULL,
            source TEXT NOT NULL,
            fetched_at TEXT NOT NULL,
            PRIMARY KEY (base_currency, quote_currency, as_of_date, source)
        );
        CREATE TABLE settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE instrument_listings (
            isin TEXT PRIMARY KEY,
            exchange TEXT NOT NULL,
            symbol TEXT NOT NULL,
            currency TEXT NOT NULL,
            source TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE account_cash_balances (
            account_id INTEGER NOT NULL,
            currency TEXT NOT NULL,
            amount TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            PRIMARY KEY (account_id, currency)
        );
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
            owner_id INTEGER,
            institution TEXT,
            UNIQUE (wallet_label, symbol)
        );
        CREATE TABLE net_worth_snapshots (
            snapshot_date TEXT NOT NULL,
            base_currency TEXT NOT NULL,
            owner_id INTEGER REFERENCES family_members(id) ON DELETE CASCADE,
            owner_key INTEGER NOT NULL,
            total_net_worth TEXT NOT NULL,
            invested_assets TEXT NOT NULL,
            cash_total TEXT NOT NULL,
            crypto_total TEXT NOT NULL,
            unrealized_pnl TEXT NOT NULL,
            recorded_at TEXT NOT NULL,
            manual_assets TEXT NOT NULL DEFAULT '0',
            liabilities TEXT NOT NULL DEFAULT '0',
            PRIMARY KEY (snapshot_date, base_currency, owner_key)
        );
        CREATE TABLE family_members (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL,
            sort_order INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE manual_items (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            category TEXT NOT NULL,
            is_liability INTEGER NOT NULL,
            amount TEXT NOT NULL,
            currency TEXT NOT NULL,
            owner_id INTEGER NOT NULL,
            notes TEXT,
            updated_at TEXT NOT NULL,
            institution TEXT
        );
        CREATE TABLE member_incomes (
            member_id INTEGER PRIMARY KEY,
            monthly_gross TEXT NOT NULL,
            monthly_net TEXT NOT NULL,
            salary_months INTEGER NOT NULL,
            annual_bonus_gross TEXT NOT NULL,
            annual_bonus_net TEXT NOT NULL,
            currency TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE recurring_expenses (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            category TEXT NOT NULL,
            amount TEXT NOT NULL,
            currency TEXT NOT NULL,
            frequency TEXT NOT NULL,
            owner_id INTEGER NOT NULL,
            notes TEXT,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE isin_aliases (
            from_isin TEXT PRIMARY KEY,
            to_isin TEXT NOT NULL,
            note TEXT,
            created_at TEXT NOT NULL
        );
        INSERT INTO family_members (id, name, kind, sort_order, created_at) VALUES
            (1, 'Person A', 'person', 1, '2024-01-01T00:00:00Z'),
            (2, 'Person B', 'person', 2, '2024-01-01T00:00:00Z'),
            (3, 'Joint', 'joint', 3, '2024-01-01T00:00:00Z');
        INSERT INTO accounts (
            id, label, broker, created_at, cash_balance_chf, kind, owner_id, display_name, category
        ) VALUES (
            1, 'Sample', 'cash', '2024-01-01T00:00:00Z', '25', 'cash', 3, 'Sample', 'cash'
        );
        INSERT INTO net_worth_snapshots (
            snapshot_date, base_currency, owner_id, owner_key, total_net_worth, invested_assets, cash_total,
            crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities
        ) VALUES (
            '2024-06-01', 'CHF', NULL, 0, '125', '25', '25', '0', '5', '2024-06-01T08:00:00Z', '100', '0'
        );",
    )
    .unwrap();
}

fn tempfile_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-schema-v13-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
