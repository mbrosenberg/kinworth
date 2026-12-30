//! Chosen listing for an ISIN: exchange, symbol, and quote currency.
//!
//! OpenFIGI fills a missing row. A manual row is a user override and is not
//! replaced by a later OpenFIGI lookup.

use rusqlite::{params, Connection, OptionalExtension};

use crate::currency::{normalize_currency, normalize_isin, normalize_source};
use crate::db_util::timestamp;
use crate::error::{Error, Result};

/// Source stored when the user sets a listing by hand.
pub const MANUAL_LISTING_SOURCE: &str = "manual";
/// Source stored when OpenFIGI chooses the listing.
pub const OPENFIGI_LISTING_SOURCE: &str = "openfigi";
/// Source stored when Yahoo Finance search chooses a working ticker.
pub const YAHOO_LISTING_SOURCE: &str = "yahoo";
/// Exchange code used when the stored symbol is already a Yahoo ticker.
pub const YAHOO_LISTING_EXCHANGE: &str = "YF";

/// One persisted listing for an ISIN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentListing {
    pub isin: String,
    pub exchange: String,
    pub symbol: String,
    pub currency: String,
    pub source: String,
    pub updated_at: String,
}

/// Create the listing table used by schema version 5.
pub fn ensure_listings_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS instrument_listings (
            isin TEXT PRIMARY KEY,
            exchange TEXT NOT NULL,
            symbol TEXT NOT NULL,
            currency TEXT NOT NULL,
            source TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )?;
    Ok(())
}

/// Store or replace the chosen listing for an ISIN.
pub fn upsert_listing(
    conn: &Connection,
    isin: &str,
    exchange: &str,
    symbol: &str,
    currency: &str,
    source: &str,
) -> Result<InstrumentListing> {
    let listing = InstrumentListing {
        isin: normalize_isin(isin)?,
        exchange: normalize_token(exchange, "exchange")?,
        symbol: normalize_token(symbol, "symbol")?,
        currency: normalize_currency(currency)?,
        source: normalize_source(source)?,
        updated_at: timestamp(),
    };
    conn.execute(
        "INSERT INTO instrument_listings (isin, exchange, symbol, currency, source, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(isin) DO UPDATE SET
            exchange = excluded.exchange,
            symbol = excluded.symbol,
            currency = excluded.currency,
            source = excluded.source,
            updated_at = excluded.updated_at",
        params![
            listing.isin,
            listing.exchange,
            listing.symbol,
            listing.currency,
            listing.source,
            listing.updated_at,
        ],
    )?;
    Ok(listing)
}

/// Store an automatic listing unless the user already saved a manual override.
pub fn upsert_automatic_listing(
    conn: &Connection,
    isin: &str,
    exchange: &str,
    symbol: &str,
    currency: &str,
    source: &str,
) -> Result<InstrumentListing> {
    if let Some(existing) = get_listing(conn, isin)? {
        if listing_is_override(&existing) {
            return Ok(existing);
        }
    }
    upsert_listing(conn, isin, exchange, symbol, currency, source)
}

/// Store a user override. Later OpenFIGI lookups leave this row unchanged.
pub fn set_manual_listing(
    conn: &Connection,
    isin: &str,
    exchange: &str,
    symbol: &str,
    currency: &str,
) -> Result<InstrumentListing> {
    upsert_listing(
        conn,
        isin,
        exchange,
        symbol,
        currency,
        MANUAL_LISTING_SOURCE,
    )
}

/// Store a user ticker for an ISIN.
///
/// Missing exchange or currency reuse the current listing when one exists.
/// Otherwise the Swiss venue and CHF quote are used so a later Yahoo refresh
/// can request `<symbol>.SW`.
pub fn set_manual_ticker(
    conn: &Connection,
    isin: &str,
    symbol: &str,
    exchange: Option<&str>,
    currency: Option<&str>,
) -> Result<InstrumentListing> {
    let existing = get_listing(conn, isin)?;
    let exchange = exchange
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| existing.as_ref().map(|listing| listing.exchange.as_str()))
        .unwrap_or("SW");
    let currency = currency
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| existing.as_ref().map(|listing| listing.currency.as_str()))
        .unwrap_or("CHF");
    set_manual_listing(conn, isin, exchange, symbol, currency)
}

