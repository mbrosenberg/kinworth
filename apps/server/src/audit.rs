//! Audit log of the server.
//!
//! Every event is a line in the server log with the target `audit`. While the
//! ledger is open, it is stored there as well. Events from the time before wait
//! in memory until somebody unlocks it. A flood of failures is cut short in the
//! ledger, never in the server log.
//!
//! [`Event::record`] takes the ledger lock, so never call it while holding that.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::fmt::Display;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::http::HeaderMap;
use axum::response::Response;
use kinworth_core::{append_audit_events, list_audit_log, AuditAction, AuditEvent, AuditOutcome};
use serde::Deserialize;

use crate::admin::{admin_json, map_user_error};
use crate::error::ApiResult;
use crate::routes::{require_admin, with_ledger, AppState};

/// Events kept in memory while the ledger is locked. The oldest go first.
const MAX_WAITING: usize = 200;

/// Failures of the same kind that the ledger takes per [`FLOOD_WINDOW`].
///
/// The login limiter keeps wrong passwords below this. Refused requests are not
/// limited, and without this a script could fill the ledger with them.
const FLOOD_LIMIT: u32 = 10;
const FLOOD_WINDOW: Duration = Duration::from_secs(60);

const DEFAULT_PAGE: u32 = 50;

/// Name in place of a username that no user has. People type passwords into
/// that field by mistake, so the text itself is never recorded.
const UNKNOWN_ACTOR: &str = "unknown";

/// Where a request came from.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Client {
    peer: Option<IpAddr>,
    forwarded_for: Option<IpAddr>,
}

impl<S: Send + Sync> FromRequestParts<S> for Client {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Infallible> {
        Ok(Self {
            peer: parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|info| info.0.ip().to_canonical()),
            forwarded_for: forwarded_for(&parts.headers),
        })
    }
}

