//! Planning-horizon persistence for the wealth projection view.
//!
//! The projection engine itself lives in the dashboard. This module stores the
//! selected horizon in the existing `settings` table so a saved value survives
//! restarts. Reads never rewrite the ledger.

use rusqlite::{params, Connection, OptionalExtension};

use crate::db_util::table_exists;
use crate::error::{Error, Result};

/// Shortest planning horizon, in whole years.
pub const MIN_PROJECTION_HORIZON_YEARS: u8 = 1;
/// Longest planning horizon, in whole years.
pub const MAX_PROJECTION_HORIZON_YEARS: u8 = 20;
/// Horizon used when nothing is stored.
pub const DEFAULT_PROJECTION_HORIZON_YEARS: u8 = 5;

const PROJECTION_HORIZON_KEY: &str = "projection_horizon_years";

/// A stored or default planning horizon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectionHorizon {
    /// Whole years in `1..=20`.
    pub years: u8,
    /// `true` when the value came from SQLite rather than the default.
    pub persisted: bool,
}

/// Clamp a candidate horizon into `1..=20`. Non-finite callers should use the default.
pub fn clamp_projection_horizon_years(years: i64) -> u8 {
    years.clamp(
        i64::from(MIN_PROJECTION_HORIZON_YEARS),
        i64::from(MAX_PROJECTION_HORIZON_YEARS),
    ) as u8
}

/// Accept only an integer horizon in `1..=20`.
pub fn validate_projection_horizon_years(years: i64) -> Result<u8> {
    if (i64::from(MIN_PROJECTION_HORIZON_YEARS)..=i64::from(MAX_PROJECTION_HORIZON_YEARS))
        .contains(&years)
    {
        Ok(years as u8)
    } else {
        Err(Error::InvalidProjectionHorizon(years))
    }
}

/// Read the saved planning horizon.
///
/// Missing settings, a missing row, or an unreadable value fall back to
/// [`DEFAULT_PROJECTION_HORIZON_YEARS`] without writing. A stored integer
/// outside `1..=20` is clamped in the returned value and left unchanged on disk.
pub fn get_projection_horizon(conn: &Connection) -> Result<ProjectionHorizon> {
    let stored = read_stored_horizon(conn)?;
    match stored {
        Some(raw) => Ok(ProjectionHorizon {
            years: clamp_projection_horizon_years(raw),
            persisted: true,
        }),
        None => Ok(ProjectionHorizon {
            years: DEFAULT_PROJECTION_HORIZON_YEARS,
            persisted: false,
        }),
    }
}

/// Persist a planning horizon. `years` must already be in `1..=20`.
pub fn set_projection_horizon(conn: &Connection, years: i64) -> Result<ProjectionHorizon> {
    let years = validate_projection_horizon_years(years)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );",
    )?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![PROJECTION_HORIZON_KEY, years.to_string()],
    )?;
    Ok(ProjectionHorizon {
        years,
        persisted: true,
    })
}

fn read_stored_horizon(conn: &Connection) -> Result<Option<i64>> {
    if !table_exists(conn, "settings")? {
        return Ok(None);
    }
    let stored: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![PROJECTION_HORIZON_KEY],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored.and_then(|value| value.trim().parse::<i64>().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;

    #[test]
    fn clamp_and_validate_accept_one_through_twenty() {
        assert_eq!(clamp_projection_horizon_years(0), 1);
        assert_eq!(clamp_projection_horizon_years(1), 1);
        assert_eq!(clamp_projection_horizon_years(10), 10);
        assert_eq!(clamp_projection_horizon_years(20), 20);
        assert_eq!(clamp_projection_horizon_years(21), 20);
        assert_eq!(validate_projection_horizon_years(1).unwrap(), 1);
        assert_eq!(validate_projection_horizon_years(20).unwrap(), 20);
        assert!(matches!(
            validate_projection_horizon_years(0),
            Err(Error::InvalidProjectionHorizon(0))
        ));
        assert!(matches!(
            validate_projection_horizon_years(21),
            Err(Error::InvalidProjectionHorizon(21))
        ));
    }

    #[test]
    fn missing_horizon_defaults_to_five_without_writing() {
        let conn = open_in_memory().unwrap();
        let horizon = get_projection_horizon(&conn).unwrap();
        assert_eq!(horizon.years, DEFAULT_PROJECTION_HORIZON_YEARS);
        assert!(!horizon.persisted);
        let stored: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![PROJECTION_HORIZON_KEY],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(stored, None);
    }

    #[test]
    fn saved_horizon_round_trips_and_preserves_a_previous_ten_year_value() {
        let conn = open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, '10')",
            params![PROJECTION_HORIZON_KEY],
        )
        .unwrap();
        let loaded = get_projection_horizon(&conn).unwrap();
        assert_eq!(loaded.years, 10);
        assert!(loaded.persisted);

        let saved = set_projection_horizon(&conn, 20).unwrap();
        assert_eq!(saved.years, 20);
        assert_eq!(get_projection_horizon(&conn).unwrap().years, 20);
        assert!(matches!(
            set_projection_horizon(&conn, 0),
            Err(Error::InvalidProjectionHorizon(0))
        ));
        assert_eq!(get_projection_horizon(&conn).unwrap().years, 20);
    }
}
