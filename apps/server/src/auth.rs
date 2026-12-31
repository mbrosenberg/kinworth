//! Optional home-network login with an HttpOnly session cookie.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::http::{header, HeaderMap, HeaderValue};
use rand::Rng;
use serde::Deserialize;

pub const SESSION_COOKIE: &str = "kinworth_session";

/// Session lifetime. SSO sessions can end earlier, see [`SSO_UNCONFIRMED_TTL`]
/// and [`SSO_UNCHECKED_TTL`]. Expired tokens are pruned on the next read or write.
pub const SESSION_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// How often the identity provider is asked about an SSO session.
pub const SSO_CHECK_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// How long an SSO session goes on while the provider cannot confirm it.
pub const SSO_UNCONFIRMED_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// Lifetime of an SSO session without a refresh token, which nobody can check.
pub const SSO_UNCHECKED_TTL: Duration = Duration::from_secs(12 * 60 * 60);

/// Failed login attempts allowed inside [`LOGIN_WINDOW`] before lockout.
pub const LOGIN_MAX_FAILURES: u32 = 5;
/// Sliding window used to count failed login attempts.
pub const LOGIN_WINDOW: Duration = Duration::from_secs(15 * 60);
/// How long login stays blocked after too many failures.
pub const LOGIN_LOCKOUT: Duration = Duration::from_secs(15 * 60);

/// Refresh token of the identity provider. `Debug` leaves the value out.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct RefreshToken(String);

impl RefreshToken {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for RefreshToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RefreshToken([redacted])")
    }
}

/// What a sign-in at the identity provider leaves behind for its session.
#[derive(Debug, Clone)]
pub struct SsoSignIn {
    pub subject: String,
    /// Groups the provider named for this person.
    pub groups: Vec<String>,
    pub refresh_token: Option<RefreshToken>,
    /// The provider keeps only the latest refresh token of a person, so the ones
    /// of older sessions no longer work.
    pub replaces_older_tokens: bool,
}

/// What is needed to ask the provider again. It only lives in memory.
#[derive(Debug, Clone)]
struct SsoLink {
    subject: String,
    groups: Vec<String>,
    refresh_token: Option<RefreshToken>,
    /// A later sign-in has used up the refresh token. The checks of that session
    /// then count for this one too.
    follows: bool,
    /// Last sign-in or check in which the provider confirmed the person.
    confirmed_at: Instant,
    /// Last check, with or without an answer.
    checked_at: Instant,
}

/// One signed-in browser session.
#[derive(Debug, Clone)]
pub struct SessionRecord {
    issued_at: Instant,
    /// Authenticated user id. Empty in insecure test mode.
    pub user_id: String,
    /// Only set for a session that was opened through SSO.
    sso: Option<SsoLink>,
}

impl SessionRecord {
    /// The SSO part, if the session belongs to this person at the provider.
    fn sso_of(&mut self, user_id: &str, subject: &str) -> Option<&mut SsoLink> {
        self.sso
            .as_mut()
            .filter(|sso| self.user_id == user_id && sso.subject == subject)
    }

    fn expired(&self, ttl: Duration, now: Instant) -> bool {
        let unconfirmed = self.sso.as_ref().is_some_and(|sso| {
            let limit = if sso.follows || sso.refresh_token.is_some() {
                SSO_UNCONFIRMED_TTL
            } else {
                SSO_UNCHECKED_TTL
            };
            now.saturating_duration_since(sso.confirmed_at) >= limit
        });
        unconfirmed || now.saturating_duration_since(self.issued_at) >= ttl
    }
}

/// An SSO session that the provider has to confirm now.
pub struct DueSession {
    /// Session token, as in the cookie.
    pub token: String,
    pub user_id: String,
    pub subject: String,
    pub refresh_token: RefreshToken,
}

/// In-memory session tokens. Restarting the process signs everyone out.
#[derive(Debug)]
pub struct SessionStore {
    tokens: Mutex<HashMap<String, SessionRecord>>,
    /// How often sessions were revoked. It only changes under the `tokens` lock.
    revocations: AtomicU64,
    ttl: Duration,
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::with_ttl(SESSION_TTL)
    }
}

