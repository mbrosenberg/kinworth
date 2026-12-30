//! Audit log of security-relevant events, stored in the encrypted ledger.
//!
//! An event names who did what, never a secret, an amount, or an email address.

use chrono::{Duration, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;

use crate::db_util::{format_timestamp, timestamp};
use crate::error::{Error, Result};

const AUDIT_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS audit_log (
    id INTEGER PRIMARY KEY,
    at TEXT NOT NULL,
    actor_id TEXT,
    actor TEXT,
    action TEXT NOT NULL,
    outcome TEXT NOT NULL,
    target TEXT,
    client TEXT,
    forwarded_for TEXT,
    detail TEXT
);
CREATE INDEX IF NOT EXISTS idx_audit_log_kind ON audit_log (action, outcome, actor);
";

/// Longest page of [`list_audit_log`].
pub const AUDIT_PAGE_MAX: u32 = 200;

/// Days an entry is kept.
const MAX_AGE_DAYS: i64 = 365;
/// Most entries with the same action, outcome, and actor. A flood pushes out
/// only its own kind, never the traces of something else.
const MAX_ROWS_PER_KIND: u32 = 500;
/// Most entries that are kept, so the log cannot fill the disk. It is far above
/// what one person can cause with every kind of event.
const MAX_ROWS: u32 = 20_000;
/// Longest target or detail text, in characters.
const MAX_TEXT_CHARS: usize = 200;

/// What happened. The codes are stored and forwarded, so they never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditAction {
    SetupCompleted,
    SignIn,
    SignInBlocked,
    SignOut,
    LedgerUnlocked,
    LedgerLocked,
    PasswordChanged,
    PasswordReset,
    RecoveryKeyUsed,
    UserCreated,
    UserChanged,
    UserDeleted,
    SsoSessionEnded,
    SsoProviderSaved,
    SsoProviderRemoved,
    SettingsChanged,
    OpenBaoEnabled,
    OpenBaoDisabled,
    BackupCreated,
    BackupDownloaded,
    DataExported,
    StatementImported,
    HistoryImported,
    AccountDeleted,
}

impl AuditAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SetupCompleted => "setup_completed",
            Self::SignIn => "sign_in",
            Self::SignInBlocked => "sign_in_blocked",
            Self::SignOut => "sign_out",
            Self::LedgerUnlocked => "ledger_unlocked",
            Self::LedgerLocked => "ledger_locked",
            Self::PasswordChanged => "password_changed",
            Self::PasswordReset => "password_reset",
            Self::RecoveryKeyUsed => "recovery_key_used",
            Self::UserCreated => "user_created",
            Self::UserChanged => "user_changed",
            Self::UserDeleted => "user_deleted",
            Self::SsoSessionEnded => "sso_session_ended",
            Self::SsoProviderSaved => "sso_provider_saved",
            Self::SsoProviderRemoved => "sso_provider_removed",
            Self::SettingsChanged => "settings_changed",
            Self::OpenBaoEnabled => "openbao_enabled",
            Self::OpenBaoDisabled => "openbao_disabled",
            Self::BackupCreated => "backup_created",
            Self::BackupDownloaded => "backup_downloaded",
            Self::DataExported => "data_exported",
            Self::StatementImported => "statement_imported",
            Self::HistoryImported => "history_imported",
            Self::AccountDeleted => "account_deleted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditOutcome {
    Success,
    Failure,
}

impl AuditOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Failure => "failure",
        }
    }
}

/// One event to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    /// UTC time as RFC 3339.
    pub at: String,
    /// Signed-in user. Empty for a failed sign-in and for the server itself.
    pub actor_id: Option<String>,
    /// Username at that time. Empty when the server acted by itself.
    pub actor: Option<String>,
    pub action: AuditAction,
    pub outcome: AuditOutcome,
    pub target: Option<String>,
    /// Address of the connection, which is the proxy if there is one.
    pub client: Option<String>,
    /// Address that the proxy reported. Without a proxy, the client can forge it.
    pub forwarded_for: Option<String>,
    pub detail: Option<String>,
}

impl AuditEvent {
    /// An event that happens now.
    pub fn new(action: AuditAction, outcome: AuditOutcome) -> Self {
        Self {
            at: timestamp(),
            actor_id: None,
            actor: None,
            action,
            outcome,
            target: None,
            client: None,
            forwarded_for: None,
            detail: None,
        }
    }
}

