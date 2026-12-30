//! Read-only statement preview.
//!
//! A dry-run uses the same [`StatementParser`] and content-hash duplicate
//! check as a real import. It never inserts, updates, or creates accounts.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension};

use crate::accounts::get_ledger_account;
use crate::broker::StatementParser;
use crate::decimal_util::canonical_decimal;
use crate::error::{Error, Result};
use crate::hash::{content_hash, RowHashes};
use crate::model::{NormalizedTransaction, TransactionKind};
use crate::settings::DEFAULT_BASE_CURRENCY;

/// How many new rows a preview returns for a sanity check.
pub const PREVIEW_SAMPLE_LIMIT: usize = 5;

/// One security named by the parsed statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPreviewSecurity {
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub name: String,
    /// New rows that would be inserted for this security.
    pub new_rows: usize,
}

/// One new row shown before the user commits the import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPreviewSampleRow {
    pub date: NaiveDate,
    pub kind: TransactionKind,
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub security_name: String,
    pub amount: String,
    pub currency: String,
}

/// Read-only result of parsing a statement against the current ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPreview {
    pub broker_id: String,
    pub broker_profile: String,
    pub account_name: String,
    pub account_id: Option<i64>,
    pub account_would_be_created: bool,
    pub total_rows: usize,
    pub new_rows: usize,
    pub duplicate_rows: usize,
    pub skipped_rows: usize,
    pub date_from: Option<NaiveDate>,
    pub date_to: Option<NaiveDate>,
    pub securities: Vec<ImportPreviewSecurity>,
    pub warnings: Vec<String>,
    pub sample_new_rows: Vec<ImportPreviewSampleRow>,
    pub skipped: Vec<crate::broker::SkippedRow>,
    pub unknown_currencies: Vec<String>,
}

/// Parse `csv_bytes` and classify each row against the ledger without writing.
pub fn preview_import_bytes(
    conn: &Connection,
    parser: &dyn StatementParser,
    account_label: &str,
    csv_bytes: &[u8],
) -> Result<ImportPreview> {
    let statement = parser.parse_statement(csv_bytes)?;
    preview_import_transactions(
        conn,
        parser,
        account_label,
        &statement.transactions,
        &statement.skipped,
    )
}

/// Classify already-parsed rows against the ledger without writing.
pub fn preview_import_transactions(
    conn: &Connection,
    parser: &dyn StatementParser,
    account_label: &str,
    transactions: &[NormalizedTransaction],
    skipped: &[crate::broker::SkippedRow],
) -> Result<ImportPreview> {
    let label = account_label.trim();
    if label.is_empty() {
        return Err(Error::EmptyAccount);
    }
    let profile = parser.profile();
    let account = lookup_account(conn, label, profile.id)?;

    let mut numbers = RowHashes::default();
    let mut new_rows = 0usize;
    let mut duplicate_rows = 0usize;
    let mut date_from: Option<NaiveDate> = None;
    let mut date_to: Option<NaiveDate> = None;
    let mut securities: BTreeMap<String, ImportPreviewSecurity> = BTreeMap::new();
    let mut sample_new_rows = Vec::new();
    let mut currencies = BTreeSet::new();

    for transaction in transactions {
        date_from = Some(match date_from {
            Some(current) => current.min(transaction.trade_date),
            None => transaction.trade_date,
        });
        date_to = Some(match date_to {
            Some(current) => current.max(transaction.trade_date),
            None => transaction.trade_date,
        });
        currencies.insert(transaction.currency.clone());
        currencies.insert(transaction.value_currency.clone());

        let hash = numbers.number(content_hash(profile.id, label, transaction));
        let duplicate = hash_exists(conn, &hash)?;
        let key = security_key(transaction);
        let entry = securities
            .entry(key)
            .or_insert_with(|| ImportPreviewSecurity {
                isin: transaction.isin.clone(),
                symbol: None,
                name: transaction.security_name.clone(),
                new_rows: 0,
            });
        if duplicate {
            duplicate_rows += 1;
        } else {
            new_rows += 1;
            entry.new_rows += 1;
            if sample_new_rows.len() < PREVIEW_SAMPLE_LIMIT {
                sample_new_rows.push(ImportPreviewSampleRow {
                    date: transaction.trade_date,
                    kind: transaction.kind,
                    isin: transaction.isin.clone(),
                    symbol: None,
                    security_name: transaction.security_name.clone(),
                    amount: canonical_decimal(transaction.amount),
                    currency: transaction.currency.clone(),
                });
            }
        }
    }

    let unknown_currencies = unknown_currencies(conn, &currencies)?;
    let mut warnings = Vec::new();
    for row in skipped {
        warnings.push(format!(
            "Line {}: unsupported transaction type '{}'",
            row.line, row.row_type
        ));
    }
    if account.would_be_created {
        warnings.push(format!(
            "A new account '{}' would be created for this import.",
            account.name
        ));
    }
    for currency in &unknown_currencies {
        warnings.push(format!(
            "Unknown currency '{currency}': no cached FX rate is stored."
        ));
    }
    if transactions.is_empty() && skipped.is_empty() {
        warnings.push("The statement contains no transaction rows.".to_string());
    }

    Ok(ImportPreview {
        broker_id: profile.id.to_string(),
        broker_profile: profile.name.to_string(),
        account_name: account.name,
        account_id: account.id,
        account_would_be_created: account.would_be_created,
        total_rows: transactions.len() + skipped.len(),
        new_rows,
        duplicate_rows,
        skipped_rows: skipped.len(),
        date_from,
        date_to,
        securities: securities.into_values().collect(),
        warnings,
        sample_new_rows,
        skipped: skipped.to_vec(),
        unknown_currencies,
    })
}

struct AccountMatch {
    id: Option<i64>,
    name: String,
    would_be_created: bool,
}

fn lookup_account(conn: &Connection, label: &str, broker_id: &str) -> Result<AccountMatch> {
    match get_ledger_account(conn, label) {
        Ok(account) => {
            if account.broker != broker_id {
                return Err(Error::BrokerMismatch {
                    label: label.to_string(),
                    existing: account.broker,
                    incoming: broker_id.to_string(),
                });
            }
            let id = conn
                .query_row(
                    "SELECT id FROM accounts WHERE label = ?1",
                    params![label],
                    |row| row.get(0),
                )
                .optional()?;
            let name = if account.display_name.trim().is_empty() {
                account.label
            } else {
                account.display_name
            };
            Ok(AccountMatch {
                id,
                name,
                would_be_created: false,
            })
        }
        Err(Error::UnknownAccount(_)) => Ok(AccountMatch {
            id: None,
            name: label.to_string(),
            would_be_created: true,
        }),
        Err(err) => Err(err),
    }
}

fn hash_exists(conn: &Connection, hash: &str) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM transactions WHERE content_hash = ?1",
            params![hash],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn security_key(transaction: &NormalizedTransaction) -> String {
    match &transaction.isin {
        Some(isin) => format!("isin:{isin}"),
        None => format!("name:{}", transaction.security_name),
    }
}

fn unknown_currencies(conn: &Connection, currencies: &BTreeSet<String>) -> Result<Vec<String>> {
    let mut unknown = Vec::new();
    for currency in currencies {
        if currency.eq_ignore_ascii_case(DEFAULT_BASE_CURRENCY) {
            continue;
        }
        if !fx_rate_exists(conn, currency)? {
            unknown.push(currency.clone());
        }
    }
    Ok(unknown)
}

fn fx_rate_exists(conn: &Connection, currency: &str) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM fx_rates
             WHERE quote_currency = ?1 OR base_currency = ?1
             LIMIT 1",
            params![currency],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}
