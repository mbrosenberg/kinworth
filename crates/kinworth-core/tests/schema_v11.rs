//! Schema version 11 keeps every earlier table and adds per-person account metadata.

use std::str::FromStr;

use kinworth_core::{
    create_account, create_crypto_holding, import_bytes, list_crypto_holdings, list_family_members,
    list_ledger_accounts, list_manual_items, list_member_incomes, list_positions,
    list_recurring_expenses, list_transactions, open_in_memory, open_path, rename_family_member,
    set_account_cash, update_account, upsert_isin_alias, AccountInput, AccountUpdate,
    CryptoHoldingInput, DepotCsvParser, BROKER_ACCOUNT_KIND, CATEGORY_FREE_ASSETS,
    CATEGORY_PILLAR3A,
};
use rusqlite::Connection;
use rust_decimal::Decimal;

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn seed_v9_book(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE accounts (
            id INTEGER PRIMARY KEY,
            label TEXT NOT NULL UNIQUE,
            broker TEXT NOT NULL,
            created_at TEXT NOT NULL,
            cash_balance_chf TEXT NOT NULL DEFAULT '0',
            cash_balance_updated_at TEXT,
            kind TEXT NOT NULL DEFAULT 'broker',
            owner_id INTEGER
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
            UNIQUE (wallet_label, symbol)
        );
        CREATE TABLE net_worth_snapshots (
            snapshot_date TEXT NOT NULL,
            base_currency TEXT NOT NULL,
            total_net_worth TEXT NOT NULL,
            invested_assets TEXT NOT NULL,
            cash_total TEXT NOT NULL,
            crypto_total TEXT NOT NULL,
            unrealized_pnl TEXT NOT NULL,
            recorded_at TEXT NOT NULL,
            manual_assets TEXT NOT NULL DEFAULT '0',
            liabilities TEXT NOT NULL DEFAULT '0',
            PRIMARY KEY (snapshot_date, base_currency)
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
            updated_at TEXT NOT NULL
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
        );",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO family_members (id, name, kind, sort_order, created_at) VALUES
            (1, 'Person A', 'person', 1, '2024-01-01T00:00:00Z'),
            (2, 'Person B', 'person', 2, '2024-01-01T00:00:00Z'),
            (3, 'Joint', 'joint', 3, '2024-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO accounts (id, label, broker, created_at, cash_balance_chf, kind, owner_id)
         VALUES
            (1, 'Freies', 'depot_csv', '2024-01-01T00:00:00Z', '25', 'broker', 1),
            (2, '3a', 'depot_csv', '2024-01-01T00:00:00Z', '10', 'broker', 2)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO securities (isin, name, as_of) VALUES ('IE00SYNTH001', 'Sample Equity ETF', '2024-01-15')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO transactions (
            account_id, content_hash, trade_date, kind, currency, price, shares, amount,
            taxes, fees, isin, value, value_currency, security_name, raw_type, source_name, imported_at
         ) VALUES (
            1, 'hash-synth-1', '2024-01-15', 'Buy', 'CHF', '10', '2', '20',
            NULL, NULL, 'IE00SYNTH001', '20', 'CHF', 'Sample Equity ETF', 'Buy', 'synthetic.csv',
            '2024-01-15T00:00:00Z'
         )",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO positions (
            account_id, isin, shares, cost_basis_chf, realized_pnl_chf, dividends_chf, figures_incomplete
         ) VALUES (1, 'IE00SYNTH001', '2', '20', '0', '0', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO account_cash_balances (account_id, currency, amount, updated_at)
         VALUES (1, 'CHF', '25', '2024-06-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO crypto_holdings (
            id, symbol, name, quantity, wallet_label, created_at, updated_at, owner_id
         ) VALUES (1, 'BTC', 'Sample coin', '1', 'Crypto', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO manual_items (
            id, name, category, is_liability, amount, currency, owner_id, notes, updated_at
         ) VALUES (1, 'Sample pension', 'pillar2', 0, '100', 'CHF', 1, NULL, '2024-06-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO member_incomes (
            member_id, monthly_gross, monthly_net, salary_months, annual_bonus_gross,
            annual_bonus_net, currency, updated_at
         ) VALUES (1, '1000', '800', 12, '0', '0', 'CHF', '2024-06-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO recurring_expenses (
            id, name, category, amount, currency, frequency, owner_id, notes, updated_at
         ) VALUES (1, 'Sample rent', 'housing', '50', 'CHF', 'monthly', 3, NULL, '2024-06-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO market_prices (isin, as_of_date, price, currency, source, fetched_at)
         VALUES ('IE00SYNTH001', '2024-06-01', '12.5', 'CHF', 'manual', '2024-06-01T08:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO fx_rates (base_currency, quote_currency, as_of_date, rate, source, fetched_at)
         VALUES ('USD', 'CHF', '2024-06-01', '0.9', 'manual', '2024-06-01T08:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO net_worth_snapshots (
            snapshot_date, base_currency, total_net_worth, invested_assets, cash_total,
            crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities
         ) VALUES ('2024-06-01', 'CHF', '125', '25', '25', '0', '5', '2024-06-01T08:00:00Z', '100', '0')",
        [],
    )
    .unwrap();
}

fn assert_preserved(conn: &Connection) {
    assert_eq!(list_transactions(conn).unwrap().len(), 1);
    assert_eq!(list_positions(conn).unwrap()[0].shares, dec("2"));
    assert_eq!(list_member_incomes(conn).unwrap().len(), 1);
    assert_eq!(
        list_member_incomes(conn).unwrap()[0].monthly_net,
        dec("800")
    );
    assert_eq!(list_recurring_expenses(conn).unwrap().len(), 1);
    assert_eq!(
        list_recurring_expenses(conn).unwrap()[0].name,
        "Sample rent"
    );
    assert_eq!(list_family_members(conn).unwrap().len(), 3);
    assert_eq!(list_crypto_holdings(conn).unwrap().len(), 1);
    assert_eq!(list_manual_items(conn).unwrap().len(), 1);
    let accounts = list_ledger_accounts(conn).unwrap();
    let free = accounts
        .iter()
        .find(|account| account.label == "Freies")
        .unwrap();
    let pillar = accounts
        .iter()
        .find(|account| account.label == "3a")
        .unwrap();
    assert_eq!(free.category, CATEGORY_FREE_ASSETS);
    assert_eq!(pillar.category, CATEGORY_PILLAR3A);
    assert_eq!(free.display_name, "Freies");
    assert_eq!(pillar.display_name, "3a");
    assert_eq!(free.owner_id, Some(1));
    assert_eq!(pillar.owner_id, Some(2));
    let free_cash: String = conn
        .query_row(
            "SELECT amount FROM account_cash_balances
             WHERE account_id = 1 AND currency = 'CHF'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(free_cash, "25");
    let cash_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM account_cash_balances", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(cash_rows >= 1);
    let prices: i64 = conn
        .query_row("SELECT COUNT(*) FROM market_prices", [], |row| row.get(0))
        .unwrap();
    assert_eq!(prices, 1);
    let fx: i64 = conn
        .query_row("SELECT COUNT(*) FROM fx_rates", [], |row| row.get(0))
        .unwrap();
    assert_eq!(fx, 1);
    let snapshots: i64 = conn
        .query_row("SELECT COUNT(*) FROM net_worth_snapshots", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(snapshots, 1);
}

#[test]
fn migrates_schema_v9_to_v11_without_losing_rows() {
    let dir = tempfile_dir();
    let path = dir.join("ledger-v9.db");
    {
        let conn = Connection::open(&path).unwrap();
        seed_v9_book(&conn);
        conn.execute_batch("PRAGMA user_version = 9;").unwrap();
    }
    let conn = open_path(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 23);
    assert_preserved(&conn);
    upsert_isin_alias(&conn, "IE00SYNTH001", "IE00SYNTH002", Some("fund merger")).unwrap();
    assert_eq!(kinworth_core::list_isin_aliases(&conn).unwrap().len(), 1);
    assert_eq!(list_transactions(&conn).unwrap().len(), 1);
}

#[test]
fn migrates_schema_v10_to_v11_and_keeps_isin_aliases() {
    let dir = tempfile_dir();
    let path = dir.join("ledger-v10.db");
    {
        let conn = Connection::open(&path).unwrap();
        seed_v9_book(&conn);
        conn.execute_batch(
            "CREATE TABLE isin_aliases (
                from_isin TEXT PRIMARY KEY,
                to_isin TEXT NOT NULL,
                note TEXT,
                created_at TEXT NOT NULL
            );
            INSERT INTO isin_aliases (from_isin, to_isin, note, created_at)
            VALUES ('IE00SYNTH001', 'IE00SYNTH002', 'fund merger', '2024-06-01T00:00:00Z');
            PRAGMA user_version = 10;",
        )
        .unwrap();
    }
    let conn = open_path(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 23);
    assert_preserved(&conn);
    let aliases = kinworth_core::list_isin_aliases(&conn).unwrap();
    assert_eq!(aliases.len(), 1);
    assert_eq!(aliases[0].from_isin, "IE00SYNTH001");
    assert_eq!(aliases[0].to_isin, "IE00SYNTH002");
}

#[test]
fn assigns_institution_and_owner_on_per_person_accounts() {
    let mut conn = open_in_memory().unwrap();
    let members = list_family_members(&conn).unwrap();
    let person_a = members[0].id;
    let person_b = members[1].id;
    rename_family_member(&conn, person_a, "Person A").unwrap();

    let free = create_account(
        &conn,
        AccountInput {
            name: "Person A brokerage".to_string(),
            kind: BROKER_ACCOUNT_KIND.to_string(),
            category: Some(CATEGORY_FREE_ASSETS.to_string()),
            owner_id: Some(person_a),
            institution: Some("Broker Beta".to_string()),
        },
    )
    .unwrap();
    let pillar = create_account(
        &conn,
        AccountInput {
            name: "Person A pillar".to_string(),
            kind: BROKER_ACCOUNT_KIND.to_string(),
            category: Some(CATEGORY_PILLAR3A.to_string()),
            owner_id: Some(person_a),
            institution: Some("Broker Beta".to_string()),
        },
    )
    .unwrap();
    let cash = create_account(
        &conn,
        AccountInput {
            name: "Person B cash".to_string(),
            kind: "cash".to_string(),
            category: None,
            owner_id: Some(person_b),
            institution: Some("Bank Alpha".to_string()),
        },
    )
    .unwrap();
    set_account_cash(&conn, &cash.label, "CHF", dec("40")).unwrap();
    create_account(
        &conn,
        AccountInput {
            name: "Freies".to_string(),
            kind: BROKER_ACCOUNT_KIND.to_string(),
            category: Some(CATEGORY_FREE_ASSETS.to_string()),
            owner_id: Some(person_a),
            institution: None,
        },
    )
    .unwrap();

    update_account(
        &conn,
        "Freies",
        AccountUpdate {
            display_name: Some("Household free assets".to_string()),
            category: Some(CATEGORY_FREE_ASSETS.to_string()),
            owner_id: Some(person_a),
            institution: Some("Bank Alpha".to_string()),
        },
    )
    .unwrap();

    let crypto = create_crypto_holding(
        &conn,
        CryptoHoldingInput {
            symbol: "ETH".to_string(),
            name: None,
            quantity: Decimal::ONE,
            avg_buy_price: None,
            cost_currency: None,
            account_key: None,
            wallet_label: Some("Person B wallet".to_string()),
            coingecko_id: None,
            owner_id: Some(person_b),
            institution: Some("Bank Alpha".to_string()),
        },
    )
    .unwrap();
    assert_eq!(crypto.owner_id, Some(person_b));
    assert_eq!(crypto.institution.as_deref(), Some("Bank Alpha"));

    let parser = DepotCsvParser;
    let csv = b"date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n2024-01-15,Buy,CHF,10,2,20,,,IE00SYNTH001,20,CHF,Sample Equity ETF\n";
    let imported =
        import_bytes(&mut conn, &parser, &free.label, Some("synthetic.csv"), csv).unwrap();
    assert_eq!(imported.inserted, 1);
    assert_eq!(imported.account_label, free.label);
    let again = import_bytes(&mut conn, &parser, "Freies", Some("synthetic.csv"), csv).unwrap();
    assert_eq!(again.inserted, 1);

    let accounts = list_ledger_accounts(&conn).unwrap();
    assert!(accounts.iter().any(|account| account.label == free.label
        && account.owner_id == Some(person_a)
        && account.institution.as_deref() == Some("Broker Beta")));
    assert!(accounts
        .iter()
        .any(|account| account.label == pillar.label && account.category == CATEGORY_PILLAR3A));
    let edited = accounts
        .iter()
        .find(|account| account.label == "Freies")
        .unwrap();
    assert_eq!(edited.display_name, "Household free assets");
    assert_eq!(edited.institution.as_deref(), Some("Bank Alpha"));
}

fn tempfile_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-schema-v11-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