impl SessionStore {
    pub fn with_ttl(ttl: Duration) -> Self {
        Self {
            tokens: Mutex::new(HashMap::new()),
            revocations: AtomicU64::new(0),
            ttl,
        }
    }

    /// How often sessions of a user, or of everyone, were revoked.
    ///
    /// Read it before checking a password, and pass it to
    /// [`Self::issue_if_unchanged`] afterwards.
    pub fn revocations(&self) -> u64 {
        self.revocations.load(Ordering::SeqCst)
    }

    /// Issue a session bound to `user_id`, unless sessions were revoked since
    /// `seen` was read. The password may then be an old one.
    pub fn issue_if_unchanged(&self, user_id: &str, seen: u64) -> Option<String> {
        let mut tokens = self.tokens.lock().ok()?;
        (self.revocations() == seen).then(|| self.insert(&mut tokens, user_id, None))
    }

    /// Issue a session for a user whom the identity provider has just confirmed.
    ///
    /// Where that has used up the tokens of older sessions, those follow the checks
    /// of this one from now on.
    pub fn issue_sso(&self, user_id: &str, sign_in: SsoSignIn) -> String {
        let now = Instant::now();
        let mut tokens = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        if sign_in.replaces_older_tokens && sign_in.refresh_token.is_some() {
            for record in tokens.values_mut() {
                if let Some(sso) = record.sso_of(user_id, &sign_in.subject) {
                    sso.follows = sso.follows || sso.refresh_token.take().is_some();
                    if !sso.follows {
                        continue;
                    }
                    sso.confirmed_at = now;
                    sso.groups.clone_from(&sign_in.groups);
                }
            }
        }
        let sso = SsoLink {
            subject: sign_in.subject,
            groups: sign_in.groups,
            refresh_token: sign_in.refresh_token,
            follows: false,
            confirmed_at: now,
            checked_at: now,
        };
        self.insert(&mut tokens, user_id, Some(sso))
    }

    fn insert(
        &self,
        tokens: &mut HashMap<String, SessionRecord>,
        user_id: &str,
        sso: Option<SsoLink>,
    ) -> String {
        let mut bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        let token = hex::encode(bytes);
        prune_sessions(tokens, self.ttl, Instant::now());
        tokens.insert(
            token.clone(),
            SessionRecord {
                issued_at: Instant::now(),
                user_id: user_id.to_string(),
                sso,
            },
        );
        token
    }

    pub fn contains(&self, token: &str) -> bool {
        self.user_id(token).is_some()
    }

    /// User id stored with `token`, if the session is still valid.
    pub fn user_id(&self, token: &str) -> Option<String> {
        let Ok(mut tokens) = self.tokens.lock() else {
            return None;
        };
        prune_sessions(&mut tokens, self.ttl, Instant::now());
        tokens.get(token).map(|record| record.user_id.clone())
    }

    /// Take the SSO sessions whose last check is [`SSO_CHECK_INTERVAL`] ago.
    ///
    /// Each counts as checked from now on, so no second run sends the same
    /// refresh token at the same time.
    pub fn take_due_sso(&self, now: Instant) -> Vec<DueSession> {
        let Ok(mut tokens) = self.tokens.lock() else {
            return Vec::new();
        };
        prune_sessions(&mut tokens, self.ttl, now);
        tokens
            .iter_mut()
            .filter_map(|(token, record)| {
                let sso = record.sso.as_mut()?;
                let refresh_token = sso.refresh_token.clone()?;
                if now.saturating_duration_since(sso.checked_at) < SSO_CHECK_INTERVAL {
                    return None;
                }
                sso.checked_at = now;
                Some(DueSession {
                    token: token.clone(),
                    user_id: record.user_id.clone(),
                    subject: sso.subject.clone(),
                    refresh_token,
                })
            })
            .collect()
    }

    /// Store the refresh token that replaces `used`, in the session that holds it
    /// now. If none does any more, nothing changes.
    pub fn rotate_refresh_token(&self, used: &RefreshToken, next: RefreshToken) {
        if let Ok(mut tokens) = self.tokens.lock() {
            let holder = tokens
                .values_mut()
                .filter_map(|record| record.sso.as_mut())
                .find(|sso| sso.refresh_token.as_ref() == Some(used));
            if let Some(sso) = holder {
                sso.refresh_token = Some(next);
            }
        }
    }

