//! Local and OIDC user accounts stored in the encrypted ledger.
//!
//! Passwords are Argon2id hashes. The household vault password stays in
//! `kinworth.key.json` and is independent of these rows.

use std::sync::LazyLock;

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::Argon2;
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::db_util::timestamp;
use crate::encryption::validate_password;
use crate::error::{Error, Result};
use crate::storage::atomically;

/// Role that may open `/api/admin/*`.
pub const ROLE_ADMIN: &str = "admin";
/// Role with finance access and no admin console.
pub const ROLE_MEMBER: &str = "member";
/// Role that sees everything a member sees and changes nothing.
pub const ROLE_VIEWER: &str = "viewer";

/// Password login only.
pub const AUTH_MODE_LOCAL: &str = "local";
/// OpenID Connect login only.
pub const AUTH_MODE_OIDC: &str = "oidc";
/// Password and OpenID Connect.
pub const AUTH_MODE_BOTH: &str = "both";

/// Username of the seeded break-glass administrator.
pub const BOOTSTRAP_ADMIN_USERNAME: &str = "admin";
/// Display name of the seeded break-glass administrator.
pub const BOOTSTRAP_ADMIN_DISPLAY_NAME: &str = "Administrator";

const USERS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('admin', 'member', 'viewer')),
    auth_mode TEXT NOT NULL CHECK (auth_mode IN ('local', 'oidc', 'both')),
    password_hash TEXT,
    oidc_subject TEXT UNIQUE,
    oidc_email TEXT,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    is_break_glass INTEGER NOT NULL DEFAULT 0 CHECK (is_break_glass IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    last_login_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_users_oidc_email
    ON users(oidc_email);
";

/// Public user record. The password hash is never included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub auth_mode: String,
    pub oidc_subject: Option<String>,
    pub oidc_email: Option<String>,
    pub is_active: bool,
    pub is_break_glass: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_login_at: Option<String>,
}

/// Session payload returned by `/api/auth/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUser {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub auth_mode: String,
    pub email: Option<String>,
}

impl From<&User> for SessionUser {
    fn from(user: &User) -> Self {
        Self {
            id: user.id.clone(),
            username: user.username.clone(),
            display_name: user.display_name.clone(),
            role: user.role.clone(),
            auth_mode: user.auth_mode.clone(),
            email: user.oidc_email.clone(),
        }
    }
}

/// Fields accepted when creating a user.
#[derive(Debug, Clone)]
pub struct UserCreate {
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub auth_mode: String,
    pub password: Option<String>,
    pub oidc_subject: Option<String>,
    pub oidc_email: Option<String>,
    pub is_break_glass: bool,
}

impl UserCreate {
    /// Hash the password, if there is one. This takes long and needs no connection.
    pub fn hash_password(&self) -> Result<Option<HashedPassword>> {
        self.password
            .as_deref()
            .filter(|password| !password.is_empty())
            .map(HashedPassword::new)
            .transpose()
    }
}

/// Fields accepted when updating a user.
#[derive(Debug, Clone, Default)]
pub struct UserUpdate {
    pub display_name: Option<String>,
    pub role: Option<String>,
    pub auth_mode: Option<String>,
    pub oidc_subject: Option<Option<String>>,
    pub oidc_email: Option<Option<String>>,
    pub is_active: Option<bool>,
    pub is_break_glass: Option<bool>,
}

/// Create the `users` table. Existing rows are never deleted.
pub fn ensure_users_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(USERS_SCHEMA)?;
    Ok(())
}

/// Rebuild a `users` table from before the viewer role with the current rule.
///
/// SQLite cannot change a `CHECK` in place. Every column of every row is copied
/// as it is, so ids, password hashes, and SSO links stay valid.
pub(crate) fn ensure_viewer_role(conn: &Connection) -> Result<()> {
    let stored: String = conn.query_row(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'users'",
        [],
        |row| row.get(0),
    )?;
    if stored.contains("'viewer'") {
        return Ok(());
    }
    atomically(conn, |tx| {
        tx.execute_batch(
            "DROP INDEX IF EXISTS idx_users_oidc_email;
             ALTER TABLE users RENAME TO users_before_viewer;",
        )?;
        tx.execute_batch(USERS_SCHEMA)?;
        tx.execute_batch(
            "INSERT INTO users (
                id, username, display_name, role, auth_mode, password_hash, oidc_subject,
                oidc_email, is_active, is_break_glass, created_at, updated_at, last_login_at)
             SELECT id, username, display_name, role, auth_mode, password_hash, oidc_subject,
                oidc_email, is_active, is_break_glass, created_at, updated_at, last_login_at
             FROM users_before_viewer
             ORDER BY rowid;
             DROP TABLE users_before_viewer;",
        )?;
        Ok(())
    })
}

