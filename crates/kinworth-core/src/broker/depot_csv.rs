use std::io::Cursor;

use chrono::{Days, NaiveDate, Utc};
use csv::StringRecord;
use rust_decimal::Decimal;

use crate::broker::{BrokerProfile, ParsedStatement, SkippedRow, StatementParser};
use crate::csv_text::restore_csv_text;
use crate::db_util::has_plausible_year;
use crate::decimal_util::parse_localized_decimal;
use crate::error::{row_error, Error, Result};
use crate::model::{NormalizedTransaction, TransactionKind};

const EXPECTED_HEADERS: [&str; 12] = [
    "date",
    "type",
    "currency",
    "price",
    "shares",
    "amount",
    "taxes",
    "fees",
    "isin",
    "value",
    "value currency",
    "security name",
];

/// Parser for the Kinworth CSV template with depot transactions.
///
/// Columns are separated by commas, or by semicolons when the export was
/// written with a decimal comma. Amounts may use Swiss grouping
/// (`10'000.00`) or a decimal comma (`10000,00`). A row whose `type` the
/// ledger does not model, such as `Transfer`, is skipped and reported. Any
/// other malformed row rejects the whole file.
#[derive(Debug, Default, Clone, Copy)]
pub struct DepotCsvParser;

impl StatementParser for DepotCsvParser {
    fn profile(&self) -> BrokerProfile {
        BrokerProfile {
            id: "depot_csv",
            name: "Kinworth CSV",
        }
    }

    fn parse(&self, csv_bytes: &[u8]) -> Result<Vec<NormalizedTransaction>> {
        Ok(parse_csv(csv_bytes)?.transactions)
    }

    fn parse_statement(&self, csv_bytes: &[u8]) -> Result<ParsedStatement> {
        parse_csv(csv_bytes)
    }
}

impl DepotCsvParser {
    /// Parse the supported rows. Skipped rows are dropped without a report.
    pub fn parse_csv(csv_bytes: &[u8]) -> Result<Vec<NormalizedTransaction>> {
        Ok(parse_csv(csv_bytes)?.transactions)
    }

    /// Parse the supported rows and report each skipped row with its line.
    pub fn parse_statement_csv(csv_bytes: &[u8]) -> Result<ParsedStatement> {
        parse_csv(csv_bytes)
    }
}

fn parse_csv(csv_bytes: &[u8]) -> Result<ParsedStatement> {
    let bytes = strip_bom(csv_bytes);
    if bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
        return Err(Error::Csv("CSV is empty".to_string()));
    }
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .delimiter(detect_delimiter(bytes))
        .flexible(false)
        .trim(csv::Trim::All)
        .from_reader(Cursor::new(bytes));

    let headers = reader
        .headers()
        .map_err(|err| Error::Csv(err.to_string()))?
        .clone();
    if headers.iter().ne(EXPECTED_HEADERS.iter().copied()) {
        return Err(row_error(
            1,
            format!(
                "unexpected header {headers:?}; expected {}",
                EXPECTED_HEADERS.join(",")
            ),
        ));
    }

    let mut transactions = Vec::new();
    let mut skipped = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|err| Error::Csv(err.to_string()))?;
        let line = record.position().map(|pos| pos.line()).unwrap_or(0);
        match parse_record(line, &record)? {
            ParsedRow::Transaction(transaction) => transactions.push(*transaction),
            ParsedRow::Skipped(row) => skipped.push(row),
        }
    }
    Ok(ParsedStatement {
        transactions,
        skipped,
    })
}

enum ParsedRow {
    Transaction(Box<NormalizedTransaction>),
    Skipped(SkippedRow),
}

/// A semicolon-separated header means the export uses decimal commas.
fn detect_delimiter(bytes: &[u8]) -> u8 {
    let header = bytes.split(|byte| *byte == b'\n').next().unwrap_or(&[]);
    let semicolons = header.iter().filter(|byte| **byte == b';').count();
    let commas = header.iter().filter(|byte| **byte == b',').count();
    if semicolons > commas {
        b';'
    } else {
        b','
    }
}

