//! Runtime automation and SSO settings stored in the encrypted ledger.
//!
//! Environment variables seed missing keys. Later writes from the admin
//! console become the live values.

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db_util::timestamp;
use crate::error::{Error, Result};
use crate::settings::{set_snapshot_timezone, DEFAULT_SNAPSHOT_TIMEZONE};

const APP_SETTINGS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

/// Keys stored in `app_settings`.
pub const KEY_OIDC_ENABLED: &str = "oidc_enabled";
pub const KEY_OIDC_PROVIDER_NAME: &str = "oidc_provider_name";
pub const KEY_REFRESH_INTERVAL_HOURS: &str = "refresh_interval_hours";
pub const KEY_SNAPSHOT_ENABLED: &str = "snapshot_enabled";
pub const KEY_SNAPSHOT_TIME: &str = "snapshot_time";
pub const KEY_SNAPSHOT_TZ: &str = "snapshot_tz";

/// When an administrator last switched the daily snapshot on.
const KEY_SNAPSHOT_ENABLED_AT: &str = "snapshot_enabled_at";

/// Identity provider entered in the settings, as JSON.
pub const KEY_OIDC_CLIENT: &str = "oidc_client";

/// Issuer that the subjects of the SSO users belong to.
const KEY_OIDC_LINKED_ISSUER: &str = "oidc_linked_issuer";

/// Longest pause between two background refreshes, in hours.
const MAX_REFRESH_HOURS: u32 = 168;
/// Longest name on the single sign-on button.
const MAX_PROVIDER_NAME_CHARS: usize = 40;

/// Effective runtime settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub oidc_enabled: bool,
    pub oidc_provider_name: String,
    pub refresh_interval_hours: u32,
    pub snapshot_enabled: bool,
    pub snapshot_time: String,
    pub snapshot_tz: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            oidc_enabled: false,
            oidc_provider_name: "SSO".to_string(),
            refresh_interval_hours: 0,
            snapshot_enabled: true,
            snapshot_time: "22:30".to_string(),
            snapshot_tz: DEFAULT_SNAPSHOT_TIMEZONE.to_string(),
        }
    }
}

/// Identity provider that an administrator entered in the settings.
///
/// It holds the client secret, so it only lives in the encrypted ledger.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OidcClientSettings {
    pub issuer_url: String,
    pub internal_issuer_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub admin_groups: Vec<String>,
    pub member_groups: Vec<String>,
    pub viewer_groups: Vec<String>,
    pub allowed_emails: Vec<String>,
}

/// Leaves the client secret out, so it cannot end up in a log.
impl std::fmt::Debug for OidcClientSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OidcClientSettings")
            .field("issuer_url", &self.issuer_url)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// Create the key-value table. Existing rows are never deleted.
pub fn ensure_app_settings_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(APP_SETTINGS_SCHEMA)?;
    Ok(())
}

/// Insert missing keys from `defaults` and return the stored settings.
///
/// Like [`save_app_settings`], this also stores the time zone where everything
/// that dates a row reads it.
pub fn load_or_seed_app_settings(conn: &Connection, defaults: &AppSettings) -> Result<AppSettings> {
    ensure_app_settings_table(conn)?;
    let tx = conn.unchecked_transaction()?;
    seed_if_absent(&tx, KEY_OIDC_ENABLED, bool_text(defaults.oidc_enabled))?;
    seed_if_absent(&tx, KEY_OIDC_PROVIDER_NAME, &defaults.oidc_provider_name)?;
    seed_if_absent(
        &tx,
        KEY_REFRESH_INTERVAL_HOURS,
        &defaults.refresh_interval_hours.to_string(),
    )?;
    seed_if_absent(
        &tx,
        KEY_SNAPSHOT_ENABLED,
        bool_text(defaults.snapshot_enabled),
    )?;
    seed_if_absent(&tx, KEY_SNAPSHOT_TIME, &defaults.snapshot_time)?;
    seed_if_absent(&tx, KEY_SNAPSHOT_TZ, &defaults.snapshot_tz)?;
    let stored = read_app_settings(&tx, defaults)?;
    set_snapshot_timezone(&tx, &stored.snapshot_tz)?;
    tx.commit()?;
    Ok(stored)
}

