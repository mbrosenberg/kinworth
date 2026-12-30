//! Checks open SSO sessions with the identity provider, so that rights revoked
//! there take effect without a new sign-in.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use kinworth_core::{AuditAction, Connection};

use crate::audit::{Changes, Event};
use crate::auth::DueSession;
use crate::config::OidcConfig;
use crate::oidc::{
    refresh_tokens, refreshed_groups, resolve_endpoints, resolve_group_role, RefreshFailure,
    ResolvedEndpoints,
};
use crate::routes::{oidc_login_enabled, redact_oidc_diagnostic, with_ledger_core, AppState};

/// The log already says that the provider rejects the client.
static CLIENT_REJECTED: AtomicBool = AtomicBool::new(false);

/// Ask the provider about every SSO session that is due at `now`, once.
///
/// It waits for the provider, so call it on the blocking pool. No lock is held
/// during a request. An answer only counts when the provider is still the same
/// afterwards, and it never brings back a session that has ended meanwhile.
///
/// While SSO is turned off, nobody is asked and no role changes. The sessions
/// then reach their time limits.
pub fn check_sso_sessions(state: &AppState, now: Instant) -> Result<(), String> {
    if !state.vault.is_unlocked() {
        return Ok(());
    }
    // The provider and the sign-ins both change under the ledger lock. Read there,
    // the refresh tokens belong to this configuration.
    let (config, due) = with_ledger_core(state, |_| {
        if !oidc_login_enabled(state) {
            return Ok((None, Vec::new()));
        }
        Ok((state.oidc_config(), state.sessions.take_due_sso(now)))
    })
    .map_err(|err| err.to_string())?;
    let Some(config) = config else {
        return Ok(());
    };
    if due.is_empty() {
        return Ok(());
    }
    let endpoints = match resolve_endpoints(&config) {
        Ok(endpoints) => endpoints,
        Err(err) => {
            log_unanswered(&err);
            return Ok(());
        }
    };
    for session in &due {
        // Signed out, or the ledger was locked, while the provider answered for another one.
        if !state.sessions.contains(&session.token) {
            continue;
        }
        let answer = ask_provider(state, &config, &endpoints, session);
        if let Err(err) = apply_answer(state, &config, session, answer, now) {
            tracing::error!("could not apply the check of an SSO session: {err}");
        }
    }
    Ok(())
}

/// Refresh the tokens of one session. Returns the groups of its person.
fn ask_provider(
    state: &AppState,
    config: &OidcConfig,
    endpoints: &ResolvedEndpoints,
    session: &DueSession,
) -> Result<Vec<String>, RefreshFailure> {
    let mut tokens = refresh_tokens(config, endpoints, &session.refresh_token)?;
    CLIENT_REJECTED.store(false, Ordering::Relaxed);
    // The old token may be used up now, whatever the rest of the answer says.
    if let Some(next) = tokens.take_refresh_token() {
        state
            .sessions
            .rotate_refresh_token(&session.refresh_token, next);
    }
    refreshed_groups(config, endpoints, &tokens, &session.subject)
}

fn apply_answer(
    state: &AppState,
    config: &OidcConfig,
    session: &DueSession,
    answer: Result<Vec<String>, RefreshFailure>,
    now: Instant,
) -> Result<(), String> {
    let event = match answer {
        Ok(groups) => apply_rules(state, config, session, &groups, now),
        Err(RefreshFailure::Refused(reason)) => end_refused(state, config, session, &reason, false),
        Err(RefreshFailure::TokenInvalid(reason)) => {
            end_refused(state, config, session, &reason, true)
        }
        Err(RefreshFailure::ClientRejected(reason)) => {
            if !CLIENT_REJECTED.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "the identity provider rejects the client, so SSO sessions cannot be checked: {}",
                    redact_oidc_diagnostic(&reason)
                );
            }
            return Ok(());
        }
        Err(RefreshFailure::Unanswered(reason)) => {
            log_unanswered(&reason);
            return Ok(());
        }
    };
    // The ledger lock is free again, as recording takes it.
    if let Some(event) = event.map_err(|err| err.to_string())? {
        event.record(state);
    }
    Ok(())
}

/// End the sessions after the provider refused a refresh token.
fn end_refused(
    state: &AppState,
    config: &OidcConfig,
    session: &DueSession,
    reason: &str,
    token_invalid: bool,
) -> kinworth_core::Result<Option<Event>> {
    with_ledger_core(state, |conn| {
        if !still_applies(state, config) {
            return Ok(None);
        }
        if !token_invalid {
            state
                .sessions
                .end_sso_of(&session.user_id, &session.subject);
        } else if !state.sessions.end_refused_sso(session) {
            return Ok(None);
        }
        Ok(Some(ended(conn, session, "refused", reason)))
    })
}

/// Whether SSO is on and still uses the provider that was asked.
fn still_applies(state: &AppState, config: &OidcConfig) -> bool {
    oidc_login_enabled(state) && state.oidc_config().as_ref() == Some(config)
}

/// Apply the rules of a sign-in to a person whom the provider has confirmed.
///
/// Unlike a sign-in, this never creates or links a user. Returns what changed.
fn apply_rules(
    state: &AppState,
    config: &OidcConfig,
    session: &DueSession,
    groups: &[String],
    now: Instant,
) -> kinworth_core::Result<Option<Event>> {
    with_ledger_core(state, |conn| {
        if !still_applies(state, config) {
            return Ok(None);
        }
        let end_all = |code, reason| {
            state
                .sessions
                .end_sso_of(&session.user_id, &session.subject);
            Ok(Some(ended(conn, session, code, reason)))
        };
        let linked = kinworth_core::find_oidc_account(conn, &session.subject, None)?
            .filter(|user| user.id == session.user_id && user.is_active);
        let Some(user) = linked else {
            return end_all("not_allowed", "the user may not use SSO any more");
        };
        let mapped = config.group_mapping_enabled();
        let mut changes = Changes::default();
        if mapped {
            let Some(role) = resolve_group_role(config, groups) else {
                return end_all("no_group", "the person is in none of the groups");
            };
            let synced = kinworth_core::sync_oidc_role(conn, &session.user_id, role)?;
            changes = Changes::of_user(&user, &synced.user);
        }
        state
            .sessions
            .confirm_sso(session, mapped.then_some(groups), now);
        Ok((!changes.is_empty()).then(|| {
            Event::new(AuditAction::UserChanged)
                .on(&user.username)
                .detail(format!("method=sso, {}", changes.into_detail()))
        }))
    })
}

/// Say that a session has ended. `code` goes to the audit log, and the words of
/// the provider only to the server log.
fn ended(conn: &Connection, session: &DueSession, code: &str, reason: &str) -> Event {
    tracing::info!(
        user_id = %session.user_id,
        reason = %redact_oidc_diagnostic(reason),
        "SSO session ended"
    );
    let event = Event::new(AuditAction::SsoSessionEnded).detail(format!("reason={code}"));
    match kinworth_core::get_user(conn, &session.user_id) {
        Ok(user) => event.on(user.username),
        // The user was deleted meanwhile.
        Err(_) => event,
    }
}

fn log_unanswered(reason: &str) {
    tracing::warn!(
        "the identity provider did not confirm an SSO session: {}",
        redact_oidc_diagnostic(reason)
    );
}
