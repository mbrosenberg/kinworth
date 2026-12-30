use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use rusqlite::{params, Connection, OptionalExtension};

use crate::db_util::table_exists;
use crate::error::{Error, Result};

/// Portfolio reporting currency. Stored `base_currency` rows are ignored.
pub const DEFAULT_BASE_CURRENCY: &str = "CHF";

/// Time zone whose local calendar day dates a snapshot when none is stored.
pub const DEFAULT_SNAPSHOT_TIMEZONE: &str = "Europe/Zurich";

const SNAPSHOT_TIMEZONE_KEY: &str = "snapshot_timezone";

/// Read the portfolio base currency. Reporting is fixed at [`DEFAULT_BASE_CURRENCY`].
///
/// Existing databases may still contain a `settings` table or a `base_currency`
/// row. Opening those files stays compatible; the stored value is not applied.
pub fn get_base_currency(_conn: &Connection) -> Result<String> {
    Ok(DEFAULT_BASE_CURRENCY.to_string())
}

/// Time zone that decides which calendar day a snapshot belongs to.
///
/// Falls back to [`DEFAULT_SNAPSHOT_TIMEZONE`] when nothing is stored or the
/// stored name is not an IANA time zone.
pub fn get_snapshot_timezone(conn: &Connection) -> Result<Tz> {
    let stored = if table_exists(conn, "settings")? {
        conn.query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![SNAPSHOT_TIMEZONE_KEY],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    } else {
        None
    };
    Ok(stored
        .and_then(|name| name.parse::<Tz>().ok())
        .unwrap_or_else(default_snapshot_timezone))
}

/// Store the snapshot time zone. `name` must be an IANA name such as `Europe/Zurich`.
///
/// The server writes its configured schedule time zone here at startup, so
/// every snapshot writer dates rows with the same local calendar.
pub fn set_snapshot_timezone(conn: &Connection, name: &str) -> Result<Tz> {
    let trimmed = name.trim();
    let tz: Tz = trimmed
        .parse()
        .map_err(|_| Error::InvalidTimezone(trimmed.to_string()))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );",
    )?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![SNAPSHOT_TIMEZONE_KEY, tz.name()],
    )?;
    Ok(tz)
}

/// Calendar date of `now` on a clock in `tz`.
pub fn local_date(now: DateTime<Utc>, tz: Tz) -> NaiveDate {
    now.with_timezone(&tz).date_naive()
}

/// Today's date in the snapshot time zone.
///
/// Between local midnight and the UTC date change this is one day ahead of
/// the UTC date, so a write in that window does not land on yesterday's row.
pub fn snapshot_today(conn: &Connection) -> Result<NaiveDate> {
    Ok(local_date(Utc::now(), get_snapshot_timezone(conn)?))
}

fn default_snapshot_timezone() -> Tz {
    DEFAULT_SNAPSHOT_TIMEZONE.parse().unwrap_or(Tz::UTC)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;
    use chrono::TimeZone;

    #[test]
    fn local_date_follows_the_zone_across_midnight() {
        let zurich: Tz = "Europe/Zurich".parse().unwrap();
        let winter = Utc.with_ymd_and_hms(2024, 1, 14, 23, 30, 0).unwrap();
        assert_eq!(winter.date_naive().to_string(), "2024-01-14");
        assert_eq!(local_date(winter, zurich).to_string(), "2024-01-15");

        let summer = Utc.with_ymd_and_hms(2024, 7, 14, 22, 30, 0).unwrap();
        assert_eq!(local_date(summer, zurich).to_string(), "2024-07-15");

        let before_midnight = Utc.with_ymd_and_hms(2024, 7, 14, 21, 59, 0).unwrap();
        assert_eq!(
            local_date(before_midnight, zurich).to_string(),
            "2024-07-14"
        );

        let new_york: Tz = "America/New_York".parse().unwrap();
        let early_utc = Utc.with_ymd_and_hms(2024, 1, 15, 2, 0, 0).unwrap();
        assert_eq!(local_date(early_utc, new_york).to_string(), "2024-01-14");
    }

    #[test]
    fn snapshot_timezone_defaults_to_zurich_and_round_trips() {
        let conn = open_in_memory().unwrap();
        assert_eq!(
            get_snapshot_timezone(&conn).unwrap().name(),
            DEFAULT_SNAPSHOT_TIMEZONE
        );
        let stored = set_snapshot_timezone(&conn, " America/New_York ").unwrap();
        assert_eq!(stored.name(), "America/New_York");
        assert_eq!(
            get_snapshot_timezone(&conn).unwrap().name(),
            "America/New_York"
        );
        assert!(matches!(
            set_snapshot_timezone(&conn, "Mars/Olympus"),
            Err(Error::InvalidTimezone(_))
        ));
        assert_eq!(
            get_snapshot_timezone(&conn).unwrap().name(),
            "America/New_York"
        );

        conn.execute(
            "UPDATE settings SET value = 'not-a-zone' WHERE key = 'snapshot_timezone'",
            [],
        )
        .unwrap();
        assert_eq!(
            get_snapshot_timezone(&conn).unwrap().name(),
            DEFAULT_SNAPSHOT_TIMEZONE
        );
    }
}