/// Persist validated settings, all or none of them.
pub fn save_app_settings(conn: &Connection, settings: &AppSettings) -> Result<AppSettings> {
    let validated = validate_app_settings(settings)?;
    ensure_app_settings_table(conn)?;
    let tx = conn.unchecked_transaction()?;
    upsert(&tx, KEY_OIDC_ENABLED, bool_text(validated.oidc_enabled))?;
    upsert(&tx, KEY_OIDC_PROVIDER_NAME, &validated.oidc_provider_name)?;
    upsert(
        &tx,
        KEY_REFRESH_INTERVAL_HOURS,
        &validated.refresh_interval_hours.to_string(),
    )?;
    if validated.snapshot_enabled && read_bool(&tx, KEY_SNAPSHOT_ENABLED)? == Some(false) {
        upsert(&tx, KEY_SNAPSHOT_ENABLED_AT, &timestamp())?;
    }
    upsert(
        &tx,
        KEY_SNAPSHOT_ENABLED,
        bool_text(validated.snapshot_enabled),
    )?;
    upsert(&tx, KEY_SNAPSHOT_TIME, &validated.snapshot_time)?;
    upsert(&tx, KEY_SNAPSHOT_TZ, &validated.snapshot_tz)?;
    set_snapshot_timezone(&tx, &validated.snapshot_tz)?;
    tx.commit()?;
    Ok(validated)
}

/// When the daily snapshot was switched on, or nothing if it was never off.
pub fn snapshot_enabled_at(conn: &Connection) -> Result<Option<DateTime<Utc>>> {
    ensure_app_settings_table(conn)?;
    Ok(read_text(conn, KEY_SNAPSHOT_ENABLED_AT)?.and_then(|value| value.parse().ok()))
}

/// The identity provider entered in the settings, if there is one.
pub fn load_oidc_client(conn: &Connection) -> Result<Option<OidcClientSettings>> {
    ensure_app_settings_table(conn)?;
    let Some(raw) = read_text(conn, KEY_OIDC_CLIENT)? else {
        return Ok(None);
    };
    // The text holds the client secret, so the error must not quote it.
    serde_json::from_str(&raw).map(Some).map_err(|_| {
        Error::InvalidSettings("the stored identity provider is not readable".to_string())
    })
}

/// Store the identity provider together with its switch and button name.
/// `None` removes the provider and its secret.
pub fn save_oidc_client(
    conn: &Connection,
    client: Option<&OidcClientSettings>,
    enabled: bool,
    provider_name: &str,
) -> Result<()> {
    let provider_name = validate_provider_name(provider_name)?;
    ensure_app_settings_table(conn)?;
    let tx = conn.unchecked_transaction()?;
    match client {
        Some(client) => {
            let raw = serde_json::to_string(client).map_err(|_| {
                Error::InvalidSettings("the identity provider cannot be stored".to_string())
            })?;
            upsert(&tx, KEY_OIDC_CLIENT, &raw)?;
            link_users_to_issuer(&tx, &client.issuer_url)?;
        }
        None => {
            remove(&tx, KEY_OIDC_CLIENT)?;
        }
    }
    upsert(&tx, KEY_OIDC_ENABLED, bool_text(enabled))?;
    upsert(&tx, KEY_OIDC_PROVIDER_NAME, &provider_name)?;
    tx.commit()?;
    Ok(())
}

/// Say which issuer is in use now. Returns true if it is another one than before.
///
/// A subject only means something at its own issuer. With another one, the links
/// go, and everyone is linked again at the next sign-in. Without this, a subject
/// that both providers use would open someone else's account.
///
/// The issuer stays on record when the provider is removed, so entering another
/// one afterwards still counts as a change.
pub fn link_users_to_issuer(conn: &Connection, issuer_url: &str) -> Result<bool> {
    ensure_app_settings_table(conn)?;
    let issuer = issuer_url.trim().trim_end_matches('/');
    let before = read_text(conn, KEY_OIDC_LINKED_ISSUER)?;
    if before.as_deref() == Some(issuer) {
        return Ok(false);
    }
    // Links from before this was recorded belong to the issuer in use.
    if before.is_some() {
        crate::users::unlink_sso_users(conn)?;
    }
    upsert(conn, KEY_OIDC_LINKED_ISSUER, issuer)?;
    Ok(before.is_some())
}

fn validate_provider_name(raw: &str) -> Result<String> {
    let provider = raw.trim();
    if provider.is_empty() || provider.chars().count() > MAX_PROVIDER_NAME_CHARS {
        return Err(Error::InvalidSettings(
            "OIDC provider name must be 1 to 40 characters".to_string(),
        ));
    }
    Ok(provider.to_string())
}

