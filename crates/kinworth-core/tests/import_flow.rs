use std::path::PathBuf;
use std::str::FromStr;

use chrono::NaiveDate;
use kinworth_core::{
    compute_positions, get_cash_balance, import_bytes, import_transactions, list_positions,
    list_transactions, open_in_memory, open_path, portfolio_summary, render_summary,
    set_cash_balance, BrokerProfile, DepotCsvParser, Error, NormalizedTransaction, StatementParser,
    TransactionKind,
};
use rust_decimal::Decimal;

fn dec(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

fn fixture_bytes() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic_depot.csv");
    std::fs::read(path).unwrap()
}

struct OtherBroker;

impl StatementParser for OtherBroker {
    fn profile(&self) -> BrokerProfile {
        BrokerProfile {
            id: "other-broker",
            name: "Other Broker",
        }
    }

    fn parse(&self, csv_bytes: &[u8]) -> kinworth_core::Result<Vec<NormalizedTransaction>> {
        DepotCsvParser::parse_csv(csv_bytes)
    }
}

#[test]
fn synthetic_fixture_round_trip() {
    let bytes = fixture_bytes();
    let mut conn = open_in_memory().unwrap();
    let outcome = import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        Some("synthetic_depot.csv"),
        &bytes,
    )
    .unwrap();
    assert_eq!(outcome.parsed, 9);
    assert_eq!(outcome.inserted, 9, "two identical trades are two trades");
    assert_eq!(outcome.duplicates_skipped, 0);

    let transactions = list_transactions(&conn).unwrap();
    assert_eq!(transactions.len(), 9);
    assert_eq!(
        transactions[0].trade_date,
        NaiveDate::from_ymd_opt(2024, 1, 2).unwrap()
    );
    assert_eq!(transactions[0].security_name, "Sample Equity ETF, Class A");
    assert_eq!(transactions[0].taxes, Some(dec("0.10")));
    assert_eq!(transactions[0].fees, Some(dec("0.05")));
    assert!(transactions
        .iter()
        .any(|tx| tx.shares == Some(dec("0.00018338"))));
    assert!(transactions
        .iter()
        .any(|tx| tx.kind == TransactionKind::Interest && tx.raw_type == "Intr"));

    let positions = list_positions(&conn).unwrap();
    let equity = positions
        .iter()
        .find(|position| position.isin == "IE00SYNTH001")
        .unwrap();
    assert_eq!(equity.shares, dec("1.00018338"));
    assert_eq!(equity.dividends_chf, dec("1.10"));
    assert_eq!(equity.security_name, "Sample Equity ETF");
    assert!(!equity.figures_incomplete);
    let bond = positions
        .iter()
        .find(|position| position.isin == "IE00SYNTH002")
        .unwrap();
    assert_eq!(bond.shares, dec("1.5"));
    assert_eq!(bond.security_name, "Sample Bond Fund");

    let fills = transactions
        .iter()
        .map(|transaction| transaction.to_fill())
        .collect::<Vec<_>>();
    let recomputed = compute_positions(&fills);
    assert_eq!(recomputed.len(), positions.len());
    for (expected, stored) in recomputed.iter().zip(&positions) {
        assert_eq!(expected.isin, stored.isin);
        assert_eq!(expected.shares, stored.shares);
        assert_eq!(expected.cost_basis_chf, stored.cost_basis_chf);
        assert_eq!(expected.realized_pnl_chf, stored.realized_pnl_chf);
        assert_eq!(expected.dividends_chf, stored.dividends_chf);
        assert_eq!(expected.figures_incomplete, stored.figures_incomplete);
    }

    let summary = portfolio_summary(&conn).unwrap();
    let account = &summary.accounts[0];
    assert_eq!(account.label, "Sample");
    assert_eq!(account.by_kind[&TransactionKind::Buy].count, 3);
    assert_eq!(
        account.by_kind[&TransactionKind::Buy].chf_total,
        dec("32.1509")
    );
    assert_eq!(account.by_kind[&TransactionKind::Sell].count, 1);
    assert_eq!(
        account.by_kind[&TransactionKind::Sell].chf_total,
        dec("10.9")
    );
    assert_eq!(account.by_kind[&TransactionKind::Dividend].count, 1);
    assert_eq!(
        account.by_kind[&TransactionKind::Dividend].chf_total,
        dec("1.1")
    );
    assert_eq!(account.cash_balance_chf, Decimal::ZERO);
    assert_eq!(account.by_kind[&TransactionKind::Fx].count, 2);
    assert_eq!(
        account.by_kind[&TransactionKind::Fx].chf_total,
        Decimal::ZERO
    );
    assert_eq!(account.by_kind[&TransactionKind::Interest].count, 2);
    assert_eq!(
        account.by_kind[&TransactionKind::Interest].chf_total,
        dec("0.04")
    );

    let rendered = render_summary(&summary);
    assert!(rendered.contains("Cash balance (CHF): 0"));
    assert!(!rendered.contains("Excluded from CHF totals"));
    assert!(!rendered
        .lines()
        .any(|line| line.trim_start().starts_with("fx ")));

    set_cash_balance(&conn, "Sample", dec("2500.25")).unwrap();
    let again = import_bytes(&mut conn, &DepotCsvParser, "Sample", None, &bytes).unwrap();
    assert_eq!(again.inserted, 0);
    assert_eq!(again.duplicates_skipped, 9);
    assert_eq!(list_transactions(&conn).unwrap().len(), 9);
    assert_eq!(
        list_positions(&conn).unwrap()[0].shares,
        positions[0].shares
    );
    assert_eq!(
        get_cash_balance(&conn, "Sample").unwrap().amount_chf,
        dec("2500.25")
    );
    assert_eq!(
        portfolio_summary(&conn).unwrap().accounts[0].cash_balance_chf,
        dec("2500.25")
    );

    let rewritten = "\
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-02,Buy,CHF,10,2,20,0.1,0.05,IE00SYNTH001,20.15,CHF,\"Sample Equity ETF, Class A\"
";
    let duplicate = import_bytes(
        &mut conn,
        &DepotCsvParser,
        "Sample",
        Some("rewritten.csv"),
        rewritten.as_bytes(),
    )
    .unwrap();
    assert_eq!(duplicate.parsed, 1);
    assert_eq!(duplicate.inserted, 0);
    assert_eq!(duplicate.duplicates_skipped, 1);
}

