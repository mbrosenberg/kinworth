//! Schema version 15 separates account kind from pillar and turns crypto
//! wallets into accounts. A version 14 ledger must upgrade in place without
//! losing a row.

use std::collections::BTreeMap;
use std::str::FromStr;

use chrono::NaiveDate;
use kinworth_core::{
    list_account_cash, list_crypto_holdings, list_family_members, list_institutions,
    list_ledger_accounts, list_manual_items, list_net_worth_history, list_positions,
    list_transactions, open_path, record_net_worth_snapshot_on, CryptoHolding, LedgerAccount,
    BROKER_ACCOUNT_KIND, CASH_ACCOUNT_KIND, CATEGORY_FREE_ASSETS, CATEGORY_PILLAR3A,
    CRYPTO_ACCOUNT_KIND,
};
use rusqlite::Connection;
use rust_decimal::Decimal;

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

#[test]
fn fresh_database_starts_at_version_15_without_accounts() {
    let path = tempfile_dir("fresh").join("fresh.db");
    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 24);
    assert!(list_ledger_accounts(&conn).unwrap().is_empty());
    assert!(list_crypto_holdings(&conn).unwrap().is_empty());
}

#[test]
fn migrates_schema_v14_in_place_without_losing_rows() {
    let path = tempfile_dir("upgrade").join("ledger-v14.db");
    let before = {
        let conn = Connection::open(&path).unwrap();
        create_v14_schema(&conn);
        seed_v14_book(&conn);
        conn.execute_batch("PRAGMA user_version = 14;").unwrap();
        row_counts(&conn)
    };

    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 24);

    // Three wallet accounts and one institution are added. Every other table keeps its rows.
    let after = row_counts(&conn);
    for (table, count) in &before {
        let expected = match table.as_str() {
            "accounts" => count + 3,
            "institutions" => count + 1,
            _ => *count,
        };
        assert_eq!(after[table], expected, "row count of {table}");
    }

    let accounts = list_ledger_accounts(&conn).unwrap();
    let household = account(&accounts, "Household cash");
    assert_eq!(household.kind, CASH_ACCOUNT_KIND);
    assert_eq!(household.category, CATEGORY_FREE_ASSETS);
    assert_eq!(household.owner_id, Some(3));
    assert_eq!(household.institution.as_deref(), Some("Bank Alpha"));
    assert_eq!(
        account(&accounts, "Savings A").category,
        CATEGORY_FREE_ASSETS
    );
    let free_depot = account(&accounts, "Free depot");
    assert_eq!(free_depot.kind, BROKER_ACCOUNT_KIND);
    assert_eq!(free_depot.category, CATEGORY_FREE_ASSETS);
    let pillar_depot = account(&accounts, "3a depot");
    assert_eq!(pillar_depot.kind, BROKER_ACCOUNT_KIND);
    assert_eq!(pillar_depot.category, CATEGORY_PILLAR3A);
    assert_eq!(pillar_depot.owner_id, Some(2));
    let legacy_categories: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM accounts WHERE category NOT IN ('free_assets', 'pillar3a', 'pillar2')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(legacy_categories, 0);

    let cash = list_account_cash(&conn, None).unwrap();
    let cash_lines: Vec<(String, String, String)> = cash
        .iter()
        .map(|row| {
            (
                row.account_label.clone(),
                row.currency.clone(),
                row.amount.to_string(),
            )
        })
        .collect();
    assert_eq!(
        cash_lines,
        vec![
            (
                "Household cash".to_string(),
                "CHF".to_string(),
                "1000".to_string()
            ),
            (
                "Household cash".to_string(),
                "EUR".to_string(),
                "100".to_string()
            ),
            (
                "Savings A".to_string(),
                "CHF".to_string(),
                "2000".to_string()
            ),
            (
                "Free depot".to_string(),
                "CHF".to_string(),
                "300".to_string()
            ),
            ("3a depot".to_string(), "CHF".to_string(), "250".to_string()),
            ("3a depot".to_string(), "USD".to_string(), "50".to_string()),
        ]
    );
    assert_eq!(list_transactions(&conn).unwrap().len(), 2);
    let positions = list_positions(&conn).unwrap();
    assert_eq!(positions.len(), 2);
    assert_eq!(positions[0].shares, dec("2"));
    assert_eq!(positions[1].shares, dec("3"));
    let manuals = list_manual_items(&conn).unwrap();
    assert_eq!(manuals.len(), 3);
    assert_eq!(
        manuals
            .iter()
            .filter(|item| item.category == "pillar2")
            .map(|item| item.amount)
            .sum::<Decimal>(),
        dec("5500")
    );
    assert_eq!(list_family_members(&conn).unwrap().len(), 3);
    assert_eq!(list_net_worth_history(&conn).unwrap().len(), 1);

    // Coins keep id, quantity, cost, and owner. Each one now sits in a wallet account.
    let holdings = list_crypto_holdings(&conn).unwrap();
    assert_eq!(holdings.len(), 4);
    let btc = coin(&holdings, 1);
    let eth = coin(&holdings, 2);
    let sol = coin(&holdings, 3);
    let ada = coin(&holdings, 4);
    assert_eq!(
        (btc.symbol.as_str(), btc.quantity, btc.owner_id),
        ("BTC", dec("0.5"), Some(1))
    );
    assert_eq!(btc.avg_buy_price, Some(dec("40000")));
    assert_eq!(btc.cost_currency.as_deref(), Some("USD"));
    assert_eq!(btc.coingecko_id.as_deref(), Some("bitcoin"));
    assert_eq!(
        (eth.symbol.as_str(), eth.quantity, eth.owner_id),
        ("ETH", dec("2"), Some(2))
    );
    assert_eq!(
        (sol.symbol.as_str(), sol.quantity, sol.owner_id),
        ("SOL", dec("10"), Some(3))
    );
    assert_eq!(
        (ada.symbol.as_str(), ada.quantity, ada.owner_id),
        ("ADA", dec("100"), Some(3))
    );

    // The default wallet had two owners, so it becomes one wallet per owner.
    assert_eq!(btc.wallet_label, "Crypto");
    assert_eq!(eth.wallet_label, "Crypto");
    assert_ne!(btc.account_key, eth.account_key);
    assert_eq!(btc.institution, None);
    assert_eq!(sol.wallet_label, "Spot wallet");
    assert_eq!(sol.account_key, ada.account_key);
    assert_eq!(sol.institution.as_deref(), Some("Exchange Gamma"));

    let wallets: Vec<&LedgerAccount> = accounts
        .iter()
        .filter(|account| account.kind == CRYPTO_ACCOUNT_KIND)
        .collect();
    assert_eq!(wallets.len(), 3);
    assert!(wallets
        .iter()
        .all(|wallet| wallet.category == CATEGORY_FREE_ASSETS));
    let spot = account(&accounts, &sol.account_key);
    assert_eq!(spot.display_name, "Spot wallet");
    assert_eq!(spot.owner_id, Some(3));
    let exchange = list_institutions(&conn)
        .unwrap()
        .into_iter()
        .find(|row| row.name == "Exchange Gamma")
        .unwrap();
    assert_eq!(spot.institution_id, Some(exchange.id));
    assert_eq!(account(&accounts, &btc.account_key).owner_id, Some(1));
    assert_eq!(account(&accounts, &eth.account_key).owner_id, Some(2));

    // Free: 1090 + 2000 + 322 bank and depot value, plus 130 crypto, minus the
    // 500 mortgage so the three pillars add up to total net worth.
    // Pillar 3a: 250 + 45 cash and 33 fund. Pillar 2: the two manual items.
    let snapshot =
        record_net_worth_snapshot_on(&conn, NaiveDate::from_ymd_opt(2024, 7, 1).unwrap()).unwrap();
    assert_eq!(snapshot.free_assets, Some(dec("3042")));
    assert_eq!(snapshot.pillar_3a, Some(dec("328")));
    assert_eq!(snapshot.pillar_2, Some(dec("5500")));
    assert_eq!(snapshot.liabilities, dec("500"));
    assert_eq!(snapshot.total_net_worth, dec("8870"));
    assert_eq!(
        snapshot.free_assets.unwrap() + snapshot.pillar_3a.unwrap() + snapshot.pillar_2.unwrap(),
        snapshot.total_net_worth
    );
    drop(conn);

    // Opening the upgraded file again changes nothing.
    let reopened = open_path(&path).unwrap();
    assert_eq!(schema_version(&reopened), 24);
    let mut expected = after.clone();
    *expected.get_mut("net_worth_snapshots").unwrap() += 4;
    assert_eq!(row_counts(&reopened), expected);
    assert_eq!(list_crypto_holdings(&reopened).unwrap(), holdings);
}