    /// Forget the refresh token of a session that belongs to another provider than
    /// the one in use now. Nobody can check it any more.
    pub fn forget_refresh_token(&self, token: &str) {
        self.with_sso(token, |sso| {
            sso.refresh_token = None;
            sso.follows = false;
        });
    }

    /// Note that the provider has confirmed the person behind an SSO session, and
    /// their groups if these decide. It also counts for the sessions that follow
    /// this one.
    pub fn confirm_sso(&self, session: &DueSession, groups: Option<&[String]>, now: Instant) {
        let Ok(mut tokens) = self.tokens.lock() else {
            return;
        };
        if !tokens.contains_key(&session.token) {
            return;
        }
        for (token, record) in tokens.iter_mut() {
            let Some(sso) = record.sso_of(&session.user_id, &session.subject) else {
                continue;
            };
            if *token == session.token || sso.follows {
                sso.confirmed_at = now;
                if let Some(groups) = groups {
                    sso.groups = groups.to_vec();
                }
            }
        }
    }

    /// End every SSO session of a person whom the provider does not let in any more.
    pub fn end_sso_of(&self, user_id: &str, subject: &str) {
        if let Ok(mut tokens) = self.tokens.lock() {
            tokens.retain(|_, record| record.sso_of(user_id, subject).is_none());
        }
    }

    /// End an SSO session whose refresh token the provider does not take any more.
    ///
    /// If it is the latest sign-in of this person that can be checked, all their
    /// SSO sessions end. Otherwise the others go on, because the later one still
    /// answers for the person. Returns false when the session has ended or has
    /// another token by now, because the answer then says nothing about it.
    pub fn end_refused_sso(&self, session: &DueSession) -> bool {
        let Ok(mut tokens) = self.tokens.lock() else {
            return false;
        };
        let refused_at = tokens.get(&session.token).and_then(|record| {
            let held = record.sso.as_ref()?.refresh_token.as_ref()?;
            (*held == session.refresh_token).then_some(record.issued_at)
        });
        let Some(refused_at) = refused_at else {
            return false;
        };
        let later = tokens.values_mut().any(|record| {
            record.issued_at > refused_at
                && record
                    .sso_of(&session.user_id, &session.subject)
                    .is_some_and(|sso| sso.refresh_token.is_some())
        });
        if later {
            tokens.remove(&session.token);
        } else {
            tokens.retain(|_, record| record.sso_of(&session.user_id, &session.subject).is_none());
        }
        true
    }

    /// Groups that the provider last named for the person behind an SSO session.
    pub fn sso_groups(&self, token: &str) -> Option<Vec<String>> {
        let mut groups = None;
        self.with_sso(token, |sso| groups = Some(sso.groups.clone()));
        groups
    }

    fn with_sso(&self, token: &str, change: impl FnOnce(&mut SsoLink)) {
        if let Ok(mut tokens) = self.tokens.lock() {
            if let Some(sso) = tokens.get_mut(token).and_then(|record| record.sso.as_mut()) {
                change(sso);
            }
        }
    }

    pub fn revoke(&self, token: &str) {
        if let Ok(mut tokens) = self.tokens.lock() {
            prune_sessions(&mut tokens, self.ttl, Instant::now());
            sign_out(&mut tokens, |other, _| other != token);
        }
    }

    /// Drop every session of `user_id`, except the one named by `keep`.
    pub fn revoke_user(&self, user_id: &str, keep: Option<&str>) {
        if let Ok(mut tokens) = self.tokens.lock() {
            self.count_revocation();
            sign_out(&mut tokens, |token, record| {
                record.user_id != user_id || Some(token) == keep
            });
        }
    }

    /// Drop every session except the one named by `keep`.
    pub fn revoke_others(&self, keep: Option<&str>) {
        if let Ok(mut tokens) = self.tokens.lock() {
            self.count_revocation();
            sign_out(&mut tokens, |token, _| Some(token) == keep);
        }
    }

    /// Drop every session, when the vault is locked or recovered.
    pub fn clear_all(&self) {
        if let Ok(mut tokens) = self.tokens.lock() {
            self.count_revocation();
            tokens.clear();
        }
    }

    /// Call it under the `tokens` lock.
    fn count_revocation(&self) {
        self.revocations.fetch_add(1, Ordering::SeqCst);
    }