fn parse_record(line: u64, record: &StringRecord) -> Result<ParsedRow> {
    if record.len() != EXPECTED_HEADERS.len() {
        return Err(row_error(
            line,
            format!(
                "expected {} columns, found {}",
                EXPECTED_HEADERS.len(),
                record.len()
            ),
        ));
    }

    let raw_type = field(record, 1).to_string();
    let Some(kind) = map_type(&raw_type) else {
        return Ok(ParsedRow::Skipped(SkippedRow {
            line,
            reason: format!("unsupported transaction type '{raw_type}'"),
            row_type: raw_type,
        }));
    };
    let trade_date = parse_date(field(record, 0)).ok_or_else(|| {
        row_error(
            line,
            format!(
                "unsupported date '{}' (expected YYYY-MM-DD or D.M.YYYY)",
                field(record, 0)
            ),
        )
    })?;
    if is_in_the_future(trade_date) {
        return Err(row_error(
            line,
            format!("the date '{trade_date}' is in the future"),
        ));
    }
    let currency = require_currency(line, "currency", field(record, 2))?;
    let price = require_positive(line, "price", field(record, 3))?;
    let shares = optional_positive(line, "shares", field(record, 4))?;
    let amount = require_positive(line, "amount", field(record, 5))?;
    let taxes = optional_non_negative(line, "taxes", field(record, 6))?;
    let fees = optional_non_negative(line, "fees", field(record, 7))?;
    let isin = optional_isin(line, field(record, 8))?;
    let value = require_decimal(line, "value", field(record, 9))?;
    let value_currency = require_currency(line, "value currency", field(record, 10))?;
    let security_name = require_name(line, field(record, 11))?;
    validate_kind(line, kind, shares, isin.as_deref())?;

    Ok(ParsedRow::Transaction(Box::new(NormalizedTransaction {
        trade_date,
        kind,
        currency,
        price,
        shares,
        amount,
        taxes,
        fees,
        isin,
        value,
        value_currency,
        security_name,
        raw_type,
    })))
}

fn map_type(raw: &str) -> Option<TransactionKind> {
    match raw {
        "Buy" => Some(TransactionKind::Buy),
        "Sell" => Some(TransactionKind::Sell),
        "Dividend" => Some(TransactionKind::Dividend),
        "Fx" => Some(TransactionKind::Fx),
        "Intr" => Some(TransactionKind::Interest),
        _ => None,
    }
}

fn validate_kind(
    line: u64,
    kind: TransactionKind,
    shares: Option<Decimal>,
    isin: Option<&str>,
) -> Result<()> {
    match kind {
        TransactionKind::Buy | TransactionKind::Sell => {
            if shares.is_none() {
                return Err(row_error(
                    line,
                    "Buy and Sell rows require a positive shares quantity",
                ));
            }
            if isin.is_none() {
                return Err(row_error(line, "Buy and Sell rows require an ISIN"));
            }
        }
        TransactionKind::Fx => {
            if shares.is_none() {
                return Err(row_error(
                    line,
                    "Fx rows require a positive quantity in the shares column",
                ));
            }
        }
        TransactionKind::Dividend => {
            if shares.is_some() {
                return Err(row_error(line, "Dividend rows must leave shares empty"));
            }
            if isin.is_none() {
                return Err(row_error(line, "Dividend rows require an ISIN"));
            }
        }
        TransactionKind::Interest => {
            if shares.is_some() {
                return Err(row_error(line, "Interest rows must leave shares empty"));
            }
        }
    }
    Ok(())
}

fn field(record: &StringRecord, index: usize) -> &str {
    record.get(index).unwrap_or("").trim()
}

fn parse_date(raw: &str) -> Option<NaiveDate> {
    parse_calendar_date(raw).filter(|date| has_plausible_year(*date))
}

/// The parser does not know the time zone of the ledger. A date is only in the
/// future when no place on earth has reached it yet.
fn is_in_the_future(date: NaiveDate) -> bool {
    date > Utc::now().date_naive() + Days::new(1)
}

fn parse_calendar_date(raw: &str) -> Option<NaiveDate> {
    if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        return Some(date);
    }
    let mut parts = raw.split('.');
    let day = parts.next()?;
    let month = parts.next()?;
    let year = parts.next()?;
    if parts.next().is_some() || year.len() != 4 || day.is_empty() || month.is_empty() {
        return None;
    }
    if day.len() > 2 || month.len() > 2 {
        return None;
    }
    let day: u32 = day.parse().ok()?;
    let month: u32 = month.parse().ok()?;
    let year: i32 = year.parse().ok()?;
    NaiveDate::from_ymd_opt(year, month, day)
}

fn require_currency(line: u64, name: &str, raw: &str) -> Result<String> {
    if raw.len() != 3 || !raw.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return Err(row_error(line, format!("{name} must be a 3-letter code")));
    }
    Ok(raw.to_ascii_uppercase())
}

fn require_decimal(line: u64, name: &str, raw: &str) -> Result<Decimal> {
    if raw.is_empty() {
        return Err(row_error(line, format!("{name} is required")));
    }
    parse_localized_decimal(raw)
        .ok_or_else(|| row_error(line, format!("invalid decimal in {name}")))
}

