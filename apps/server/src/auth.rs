//! Optional home-network login with an HttpOnly session cookie.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::{header, HeaderMap, HeaderValue};
use rand::RngCore;

pub const SESSION_COOKIE: &str = "kinworth_session";

/// Session lifetime. Expired tokens are pruned on the next read or write.
pub const SESSION_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Failed login attempts allowed inside [`LOGIN_WINDOW`] before lockout.
pub const LOGIN_MAX_FAILURES: u32 = 5;
/// Sliding window used to count failed login attempts.
pub const LOGIN_WINDOW: Duration = Duration::from_secs(15 * 60);
/// How long login stays blocked after too many failures.
pub const LOGIN_LOCKOUT: Duration = Duration::from_secs(15 * 60);

/// One signed-in browser session.
#[derive(Debug, Clone)]
pub struct SessionRecord {
    issued_at: Instant,
    /// Authenticated user id. Empty in insecure test mode.
    pub user_id: String,
}

/// In-memory session tokens. Restarting the process signs everyone out.
#[derive(Debug)]
pub struct SessionStore {
    tokens: Mutex<HashMap<String, SessionRecord>>,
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
            ttl,
        }
    }

    /// Issue a session bound to `user_id`.
    pub fn issue_for(&self, user_id: &str) -> String {
        let mut bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut bytes);
        let token = hex::encode(bytes);
        if let Ok(mut tokens) = self.tokens.lock() {
            prune_sessions(&mut tokens, self.ttl, Instant::now());
            tokens.insert(
                token.clone(),
                SessionRecord {
                    issued_at: Instant::now(),
                    user_id: user_id.to_string(),
                },
            );
        }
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

    pub fn revoke(&self, token: &str) {
        if let Ok(mut tokens) = self.tokens.lock() {
            prune_sessions(&mut tokens, self.ttl, Instant::now());
            tokens.remove(token);
        }
    }

    /// Drop every session of `user_id`, except the one named by `keep`.
    pub fn revoke_user(&self, user_id: &str, keep: Option<&str>) {
        if let Ok(mut tokens) = self.tokens.lock() {
            tokens
                .retain(|token, record| record.user_id != user_id || Some(token.as_str()) == keep);
        }
    }

    /// Drop every session except the one named by `keep`.
    pub fn revoke_others(&self, keep: Option<&str>) {
        if let Ok(mut tokens) = self.tokens.lock() {
            tokens.retain(|token, _| Some(token.as_str()) == keep);
        }
    }

    /// Drop every session. Used when the vault is locked.
    pub fn clear_all(&self) {
        if let Ok(mut tokens) = self.tokens.lock() {
            tokens.clear();
        }
    }

    #[cfg(test)]
    fn insert_issued_at(&self, token: &str, issued_at: Instant) {
        if let Ok(mut tokens) = self.tokens.lock() {
            tokens.insert(
                token.to_string(),
                SessionRecord {
                    issued_at,
                    user_id: String::new(),
                },
            );
        }
    }
}

fn prune_sessions(tokens: &mut HashMap<String, SessionRecord>, ttl: Duration, now: Instant) {
    tokens.retain(|_, record| now.saturating_duration_since(record.issued_at) < ttl);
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
}