/// The last address in `X-Forwarded-For`, which the nearest proxy added. The
/// ones before it are whatever the client sent.
fn forwarded_for(headers: &HeaderMap) -> Option<IpAddr> {
    let last = headers.get_all("x-forwarded-for").iter().next_back()?;
    let address = last.to_str().ok()?.rsplit(',').next()?.trim();
    address.parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

/// One event on its way into the logs.
#[derive(Clone)]
pub(crate) struct Event {
    event: AuditEvent,
    ledger_target: Option<String>,
}

impl Event {
    /// Something that worked.
    pub(crate) fn new(action: AuditAction) -> Self {
        Self {
            event: AuditEvent::new(action, AuditOutcome::Success),
            ledger_target: None,
        }
    }

    /// Something that was refused or did not work.
    pub(crate) fn failed(action: AuditAction) -> Self {
        Self {
            event: AuditEvent::new(action, AuditOutcome::Failure),
            ledger_target: None,
        }
    }

    pub(crate) fn via(mut self, client: Client) -> Self {
        self.event.client = client.peer.map(|ip| ip.to_string());
        self.event.forwarded_for = client.forwarded_for.map(|ip| ip.to_string());
        self
    }

    /// The signed-in user who did it.
    pub(crate) fn by(mut self, user: &kinworth_core::User) -> Self {
        self.event.actor_id = Some(user.id.clone());
        self.event.actor = Some(user.username.clone());
        self
    }

    /// Someone who did not prove who they are. `username` must be the name of
    /// an existing user.
    pub(crate) fn by_claimed(mut self, username: Option<String>) -> Self {
        self.event.actor = Some(username.unwrap_or_else(|| UNKNOWN_ACTOR.to_string()));
        self
    }

    pub(crate) fn on(mut self, target: impl Into<String>) -> Self {
        self.event.target = Some(target.into());
        self
    }

    /// A name from the ledger, for example of an account. It stays in the
    /// ledger, as the server log is not encrypted.
    pub(crate) fn on_ledger_item(mut self, name: impl Into<String>) -> Self {
        self.ledger_target = Some(name.into());
        self
    }

    /// Only codes, counts, and field names. No secrets and no email addresses.
    pub(crate) fn detail(mut self, detail: impl Into<String>) -> Self {
        self.event.detail = Some(detail.into());
        self
    }

    /// Write the event to the server log and to the ledger.
    ///
    /// Neither can fail the action that is recorded.
    pub(crate) fn record(mut self, state: &AppState) {
        write_log_line(&self.event);
        if self.ledger_target.is_some() {
            self.event.target = self.ledger_target;
        }
        if state.audit.take(self.event, Instant::now()) {
            store_waiting(state);
        }
    }
}

fn write_log_line(event: &AuditEvent) {
    tracing::info!(
        target: "audit",
        action = event.action.as_str(),
        outcome = event.outcome.as_str(),
        actor = event.actor.as_deref(),
        actor_id = event.actor_id.as_deref(),
        target = event.target.as_deref(),
        client = event.client.as_deref(),
        forwarded_for = event.forwarded_for.as_deref(),
        detail = event.detail.as_deref(),
        "audit event"
    );
}

/// Move the waiting events into the ledger, if it is open.
pub(crate) fn store_waiting(state: &AppState) {
    let Ok(ledger) = state.vault.ledger() else {
        return;
    };
    let Ok(conn) = ledger.lock() else {
        tracing::error!("could not write the audit log: the ledger lock is poisoned");
        return;
    };
    if let Err(err) = state.audit.store(&conn) {
        tracing::error!("could not write the audit log: {err}");
    }
}

/// Events that are not in the ledger yet, and the flood protection.
#[derive(Default)]
pub struct AuditTrail {
    waiting: Mutex<VecDeque<AuditEvent>>,
    floods: Mutex<HashMap<FailureKind, Flood>>,
}

/// Action, actor, and detail. All of them come from the server or from its
/// users, so a client cannot make up new kinds.
type FailureKind = (&'static str, Option<String>, Option<String>);

/// The failures of one kind since the first one of a window.
struct Flood {
    since: Instant,
    count: u32,
    /// The last failure over the limit. It is stored when the window ends.
    last: Option<AuditEvent>,
}

impl Flood {
    /// The last failure that was held back, with the number of the others.
    fn into_summary(self) -> Option<AuditEvent> {
        let mut last = self.last?;
        let skipped = self.count.saturating_sub(FLOOD_LIMIT + 1);
        if skipped > 0 {
            let detail = last.detail.unwrap_or_default();
            last.detail = Some(format!("{detail}, skipped={skipped}"));
        }
        Some(last)
    }
}

impl AuditTrail {
    /// Queue an event for the ledger, unless it is part of a flood. Returns
    /// whether there is something new to store.
    fn take(&self, event: AuditEvent, now: Instant) -> bool {
        let ended = self.end_floods(now);
        let admitted = event.outcome == AuditOutcome::Success || self.admit(&event, now);
        if admitted {
            self.push(event);
        }
        ended || admitted
    }

    fn admit(&self, event: &AuditEvent, now: Instant) -> bool {
        let kind = (
            event.action.as_str(),
            event.actor.clone(),
            event.detail.clone(),
        );
        let mut floods = lock(&self.floods);
        let flood = floods.entry(kind).or_insert(Flood {
            since: now,
            count: 0,
            last: None,
        });
        flood.count = flood.count.saturating_add(1);
        let admitted = flood.count <= FLOOD_LIMIT;
        if !admitted {
            flood.last = Some(event.clone());
        }
        admitted
    }

    /// Queue the summary of every flood whose window is over. Returns whether
    /// there was one.
    fn end_floods(&self, now: Instant) -> bool {
        let over = |flood: &Flood| now.saturating_duration_since(flood.since) >= FLOOD_WINDOW;
        let mut summaries: Vec<_> = lock(&self.floods)
            .extract_if(|_, flood| over(flood))
            .filter_map(|(_, flood)| flood.into_summary())
            .collect();
        summaries.sort_by(|a, b| a.at.cmp(&b.at));
        let ended = !summaries.is_empty();
        summaries.into_iter().for_each(|event| self.push(event));
        ended
    }

    fn push(&self, event: AuditEvent) {
        let mut waiting = lock(&self.waiting);
        if waiting.len() == MAX_WAITING {
            waiting.pop_front();
        }
        waiting.push_back(event);
    }

    /// After an error the events stay here for the next try.
    fn store(&self, conn: &kinworth_core::Connection) -> kinworth_core::Result<()> {
        let mut waiting = lock(&self.waiting);
        if waiting.is_empty() {
            return Ok(());
        }
        append_audit_events(conn, waiting.iter())?;
        waiting.clear();
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a change did, as the detail of its event.
#[derive(Default)]
pub(crate) struct Changes(Vec<String>);

impl Changes {
    /// A field together with both values. Only for values that may be read by
    /// everyone who sees the server log.
    pub(crate) fn value<T: PartialEq + Display>(&mut self, name: &str, before: T, after: T) {
        if before != after {
            self.0.push(format!("{name}={before}->{after}"));
        }
    }

    /// Only the name of a field.
    pub(crate) fn field<T: PartialEq>(&mut self, name: &str, before: T, after: T) {
        if before != after {
            self.0.push(name.to_string());
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn into_detail(self) -> String {
        self.0.join(", ")
    }

    pub(crate) fn of_user(before: &kinworth_core::User, after: &kinworth_core::User) -> Self {
        let mut changes = Self::default();
        changes.value("role", &before.role, &after.role);
        changes.value("auth_mode", &before.auth_mode, &after.auth_mode);
        changes.value("active", before.is_active, after.is_active);
        changes.value("break_glass", before.is_break_glass, after.is_break_glass);
        changes.field("display_name", &before.display_name, &after.display_name);
        changes.field("sso_subject", &before.oidc_subject, &after.oidc_subject);
        changes.field("sso_email", &before.oidc_email, &after.oidc_email);
        changes
    }
}

/// Role and sign-in method of a new user, as the detail of its event.
pub(crate) fn user_summary(user: &kinworth_core::User) -> String {
    format!("role={}, auth_mode={}", user.role, user.auth_mode)
}

#[derive(Debug, Deserialize)]
pub(crate) struct AuditQuery {
    before: Option<i64>,
    limit: Option<u32>,
}

/// Newest entries first. `before` continues after the last page.
pub(crate) async fn list_admin_audit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    if state.audit.end_floods(Instant::now()) {
        store_waiting(&state);
    }
    let limit = query.limit.unwrap_or(DEFAULT_PAGE);
    let page = with_ledger(&state, |conn| {
        list_audit_log(conn, query.before, limit).map_err(map_user_error)
    })?;
    Ok(admin_json(page))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(detail: &str) -> AuditEvent {
        Event::failed(AuditAction::SignIn).detail(detail).event
    }

    fn waiting_details(trail: &AuditTrail) -> Vec<String> {
        lock(&trail.waiting)
            .iter()
            .filter_map(|event| event.detail.clone())
            .collect()
    }

    #[test]
    fn a_flood_is_cut_off_and_counted_when_its_window_ends() {
        let trail = AuditTrail::default();
        let start = Instant::now();
        for _ in 0..FLOOD_LIMIT {
            assert!(trail.take(refused("sso"), start));
        }
        for _ in 0..4 {
            assert!(!trail.take(refused("sso"), start));
        }
        // Another kind of failure still comes through.
        assert!(trail.take(refused("password"), start));
        assert!(!trail.end_floods(start));
        // The count does not wait for another failure of this kind.
        assert!(trail.end_floods(start + FLOOD_WINDOW));
        let waiting = waiting_details(&trail);
        assert_eq!(waiting.len(), FLOOD_LIMIT as usize + 2);
        assert_eq!(waiting.last().unwrap(), "sso, skipped=3");
        assert!(lock(&trail.floods).is_empty());
        assert!(!trail.end_floods(start + FLOOD_WINDOW));
        assert!(trail.take(refused("sso"), start + FLOOD_WINDOW));
    }

    #[test]
    fn successes_are_never_held_back() {
        let trail = AuditTrail::default();
        let now = Instant::now();
        for _ in 0..FLOOD_LIMIT * 2 {
            assert!(trail.take(Event::new(AuditAction::SignIn).event, now));
        }
    }

    #[test]
    fn the_queue_is_bounded_and_keeps_the_newest() {
        let trail = AuditTrail::default();
        for n in 0..=MAX_WAITING {
            trail.push(refused(&n.to_string()));
        }
        let waiting = lock(&trail.waiting);
        assert_eq!(waiting.len(), MAX_WAITING);
        assert_eq!(waiting[0].detail.as_deref(), Some("1"));
    }

    #[test]
    fn only_the_address_from_the_nearest_proxy_counts() {
        let read = |values: &[&str]| {
            let mut headers = HeaderMap::new();
            for value in values {
                headers.append("x-forwarded-for", value.parse().unwrap());
            }
            forwarded_for(&headers).map(|ip| ip.to_string())
        };
        assert_eq!(read(&[]), None);
        assert_eq!(
            read(&["203.0.113.9, 198.51.100.7"]).unwrap(),
            "198.51.100.7"
        );
        assert_eq!(
            read(&["203.0.113.9", "2001:db8::1"]).unwrap(),
            "2001:db8::1"
        );
        assert_eq!(read(&["203.0.113.9, <script>"]), None);
    }

    #[test]
    fn changes_name_fields_and_only_harmless_values() {
        let mut changes = Changes::default();
        changes.value("role", "member", "admin");
        changes.value("active", true, true);
        changes.field("sso_email", "a@example.com", "b@example.com");
        assert_eq!(changes.into_detail(), "role=member->admin, sso_email");
    }
}