    #[cfg(test)]
    fn issue_for(&self, user_id: &str) -> String {
        self.issue_if_unchanged(user_id, self.revocations())
            .unwrap()
    }

    #[cfg(test)]
    fn insert_issued_at(&self, token: &str, issued_at: Instant) {
        if let Ok(mut tokens) = self.tokens.lock() {
            tokens.insert(
                token.to_string(),
                SessionRecord {
                    issued_at,
                    user_id: String::new(),
                    sso: None,
                },
            );
        }
    }
}

fn prune_sessions(tokens: &mut HashMap<String, SessionRecord>, ttl: Duration, now: Instant) {
    tokens.retain(|_, record| !record.expired(ttl, now));
}

/// Drop the sessions that `stays` does not name.
///
/// A dropped session leaves its refresh token to one that has followed it, so that
/// the provider is still asked about the person.
fn sign_out(
    tokens: &mut HashMap<String, SessionRecord>,
    stays: impl Fn(&str, &SessionRecord) -> bool,
) {
    let dropped: Vec<SessionRecord> = tokens
        .extract_if(|token, record| !stays(token, record))
        .map(|(_, record)| record)
        .collect();
    for record in dropped {
        let Some(gone) = record.sso.filter(|sso| sso.refresh_token.is_some()) else {
            continue;
        };
        let follower = tokens
            .values_mut()
            .filter_map(|other| other.sso_of(&record.user_id, &gone.subject))
            .find(|sso| sso.follows);
        if let Some(sso) = follower {
            sso.refresh_token = gone.refresh_token;
            sso.follows = false;
        }
    }
}

/// In-memory brute-force guard for every route that checks a secret.
///
/// Failures of all accounts count towards one shared limit. A success clears
/// only the failures of its own account, so a member who signs in cannot reset
/// the count while guessing someone else's password.
#[derive(Debug)]
pub struct LoginLimiter {
    state: Mutex<LimiterState>,
    max_failures: u32,
    window: Duration,
    lockout: Duration,
}

#[derive(Debug, Default)]
struct LimiterState {
    failures: Vec<(Instant, String)>,
    /// Checks that have started and are not settled yet.
    pending: usize,
    locked_until: Option<Instant>,
}

impl Default for LoginLimiter {
    fn default() -> Self {
        Self::new(LOGIN_MAX_FAILURES, LOGIN_WINDOW, LOGIN_LOCKOUT)
    }
}

impl LoginLimiter {
    pub fn new(max_failures: u32, window: Duration, lockout: Duration) -> Self {
        Self {
            state: Mutex::new(LimiterState::default()),
            max_failures,
            window,
            lockout,
        }
    }

    /// Reserve one check of a secret for `account`, or `None` while blocked.
    ///
    /// A reservation counts like a failure until it is settled. Requests that
    /// arrive together therefore get no more guesses than the limit allows.
    pub fn attempt(&self, account: &str) -> Option<LoginAttempt<'_>> {
        let mut state = self.state.lock().ok()?;
        self.prune(&mut state, Instant::now());
        if state.locked_until.is_some()
            || state.failures.len() + state.pending >= self.max_failures as usize
        {
            return None;
        }
        state.pending += 1;
        Some(LoginAttempt {
            limiter: self,
            account: account.to_lowercase(),
        })
    }

    fn prune(&self, state: &mut LimiterState, now: Instant) {
        if state.locked_until.is_some_and(|until| until <= now) {
            state.locked_until = None;
        }
        state
            .failures
            .retain(|(stamp, _)| now.saturating_duration_since(*stamp) < self.window);
    }
}

/// One reserved check. Dropping it without a result, after a database error for
/// example, gives the reservation back.
#[must_use]
pub struct LoginAttempt<'a> {
    limiter: &'a LoginLimiter,
    account: String,
}

impl LoginAttempt<'_> {
    /// The secret was wrong. Returns true when this failure starts a lockout.
    pub fn failed(self) -> bool {
        let Ok(mut state) = self.limiter.state.lock() else {
            return true;
        };
        let now = Instant::now();
        state.failures.push((now, self.account.clone()));
        let locked = state.failures.len() >= self.limiter.max_failures as usize;
        if locked {
            state.locked_until = Some(now + self.limiter.lockout);
            state.failures.clear();
        }
        locked
    }

    /// The secret was right. Forgets the failures of this account.
    pub fn succeeded(self) {
        if let Ok(mut state) = self.limiter.state.lock() {
            state.failures.retain(|(_, failed)| *failed != self.account);
        }
    }
}

