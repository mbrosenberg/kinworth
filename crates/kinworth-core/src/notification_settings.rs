//! Receiver of the notifications, stored in the encrypted ledger.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::app_settings::{ensure_app_settings_table, read_text, remove, upsert};
use crate::error::{Error, Result};

const KEY_NOTIFICATIONS: &str = "notifications";
const KEY_NOTIFICATION_LOG: &str = "notification_log";

/// What the receiver understands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationKind {
    #[default]
    Ntfy,
    Webhook,
}

/// Where the server reports problems.
///
/// Whoever knows the address can often write to it, and the token is a secret.
/// So both only live in the encrypted ledger.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    pub enabled: bool,
    pub kind: NotificationKind,
    pub address: String,
    /// Empty when the receiver needs none.
    pub token: String,
}

/// Leaves the address and the token out, so they cannot end up in a log.
impl std::fmt::Debug for NotificationSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotificationSettings")
            .field("enabled", &self.enabled)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// The receiver entered in the settings, if there is one.
pub fn load_notification_settings(conn: &Connection) -> Result<Option<NotificationSettings>> {
    ensure_app_settings_table(conn)?;
    let Some(raw) = read_text(conn, KEY_NOTIFICATIONS)? else {
        return Ok(None);
    };
    // The text holds the token, so the error must not quote it.
    serde_json::from_str(&raw).map(Some).map_err(|_| {
        Error::InvalidSettings("the stored notification settings are not readable".to_string())
    })
}

/// Store the receiver. `None` removes it together with its token.
pub fn save_notification_settings(
    conn: &Connection,
    settings: Option<&NotificationSettings>,
) -> Result<()> {
    ensure_app_settings_table(conn)?;
    let Some(settings) = settings else {
        return remove(conn, KEY_NOTIFICATIONS);
    };
    let raw = serde_json::to_string(settings).map_err(|_| {
        Error::InvalidSettings("the notification settings cannot be stored".to_string())
    })?;
    upsert(conn, KEY_NOTIFICATIONS, &raw)
}

/// Which problems were reported, as JSON that the server writes and reads.
pub fn load_notification_log(conn: &Connection) -> Result<Option<String>> {
    ensure_app_settings_table(conn)?;
    read_text(conn, KEY_NOTIFICATION_LOG)
}

pub fn save_notification_log(conn: &Connection, log: &str) -> Result<()> {
    ensure_app_settings_table(conn)?;
    upsert(conn, KEY_NOTIFICATION_LOG, log)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;

    #[test]
    fn the_receiver_is_stored_and_removed_with_its_token() {
        let conn = open_in_memory().unwrap();
        assert_eq!(load_notification_settings(&conn).unwrap(), None);
        let settings = NotificationSettings {
            enabled: true,
            kind: NotificationKind::Webhook,
            address: "https://hooks.example.com/private-path".to_string(),
            token: "very-secret".to_string(),
        };
        let shown = format!("{settings:?}");
        assert!(!shown.contains("very-secret") && !shown.contains("private-path"));
        save_notification_settings(&conn, Some(&settings)).unwrap();
        assert_eq!(load_notification_settings(&conn).unwrap(), Some(settings));

        upsert(&conn, KEY_NOTIFICATIONS, "{\"token\":\"very-secret").unwrap();
        let err = load_notification_settings(&conn).unwrap_err().to_string();
        assert!(!err.contains("very-secret"), "{err}");

        save_notification_settings(&conn, None).unwrap();
        assert_eq!(load_notification_settings(&conn).unwrap(), None);
    }
}