#[test]
fn migration_gives_every_wallet_its_own_key_when_names_collide() {
    let path = tempfile_dir("collide").join("ledger-v14.db");
    {
        let conn = Connection::open(&path).unwrap();
        create_v14_schema(&conn);
        conn.execute_batch(
            "INSERT INTO family_members (id, name, kind, sort_order, created_at) VALUES
                (1, 'Person A', 'person', 1, '2024-01-01T00:00:00Z'),
                (2, 'Person B', 'person', 2, '2024-01-01T00:00:00Z'),
                (3, 'Joint', 'joint', 3, '2024-01-01T00:00:00Z');
             -- A bank account already uses the default wallet name as its key.
             INSERT INTO accounts (
                id, label, broker, created_at, kind, owner_id, display_name, category
             ) VALUES (1, 'Crypto', 'manual', '2024-01-01T00:00:00Z', 'cash', 3, 'Crypto', 'cash');
             INSERT INTO crypto_holdings (
                id, symbol, name, quantity, wallet_label, created_at, updated_at, owner_id
             ) VALUES
                (1, 'BTC', 'Bitcoin', '1', 'Crypto', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', 1),
                (2, 'ETH', 'Ethereum', '2', 'Crypto', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', 2),
                (3, 'BTC', 'Bitcoin', '3', 'Crypto (2)', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', 1),
                (4, 'ETH', 'Ethereum', '4', 'Crypto (3)', '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', 2);
             PRAGMA user_version = 14;",
        )
        .unwrap();
    }

    let conn = open_path(&path).unwrap();
    let holdings = list_crypto_holdings(&conn).unwrap();
    assert_eq!(holdings.len(), 4);
    let quantities: Vec<(i64, Decimal, Option<i64>)> = {
        let mut rows: Vec<_> = holdings
            .iter()
            .map(|row| (row.id, row.quantity, row.owner_id))
            .collect();
        rows.sort_by_key(|row| row.0);
        rows
    };
    assert_eq!(
        quantities,
        vec![
            (1, dec("1"), Some(1)),
            (2, dec("2"), Some(2)),
            (3, dec("3"), Some(1)),
            (4, dec("4"), Some(2)),
        ]
    );
    let mut keys: Vec<&str> = holdings
        .iter()
        .map(|row| row.account_key.as_str())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), 4);
    assert!(!keys.contains(&"Crypto"));
    assert_eq!(coin(&holdings, 3).wallet_label, "Crypto (2)");
    assert_eq!(coin(&holdings, 3).account_key, "Crypto (2)");
    let bank = list_ledger_accounts(&conn)
        .unwrap()
        .into_iter()
        .find(|account| account.label == "Crypto")
        .unwrap();
    assert_eq!(bank.kind, CASH_ACCOUNT_KIND);
    assert_eq!(bank.category, CATEGORY_FREE_ASSETS);
}

#[test]
fn migrates_the_same_coin_held_by_two_people_in_the_default_wallet() {
    let path = tempfile_dir("shared").join("ledger-v14.db");
    {
        let conn = Connection::open(&path).unwrap();
        create_v14_schema(&conn);
        // A version 14 ledger written after coin uniqueness became per owner.
        conn.execute_batch(
            "DROP TABLE crypto_holdings;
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
                UNIQUE (wallet_label, symbol, owner_id)
             );
             INSERT INTO family_members (id, name, kind, sort_order, created_at) VALUES
                (1, 'Person A', 'person', 1, '2024-01-01T00:00:00Z'),
                (2, 'Person B', 'person', 2, '2024-01-01T00:00:00Z'),
                (3, 'Joint', 'joint', 3, '2024-01-01T00:00:00Z');
             INSERT INTO crypto_holdings (
                id, symbol, name, quantity, avg_buy_price, cost_currency, wallet_label,
                created_at, updated_at, owner_id
             ) VALUES
                (1, 'BTC', 'Bitcoin', '0.5', '40000', 'CHF', 'Crypto',
                 '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', 1),
                (2, 'BTC', 'Bitcoin', '0.25', '30000', 'CHF', 'Crypto',
                 '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', 2),
                (3, 'ETH', 'Ethereum', '4', NULL, NULL, 'Crypto',
                 '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z', 2);
             PRAGMA user_version = 14;",
        )
        .unwrap();
    }

    let conn = open_path(&path).unwrap();
    assert_eq!(schema_version(&conn), 24);
    let holdings = list_crypto_holdings(&conn).unwrap();
    assert_eq!(holdings.len(), 3);
    let (first, second, third) = (coin(&holdings, 1), coin(&holdings, 2), coin(&holdings, 3));
    assert_eq!((first.quantity, first.owner_id), (dec("0.5"), Some(1)));
    assert_eq!((second.quantity, second.owner_id), (dec("0.25"), Some(2)));
    assert_eq!(second.avg_buy_price, Some(dec("30000")));
    assert_eq!((third.quantity, third.owner_id), (dec("4"), Some(2)));
    for holding in [first, second, third] {
        assert_eq!(holding.wallet_label, "Crypto");
    }
    // One wallet per person. Person B's two coins share a wallet.
    assert_ne!(first.account_key, second.account_key);
    assert_eq!(second.account_key, third.account_key);
    let wallets: Vec<LedgerAccount> = list_ledger_accounts(&conn)
        .unwrap()
        .into_iter()
        .filter(|account| account.kind == CRYPTO_ACCOUNT_KIND)
        .collect();
    assert_eq!(wallets.len(), 2);
    assert_eq!(
        wallets
            .iter()
            .map(|wallet| wallet.owner_id)
            .collect::<Vec<_>>(),
        vec![Some(1), Some(2)]
    );
    drop(conn);

    let reopened = open_path(&path).unwrap();
    assert_eq!(list_crypto_holdings(&reopened).unwrap(), holdings);
    assert_eq!(
        list_ledger_accounts(&reopened)
            .unwrap()
            .iter()
            .filter(|account| account.kind == CRYPTO_ACCOUNT_KIND)
            .count(),
        2
    );
}