/// Validate ranges and formats without writing.
pub fn validate_app_settings(settings: &AppSettings) -> Result<AppSettings> {
    let provider = validate_provider_name(&settings.oidc_provider_name)?;
    if settings.refresh_interval_hours > MAX_REFRESH_HOURS {
        return Err(Error::InvalidSettings(
            "refresh interval must be between 0 and 168 hours".to_string(),
        ));
    }
    let time = parse_hhmm(&settings.snapshot_time)?;
    let tz = parse_tz(&settings.snapshot_tz)?;
    Ok(AppSettings {
        oidc_enabled: settings.oidc_enabled,
        oidc_provider_name: provider,
        refresh_interval_hours: settings.refresh_interval_hours,
        snapshot_enabled: settings.snapshot_enabled,
        snapshot_time: time,
        snapshot_tz: tz,
    })
}

fn read_app_settings(conn: &Connection, defaults: &AppSettings) -> Result<AppSettings> {
    let stored = AppSettings {
        oidc_enabled: read_bool(conn, KEY_OIDC_ENABLED)?.unwrap_or(defaults.oidc_enabled),
        oidc_provider_name: read_text(conn, KEY_OIDC_PROVIDER_NAME)?
            .unwrap_or_else(|| defaults.oidc_provider_name.clone()),
        refresh_interval_hours: read_text(conn, KEY_REFRESH_INTERVAL_HOURS)?
            .and_then(|value| value.parse().ok())
            .unwrap_or(defaults.refresh_interval_hours),
        snapshot_enabled: read_bool(conn, KEY_SNAPSHOT_ENABLED)?
            .unwrap_or(defaults.snapshot_enabled),
        snapshot_time: read_text(conn, KEY_SNAPSHOT_TIME)?
            .unwrap_or_else(|| defaults.snapshot_time.clone()),
        snapshot_tz: read_text(conn, KEY_SNAPSHOT_TZ)?
            .unwrap_or_else(|| defaults.snapshot_tz.clone()),
    };
    validate_app_settings(&stored)
}

pub(crate) fn seed_if_absent(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO app_settings (key, value) VALUES (?1, ?2)",
        params![key, value],
    )?;
    Ok(())
}

pub(crate) fn upsert(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub(crate) fn remove(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key])?;
    Ok(())
}

