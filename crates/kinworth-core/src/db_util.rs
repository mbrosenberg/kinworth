//! Small helpers shared by the modules that read and write the ledger.

use std::str::FromStr;

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use rust_decimal::Decimal;

use crate::error::{Error, Result};

/// Current time as the ledger stores it.
pub(crate) fn timestamp() -> String {
    format_timestamp(Utc::now())
}

/// A time as the ledger stores it. Texts in this form sort by time.
pub(crate) fn format_timestamp(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub(crate) fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![name],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

pub(crate) fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for row in rows {
        if row? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn add_column_if_missing(
    conn: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<()> {
    if !column_exists(conn, table, column)? {
        conn.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition};"
        ))?;
    }
    Ok(())
}

/// A text column of the current row, without copying it.
pub(crate) fn text_column<'row>(row: &'row Row<'_>, index: usize) -> Result<&'row str> {
    let value = row.get_ref(index)?.as_str();
    Ok(value.map_err(rusqlite::Error::from)?)
}

pub(crate) fn parse_decimal(value: &str) -> Result<Decimal> {
    Decimal::from_str(value).map_err(|_| Error::Data(format!("invalid stored decimal '{value}'")))
}

pub(crate) fn parse_date(value: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| Error::Data(format!("invalid stored date '{value}'")))
}

/// False for a year before 1900, which is most likely a two-digit year.
pub(crate) fn has_plausible_year(date: NaiveDate) -> bool {
    (1900..=9999).contains(&date.year())
}

pub(crate) fn parse_timestamp(value: &str) -> Result<DateTime<Utc>> {
    let text = value.strip_suffix('Z').unwrap_or(value);
    NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S")
        .map(|dt| dt.and_utc())
        .map_err(|_| Error::Data(format!("invalid stored timestamp '{value}'")))
}
