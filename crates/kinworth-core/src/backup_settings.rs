//! Settings and last result of the automatic backups, stored in the encrypted ledger.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::app_settings::{
    bool_text, ensure_app_settings_table, parse_hhmm, read_bool, read_text, seed_if_absent, upsert,
};
use crate::error::{Error, Result};

const KEY_BACKUP_ENABLED: &str = "backup_enabled";
const KEY_BACKUP_TIME: &str = "backup_time";
const KEY_BACKUP_KEEP: &str = "backup_keep";
const KEY_BACKUP_RESULT: &str = "backup_last_result";

/// Most backups that the server keeps.
pub const MAX_BACKUP_KEEP: u32 = 365;

/// When the server writes a backup and how many it keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSettings {
    pub enabled: bool,
    /// Clock time in the snapshot time zone, `HH:MM`.
    pub time: String,
    pub keep: u32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            time: "02:15".to_string(),
            keep: 14,
        }
    }
}

/// How the last backup ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupResult {
    pub ok: bool,
    /// RFC 3339 time in UTC.
    pub at: String,
    /// Why it failed.
    pub detail: Option<String>,
}

/// Insert missing keys from `defaults` and return the stored settings.
pub fn load_or_seed_backup_settings(
    conn: &Connection,
    defaults: &BackupSettings,
) -> Result<BackupSettings> {
    ensure_app_settings_table(conn)?;
    seed_if_absent(conn, KEY_BACKUP_ENABLED, bool_text(defaults.enabled))?;
    seed_if_absent(conn, KEY_BACKUP_TIME, &defaults.time)?;
    seed_if_absent(conn, KEY_BACKUP_KEEP, &defaults.keep.to_string())?;
    validate_backup_settings(&BackupSettings {
        enabled: read_bool(conn, KEY_BACKUP_ENABLED)?.unwrap_or(defaults.enabled),
        time: read_text(conn, KEY_BACKUP_TIME)?.unwrap_or_else(|| defaults.time.clone()),
        keep: read_text(conn, KEY_BACKUP_KEEP)?
            .and_then(|value| value.parse().ok())
            .unwrap_or(defaults.keep),
    })
}

/// Persist validated settings.
pub fn save_backup_settings(conn: &Connection, settings: &BackupSettings) -> Result<()> {
    let validated = validate_backup_settings(settings)?;
    ensure_app_settings_table(conn)?;
    let tx = conn.unchecked_transaction()?;
    upsert(&tx, KEY_BACKUP_ENABLED, bool_text(validated.enabled))?;
    upsert(&tx, KEY_BACKUP_TIME, &validated.time)?;
    upsert(&tx, KEY_BACKUP_KEEP, &validated.keep.to_string())?;
    tx.commit()?;
    Ok(())
}

/// Validate ranges and formats without writing.
pub fn validate_backup_settings(settings: &BackupSettings) -> Result<BackupSettings> {
    if settings.keep == 0 || settings.keep > MAX_BACKUP_KEEP {
        return Err(Error::InvalidSettings(format!(
            "the number of backups to keep must be between 1 and {MAX_BACKUP_KEEP}"
        )));
    }
    Ok(BackupSettings {
        enabled: settings.enabled,
        time: parse_hhmm(&settings.time)?,
        keep: settings.keep,
    })
}

/// How the last backup ended, if there was one. An unreadable entry counts as none.
pub fn load_backup_result(conn: &Connection) -> Result<Option<BackupResult>> {
    ensure_app_settings_table(conn)?;
    Ok(read_text(conn, KEY_BACKUP_RESULT)?.and_then(|raw| serde_json::from_str(&raw).ok()))
}

pub fn save_backup_result(conn: &Connection, result: &BackupResult) -> Result<()> {
    ensure_app_settings_table(conn)?;
    let raw = serde_json::to_string(result)
        .map_err(|err| Error::Data(format!("the backup result cannot be stored: {err}")))?;
    upsert(conn, KEY_BACKUP_RESULT, &raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;

    #[test]
    fn an_existing_ledger_starts_with_the_defaults_and_keeps_later_writes() {
        let conn = open_in_memory().unwrap();
        let defaults = BackupSettings::default();
        let seeded = load_or_seed_backup_settings(&conn, &defaults).unwrap();
        assert_eq!(seeded, defaults);
        assert_eq!(load_backup_result(&conn).unwrap(), None);

        let changed = BackupSettings {
            enabled: false,
            time: "4:05".to_string(),
            keep: 3,
        };
        save_backup_settings(&conn, &changed).unwrap();
        let reloaded = load_or_seed_backup_settings(&conn, &defaults).unwrap();
        assert!(!reloaded.enabled);
        assert_eq!(reloaded.time, "04:05");
        assert_eq!(reloaded.keep, 3);

        let result = BackupResult {
            ok: false,
            at: "2024-06-01T00:15:00Z".to_string(),
            detail: Some("no space left".to_string()),
        };
        save_backup_result(&conn, &result).unwrap();
        assert_eq!(load_backup_result(&conn).unwrap(), Some(result));
        upsert(&conn, KEY_BACKUP_RESULT, "{").unwrap();
        assert_eq!(load_backup_result(&conn).unwrap(), None);
    }

    #[test]
    fn refuses_to_keep_nothing_and_an_invalid_time() {
        let conn = open_in_memory().unwrap();
        for (keep, time) in [(0, "02:15"), (366, "02:15"), (14, "24:00"), (14, "noon")] {
            let settings = BackupSettings {
                enabled: true,
                time: time.to_string(),
                keep,
            };
            let err = save_backup_settings(&conn, &settings).unwrap_err();
            assert!(matches!(err, Error::InvalidSettings(_)), "{keep} {time}");
        }
    }
}