/// Seed the break-glass administrator when the table is empty.
///
/// `password` is hashed when present so the first unlock can also sign in
/// with the username `admin`. An existing `admin` only gets it when the account
/// may use a password and has none yet.
pub fn bootstrap_users(conn: &Connection, password: Option<&str>) -> Result<User> {
    ensure_users_table(conn)?;
    if let Some(existing) = find_user_by_username(conn, BOOTSTRAP_ADMIN_USERNAME)? {
        if existing.auth_mode != AUTH_MODE_OIDC && existing.password_hash_missing(conn)? {
            if let Some(password) = password {
                set_user_password(conn, &existing.id, password)?;
                return get_user(conn, &existing.id);
            }
        }
        return Ok(existing);
    }
    if user_count(conn)? > 0 {
        return first_active_admin(conn)?
            .ok_or_else(|| Error::Data("users exist but no active admin is present".to_string()));
    }
    let password_hash = match password {
        Some(password) => Some(hash_password(password)?),
        None => None,
    };
    insert_user(
        conn,
        NewUser {
            username: BOOTSTRAP_ADMIN_USERNAME,
            display_name: BOOTSTRAP_ADMIN_DISPLAY_NAME,
            role: ROLE_ADMIN,
            auth_mode: AUTH_MODE_LOCAL,
            password_hash: password_hash.as_deref(),
            oidc_subject: None,
            oidc_email: None,
            is_break_glass: true,
        },
    )
}

/// Carry a new household password over to the bootstrap administrator.
///
/// That account signs in with the household password, so the old one must stop
/// working there too. With `old`, an administrator who chose a password of
/// their own keeps it. Without it, after a recovery, the password is replaced.
pub fn replace_household_password(conn: &Connection, old: Option<&str>, new: &str) -> Result<()> {
    let Some(admin) = find_user_by_username(conn, BOOTSTRAP_ADMIN_USERNAME)? else {
        return Ok(());
    };
    if admin.auth_mode == AUTH_MODE_OIDC {
        return Ok(());
    }
    if let (Some(old), Some(hash)) = (old, password_hash_for(conn, &admin.id)?) {
        if !verify_password(old, &hash) {
            return Ok(());
        }
    }
    set_user_password(conn, &admin.id, new)?;
    Ok(())
}

/// List every user, newest last. Password hashes are omitted.
pub fn list_users(conn: &Connection) -> Result<Vec<User>> {
    ensure_users_table(conn)?;
    let mut stmt = conn.prepare(
        "SELECT id, username, display_name, role, auth_mode, oidc_subject, oidc_email,
                is_active, is_break_glass, created_at, updated_at, last_login_at
         FROM users
         ORDER BY created_at, username COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], user_from_row)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Error::from)
}

/// Load one user by id.
pub fn get_user(conn: &Connection, id: &str) -> Result<User> {
    find_user_by_id(conn, id)?.ok_or_else(|| Error::UnknownUser(id.to_string()))
}

/// Load one user by username, ignoring ASCII case.
pub fn find_user_by_username(conn: &Connection, username: &str) -> Result<Option<User>> {
    ensure_users_table(conn)?;
    conn.query_row(
        "SELECT id, username, display_name, role, auth_mode, oidc_subject, oidc_email,
                is_active, is_break_glass, created_at, updated_at, last_login_at
         FROM users
         WHERE username = ?1 COLLATE NOCASE",
        params![username.trim()],
        user_from_row,
    )
    .optional()
    .map_err(Error::from)
}

/// Load one user by id, if present.
pub fn find_user_by_id(conn: &Connection, id: &str) -> Result<Option<User>> {
    ensure_users_table(conn)?;
    conn.query_row(
        "SELECT id, username, display_name, role, auth_mode, oidc_subject, oidc_email,
                is_active, is_break_glass, created_at, updated_at, last_login_at
         FROM users
         WHERE id = ?1",
        params![id],
        user_from_row,
    )
    .optional()
    .map_err(Error::from)
}

/// Create a user after validating role, auth mode, and credentials.
pub fn create_user(conn: &Connection, input: UserCreate) -> Result<User> {
    let password_hash = input.hash_password()?;
    create_user_with_hash(conn, input, password_hash.as_ref())
}

/// Like [`create_user`], with the finished hash of the password in `input`.
pub fn create_user_with_hash(
    conn: &Connection,
    input: UserCreate,
    password_hash: Option<&HashedPassword>,
) -> Result<User> {
    ensure_users_table(conn)?;
    let username = normalize_username(&input.username)?;
    let display_name = normalize_display_name(&input.display_name)?;
    let role = normalize_role(&input.role)?;
    let auth_mode = normalize_auth_mode(&input.auth_mode)?;
    let oidc_subject = normalize_optional(&input.oidc_subject);
    let oidc_email = normalize_email(&input.oidc_email)?;
    validate_auth_requirements(
        &auth_mode,
        password_hash.is_some(),
        &oidc_subject,
        &oidc_email,
        input.is_break_glass,
    )?;
    if find_user_by_username(conn, &username)?.is_some() {
        return Err(Error::DuplicateUsername(username));
    }
    if let Some(subject) = oidc_subject.as_deref() {
        if find_user_by_oidc_subject(conn, subject)?.is_some() {
            return Err(Error::DuplicateOidcSubject(subject.to_string()));
        }
    }
    insert_user(
        conn,
        NewUser {
            username: &username,
            display_name: &display_name,
            role: &role,
            auth_mode: &auth_mode,
            password_hash: password_hash.map(|hash| hash.0.as_str()),
            oidc_subject: oidc_subject.as_deref(),
            oidc_email: oidc_email.as_deref(),
            is_break_glass: input.is_break_glass,
        },
    )
}