/// Read the stored listing for one ISIN.
pub fn get_listing(conn: &Connection, isin: &str) -> Result<Option<InstrumentListing>> {
    let isin = normalize_isin(isin)?;
    let row = conn
        .query_row(
            "SELECT isin, exchange, symbol, currency, source, updated_at
             FROM instrument_listings WHERE isin = ?1",
            params![isin],
            map_listing,
        )
        .optional()?;
    Ok(row)
}

/// All stored listings, ordered by ISIN.
pub fn list_listings(conn: &Connection) -> Result<Vec<InstrumentListing>> {
    let mut stmt = conn.prepare(
        "SELECT isin, exchange, symbol, currency, source, updated_at
         FROM instrument_listings
         ORDER BY isin",
    )?;
    let rows = stmt.query_map([], map_listing)?;
    let mut listings = Vec::new();
    for row in rows {
        listings.push(row?);
    }
    Ok(listings)
}

/// True when the stored listing is a user override.
pub fn listing_is_override(listing: &InstrumentListing) -> bool {
    listing.source == MANUAL_LISTING_SOURCE
}

fn map_listing(row: &rusqlite::Row<'_>) -> rusqlite::Result<InstrumentListing> {
    Ok(InstrumentListing {
        isin: row.get(0)?,
        exchange: row.get(1)?,
        symbol: row.get(2)?,
        currency: row.get(3)?,
        source: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

fn normalize_token(raw: &str, label: &str) -> Result<String> {
    let value = raw.trim();
    if value.is_empty() || value.chars().count() > 32 || value.chars().any(|ch| ch.is_control()) {
        return Err(Error::Data(format!("invalid {label}")));
    }
    Ok(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;

    #[test]
    fn manual_override_is_kept_and_openfigi_can_fill_a_gap() {
        let conn = open_in_memory().unwrap();
        let mapped = upsert_listing(
            &conn,
            "ie00synth001",
            "SW",
            "SAMP",
            "chf",
            OPENFIGI_LISTING_SOURCE,
        )
        .unwrap();
        assert_eq!(mapped.isin, "IE00SYNTH001");
        assert_eq!(mapped.currency, "CHF");
        let override_row = set_manual_listing(&conn, "IE00SYNTH001", "GY", "SAMP", "EUR").unwrap();
        assert!(listing_is_override(&override_row));
        assert_eq!(
            get_listing(&conn, "IE00SYNTH001")
                .unwrap()
                .unwrap()
                .exchange,
            "GY"
        );
        assert_eq!(list_listings(&conn).unwrap().len(), 1);
        assert!(matches!(
            set_manual_listing(&conn, "SHORT", "SW", "SAMP", "CHF"),
            Err(Error::InvalidIsin(_))
        ));
        let ticker = set_manual_ticker(&conn, "IE00SYNTH001", "SAMP.SW", None, None).unwrap();
        assert_eq!(ticker.symbol, "SAMP.SW");
        assert_eq!(ticker.exchange, "GY");
        assert_eq!(ticker.currency, "EUR");
        assert!(listing_is_override(&ticker));
        let fresh = set_manual_ticker(&conn, "US00SYNTH001", "SAMP", None, None).unwrap();
        assert_eq!(fresh.exchange, "SW");
        assert_eq!(fresh.currency, "CHF");
        let kept = upsert_automatic_listing(
            &conn,
            "IE00SYNTH001",
            "SW",
            "OTHER",
            "CHF",
            YAHOO_LISTING_SOURCE,
        )
        .unwrap();
        assert_eq!(kept.symbol, "SAMP.SW");
        assert_eq!(kept.source, MANUAL_LISTING_SOURCE);
    }
}
