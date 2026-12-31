//! Schema version 14 adds institutions in place and links existing accounts.

use kinworth_core::{
    list_account_cash, list_institutions, list_ledger_accounts, list_positions, list_transactions,
    open_path,
};
use rusqlite::Connection;

#[test]
fn fresh_database_starts_empty() {
    let dir = tempfile_dir();
    let path = dir.join("fresh.db");
    let conn = open_path(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 24);
    assert!(list_institutions(&conn).unwrap().is_empty());
    assert!(list_ledger_accounts(&conn).unwrap().is_empty());
}

#[test]
fn migrates_schema_v13_institutions_without_losing_rows() {
    let dir = tempfile_dir();
    let path = dir.join("ledger-v13.db");
    {
        let conn = Connection::open(&path).unwrap();
        seed_v13_book(&conn);
        conn.execute_batch("PRAGMA user_version = 13;").unwrap();
    }

    let conn = open_path(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 24);

    let institutions = list_institutions(&conn).unwrap();
    assert_eq!(institutions.len(), 2);
    assert!(institutions.iter().any(|row| row.name == "Broker Beta"));
    assert!(institutions.iter().any(|row| row.name == "Bank Alpha"));

    let accounts = list_ledger_accounts(&conn).unwrap();
    assert_eq!(accounts.len(), 2);
    let depot = accounts
        .iter()
        .find(|account| account.label == "Sample")
        .unwrap();
    assert_eq!(depot.institution.as_deref(), Some("Broker Beta"));
    assert!(depot.institution_id.is_some());
    let cash = accounts
        .iter()
        .find(|account| account.label == "Household cash")
        .unwrap();
    assert_eq!(cash.institution.as_deref(), Some("Bank Alpha"));
    assert!(cash.institution_id.is_some());

    assert_eq!(list_transactions(&conn).unwrap().len(), 1);
    assert_eq!(list_positions(&conn).unwrap().len(), 1);
    assert_eq!(
        list_account_cash(&conn, Some("Household cash")).unwrap()[0]
            .amount
            .to_string(),
        "25"
    );

    let snapshots: i64 = conn
        .query_row("SELECT COUNT(*) FROM net_worth_snapshots", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(snapshots, 1);
}

fn seed_v13_book(conn: &Connection) {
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
            kind TEXT NOT NULL CHECK (kind IN ('Buy', 'Sell', 'Dividend', 'Fx', 'Interest')),
            currency TEXT NOT NULL,
            price TEXT NOT NULL,
            shares TEXT,
            amount TEXT NOT NULL,
            taxes TEXT,
            fees TEXT,
            isin TEXT REFERENCES securities(isin),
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
            figures_incomplete INTEGER NOT NULL CHECK (figures_incomplete IN (0, 1)),
            PRIMARY KEY (account_id, isin)
        );
        CREATE TABLE security_prices (
            isin TEXT PRIMARY KEY REFERENCES securities(isin),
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
            currency TEXT NOT NULL CHECK (currency GLOB '[A-Z][A-Z][A-Z]'),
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
            owner_id INTEGER,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            institution TEXT
        );
        CREATE TABLE family_members (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL CHECK (kind IN ('person', 'joint')),
            sort_order INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE manual_items (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            category TEXT NOT NULL,
            amount TEXT NOT NULL,
            currency TEXT NOT NULL,
            owner_id INTEGER NOT NULL,
            notes TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            institution TEXT
        );
        CREATE TABLE net_worth_snapshots (
            snapshot_date TEXT NOT NULL,
            base_currency TEXT NOT NULL,
            owner_id INTEGER,
            owner_key INTEGER NOT NULL DEFAULT 0,
            total_net_worth TEXT NOT NULL,
            invested_assets TEXT NOT NULL,
            cash_total TEXT NOT NULL,
            crypto_total TEXT NOT NULL,
            unrealized_pnl TEXT NOT NULL,
            recorded_at TEXT NOT NULL,
            manual_assets TEXT NOT NULL DEFAULT '0',
            liabilities TEXT NOT NULL DEFAULT '0',
            free_assets TEXT,
            pillar_3a TEXT,
            pillar_2 TEXT,
            is_monthly_checkin INTEGER NOT NULL DEFAULT 0,
            checkin_note TEXT,
            source TEXT NOT NULL DEFAULT 'auto',
            PRIMARY KEY (snapshot_date, owner_key)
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
            id, label, broker, created_at, cash_balance_chf, kind, owner_id, display_name, category, institution
        ) VALUES
            (1, 'Sample', 'depot_csv', '2024-01-01T00:00:00Z', '0', 'broker', 1, 'Sample depot', 'free_assets', 'Broker Beta'),
            (2, 'Household cash', 'manual', '2024-01-01T00:00:00Z', '25', 'cash', 3, 'Household cash', 'cash', 'Bank Alpha');
        INSERT INTO securities (isin, name, as_of) VALUES
            ('IE00SYNTH001', 'Sample Fund', '2024-06-01');
        INSERT INTO transactions (
            account_id, content_hash, trade_date, kind, currency, price, shares, amount,
            taxes, fees, isin, value, value_currency, security_name, raw_type, source_name, imported_at
        ) VALUES (
            1, 'hash-sample-1', '2024-06-01', 'Buy', 'CHF', '10', '2', '-20',
            NULL, NULL, 'IE00SYNTH001', '-20', 'CHF', 'Sample Fund', 'Buy', 'synthetic.csv', '2024-06-01T00:00:00Z'
        );
        INSERT INTO positions (
            account_id, isin, shares, cost_basis_chf, realized_pnl_chf, dividends_chf, figures_incomplete
        ) VALUES (
            1, 'IE00SYNTH001', '2', '20', '0', '0', 0
        );
        INSERT INTO account_cash_balances (account_id, currency, amount, updated_at)
        VALUES (2, 'CHF', '25', '2024-06-01T00:00:00Z');
        INSERT INTO net_worth_snapshots (
            snapshot_date, base_currency, owner_id, owner_key, total_net_worth, invested_assets, cash_total,
            crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities, free_assets, pillar_3a, pillar_2,
            is_monthly_checkin, checkin_note, source
        ) VALUES (
            '2024-06-01', 'CHF', NULL, 0, '125', '25', '25', '0', '5', '2024-06-01T08:00:00Z', '100', '0',
            '25', '0', '100', 0, NULL, 'auto'
        );",
    )
    .unwrap();
}

fn tempfile_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-schema-v14-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