impl Drop for LoginAttempt<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.limiter.state.lock() {
            state.pending = state.pending.saturating_sub(1);
        }
    }
}

pub fn session_token(headers: &HeaderMap) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    cookie.split(';').find_map(|part| {
        let part = part.trim();
        part.strip_prefix(&format!("{SESSION_COOKIE}="))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    })
}

pub fn cookie_secure(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("https"))
}

pub fn set_session_cookie(token: &str, secure: bool) -> HeaderValue {
    let secure_flag = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{secure_flag}",
        SESSION_TTL.as_secs()
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("kinworth_session=; Path=/"))
}

pub fn clear_session_cookie() -> HeaderValue {
    HeaderValue::from_static("kinworth_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_tokens_expire_and_are_pruned() {
        let store = SessionStore::with_ttl(Duration::from_secs(30));
        store.insert_issued_at("fresh", Instant::now());
        store.insert_issued_at(
            "stale",
            Instant::now()
                .checked_sub(Duration::from_secs(31))
                .unwrap_or_else(Instant::now),
        );
        assert!(store.contains("fresh"));
        assert!(!store.contains("stale"));
        store.revoke("fresh");
        assert!(!store.contains("fresh"));
    }

    fn refresh_token(value: &str) -> RefreshToken {
        RefreshToken(value.to_string())
    }

    fn sign_in(token: Option<&str>) -> SsoSignIn {
        SsoSignIn {
            subject: "sub".to_string(),
            groups: Vec::new(),
            refresh_token: token.map(refresh_token),
            replaces_older_tokens: false,
        }
    }

    #[test]
    fn an_sso_session_ends_when_the_provider_does_not_confirm_it() {
        let store = SessionStore::default();
        let start = Instant::now();
        let password = store.issue_for("a");
        let unchecked = store.issue_sso("a", sign_in(None));
        let checked = store.issue_sso("a", sign_in(Some("first")));
        let minute = Duration::from_secs(60);

        assert!(store
            .take_due_sso(start + SSO_CHECK_INTERVAL - minute)
            .is_empty());
        let due = store.take_due_sso(start + SSO_UNCHECKED_TTL - minute);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].token, checked);
        assert!(store.contains(&unchecked));

        // Already taken, but the session without a refresh token is over.
        assert!(store
            .take_due_sso(start + SSO_UNCHECKED_TTL + minute)
            .is_empty());
        assert!(!store.contains(&unchecked));
        assert!(store.contains(&checked));

        let confirm = |due: &DueSession, now| store.confirm_sso(due, None, now);
        confirm(&due[0], start + SSO_UNCHECKED_TTL);
        store.take_due_sso(start + SSO_UNCONFIRMED_TTL + minute);
        assert!(store.contains(&checked));
        store.take_due_sso(start + SSO_UNCHECKED_TTL + SSO_UNCONFIRMED_TTL + minute);
        assert!(!store.contains(&checked));
        assert!(store.contains(&password));
    }

    #[test]
    fn a_confirmed_sso_session_still_ends_after_the_session_lifetime() {
        let store = SessionStore::default();
        let token = store.issue_sso("a", sign_in(Some("first")));
        let end = Instant::now() + SESSION_TTL;
        let due = store.take_due_sso(Instant::now() + SSO_CHECK_INTERVAL);
        store.confirm_sso(&due[0], None, end);
        assert!(store.take_due_sso(end).is_empty());
        assert!(!store.contains(&token));
    }

    #[test]
    fn a_rotated_refresh_token_only_replaces_the_one_that_was_used() {
        let store = SessionStore::default();
        let first = refresh_token("first");
        let token = store.issue_sso("a", sign_in(Some("first")));
        let due = |checks: u32| store.take_due_sso(Instant::now() + SSO_CHECK_INTERVAL * checks);
        store.rotate_refresh_token(&first, refresh_token("second"));
        store.rotate_refresh_token(&first, refresh_token("late"));
        let taken = due(1);
        assert_eq!(taken[0].refresh_token.expose(), "second");

        store.forget_refresh_token(&token);
        store.rotate_refresh_token(&refresh_token("second"), refresh_token("third"));
        assert!(due(2).is_empty());

        store.revoke(&token);
        store.rotate_refresh_token(&first, refresh_token("second"));
        store.confirm_sso(&taken[0], None, Instant::now());
        assert!(!store.contains(&token));
    }

    fn replacing(token: &str) -> SsoSignIn {
        SsoSignIn {
            replaces_older_tokens: true,
            ..sign_in(Some(token))
        }
    }

    /// The sessions that the provider has to confirm after one interval.
    fn due_tokens(store: &SessionStore) -> Vec<DueSession> {
        store.take_due_sso(Instant::now() + SSO_CHECK_INTERVAL)
    }

    #[test]
    fn older_sessions_follow_the_sign_in_that_used_up_their_token() {
        let store = SessionStore::default();
        let laptop = store.issue_sso("a", replacing("first"));
        let other_person = store.issue_sso("b", replacing("other person"));
        let phone = store.issue_sso("a", replacing("second"));

        let due = due_tokens(&store);
        assert_eq!(due.len(), 2);
        let of_phone = due.iter().find(|due| due.token == phone).unwrap();
        assert_eq!(of_phone.refresh_token.expose(), "second");

        // An answer about the used up token says nothing about the laptop.
        let late = DueSession {
            token: laptop.clone(),
            user_id: "a".to_string(),
            subject: "sub".to_string(),
            refresh_token: refresh_token("first"),
        };
        assert!(!store.end_refused_sso(&late));
        assert!(store.contains(&laptop));

        assert!(store.end_refused_sso(of_phone));
        assert!(!store.contains(&laptop));
        assert!(!store.contains(&phone));
        assert!(store.contains(&other_person));
    }

    #[test]
    fn a_session_that_follows_none_ends_although_another_one_is_confirmed() {
        let store = SessionStore::default();
        let start = Instant::now();
        let unchecked = store.issue_sso("a", sign_in(None));
        let forgotten = store.issue_sso("a", replacing("old provider"));
        store.forget_refresh_token(&forgotten);
        let checked = store.issue_sso("a", replacing("first"));
        let followed_by = store.issue_sso("a", replacing("second"));

        let later = start + SSO_UNCHECKED_TTL - Duration::from_secs(60);
        let due = store.take_due_sso(later);
        assert_eq!(due.len(), 1);
        store.confirm_sso(&due[0], None, later);
        store.take_due_sso(start + SSO_UNCHECKED_TTL + Duration::from_secs(60));
        assert!(!store.contains(&unchecked));
        assert!(!store.contains(&forgotten));

        // The one that follows has the same limit as the one it follows.
        store.take_due_sso(later + SSO_UNCONFIRMED_TTL - Duration::from_secs(1));
        assert!(store.contains(&checked));
        assert!(store.contains(&followed_by));
        store.take_due_sso(later + SSO_UNCONFIRMED_TTL);
        assert!(!store.contains(&checked));
        assert!(!store.contains(&followed_by));
    }

    #[test]
    fn a_sign_in_without_a_refresh_token_replaces_none() {
        let store = SessionStore::default();
        let first = store.issue_sso("a", replacing("first"));
        store.issue_sso(
            "a",
            SsoSignIn {
                refresh_token: None,
                ..replacing("")
            },
        );
        let due = due_tokens(&store);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].token, first);
    }

    #[test]
    fn a_signed_out_session_leaves_its_token_to_one_that_followed_it() {
        let store = SessionStore::default();
        let laptop = store.issue_sso("a", replacing("first"));
        let phone = store.issue_sso("a", replacing("second"));
        // The phone signs out while the provider answers for it.
        store.revoke(&phone);
        store.rotate_refresh_token(&refresh_token("second"), refresh_token("third"));
        let due = due_tokens(&store);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].token, laptop);
        assert_eq!(due[0].refresh_token.expose(), "third");

        // The same goes for a session that ends because the user has changed.
        store.issue_sso("a", replacing("fourth"));
        store.revoke_user("a", Some(&laptop));
        let due = store.take_due_sso(Instant::now() + SSO_CHECK_INTERVAL * 2);
        assert_eq!(due[0].refresh_token.expose(), "fourth");

        // Nobody else gets it.
        let other_person = store.issue_sso("b", sign_in(None));
        store.revoke(&laptop);
        store.take_due_sso(Instant::now() + SSO_CHECK_INTERVAL * 3);
        assert!(store.contains(&other_person));
        assert!(store
            .take_due_sso(Instant::now() + SSO_CHECK_INTERVAL * 4)
            .is_empty());
    }

    #[test]
    fn a_refused_token_of_an_older_sign_in_only_ends_that_session() {
        let store = SessionStore::default();
        let password = store.issue_for("a");
        let laptop = store.issue_sso("a", sign_in(Some("first")));
        let phone = store.issue_sso("a", sign_in(Some("second")));
        let tablet = store.issue_sso("a", sign_in(None));
        let due = due_tokens(&store);
        let of = |token: &String| due.iter().find(|due| due.token == *token).unwrap();

        assert!(store.end_refused_sso(of(&laptop)));
        assert!(!store.contains(&laptop));
        assert!(store.contains(&phone));
        assert!(store.contains(&tablet));

        assert!(store.end_refused_sso(of(&phone)));
        assert!(!store.contains(&phone));
        assert!(!store.contains(&tablet));
        assert!(store.contains(&password));
    }

    #[test]
    fn debug_output_hides_the_refresh_token() {
        let store = SessionStore::default();
        store.issue_sso("a", sign_in(Some("top-secret")));
        assert!(!format!("{store:?}").contains("top-secret"));
    }

    fn limiter() -> LoginLimiter {
        LoginLimiter::new(3, Duration::from_secs(60), Duration::from_secs(60))
    }

    #[test]
    fn login_limiter_locks_out_after_repeated_failures() {
        let limiter = limiter();
        assert!(!limiter.attempt("admin").unwrap().failed());
        assert!(!limiter.attempt("admin").unwrap().failed());
        limiter.attempt("Admin").unwrap().succeeded();
        assert!(!limiter.attempt("admin").unwrap().failed());
        assert!(!limiter.attempt("admin").unwrap().failed());
        assert!(limiter.attempt("admin").unwrap().failed());
        assert!(limiter.attempt("admin").is_none());
    }

    #[test]
    fn another_account_cannot_reset_the_failure_count() {
        let limiter = limiter();
        assert!(!limiter.attempt("admin").unwrap().failed());
        assert!(!limiter.attempt("admin").unwrap().failed());
        limiter.attempt("member").unwrap().succeeded();
        assert!(limiter.attempt("admin").unwrap().failed());
    }

    #[test]
    fn checks_in_flight_count_against_the_limit() {
        let limiter = limiter();
        let first = limiter.attempt("admin").unwrap();
        let second = limiter.attempt("admin").unwrap();
        let third = limiter.attempt("admin").unwrap();
        assert!(limiter.attempt("admin").is_none());
        drop(first);
        assert!(!second.failed());
        assert!(!third.failed());
        assert!(limiter.attempt("admin").unwrap().failed());
        assert!(limiter.attempt("admin").is_none());
    }

    #[test]
    fn sessions_are_revoked_per_user_and_can_keep_the_current_one() {
        let store = SessionStore::default();
        let first = store.issue_for("a");
        let second = store.issue_for("a");
        let other = store.issue_for("b");
        store.revoke_user("a", Some(&second));
        assert!(!store.contains(&first));
        assert!(store.contains(&second));
        store.revoke_others(Some(&other));
        assert!(!store.contains(&second));
        assert!(store.contains(&other));
    }

    #[test]
    fn a_password_checked_before_a_revocation_opens_no_session() {
        let store = SessionStore::default();
        let revocations: [fn(&SessionStore); 3] = [
            |store| store.revoke_user("a", None),
            |store| store.revoke_others(None),
            SessionStore::clear_all,
        ];
        for revoke in revocations {
            let seen = store.revocations();
            revoke(&store);
            assert!(store.issue_if_unchanged("a", seen).is_none());
        }
        let own = store.issue_for("a");
        let seen = store.revocations();
        store.revoke(&own);
        assert!(store.issue_if_unchanged("a", seen).is_some());
    }
}