/// Update mutable user fields. The last active admin cannot be demoted or deactivated.
pub fn update_user(conn: &Connection, id: &str, update: UserUpdate) -> Result<User> {
    let current = get_user(conn, id)?;
    let display_name = match update.display_name {
        Some(value) => normalize_display_name(&value)?,
        None => current.display_name.clone(),
    };
    let role = match update.role {
        Some(value) => normalize_role(&value)?,
        None => current.role.clone(),
    };
    let auth_mode = match update.auth_mode {
        Some(value) => normalize_auth_mode(&value)?,
        None => current.auth_mode.clone(),
    };
    let oidc_subject = match update.oidc_subject {
        Some(value) => normalize_optional(&value),
        None => current.oidc_subject.clone(),
    };
    let oidc_email = match update.oidc_email {
        Some(value) => normalize_email(&value)?,
        None => current.oidc_email.clone(),
    };
    let is_active = update.is_active.unwrap_or(current.is_active);
    let is_break_glass = update.is_break_glass.unwrap_or(current.is_break_glass);
    if current.role == ROLE_ADMIN && current.is_active && (role != ROLE_ADMIN || !is_active) {
        forbid_last_admin(conn, id)?;
    }
    if let Some(subject) = oidc_subject.as_deref() {
        if let Some(other) = find_user_by_oidc_subject(conn, subject)? {
            if other.id != current.id {
                return Err(Error::DuplicateOidcSubject(subject.to_string()));
            }
        }
    }
    let has_password = password_hash_for(conn, id)?.is_some();
    validate_auth_requirements(
        &auth_mode,
        has_password,
        &oidc_subject,
        &oidc_email,
        is_break_glass,
    )?;
    let now = timestamp();
    conn.execute(
        "UPDATE users
         SET display_name = ?1, role = ?2, auth_mode = ?3, oidc_subject = ?4, oidc_email = ?5,
             is_active = ?6, is_break_glass = ?7, updated_at = ?8
         WHERE id = ?9",
        params![
            display_name,
            role,
            auth_mode,
            oidc_subject,
            oidc_email,
            i64::from(is_active),
            i64::from(is_break_glass),
            now,
            id
        ],
    )?;
    get_user(conn, id)
}

/// Replace a user's local password.
pub fn set_user_password(conn: &Connection, id: &str, password: &str) -> Result<User> {
    set_user_password_hash(conn, id, &HashedPassword::new(password)?)
}

/// Like [`set_user_password`], with the finished hash.
pub fn set_user_password_hash(conn: &Connection, id: &str, hash: &HashedPassword) -> Result<User> {
    let user = get_user(conn, id)?;
    if user.auth_mode == AUTH_MODE_OIDC {
        return Err(Error::InvalidUser(
            "this account signs in with SSO only".to_string(),
        ));
    }
    let now = timestamp();
    conn.execute(
        "UPDATE users SET password_hash = ?1, updated_at = ?2 WHERE id = ?3",
        params![hash.0, now, id],
    )?;
    get_user(conn, id)
}

/// Delete a user. The last active admin cannot be removed.
pub fn delete_user(conn: &Connection, id: &str) -> Result<()> {
    let user = get_user(conn, id)?;
    if user.role == ROLE_ADMIN && user.is_active {
        forbid_last_admin(conn, id)?;
    }
    conn.execute("DELETE FROM users WHERE id = ?1", params![id])?;
    Ok(())
}

/// Forget which accounts at the identity provider the users belong to.
pub(crate) fn unlink_sso_users(conn: &Connection) -> Result<()> {
    ensure_users_table(conn)?;
    conn.execute(
        "UPDATE users SET oidc_subject = NULL, updated_at = ?1 WHERE oidc_subject IS NOT NULL",
        params![timestamp()],
    )?;
    Ok(())
}

/// Whether an active administrator can sign in with a password of their own.
pub fn has_password_admin(conn: &Connection) -> Result<bool> {
    ensure_users_table(conn)?;
    conn.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM users
             WHERE role = 'admin' AND is_active = 1
               AND auth_mode IN ('local', 'both') AND password_hash IS NOT NULL)",
        [],
        |row| row.get(0),
    )
    .map_err(Error::from)
}

/// Verify a local username and password. Inactive users and SSO-only accounts fail.
///
/// The check is slow on purpose. Take the three steps of [`PasswordLogin`] where
/// others wait for the connection.
pub fn authenticate_local(conn: &Connection, username: &str, password: &str) -> Result<User> {
    PasswordLogin::find(conn, username)?
        .verify(password)?
        .finish(conn)
}

/// First step of a sign-in with a password: the hash that it has to match.
pub struct PasswordLogin {
    /// `None` when nobody may sign in with this username and a password.
    user_id: Option<String>,
    hash: String,
}

/// Second step: the password was right for this hash.
pub struct VerifiedLogin {
    user_id: String,
    hash: String,
}

/// Hash that no user has. An unknown username is checked against it, so that the
/// time of the answer does not tell which usernames exist.
static NOBODYS_HASH: LazyLock<String> =
    LazyLock::new(|| hash_password(&new_id()).unwrap_or_default());

impl PasswordLogin {
    pub fn find(conn: &Connection, username: &str) -> Result<Self> {
        let user = find_user_by_username(conn, username)?;
        let known = match user.filter(may_use_password) {
            Some(user) => password_hash_for(conn, &user.id)?.map(|hash| (user.id, hash)),
            None => None,
        };
        Ok(match known {
            Some((id, hash)) => Self {
                user_id: Some(id),
                hash,
            },
            None => Self {
                user_id: None,
                hash: NOBODYS_HASH.clone(),
            },
        })
    }