fn require_positive(line: u64, name: &str, raw: &str) -> Result<Decimal> {
    let value = require_decimal(line, name, raw)?;
    if value <= Decimal::ZERO {
        return Err(row_error(line, format!("{name} must be positive")));
    }
    Ok(value)
}

fn optional_positive(line: u64, name: &str, raw: &str) -> Result<Option<Decimal>> {
    if raw.is_empty() {
        return Ok(None);
    }
    Ok(Some(require_positive(line, name, raw)?))
}

fn optional_non_negative(line: u64, name: &str, raw: &str) -> Result<Option<Decimal>> {
    if raw.is_empty() {
        return Ok(None);
    }
    let value = require_decimal(line, name, raw)?;
    if value < Decimal::ZERO {
        return Err(row_error(line, format!("{name} must not be negative")));
    }
    Ok(Some(value))
}

fn optional_isin(line: u64, raw: &str) -> Result<Option<String>> {
    if raw.is_empty() {
        return Ok(None);
    }
    let isin = raw.to_ascii_uppercase();
    if isin.len() != 12 || !isin.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        return Err(row_error(
            line,
            "ISIN must be 12 letters or digits when present",
        ));
    }
    Ok(Some(isin))
}

fn require_name(line: u64, raw: &str) -> Result<String> {
    if raw.is_empty() {
        return Err(row_error(line, "security name is required"));
    }
    let name = restore_csv_text(raw);
    if name.chars().count() > 300 {
        return Err(row_error(
            line,
            "security name is longer than 300 characters",
        ));
    }
    Ok(name.into_owned())
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    const HEADER: &str = "date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\n";

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    fn parse(body: &str) -> Result<Vec<NormalizedTransaction>> {
        let mut csv = String::from(HEADER);
        csv.push_str(body);
        DepotCsvParser::parse_csv(csv.as_bytes())
    }

    #[test]
    fn maps_types_dates_and_fractional_shares() {
        let rows = parse(
            "\
02.01.2024,Buy,chf,10.00,2,20,0.10,0.05,ie00synth001,20.15,CHF,\"Sample ETF, Class A\"
2024-01-03,Buy,USD,5.5,0.00018338,0.00100859,,,IE00SYNTH001,0.00090,CHF,Sample ETF
4.5.2024,Sell,CHF,11,1,11,,,IE00SYNTH001,-10.90,CHF,Sample ETF\u{00AE}
2024-06-01,Dividend,USD,1.25,,1.25,,,IE00SYNTH001,1.10,CHF,Sample ETF
15.03.2024,Fx,EUR,0.95,100,95,,,,95,EUR,US Dollar
2024-03-16,Intr,CHF,0.02,,0.02,,,,0.02,CHF,Swiss franc
",
        )
        .unwrap();

        assert_eq!(rows.len(), 6);
        assert_eq!(
            rows[0].trade_date,
            NaiveDate::from_ymd_opt(2024, 1, 2).unwrap()
        );
        assert_eq!(rows[0].kind, TransactionKind::Buy);
        assert_eq!(rows[0].currency, "CHF");
        assert_eq!(rows[0].taxes, Some(dec("0.10")));
        assert_eq!(rows[0].fees, Some(dec("0.05")));
        assert_eq!(rows[0].isin.as_deref(), Some("IE00SYNTH001"));
        assert_eq!(rows[0].security_name, "Sample ETF, Class A");
        assert_eq!(rows[1].shares, Some(dec("0.00018338")));
        assert_eq!(rows[1].currency, "USD");
        assert_eq!(rows[1].value_currency, "CHF");
        assert_eq!(
            rows[2].trade_date,
            NaiveDate::from_ymd_opt(2024, 5, 4).unwrap()
        );
        assert_eq!(rows[2].kind, TransactionKind::Sell);
        assert_eq!(rows[2].value, dec("-10.90"));
        assert!(rows[2].security_name.contains('\u{00AE}'));
        assert_eq!(rows[3].kind, TransactionKind::Dividend);
        assert_eq!(rows[3].shares, None);
        assert_eq!(rows[4].kind, TransactionKind::Fx);
        assert_eq!(rows[4].isin, None);
        assert_eq!(rows[4].value_currency, "EUR");
        assert_eq!(rows[5].kind, TransactionKind::Interest);
        assert_eq!(rows[5].raw_type, "Intr");
        assert_eq!(rows[5].shares, None);
    }

    #[test]
    fn accepts_bom_and_crlf() {
        let csv = "\u{feff}date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name\r\n2024-01-01,Intr,CHF,0.01,,0.01,,,,0.01,CHF,Cash\r\n";
        let rows = DepotCsvParser::parse_csv(csv.as_bytes()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, TransactionKind::Interest);
    }

    #[test]
    fn skips_unsupported_row_types_and_keeps_the_rest_of_the_file() {
        let mut csv = String::from(HEADER);
        csv.push_str(
            "\
2024-01-01,Buy,CHF,10,2,20,,,IE00SYNTH001,20,CHF,Sample ETF
2024-01-02,Transfer,CHF,,,500,,,,500,CHF,Deposit
2024-01-03,Dividend,CHF,1.25,,1.25,,,IE00SYNTH001,1.25,CHF,Sample ETF
2024-01-04,Withdrawal,CHF,,,,,,,,,
",
        );
        let parsed = DepotCsvParser::parse_statement_csv(csv.as_bytes()).unwrap();
        assert_eq!(parsed.transactions.len(), 2);
        assert_eq!(parsed.transactions[0].kind, TransactionKind::Buy);
        assert_eq!(parsed.transactions[1].kind, TransactionKind::Dividend);
        assert_eq!(
            parsed.skipped,
            vec![
                SkippedRow {
                    line: 3,
                    row_type: "Transfer".to_string(),
                    reason: "unsupported transaction type 'Transfer'".to_string(),
                },
                SkippedRow {
                    line: 5,
                    row_type: "Withdrawal".to_string(),
                    reason: "unsupported transaction type 'Withdrawal'".to_string(),
                },
            ]
        );
        assert_eq!(DepotCsvParser::parse_csv(csv.as_bytes()).unwrap().len(), 2);
        assert_eq!(
            DepotCsvParser
                .parse_statement(csv.as_bytes())
                .unwrap()
                .skipped
                .len(),
            2
        );
    }

    #[test]
    fn parses_swiss_grouping_and_decimal_commas() {
        let rows = parse(
            "\
2024-01-01,Buy,CHF,100.00,100,10'000.00,,,IE00SYNTH001,10'000.00,CHF,Sample ETF
2024-01-02,Sell,CHF,\"101,50\",10,\"1'015,00\",\"0,50\",,IE00SYNTH001,\"-1'014,50\",CHF,Sample ETF
",
        )
        .unwrap();
        assert_eq!(rows[0].amount, dec("10000"));
        assert_eq!(rows[0].value, dec("10000"));
        assert_eq!(rows[1].price, dec("101.5"));
        assert_eq!(rows[1].amount, dec("1015"));
        assert_eq!(rows[1].taxes, Some(dec("0.5")));
        assert_eq!(rows[1].value, dec("-1014.5"));

        let semicolons = "\
date;type;currency;price;shares;amount;taxes;fees;isin;value;value currency;security name
02.01.2024;Buy;CHF;100,25;2,5;250,63;;0,10;IE00SYNTH001;250,73;CHF;Sample ETF, Class A
";
        let rows = DepotCsvParser::parse_csv(semicolons.as_bytes()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].price, dec("100.25"));
        assert_eq!(rows[0].shares, Some(dec("2.5")));
        assert_eq!(rows[0].amount, dec("250.63"));
        assert_eq!(rows[0].fees, Some(dec("0.1")));
        assert_eq!(rows[0].value, dec("250.73"));
        assert_eq!(rows[0].security_name, "Sample ETF, Class A");
    }

    #[test]
    fn rejects_bad_numbers_bad_dates_and_missing_isin() {
        let number_err =
            parse("2024-01-01,Buy,CHF,abc,1,1,,,IE00SYNTH001,1,CHF,Sample\n").unwrap_err();
        assert!(number_err.to_string().contains("invalid decimal in price"));

        let date_err = parse("2024/01/01,Buy,CHF,1,1,1,,,IE00SYNTH001,1,CHF,Sample\n").unwrap_err();
        assert!(date_err.to_string().contains("unsupported date"));

        for year in ["24", "0024", "1899"] {
            let row = format!("{year}-01-01,Buy,CHF,1,1,1,,,IE00SYNTH001,1,CHF,Sample\n");
            let year_err = parse(&row).unwrap_err();
            assert!(year_err.to_string().contains("unsupported date"));
        }
        let today = Utc::now().date_naive();
        let on = |date: NaiveDate| {
            parse(&format!(
                "{date},Buy,CHF,1,1,1,,,IE00SYNTH001,1,CHF,Sample\n"
            ))
        };
        assert!(on(today).is_ok());
        let future_err = on(today + Days::new(2)).unwrap_err();
        assert!(future_err.to_string().contains("in the future"));

        let isin_err = parse("2024-01-01,Buy,CHF,1,1,1,,,,1,CHF,Sample\n").unwrap_err();
        assert!(isin_err.to_string().contains("require an ISIN"));

        let header_err = DepotCsvParser.parse(b"a,b,c\n1,2,3\n").unwrap_err();
        assert!(header_err.to_string().contains("unexpected header"));
    }
}