pub(crate) fn read_text(conn: &Connection, key: &str) -> Result<Option<String>> {
    conn.query_row(
        "SELECT value FROM app_settings WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
    .map_err(Error::from)
}

pub(crate) fn read_bool(conn: &Connection, key: &str) -> Result<Option<bool>> {
    Ok(read_text(conn, key)?.map(|value| parse_bool(&value)))
}

fn parse_bool(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub(crate) fn bool_text(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

pub(crate) fn parse_hhmm(raw: &str) -> Result<String> {
    let value = raw.trim();
    let (hour, minute) = value
        .split_once(':')
        .ok_or_else(|| Error::InvalidSettings(format!("time '{value}' must be HH:MM")))?;
    let hour: u32 = hour
        .parse()
        .map_err(|_| Error::InvalidSettings(format!("time '{value}' must be HH:MM")))?;
    let minute: u32 = minute
        .parse()
        .map_err(|_| Error::InvalidSettings(format!("time '{value}' must be HH:MM")))?;
    if hour > 23 || minute > 59 {
        return Err(Error::InvalidSettings(format!(
            "time '{value}' must be HH:MM"
        )));
    }
    Ok(format!("{hour:02}:{minute:02}"))
}

fn parse_tz(raw: &str) -> Result<String> {
    let value = raw.trim();
    value
        .parse::<chrono_tz::Tz>()
        .map(|tz| tz.name().to_string())
        .map_err(|_| Error::InvalidTimezone(value.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;

    fn defaults() -> AppSettings {
        AppSettings {
            refresh_interval_hours: 24,
            ..AppSettings::default()
        }
    }

    #[test]
    fn seeds_defaults_once_and_keeps_later_writes() {
        let conn = open_in_memory().unwrap();
        let seeded = load_or_seed_app_settings(&conn, &defaults()).unwrap();
        assert_eq!(seeded.refresh_interval_hours, 24);
        let mut next = seeded.clone();
        next.refresh_interval_hours = 6;
        next.oidc_provider_name = "Example IdP".to_string();
        save_app_settings(&conn, &next).unwrap();
        let reloaded = load_or_seed_app_settings(&conn, &defaults()).unwrap();
        assert_eq!(reloaded.refresh_interval_hours, 6);
        assert_eq!(reloaded.oidc_provider_name, "Example IdP");
    }

    #[test]
    fn the_time_zone_of_the_settings_dates_the_rows() {
        let conn = open_in_memory().unwrap();
        let zone = || crate::settings::get_snapshot_timezone(&conn).unwrap();
        let defaults = AppSettings {
            snapshot_tz: "America/New_York".to_string(),
            ..defaults()
        };
        let mut settings = load_or_seed_app_settings(&conn, &defaults).unwrap();
        assert_eq!(zone().name(), "America/New_York");
        settings.snapshot_tz = "Asia/Tokyo".to_string();
        save_app_settings(&conn, &settings).unwrap();
        assert_eq!(zone().name(), "Asia/Tokyo");

        // An unlock writes the zone of the environment first.
        set_snapshot_timezone(&conn, "America/New_York").unwrap();
        load_or_seed_app_settings(&conn, &defaults).unwrap();
        assert_eq!(zone().name(), "Asia/Tokyo");

        // Without the time zone, the other settings stay as they were too.
        conn.execute_batch(
            "CREATE TRIGGER block_zone BEFORE UPDATE ON settings
             BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
        )
        .unwrap();
        settings.refresh_interval_hours = 6;
        assert!(save_app_settings(&conn, &settings).is_err());
        conn.execute_batch("DROP TRIGGER block_zone;").unwrap();
        let stored = load_or_seed_app_settings(&conn, &defaults).unwrap();
        assert_eq!(stored.refresh_interval_hours, 24);
    }

    #[test]
    fn remembers_when_the_daily_snapshot_was_switched_on() {
        let conn = open_in_memory().unwrap();
        let mut settings = load_or_seed_app_settings(&conn, &defaults()).unwrap();
        save_app_settings(&conn, &settings).unwrap();
        settings.snapshot_enabled = false;
        save_app_settings(&conn, &settings).unwrap();
        assert_eq!(snapshot_enabled_at(&conn).unwrap(), None, "never off");

        settings.snapshot_enabled = true;
        save_app_settings(&conn, &settings).unwrap();
        let enabled_at = snapshot_enabled_at(&conn).unwrap().unwrap();
        assert!((Utc::now() - enabled_at).num_seconds() < 60);

        upsert(&conn, KEY_SNAPSHOT_ENABLED_AT, "2024-06-01T10:00:00Z").unwrap();
        save_app_settings(&conn, &settings).unwrap();
        let kept = snapshot_enabled_at(&conn).unwrap().unwrap();
        assert_eq!(kept.to_rfc3339(), "2024-06-01T10:00:00+00:00", "was on");
    }

    #[test]
    fn the_identity_provider_is_stored_and_removed_with_its_secret() {
        let conn = open_in_memory().unwrap();
        load_or_seed_app_settings(&conn, &defaults()).unwrap();
        assert_eq!(load_oidc_client(&conn).unwrap(), None);
        let client = OidcClientSettings {
            issuer_url: "https://idp.example.com".to_string(),
            client_id: "kinworth".to_string(),
            client_secret: "very-secret".to_string(),
            admin_groups: vec!["kinworth-admins".to_string()],
            ..OidcClientSettings::default()
        };
        assert!(!format!("{client:?}").contains("very-secret"));
        save_oidc_client(&conn, Some(&client), true, " Example IdP ").unwrap();
        assert_eq!(load_oidc_client(&conn).unwrap(), Some(client.clone()));
        let settings = load_or_seed_app_settings(&conn, &defaults()).unwrap();
        assert!(settings.oidc_enabled);
        assert_eq!(settings.oidc_provider_name, "Example IdP");

        assert!(save_oidc_client(&conn, None, false, "").is_err());
        assert_eq!(load_oidc_client(&conn).unwrap(), Some(client));
        save_oidc_client(&conn, None, false, "SSO").unwrap();
        assert_eq!(load_oidc_client(&conn).unwrap(), None);

        upsert(&conn, KEY_OIDC_CLIENT, "{\"clientSecret\":\"very-secret").unwrap();
        let err = load_oidc_client(&conn).unwrap_err().to_string();
        assert!(!err.contains("very-secret"), "{err}");
    }

    #[test]
    fn a_provider_from_before_the_viewer_groups_still_loads() {
        let conn = open_in_memory().unwrap();
        let stored = r#"{"issuerUrl":"https://idp.example.com","internalIssuerUrl":"",
            "clientId":"kinworth","clientSecret":"secret","adminGroups":["admins"],
            "memberGroups":["family"],"allowedEmails":[]}"#;
        ensure_app_settings_table(&conn).unwrap();
        upsert(&conn, KEY_OIDC_CLIENT, stored).unwrap();
        let client = load_oidc_client(&conn).unwrap().unwrap();
        assert_eq!(client.member_groups, ["family"]);
        assert!(client.viewer_groups.is_empty());
    }

    #[test]
    fn rejects_an_out_of_range_refresh_interval() {
        let err = validate_app_settings(&AppSettings {
            refresh_interval_hours: 200,
            ..AppSettings::default()
        })
        .unwrap_err();
        assert!(matches!(err, Error::InvalidSettings(_)));
    }
}