    /// Check the password. This takes long and needs no connection.
    pub fn verify(self, password: &str) -> Result<VerifiedLogin> {
        let matches = verify_password(password, &self.hash);
        match self.user_id {
            Some(user_id) if matches => Ok(VerifiedLogin {
                user_id,
                hash: self.hash,
            }),
            _ => Err(Error::InvalidPassword),
        }
    }
}

impl VerifiedLogin {
    /// Last step: record the sign-in, unless the user or the password has changed
    /// since the first one.
    pub fn finish(self, conn: &Connection) -> Result<User> {
        let unchanged = find_user_by_id(conn, &self.user_id)?
            .is_some_and(|user| may_use_password(&user))
            && password_hash_for(conn, &self.user_id)?.as_ref() == Some(&self.hash);
        if !unchanged {
            return Err(Error::InvalidPassword);
        }
        touch_login(conn, &self.user_id)?;
        get_user(conn, &self.user_id)
    }
}

fn may_use_password(user: &User) -> bool {
    user.is_active && (user.auth_mode == AUTH_MODE_LOCAL || user.auth_mode == AUTH_MODE_BOTH)
}

/// Match an OIDC identity to an active user with `oidc` or `both` auth.
///
/// Subject is preferred. Email is a case-insensitive fallback.
pub fn find_oidc_user(
    conn: &Connection,
    subject: &str,
    email: Option<&str>,
) -> Result<Option<User>> {
    Ok(find_oidc_account(conn, subject, email)?.filter(|user| user.is_active))
}

/// Match an OIDC identity to a user with `oidc` or `both` auth, including inactive rows.
///
/// Subject is preferred. Email is a case-insensitive fallback, so pass only an
/// address the provider has verified. It never matches an active account that is
/// bound to another subject. A deactivated one does match, so its owner cannot
/// come back under a new subject. Local-only accounts are never returned.
pub fn find_oidc_account(
    conn: &Connection,
    subject: &str,
    email: Option<&str>,
) -> Result<Option<User>> {
    ensure_users_table(conn)?;
    if let Some(user) = find_user_by_oidc_subject(conn, subject)? {
        if oidc_auth_mode(&user.auth_mode) {
            return Ok(Some(user));
        }
        return Ok(None);
    }
    let Some(email) = email.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let mut stmt = conn.prepare(
        "SELECT id, username, display_name, role, auth_mode, oidc_subject, oidc_email,
                is_active, is_break_glass, created_at, updated_at, last_login_at
         FROM users
         WHERE oidc_email IS NOT NULL AND lower(oidc_email) = lower(?1)
           AND (COALESCE(oidc_subject, '') = '' OR is_active = 0)
         ORDER BY is_active DESC, created_at",
    )?;
    let mut rows = stmt.query(params![email])?;
    while let Some(row) = rows.next()? {
        let user = user_from_row(row)?;
        if oidc_auth_mode(&user.auth_mode) {
            return Ok(Some(user));
        }
    }
    Ok(None)
}

/// Match a user that an administrator prepared for SSO by username alone.
///
/// The username is a weak link, because some providers let people change their
/// own. So it only counts for an SSO-only user that is not linked yet and has no
/// email address on file. An administrator is only matched when the provider's
/// groups make this person one anyway (`role`), because the last one keeps that
/// role even when the groups say otherwise. A member or a viewer always gets the
/// role of the groups, so a link cannot give anyone more rights. Inactive rows
/// are included, so a deactivated person is turned away and not created again.
pub fn find_unlinked_sso_user(
    conn: &Connection,
    username: &str,
    role: &str,
) -> Result<Option<User>> {
    Ok(
        find_user_by_username(conn, username.trim())?.filter(|user| {
            let blank = |value: &Option<String>| value.as_deref().unwrap_or("").trim().is_empty();
            user.auth_mode == AUTH_MODE_OIDC
                && !user.is_break_glass
                && blank(&user.oidc_subject)
                && blank(&user.oidc_email)
                && (user.role != ROLE_ADMIN || role == ROLE_ADMIN || !user.is_active)
        }),
    )
}

/// Store `oidc_subject` when a match by email or username found a row that had none.
pub fn bind_oidc_subject(conn: &Connection, id: &str, subject: &str) -> Result<User> {
    let user = get_user(conn, id)?;
    if user
        .oidc_subject
        .as_deref()
        .is_some_and(|value| !value.is_empty())
    {
        return Ok(user);
    }
    update_user(
        conn,
        id,
        UserUpdate {
            oidc_subject: Some(Some(subject.to_string())),
            ..UserUpdate::default()
        },
    )
}

/// Result of applying a group-mapped role to an existing OIDC user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcRoleSync {
    pub user: User,
    pub demotion_skipped: bool,
}

/// Copy the resolved OIDC role onto an existing user.
///
/// The last active admin is never demoted. Callers should log a warning when
/// `demotion_skipped` is true.
pub fn sync_oidc_role(conn: &Connection, id: &str, role: &str) -> Result<OidcRoleSync> {
    let user = get_user(conn, id)?;
    let role = normalize_role(role)?;
    if user.role == role {
        return Ok(OidcRoleSync {
            user,
            demotion_skipped: false,
        });
    }
    match update_user(
        conn,
        id,
        UserUpdate {
            role: Some(role),
            ..UserUpdate::default()
        },
    ) {
        Ok(updated) => Ok(OidcRoleSync {
            user: updated,
            demotion_skipped: false,
        }),
        Err(Error::LastAdmin) => Ok(OidcRoleSync {
            user,
            demotion_skipped: true,
        }),
        Err(err) => Err(err),
    }
}