#[test]
fn rejects_empty_account_and_foreign_broker() {
    let bytes = fixture_bytes();
    let mut conn = open_in_memory().unwrap();
    let empty = import_bytes(&mut conn, &DepotCsvParser, "  ", None, &bytes).unwrap_err();
    assert!(matches!(empty, Error::EmptyAccount));

    import_bytes(&mut conn, &DepotCsvParser, "Sample", None, &bytes).unwrap();
    let mismatch = import_bytes(&mut conn, &OtherBroker, "Sample", None, &bytes).unwrap_err();
    assert!(matches!(mismatch, Error::BrokerMismatch { .. }));
}

#[test]
fn header_only_import_creates_an_empty_account() {
    let header = b"date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n";
    let mut conn = open_in_memory().unwrap();
    let outcome = import_bytes(&mut conn, &DepotCsvParser, "Empty", None, header).unwrap();
    assert_eq!(outcome.parsed, 0);
    assert_eq!(outcome.inserted, 0);
    let summary = portfolio_summary(&conn).unwrap();
    assert_eq!(summary.accounts.len(), 1);
    assert_eq!(summary.accounts[0].label, "Empty");
    assert_eq!(summary.accounts[0].by_kind[&TransactionKind::Buy].count, 0);
}

#[test]
fn ledger_persists_across_reopen() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("kinworth-test-{}-{nanos}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let bytes = fixture_bytes();
    {
        let mut conn = open_path(&path).unwrap();
        import_bytes(&mut conn, &DepotCsvParser, "Sample", None, &bytes).unwrap();
    }
    {
        let mut conn = open_path(&path).unwrap();
        assert_eq!(list_transactions(&conn).unwrap().len(), 9);
        let again = import_transactions(
            &mut conn,
            &DepotCsvParser,
            "Sample",
            None,
            &DepotCsvParser::parse_csv(&bytes).unwrap(),
        )
        .unwrap();
        assert_eq!(again.inserted, 0);
        assert_eq!(again.duplicates_skipped, 9);
    }
    let _ = std::fs::remove_file(&path);
}