/// One stored event. The codes are plain text, so a log that a newer version
/// wrote stays readable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    pub at: String,
    pub actor_id: Option<String>,
    pub actor: Option<String>,
    pub action: String,
    pub outcome: String,
    pub target: Option<String>,
    pub client: Option<String>,
    pub forwarded_for: Option<String>,
    pub detail: Option<String>,
}

/// Entries from new to old.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditPage {
    pub entries: Vec<AuditEntry>,
    /// Pass this as `before` to get the next page. Empty on the last one.
    pub next_before: Option<i64>,
}

fn ensure_audit_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(AUDIT_SCHEMA)?;
    Ok(())
}

/// Store events in their order and drop old entries. Either all are stored or none.
pub fn append_audit_events<'a>(
    conn: &Connection,
    events: impl IntoIterator<Item = &'a AuditEvent>,
) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    ensure_audit_table(&tx)?;
    for event in events {
        tx.execute(
            "INSERT INTO audit_log
                 (at, actor_id, actor, action, outcome, target, client, forwarded_for, detail)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                event.at,
                event.actor_id,
                event.actor,
                event.action.as_str(),
                event.outcome.as_str(),
                event.target.as_deref().map(clip),
                event.client,
                event.forwarded_for,
                event.detail.as_deref().map(clip),
            ],
        )?;
        prune_kind(&tx, event)?;
    }
    prune(&tx, MAX_ROWS)?;
    tx.commit()?;
    Ok(())
}

/// Read up to `limit` entries that are older than `before`, newest first.
pub fn list_audit_log(conn: &Connection, before: Option<i64>, limit: u32) -> Result<AuditPage> {
    ensure_audit_table(conn)?;
    let limit = limit.clamp(1, AUDIT_PAGE_MAX) as usize;
    let mut stmt = conn.prepare(
        "SELECT id, at, actor_id, actor, action, outcome, target, client, forwarded_for, detail
         FROM audit_log
         WHERE id < ?1
         ORDER BY id DESC
         LIMIT ?2",
    )?;
    // One more than asked for tells whether there is another page.
    let rows = stmt.query_map(
        params![before.unwrap_or(i64::MAX), limit as i64 + 1],
        |row| {
            Ok(AuditEntry {
                id: row.get(0)?,
                at: row.get(1)?,
                actor_id: row.get(2)?,
                actor: row.get(3)?,
                action: row.get(4)?,
                outcome: row.get(5)?,
                target: row.get(6)?,
                client: row.get(7)?,
                forwarded_for: row.get(8)?,
                detail: row.get(9)?,
            })
        },
    )?;
    let mut entries = rows
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Error::from)?;
    let more = entries.len() > limit;
    entries.truncate(limit);
    Ok(AuditPage {
        next_before: entries.last().filter(|_| more).map(|entry| entry.id),
        entries,
    })
}

/// Drop the oldest entries of the same kind as `event`.
fn prune_kind(conn: &Connection, event: &AuditEvent) -> Result<()> {
    conn.execute(
        "DELETE FROM audit_log
         WHERE action = ?1 AND outcome = ?2 AND actor IS ?3 AND id <= (
             SELECT id FROM audit_log
             WHERE action = ?1 AND outcome = ?2 AND actor IS ?3
             ORDER BY id DESC LIMIT 1 OFFSET ?4)",
        params![
            event.action.as_str(),
            event.outcome.as_str(),
            event.actor,
            MAX_ROWS_PER_KIND
        ],
    )?;
    Ok(())
}