/// Create an admin from an env-allowlisted OIDC identity when no row exists yet.
pub fn provision_oidc_admin(
    conn: &Connection,
    subject: &str,
    email: Option<&str>,
    display_name: Option<&str>,
) -> Result<User> {
    provision_oidc_user(conn, subject, email, display_name, None, ROLE_ADMIN)
}

/// Create an OIDC-only user with the given role when no matching row exists yet.
pub fn provision_oidc_user(
    conn: &Connection,
    subject: &str,
    email: Option<&str>,
    display_name: Option<&str>,
    preferred_username: Option<&str>,
    role: &str,
) -> Result<User> {
    if let Some(existing) = find_oidc_user(conn, subject, email)? {
        return Ok(existing);
    }
    let role = normalize_role(role)?;
    let username = unique_username(conn, preferred_username, display_name, email, subject)?;
    let display = display_name
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            preferred_username
                .map(str::trim)
                .filter(|value| !value.is_empty())
        })
        .or_else(|| email.map(str::trim).filter(|value| !value.is_empty()))
        .unwrap_or(&username)
        .to_string();
    insert_user(
        conn,
        NewUser {
            username: &username,
            display_name: &display,
            role: &role,
            auth_mode: AUTH_MODE_OIDC,
            password_hash: None,
            oidc_subject: Some(subject),
            oidc_email: email,
            is_break_glass: false,
        },
    )
}

/// Record a successful login timestamp.
pub fn touch_login(conn: &Connection, id: &str) -> Result<()> {
    let now = timestamp();
    conn.execute(
        "UPDATE users SET last_login_at = ?1, updated_at = ?1 WHERE id = ?2",
        params![now, id],
    )?;
    Ok(())
}

/// First active admin, preferring the break-glass account.
pub fn first_active_admin(conn: &Connection) -> Result<Option<User>> {
    ensure_users_table(conn)?;
    conn.query_row(
        "SELECT id, username, display_name, role, auth_mode, oidc_subject, oidc_email,
                is_active, is_break_glass, created_at, updated_at, last_login_at
         FROM users
         WHERE role = 'admin' AND is_active = 1
         ORDER BY is_break_glass DESC, created_at, username COLLATE NOCASE
         LIMIT 1",
        [],
        user_from_row,
    )
    .optional()
    .map_err(Error::from)
}

/// A password as it is stored. Making one takes long and needs no connection.
pub struct HashedPassword(String);

impl HashedPassword {
    pub fn new(password: &str) -> Result<Self> {
        hash_password(password).map(Self)
    }
}

/// Hash a password with Argon2id.
pub fn hash_password(password: &str) -> Result<String> {
    validate_password(password)?;
    // The crate draws a random 16-byte salt from the operating system.
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash: PasswordHash| hash.to_string())
        .map_err(|err| Error::Data(format!("password hashing failed: {err}")))
}

/// Check a password against a stored Argon2id hash.
pub fn verify_password(password: &str, password_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(password_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

struct NewUser<'a> {
    username: &'a str,
    display_name: &'a str,
    role: &'a str,
    auth_mode: &'a str,
    password_hash: Option<&'a str>,
    oidc_subject: Option<&'a str>,
    oidc_email: Option<&'a str>,
    is_break_glass: bool,
}

fn insert_user(conn: &Connection, user: NewUser<'_>) -> Result<User> {
    let id = new_id();
    let now = timestamp();
    conn.execute(
        "INSERT INTO users (
            id, username, display_name, role, auth_mode, password_hash, oidc_subject, oidc_email,
            is_active, is_break_glass, created_at, updated_at, last_login_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?10, ?10, NULL)",
        params![
            id,
            user.username,
            user.display_name,
            user.role,
            user.auth_mode,
            user.password_hash,
            user.oidc_subject,
            user.oidc_email,
            i64::from(user.is_break_glass),
            now
        ],
    )?;
    get_user(conn, &id)
}

fn find_user_by_oidc_subject(conn: &Connection, subject: &str) -> Result<Option<User>> {
    conn.query_row(
        "SELECT id, username, display_name, role, auth_mode, oidc_subject, oidc_email,
                is_active, is_break_glass, created_at, updated_at, last_login_at
         FROM users
         WHERE oidc_subject = ?1",
        params![subject],
        user_from_row,
    )
    .optional()
    .map_err(Error::from)
}

fn password_hash_for(conn: &Connection, id: &str) -> Result<Option<String>> {
    conn.query_row(
        "SELECT password_hash FROM users WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )
    .optional()
    .map(|value| value.flatten())
    .map_err(Error::from)
}

impl User {
    fn password_hash_missing(&self, conn: &Connection) -> Result<bool> {
        Ok(password_hash_for(conn, &self.id)?.is_none())
    }
}

fn forbid_last_admin(conn: &Connection, id: &str) -> Result<()> {
    let remaining: i64 = conn.query_row(
        "SELECT COUNT(*) FROM users WHERE role = 'admin' AND is_active = 1 AND id != ?1",
        params![id],
        |row| row.get(0),
    )?;
    if remaining == 0 {
        return Err(Error::LastAdmin);
    }
    Ok(())
}

fn user_count(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))
        .map_err(Error::from)
}