fn account<'a>(accounts: &'a [LedgerAccount], label: &str) -> &'a LedgerAccount {
    accounts
        .iter()
        .find(|account| account.label == label)
        .unwrap_or_else(|| panic!("account {label} is missing"))
}

fn coin(holdings: &[CryptoHolding], id: i64) -> &CryptoHolding {
    holdings
        .iter()
        .find(|holding| holding.id == id)
        .unwrap_or_else(|| panic!("coin {id} is missing"))
}

fn schema_version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

fn row_counts(conn: &Connection) -> BTreeMap<String, i64> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap();
    let tables: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    tables
        .into_iter()
        .map(|table| {
            let count: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |row| {
                    row.get(0)
                })
                .unwrap();
            (table, count)
        })
        .collect()
}

/// Synthetic household: two bank accounts, a free depot, a Pillar 3a depot,
/// manual Pillar 2 items, a mortgage, and coins in two free-text wallets.
fn seed_v14_book(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO family_members (id, name, kind, sort_order, created_at) VALUES
            (1, 'Person A', 'person', 1, '2024-01-01T00:00:00Z'),
            (2, 'Person B', 'person', 2, '2024-01-01T00:00:00Z'),
            (3, 'Joint', 'joint', 3, '2024-01-01T00:00:00Z');
         INSERT INTO institutions (id, name, sort_order, created_at, updated_at) VALUES
            (1, 'Bank Alpha', 1, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z'),
            (2, 'Broker Beta', 2, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z');
         INSERT INTO accounts (
            id, label, broker, created_at, cash_balance_chf, cash_balance_updated_at, kind,
            owner_id, display_name, category, institution, institution_id
         ) VALUES
            (1, 'Household cash', 'manual', '2024-01-01T00:00:00Z', '1000', '2024-06-01T00:00:00Z',
             'cash', 3, 'Household cash', 'cash', 'Bank Alpha', 1),
            (2, 'Savings A', 'manual', '2024-01-01T00:00:00Z', '2000', '2024-06-01T00:00:00Z',
             'cash', 1, 'Savings A', 'cash', 'Bank Alpha', 1),
            (3, 'Free depot', 'depot_csv', '2024-01-01T00:00:00Z', '300', '2024-06-01T00:00:00Z',
             'broker', 1, 'Free depot', 'free_assets', 'Broker Beta', 2),
            (4, '3a depot', 'depot_csv', '2024-01-01T00:00:00Z', '250', '2024-06-01T00:00:00Z',
             'broker', 2, '3a depot', 'pillar3a', 'Broker Beta', 2);
         INSERT INTO account_cash_balances (account_id, currency, amount, updated_at) VALUES
            (1, 'CHF', '1000', '2024-06-01T00:00:00Z'),
            (1, 'EUR', '100', '2024-06-01T00:00:00Z'),
            (2, 'CHF', '2000', '2024-06-01T00:00:00Z'),
            (3, 'CHF', '300', '2024-06-01T00:00:00Z'),
            (4, 'CHF', '250', '2024-06-01T00:00:00Z'),
            (4, 'USD', '50', '2024-06-01T00:00:00Z');
         INSERT INTO securities (isin, name, as_of) VALUES
            ('CH00SYNTH001', 'Sample CHF Fund', '2024-06-01');
         INSERT INTO transactions (
            id, account_id, content_hash, trade_date, kind, currency, price, shares, amount,
            taxes, fees, isin, value, value_currency, security_name, raw_type, source_name, imported_at
         ) VALUES
            (1, 3, 'hash-synth-free', '2024-01-15', 'Buy', 'CHF', '10', '2', '20', NULL, NULL,
             'CH00SYNTH001', '20', 'CHF', 'Sample CHF Fund', 'Buy', 'synthetic.csv', '2024-01-15T00:00:00Z'),
            (2, 4, 'hash-synth-3a', '2024-01-15', 'Buy', 'CHF', '10', '3', '30', NULL, NULL,
             'CH00SYNTH001', '30', 'CHF', 'Sample CHF Fund', 'Buy', 'synthetic.csv', '2024-01-15T00:00:00Z');
         INSERT INTO positions (
            account_id, isin, shares, cost_basis_chf, realized_pnl_chf, dividends_chf, figures_incomplete
         ) VALUES
            (3, 'CH00SYNTH001', '2', '20', '0', '0', 0),
            (4, 'CH00SYNTH001', '3', '30', '0', '0', 0);
         INSERT INTO manual_items (
            id, name, category, is_liability, amount, currency, owner_id, notes, institution, updated_at
         ) VALUES
            (1, 'Sample pension fund', 'pillar2', 0, '4000', 'CHF', 1, NULL, NULL, '2024-06-01T00:00:00Z'),
            (2, 'Second pension fund', 'pillar2', 0, '1500', 'CHF', 2, NULL, NULL, '2024-06-01T00:00:00Z'),
            (3, 'Sample mortgage', 'mortgage', 1, '500', 'CHF', 3, NULL, 'Bank Alpha', '2024-06-01T00:00:00Z');
         INSERT INTO crypto_holdings (
            id, symbol, name, quantity, avg_buy_price, cost_currency, wallet_label, coingecko_id,
            created_at, updated_at, owner_id, institution
         ) VALUES
            (1, 'BTC', 'Bitcoin', '0.5', '40000', 'USD', 'Crypto', 'bitcoin',
             '2024-02-01T00:00:00Z', '2024-02-01T00:00:00Z', 1, NULL),
            (2, 'ETH', 'Ethereum', '2', NULL, NULL, 'Crypto', 'ethereum',
             '2024-02-01T00:00:00Z', '2024-02-01T00:00:00Z', 2, NULL),
            (3, 'SOL', 'Solana', '10', NULL, NULL, 'Spot wallet', 'solana',
             '2024-02-01T00:00:00Z', '2024-02-01T00:00:00Z', 3, 'Exchange Gamma'),
            (4, 'ADA', 'Cardano', '100', NULL, NULL, 'Spot wallet', 'cardano',
             '2024-02-01T00:00:00Z', '2024-02-01T00:00:00Z', 3, 'Exchange Gamma');
         INSERT INTO market_prices (isin, as_of_date, price, currency, source, fetched_at) VALUES
            ('CH00SYNTH001', '2024-06-01', '11', 'CHF', 'manual', '2024-06-01T08:00:00Z'),
            ('CRYPTO:BTC', '2024-06-01', '100', 'CHF', 'manual', '2024-06-01T08:00:00Z'),
            ('CRYPTO:ETH', '2024-06-01', '10', 'CHF', 'manual', '2024-06-01T08:00:00Z'),
            ('CRYPTO:SOL', '2024-06-01', '1', 'CHF', 'manual', '2024-06-01T08:00:00Z'),
            ('CRYPTO:ADA', '2024-06-01', '0.5', 'CHF', 'manual', '2024-06-01T08:00:00Z');
         INSERT INTO fx_rates (base_currency, quote_currency, as_of_date, rate, source, fetched_at) VALUES
            ('USD', 'CHF', '2024-06-01', '0.9', 'manual', '2024-06-01T08:00:00Z'),
            ('EUR', 'CHF', '2024-06-01', '0.9', 'manual', '2024-06-01T08:00:00Z');
         INSERT INTO net_worth_snapshots (
            snapshot_date, base_currency, owner_id, owner_key, total_net_worth, invested_assets, cash_total,
            crypto_total, unrealized_pnl, recorded_at, manual_assets, liabilities, free_assets, pillar_3a,
            pillar_2, is_monthly_checkin, checkin_note, source
         ) VALUES (
            '2024-06-01', 'CHF', NULL, 0, '8870', '55', '3685', '130', '5', '2024-06-01T08:00:00Z',
            '5500', '500', '3542', '328', '5500', 1, 'Synthetic check-in', 'manual'
         );",
    )
    .unwrap();
}

/// Table layout written by the release that used schema version 14.
fn create_v14_schema(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE accounts (
            id INTEGER PRIMARY KEY,
            label TEXT NOT NULL UNIQUE,
            broker TEXT NOT NULL,
            created_at TEXT NOT NULL,
            cash_balance_chf TEXT NOT NULL DEFAULT '0',
            cash_balance_updated_at TEXT,
            kind TEXT NOT NULL DEFAULT 'broker',
            owner_id INTEGER REFERENCES family_members(id),
            display_name TEXT,
            category TEXT,
            institution TEXT,
            institution_id INTEGER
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
        CREATE INDEX idx_transactions_account_date
            ON transactions(account_id, trade_date, id);
        CREATE INDEX idx_transactions_isin
            ON transactions(isin);
        CREATE TABLE positions (
            account_id INTEGER NOT NULL REFERENCES accounts(id),
            isin TEXT NOT NULL REFERENCES securities(isin),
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
        CREATE INDEX idx_market_prices_isin_date
            ON market_prices(isin, as_of_date);
        CREATE TABLE fx_rates (
            base_currency TEXT NOT NULL,
            quote_currency TEXT NOT NULL,
            as_of_date TEXT NOT NULL,
            rate TEXT NOT NULL,
            source TEXT NOT NULL,
            fetched_at TEXT NOT NULL,
            PRIMARY KEY (base_currency, quote_currency, as_of_date, source)
        );
        CREATE INDEX idx_fx_rates_pair_date
            ON fx_rates(base_currency, quote_currency, as_of_date);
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
            account_id INTEGER NOT NULL REFERENCES accounts(id),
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
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            owner_id INTEGER REFERENCES family_members(id),
            institution TEXT,
            UNIQUE (wallet_label, symbol)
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
            category TEXT NOT NULL CHECK (category IN (
                'pillar2', 'real_estate', 'other_asset', 'mortgage', 'debt'
            )),
            is_liability INTEGER NOT NULL CHECK (is_liability IN (0, 1)),
            amount TEXT NOT NULL,
            currency TEXT NOT NULL,
            owner_id INTEGER NOT NULL REFERENCES family_members(id),
            notes TEXT,
            institution TEXT,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE member_incomes (
            member_id INTEGER PRIMARY KEY REFERENCES family_members(id),
            monthly_gross TEXT NOT NULL,
            monthly_net TEXT NOT NULL,
            salary_months INTEGER NOT NULL DEFAULT 12 CHECK (salary_months IN (12, 13)),
            annual_bonus_gross TEXT NOT NULL DEFAULT '0',
            annual_bonus_net TEXT NOT NULL DEFAULT '0',
            currency TEXT NOT NULL DEFAULT 'CHF',
            updated_at TEXT NOT NULL
        );
        CREATE TABLE recurring_expenses (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            category TEXT NOT NULL CHECK (category IN (
                'housing', 'health', 'taxes', 'groceries', 'mobility',
                'utilities', 'subscriptions', 'leisure', 'other'
            )),
            amount TEXT NOT NULL,
            currency TEXT NOT NULL DEFAULT 'CHF',
            frequency TEXT NOT NULL CHECK (frequency IN ('monthly', 'quarterly', 'yearly')),
            owner_id INTEGER NOT NULL REFERENCES family_members(id),
            notes TEXT,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE isin_aliases (
            from_isin TEXT PRIMARY KEY,
            to_isin TEXT NOT NULL,
            note TEXT,
            created_at TEXT NOT NULL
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
            free_assets TEXT,
            pillar_3a TEXT,
            pillar_2 TEXT,
            is_monthly_checkin INTEGER NOT NULL DEFAULT 0,
            checkin_note TEXT,
            source TEXT NOT NULL DEFAULT 'auto',
            PRIMARY KEY (snapshot_date, base_currency, owner_key)
        );
        CREATE TABLE institutions (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            sort_order INTEGER NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )
    .unwrap();
}

fn tempfile_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kinworth-schema-v15-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