fn prune(conn: &Connection, max_rows: u32) -> Result<()> {
    let oldest = format_timestamp(Utc::now() - Duration::days(MAX_AGE_DAYS));
    conn.execute("DELETE FROM audit_log WHERE at < ?1", params![oldest])?;
    conn.execute(
        "DELETE FROM audit_log WHERE id <= (
             SELECT id FROM audit_log ORDER BY id DESC LIMIT 1 OFFSET ?1)",
        params![max_rows],
    )?;
    Ok(())
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_TEXT_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;

    fn event(actor_id: Option<&str>, detail: &str) -> AuditEvent {
        AuditEvent {
            actor_id: actor_id.map(str::to_string),
            detail: Some(detail.to_string()),
            ..AuditEvent::new(AuditAction::SignIn, AuditOutcome::Success)
        }
    }

    fn details(conn: &Connection) -> Vec<String> {
        list_audit_log(conn, None, AUDIT_PAGE_MAX)
            .unwrap()
            .entries
            .into_iter()
            .filter_map(|entry| entry.detail)
            .collect()
    }

    #[test]
    fn pages_run_from_new_to_old_without_gaps() {
        let conn = open_in_memory().unwrap();
        assert!(list_audit_log(&conn, None, 10).unwrap().entries.is_empty());
        let events: Vec<_> = (1..=5).map(|n| event(None, &n.to_string())).collect();
        append_audit_events(&conn, &events).unwrap();
        let first = list_audit_log(&conn, None, 2).unwrap();
        assert_eq!(first.entries[0].detail.as_deref(), Some("5"));
        assert_eq!(first.entries[0].action, "sign_in");
        // An entry that arrives in between does not shift the next page.
        append_audit_events(&conn, [&event(None, "6")]).unwrap();
        let second = list_audit_log(&conn, first.next_before, 2).unwrap();
        assert_eq!(second.entries[0].detail.as_deref(), Some("3"));
        let last = list_audit_log(&conn, second.next_before, 2).unwrap();
        assert_eq!(last.entries.len(), 1);
        assert_eq!(last.next_before, None);
    }

    #[test]
    fn a_page_never_exceeds_the_limit() {
        let conn = open_in_memory().unwrap();
        let events: Vec<_> = (0..201).map(|_| event(None, "x")).collect();
        append_audit_events(&conn, &events).unwrap();
        let page = list_audit_log(&conn, None, u32::MAX).unwrap();
        assert_eq!(page.entries.len(), AUDIT_PAGE_MAX as usize);
        assert!(page.next_before.is_some());
        assert_eq!(list_audit_log(&conn, None, 0).unwrap().entries.len(), 1);
    }

    #[test]
    fn old_entries_go_with_the_next_append() {
        let conn = open_in_memory().unwrap();
        let days_ago = |days: i64| AuditEvent {
            at: format_timestamp(Utc::now() - Duration::days(days)),
            ..event(None, &days.to_string())
        };
        append_audit_events(&conn, &[days_ago(400), days_ago(360)]).unwrap();
        append_audit_events(&conn, [&event(None, "0")]).unwrap();
        assert_eq!(details(&conn), ["0", "360"]);
    }

    #[test]
    fn a_flood_pushes_out_only_its_own_kind() {
        let conn = open_in_memory().unwrap();
        let by = |actor: Option<&str>, action, outcome| AuditEvent {
            actor: actor.map(str::to_string),
            ..AuditEvent::new(action, outcome)
        };
        let success = |actor, action| by(actor, action, AuditOutcome::Success);
        let kept = [
            success(Some("admin"), AuditAction::BackupDownloaded),
            success(Some("admin"), AuditAction::HistoryImported),
            success(Some("member"), AuditAction::SignIn),
            // Changes by the identity provider and an unlock by the server.
            success(None, AuditAction::UserChanged),
            success(None, AuditAction::LedgerUnlocked),
            by(Some("admin"), AuditAction::SignIn, AuditOutcome::Failure),
        ];
        append_audit_events(&conn, &kept).unwrap();
        let floods = [
            success(Some("member"), AuditAction::HistoryImported),
            by(Some("unknown"), AuditAction::SignIn, AuditOutcome::Failure),
            by(None, AuditAction::LedgerUnlocked, AuditOutcome::Failure),
        ];
        for flood in &floods {
            let events = std::iter::repeat_n(flood, MAX_ROWS_PER_KIND as usize + 20);
            append_audit_events(&conn, events).unwrap();
        }
        let rows = |filter: &str| -> u32 {
            let sql = format!("SELECT count(*) FROM audit_log WHERE {filter}");
            conn.query_row(&sql, [], |row| row.get(0)).unwrap()
        };
        assert_eq!(rows(&format!("id <= {}", kept.len())), kept.len() as u32);
        assert_eq!(
            rows("true"),
            kept.len() as u32 + floods.len() as u32 * MAX_ROWS_PER_KIND
        );
    }

    #[test]
    fn the_total_is_bounded() {
        let conn = open_in_memory().unwrap();
        let events: Vec<_> = (1..=6).map(|n| event(None, &n.to_string())).collect();
        append_audit_events(&conn, &events).unwrap();
        prune(&conn, 2).unwrap();
        assert_eq!(details(&conn), ["6", "5"]);
    }

    #[test]
    fn long_texts_are_clipped() {
        let conn = open_in_memory().unwrap();
        append_audit_events(&conn, [&event(None, &"ü".repeat(500))]).unwrap();
        assert_eq!(details(&conn)[0].chars().count(), MAX_TEXT_CHARS);
    }
}