fn user_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: row.get(0)?,
        username: row.get(1)?,
        display_name: row.get(2)?,
        role: row.get(3)?,
        auth_mode: row.get(4)?,
        oidc_subject: row.get(5)?,
        oidc_email: row.get(6)?,
        is_active: row.get::<_, i64>(7)? != 0,
        is_break_glass: row.get::<_, i64>(8)? != 0,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        last_login_at: row.get(11)?,
    })
}

fn normalize_username(raw: &str) -> Result<String> {
    let value = raw.trim();
    if value.is_empty() || value.len() > 64 {
        return Err(Error::InvalidUser(
            "username must be 1 to 64 characters".to_string(),
        ));
    }
    if !value
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.')
    {
        return Err(Error::InvalidUser(
            "username may contain letters, digits, '.', '_' and '-'".to_string(),
        ));
    }
    Ok(value.to_string())
}

fn normalize_display_name(raw: &str) -> Result<String> {
    let value = raw.trim();
    if value.is_empty() || value.chars().count() > 80 {
        return Err(Error::InvalidUser(
            "display name must be 1 to 80 characters".to_string(),
        ));
    }
    Ok(value.to_string())
}

fn normalize_role(raw: &str) -> Result<String> {
    match raw.trim() {
        ROLE_ADMIN => Ok(ROLE_ADMIN.to_string()),
        ROLE_MEMBER => Ok(ROLE_MEMBER.to_string()),
        ROLE_VIEWER => Ok(ROLE_VIEWER.to_string()),
        other => Err(Error::InvalidUser(format!("unknown role '{other}'"))),
    }
}

fn normalize_auth_mode(raw: &str) -> Result<String> {
    match raw.trim() {
        AUTH_MODE_LOCAL => Ok(AUTH_MODE_LOCAL.to_string()),
        AUTH_MODE_OIDC => Ok(AUTH_MODE_OIDC.to_string()),
        AUTH_MODE_BOTH => Ok(AUTH_MODE_BOTH.to_string()),
        other => Err(Error::InvalidUser(format!("unknown auth mode '{other}'"))),
    }
}

fn normalize_optional(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
}

fn normalize_email(value: &Option<String>) -> Result<Option<String>> {
    let Some(email) = normalize_optional(value) else {
        return Ok(None);
    };
    if !email.contains('@') || email.len() > 254 {
        return Err(Error::InvalidUser("oidc email is not valid".to_string()));
    }
    Ok(Some(email))
}

fn validate_auth_requirements(
    auth_mode: &str,
    has_password: bool,
    oidc_subject: &Option<String>,
    oidc_email: &Option<String>,
    is_break_glass: bool,
) -> Result<()> {
    let needs_password = auth_mode == AUTH_MODE_LOCAL || auth_mode == AUTH_MODE_BOTH;
    if needs_password && !has_password {
        return Err(Error::InvalidUser(
            "password is required for local login".to_string(),
        ));
    }
    // An SSO-only user can be linked by username, see `find_unlinked_sso_user`.
    // One with a password or the emergency account cannot, so its link has to be said.
    let linked_by_username = auth_mode == AUTH_MODE_OIDC && !is_break_glass;
    if oidc_auth_mode(auth_mode)
        && !linked_by_username
        && oidc_subject.is_none()
        && oidc_email.is_none()
    {
        return Err(Error::InvalidUser(
            "an email address is required to link this account with SSO".to_string(),
        ));
    }
    Ok(())
}

fn oidc_auth_mode(auth_mode: &str) -> bool {
    auth_mode == AUTH_MODE_OIDC || auth_mode == AUTH_MODE_BOTH
}

fn unique_username(
    conn: &Connection,
    preferred_username: Option<&str>,
    display_name: Option<&str>,
    email: Option<&str>,
    subject: &str,
) -> Result<String> {
    let base = preferred_username
        .map(sanitize_username)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            email
                .and_then(|value| value.split('@').next())
                .map(sanitize_username)
                .filter(|value| !value.is_empty())
        })
        .or_else(|| {
            display_name
                .map(sanitize_username)
                .filter(|value| !value.is_empty())
        })
        .unwrap_or_else(|| sanitize_username(subject));
    let base = if base.is_empty() {
        "oidc-user".to_string()
    } else {
        base
    };
    if find_user_by_username(conn, &base)?.is_none() {
        return Ok(base);
    }
    for index in 2..1000 {
        let candidate = format!("{base}-{index}");
        if find_user_by_username(conn, &candidate)?.is_none() {
            return Ok(candidate);
        }
    }
    Err(Error::InvalidUser(
        "could not allocate a username for the SSO account".to_string(),
    ))
}

