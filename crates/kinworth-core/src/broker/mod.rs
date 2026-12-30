//! Broker statement parsers.
//!
//! The ledger stores [`NormalizedTransaction`] values only. Each broker
//! implements [`StatementParser`]. Version 1 provides [`DepotCsvParser`].

mod depot_csv;

pub use depot_csv::DepotCsvParser;

use crate::error::Result;
use crate::model::NormalizedTransaction;

/// Identifies a broker implementation stored on imported accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrokerProfile {
    pub id: &'static str,
    pub name: &'static str,
}

/// One statement row that was left out of the import, with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedRow {
    /// One-based line number in the source file.
    pub line: u64,
    /// The row's type label as written in the file, such as `Transfer`.
    pub row_type: String,
    /// English explanation for logs and the command line.
    pub reason: String,
}

/// The rows a parser accepted, plus the rows it deliberately left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedStatement {
    pub transactions: Vec<NormalizedTransaction>,
    /// Rows of a kind the ledger does not model. They are reported, not imported.
    pub skipped: Vec<SkippedRow>,
}

/// Parses a broker CSV into normalized transactions.
///
/// Implementations do not assign an account. The depot CSV has no
/// account column, so the caller passes the account label at import time.
pub trait StatementParser {
    fn profile(&self) -> BrokerProfile;
    fn parse(&self, csv_bytes: &[u8]) -> Result<Vec<NormalizedTransaction>>;

    /// Parse and also report the rows that were skipped.
    ///
    /// The default reports no skipped rows. A parser that skips unsupported
    /// row kinds overrides this so the import can show them to the user.
    fn parse_statement(&self, csv_bytes: &[u8]) -> Result<ParsedStatement> {
        Ok(ParsedStatement {
            transactions: self.parse(csv_bytes)?,
            skipped: Vec::new(),
        })
    }
}