fn sanitize_username(raw: &str) -> String {
    raw.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.' {
                ch
            } else {
                '-'
            }
        })
        .take(48)
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn new_id() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;

    /// Written by argon2 0.5. Stored passwords must survive an update of the crate.
    #[test]
    fn verifies_a_hash_from_an_earlier_argon2_release() {
        let stored = "$argon2id$v=19$m=19456,t=2,p=1$BwcHBwcHBwcHBwcHBwcHBw$WirmphVnimpP5HzIWYfZ9UCqj+Mux3OTbyRAeZcYnPw";
        assert!(verify_password("household-secret", stored));
        assert!(!verify_password("another-secret", stored));
        let fresh = hash_password("household-secret").unwrap();
        assert!(fresh.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
        assert!(verify_password("household-secret", &fresh));
    }

    #[test]
    fn an_sso_user_named_admin_gets_no_password() {
        let conn = open_in_memory().unwrap();
        let person = provision_oidc_user(
            &conn,
            "sub-a",
            Some("person.a@example.com"),
            None,
            Some("admin"),
            ROLE_ADMIN,
        )
        .unwrap();
        assert_eq!(person.username, BOOTSTRAP_ADMIN_USERNAME);
        let found = bootstrap_users(&conn, Some("household-secret")).unwrap();
        assert_eq!(found, person);
        assert!(!has_password_admin(&conn).unwrap());
    }

    #[test]
    fn a_sign_in_stops_when_the_user_changes_during_the_check() {
        let conn = open_in_memory().unwrap();
        let admin = bootstrap_users(&conn, Some("household-secret")).unwrap();
        let checked = || {
            PasswordLogin::find(&conn, "admin")
                .unwrap()
                .verify("household-secret")
                .unwrap()
        };
        assert_eq!(checked().finish(&conn).unwrap().id, admin.id);

        let inactive = checked();
        conn.execute("UPDATE users SET is_active = 0", []).unwrap();
        assert!(inactive.finish(&conn).is_err());
        conn.execute("UPDATE users SET is_active = 1", []).unwrap();

        let sso_only = checked();
        conn.execute("UPDATE users SET auth_mode = 'oidc'", [])
            .unwrap();
        assert!(sso_only.finish(&conn).is_err());
        conn.execute("UPDATE users SET auth_mode = 'local'", [])
            .unwrap();

        let replaced = checked();
        set_user_password(&conn, &admin.id, "household-secret").unwrap();
        assert!(replaced.finish(&conn).is_err());
        assert!(authenticate_local(&conn, "admin", "household-secret").is_ok());
    }

    #[test]
    fn a_name_that_may_not_sign_in_is_checked_like_the_others() {
        let conn = open_in_memory().unwrap();
        bootstrap_users(&conn, None).unwrap();
        provision_oidc_user(&conn, "sub-a", None, None, Some("person.a"), ROLE_MEMBER).unwrap();
        let cost = |hash: &str| hash.split('$').nth(3).map(str::to_string);
        let real = hash_password("household-secret").unwrap();
        for username in ["nobody", "admin", "person.a"] {
            let login = PasswordLogin::find(&conn, username).unwrap();
            assert_eq!(cost(&login.hash), cost(&real), "{username}");
            assert!(cost(&login.hash).is_some());
            assert!(login.verify("household-secret").is_err());
        }
    }

    #[test]
    fn bootstrap_seeds_one_break_glass_admin() {
        let conn = open_in_memory().unwrap();
        let admin = bootstrap_users(&conn, Some("household-secret")).unwrap();
        assert_eq!(admin.username, "admin");
        assert_eq!(admin.display_name, "Administrator");
        assert_eq!(admin.role, ROLE_ADMIN);
        assert!(admin.is_break_glass);
        let again = bootstrap_users(&conn, Some("household-secret")).unwrap();
        assert_eq!(again.id, admin.id);
        assert_eq!(list_users(&conn).unwrap().len(), 1);
        let signed_in = authenticate_local(&conn, "ADMIN", "household-secret").unwrap();
        assert_eq!(signed_in.id, admin.id);
    }

    #[test]
    fn last_admin_cannot_be_demoted_or_deleted() {
        let conn = open_in_memory().unwrap();
        let admin = bootstrap_users(&conn, Some("household-secret")).unwrap();
        let demote = update_user(
            &conn,
            &admin.id,
            UserUpdate {
                role: Some(ROLE_MEMBER.to_string()),
                ..UserUpdate::default()
            },
        )
        .unwrap_err();
        assert!(matches!(demote, Error::LastAdmin));
        let delete = delete_user(&conn, &admin.id).unwrap_err();
        assert!(matches!(delete, Error::LastAdmin));
    }

    #[test]
    fn oidc_account_lookup_includes_inactive_and_skips_local_only() {
        let conn = open_in_memory().unwrap();
        bootstrap_users(&conn, Some("household-secret")).unwrap();
        let oidc = provision_oidc_user(
            &conn,
            "subject-1",
            Some("user@example.com"),
            Some("Example User"),
            Some("example.user"),
            ROLE_MEMBER,
        )
        .unwrap();
        assert_eq!(oidc.role, ROLE_MEMBER);
        assert_eq!(oidc.username, "example.user");
        assert_eq!(oidc.display_name, "Example User");
        update_user(
            &conn,
            &oidc.id,
            UserUpdate {
                is_active: Some(false),
                ..UserUpdate::default()
            },
        )
        .unwrap();
        assert!(find_oidc_user(&conn, "subject-1", Some("user@example.com"))
            .unwrap()
            .is_none());
        let inactive = find_oidc_account(&conn, "subject-1", Some("user@example.com"))
            .unwrap()
            .expect("inactive oidc row");
        assert!(!inactive.is_active);

        let local = create_user(
            &conn,
            UserCreate {
                username: "local-only".to_string(),
                display_name: "Local Only".to_string(),
                role: ROLE_MEMBER.to_string(),
                auth_mode: AUTH_MODE_LOCAL.to_string(),
                password: Some("household-secret".to_string()),
                oidc_subject: None,
                oidc_email: Some("local@example.com".to_string()),
                is_break_glass: false,
            },
        )
        .unwrap();
        assert!(
            find_oidc_account(&conn, "missing", Some("local@example.com"))
                .unwrap()
                .is_none()
        );
        assert_eq!(local.auth_mode, AUTH_MODE_LOCAL);
    }

    #[test]
    fn oidc_role_sync_keeps_the_last_active_admin() {
        let conn = open_in_memory().unwrap();
        let admin = bootstrap_users(&conn, Some("household-secret")).unwrap();
        let oidc_admin = provision_oidc_user(
            &conn,
            "admin-subject",
            Some("admin-user@example.com"),
            Some("OIDC Admin"),
            None,
            ROLE_ADMIN,
        )
        .unwrap();
        update_user(
            &conn,
            &admin.id,
            UserUpdate {
                is_active: Some(false),
                ..UserUpdate::default()
            },
        )
        .unwrap();
        for role in [ROLE_MEMBER, ROLE_VIEWER] {
            let skipped = sync_oidc_role(&conn, &oidc_admin.id, role).unwrap();
            assert!(skipped.demotion_skipped);
            assert_eq!(skipped.user.role, ROLE_ADMIN);
        }

        update_user(
            &conn,
            &admin.id,
            UserUpdate {
                is_active: Some(true),
                ..UserUpdate::default()
            },
        )
        .unwrap();
        for role in [ROLE_MEMBER, ROLE_VIEWER, ROLE_ADMIN, ROLE_VIEWER] {
            let synced = sync_oidc_role(&conn, &oidc_admin.id, role).unwrap();
            assert!(!synced.demotion_skipped);
            assert_eq!(synced.user.role, role);
        }
    }

    #[test]
    fn a_username_links_only_a_prepared_sso_user() {
        let conn = open_in_memory().unwrap();
        bootstrap_users(&conn, Some("household-secret")).unwrap();
        let prepare = |username: &str, role: &str, mode: &str, email: Option<&str>| {
            create_user(
                &conn,
                UserCreate {
                    username: username.to_string(),
                    display_name: username.to_string(),
                    role: role.to_string(),
                    auth_mode: mode.to_string(),
                    password: (mode != AUTH_MODE_OIDC).then(|| "member-secret-1".to_string()),
                    oidc_subject: None,
                    oidc_email: email.map(str::to_string),
                    is_break_glass: false,
                },
            )
        };
        let found = |username: &str, role: &str| {
            find_unlinked_sso_user(&conn, username, role)
                .unwrap()
                .map(|user| user.username)
        };
        let member = prepare("person.a", ROLE_MEMBER, AUTH_MODE_OIDC, None).unwrap();
        let admin = prepare("person.b", ROLE_ADMIN, AUTH_MODE_OIDC, None).unwrap();
        prepare("person.c", ROLE_MEMBER, AUTH_MODE_LOCAL, None).unwrap();
        let email = Some("person@example.com");
        prepare("person.d", ROLE_MEMBER, AUTH_MODE_BOTH, email).unwrap();
        prepare("person.e", ROLE_MEMBER, AUTH_MODE_OIDC, email).unwrap();
        assert!(prepare("person.f", ROLE_MEMBER, AUTH_MODE_BOTH, None).is_err());

        assert_eq!(found("Person.A", ROLE_MEMBER).as_deref(), Some("person.a"));
        assert_eq!(found("person.b", ROLE_ADMIN).as_deref(), Some("person.b"));
        for role in [ROLE_MEMBER, ROLE_VIEWER] {
            assert_eq!(found("person.b", role), None);
        }
        assert_eq!(found("person.a", ROLE_VIEWER).as_deref(), Some("person.a"));
        let others = ["admin", "person.c", "person.d", "person.e", "nobody"];
        assert_eq!(
            others.map(|name| found(name, ROLE_ADMIN)),
            [const { None }; 5]
        );

        update_user(
            &conn,
            &admin.id,
            UserUpdate {
                is_active: Some(false),
                ..UserUpdate::default()
            },
        )
        .unwrap();
        assert_eq!(found("person.b", ROLE_MEMBER).as_deref(), Some("person.b"));
        bind_oidc_subject(&conn, &member.id, "subject-a").unwrap();
        assert_eq!(found("person.a", ROLE_MEMBER), None);
    }

    #[test]
    fn bind_oidc_subject_fills_an_empty_subject() {
        let conn = open_in_memory().unwrap();
        bootstrap_users(&conn, Some("household-secret")).unwrap();
        let user = create_user(
            &conn,
            UserCreate {
                username: "email-only".to_string(),
                display_name: "Email Only".to_string(),
                role: ROLE_MEMBER.to_string(),
                auth_mode: AUTH_MODE_OIDC.to_string(),
                password: None,
                oidc_subject: None,
                oidc_email: Some("email-only@example.com".to_string()),
                is_break_glass: false,
            },
        )
        .unwrap();
        assert!(user.oidc_subject.is_none());
        let bound = bind_oidc_subject(&conn, &user.id, "bound-subject").unwrap();
        assert_eq!(bound.oidc_subject.as_deref(), Some("bound-subject"));
    }
}
