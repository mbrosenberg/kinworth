//! Runtime configuration from environment variables and CLI flags.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use clap::{Parser, ValueEnum};
use kinworth_core::{AppSettings, BackupSettings};

const DEFAULT_DB_PATH: &str = "./kinworth.db";
const DEFAULT_BIND: &str = "0.0.0.0:8080";
const DEFAULT_STATIC_DIR: &str = "apps/web/dist";

/// Command-line flags. Each flag falls back to the matching environment variable.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "kinworth-server",
    about = "Kinworth home-network server",
    version
)]
pub struct Cli {
    /// SQLite ledger path.
    #[arg(long, env = "KINWORTH_DB_PATH", default_value = DEFAULT_DB_PATH)]
    pub db_path: PathBuf,
    /// Address the HTTP server binds to.
    #[arg(long, env = "KINWORTH_BIND", default_value = DEFAULT_BIND)]
    pub bind: String,
    /// Directory that holds the built React app.
    #[arg(long, env = "KINWORTH_STATIC_DIR", default_value = DEFAULT_STATIC_DIR)]
    pub static_dir: PathBuf,
    /// Code the first visitor enters to set the server up. Random and logged when unset.
    #[arg(long, env = "KINWORTH_SETUP_CODE", hide_env_values = true)]
    pub setup_code: Option<String>,
    /// Ask a running server on this machine for its health, then exit.
    #[arg(long)]
    pub healthcheck: bool,
    /// Form of the log. `json` writes one JSON object per line, for a log collector.
    #[arg(long, env = "KINWORTH_LOG_FORMAT", value_enum, default_value = "text")]
    pub log_format: LogFormat,
    /// Hours between background price and FX refreshes, at most 168. Unset or 0 leaves
    /// only the refresh before the daily snapshot. First start only: later the value
    /// from the settings page counts.
    #[arg(long, env = "KINWORTH_REFRESH_INTERVAL_HOURS")]
    pub refresh_interval_hours: Option<u64>,
    /// Daily auto-snapshot. Defaults to enabled. Set false or 0 to disable.
    #[arg(long, env = "KINWORTH_SNAPSHOT_ENABLED", default_value = "true")]
    pub snapshot_enabled: String,
    /// Local clock time for the daily snapshot, `HH:MM`.
    #[arg(long, env = "KINWORTH_SNAPSHOT_TIME", default_value = "22:30")]
    pub snapshot_time: String,
    /// Time zone used for the daily snapshot clock.
    #[arg(long, env = "KINWORTH_SNAPSHOT_TZ", default_value = "Europe/Zurich")]
    pub snapshot_tz: String,
    /// Folder for the automatic backups. Defaults to `backups` next to the ledger.
    #[arg(long, env = "KINWORTH_BACKUP_DIR")]
    pub backup_dir: Option<PathBuf>,
    /// Daily backup. Defaults to enabled. Set false or 0 to disable. First start only,
    /// like the next two: later the values from the settings page count.
    #[arg(long, env = "KINWORTH_BACKUP_ENABLED", default_value = "true")]
    pub backup_enabled: String,
    /// Local clock time for the daily backup, `HH:MM`, in the time zone of the snapshot.
    #[arg(long, env = "KINWORTH_BACKUP_TIME", default_value = "02:15")]
    pub backup_time: String,
    /// Number of automatic backups to keep, at most 365.
    #[arg(long, env = "KINWORTH_BACKUP_KEEP", default_value_t = 14)]
    pub backup_keep: u32,
    /// Open a plaintext ledger with no login. For offline tests only.
    #[arg(long, env = "KINWORTH_INSECURE_NO_AUTH", default_value = "false")]
    pub insecure_no_auth: String,
    /// Public OIDC issuer URL. Unset leaves SSO to the settings page.
    #[arg(long, env = "KINWORTH_OIDC_ISSUER_URL")]
    pub oidc_issuer_url: Option<String>,
    /// Optional server-to-server issuer URL used inside Docker networks.
    #[arg(long, env = "KINWORTH_OIDC_INTERNAL_ISSUER_URL")]
    pub oidc_internal_issuer_url: Option<String>,
    /// OIDC client identifier. Required when SSO is enabled.
    #[arg(long, env = "KINWORTH_OIDC_CLIENT_ID")]
    pub oidc_client_id: Option<String>,
    /// OIDC client secret. Required when SSO is enabled.
    #[arg(long, env = "KINWORTH_OIDC_CLIENT_SECRET", hide_env_values = true)]
    pub oidc_client_secret: Option<String>,
    /// Display name for the SSO button. Defaults to `SSO`.
    #[arg(long, env = "KINWORTH_OIDC_PROVIDER_NAME")]
    pub oidc_provider_name: Option<String>,
    /// Comma-separated allowlist of OIDC `sub` values.
    #[arg(long, env = "KINWORTH_OIDC_ALLOWED_SUBJECTS")]
    pub oidc_allowed_subjects: Option<String>,
    /// Comma-separated allowlist of emails, matched case-insensitively.
    #[arg(long, env = "KINWORTH_OIDC_ALLOWED_EMAILS")]
    pub oidc_allowed_emails: Option<String>,
    /// Comma-separated OIDC groups that map to the admin role.
    #[arg(long, env = "KINWORTH_OIDC_ADMIN_GROUPS")]
    pub oidc_admin_groups: Option<String>,
    /// Comma-separated OIDC groups that map to the member role.
    #[arg(long, env = "KINWORTH_OIDC_MEMBER_GROUPS")]
    pub oidc_member_groups: Option<String>,
    /// Comma-separated OIDC groups that map to the read-only viewer role.
    #[arg(long, env = "KINWORTH_OIDC_VIEWER_GROUPS")]
    pub oidc_viewer_groups: Option<String>,
    /// OIDC scopes. Defaults to `openid profile email groups`.
    #[arg(long, env = "KINWORTH_OIDC_SCOPES")]
    pub oidc_scopes: Option<String>,
}

/// How the server writes its log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    Text,
    Json,
}

/// Optional OpenID Connect settings. SSO stays off unless an issuer URL is set.
#[derive(Clone, PartialEq, Eq)]
pub struct OidcConfig {
    pub issuer_url: String,
    pub internal_issuer_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub provider_name: String,
    pub allowed_subjects: Vec<String>,
    pub allowed_emails: Vec<String>,
    pub admin_groups: Vec<String>,
    pub member_groups: Vec<String>,
    pub viewer_groups: Vec<String>,
    pub scopes: String,
}

/// Leaves the client secret out, so it cannot end up in a log.
impl std::fmt::Debug for OidcConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OidcConfig")
            .field("issuer_url", &self.issuer_url)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// Why single sign-on settings cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OidcConfigError {
    Issuer,
    InternalIssuer,
    ClientId,
    ClientSecret,
    /// Neither groups nor a list say who may sign in.
    Access,
}

impl OidcConfig {
    /// True when at least one admin, member, or viewer group is configured.
    pub fn group_mapping_enabled(&self) -> bool {
        [&self.admin_groups, &self.member_groups, &self.viewer_groups]
            .iter()
            .any(|groups| !groups.is_empty())
    }

    /// True when both name the same client at the same provider.
    pub fn same_client(&self, other: &Self) -> bool {
        self.issuer_url == other.issuer_url
            && self.internal_issuer_url == other.internal_issuer_url
            && self.client_id == other.client_id
    }

    /// Parse optional OIDC settings. Returns `Ok(None)` when the issuer is unset.
    #[allow(clippy::too_many_arguments)]
    pub fn parse(
        issuer_url: Option<&str>,
        internal_issuer_url: Option<&str>,
        client_id: Option<&str>,
        client_secret: Option<&str>,
        provider_name: Option<&str>,
        allowed_subjects: Option<&str>,
        allowed_emails: Option<&str>,
        admin_groups: Option<&str>,
        member_groups: Option<&str>,
        viewer_groups: Option<&str>,
        scopes: Option<&str>,
    ) -> Result<Option<Self>, String> {
        let Some(issuer) = nonempty(issuer_url) else {
            return Ok(None);
        };
        let text = |value: Option<&str>| nonempty(value).unwrap_or_default().to_string();
        Self {
            issuer_url: issuer.to_string(),
            internal_issuer_url: text(internal_issuer_url),
            client_id: text(client_id),
            client_secret: text(client_secret),
            provider_name: nonempty(provider_name).unwrap_or("SSO").to_string(),
            allowed_subjects: split_csv(allowed_subjects),
            allowed_emails: split_csv(allowed_emails),
            admin_groups: split_csv(admin_groups),
            member_groups: split_csv(member_groups),
            viewer_groups: split_csv(viewer_groups),
            scopes: text(scopes),
        }
        .checked()
        .map(Some)
        .map_err(|err| match err {
            OidcConfigError::Issuer => format!(
                "invalid KINWORTH_OIDC_ISSUER_URL '{issuer}': expected an http(s) URL"
            ),
            OidcConfigError::InternalIssuer => format!(
                "invalid KINWORTH_OIDC_INTERNAL_ISSUER_URL '{}': expected an http(s) URL",
                text(internal_issuer_url)
            ),
            OidcConfigError::ClientId => "OIDC is enabled (KINWORTH_OIDC_ISSUER_URL is set) but KINWORTH_OIDC_CLIENT_ID is missing".to_string(),
            OidcConfigError::ClientSecret => "OIDC is enabled (KINWORTH_OIDC_ISSUER_URL is set) but KINWORTH_OIDC_CLIENT_SECRET is missing".to_string(),
            OidcConfigError::Access => "OIDC is enabled but neither group mapping (KINWORTH_OIDC_ADMIN_GROUPS, KINWORTH_OIDC_MEMBER_GROUPS or KINWORTH_OIDC_VIEWER_GROUPS) nor an allowlist (KINWORTH_OIDC_ALLOWED_SUBJECTS or KINWORTH_OIDC_ALLOWED_EMAILS) is set".to_string(),
        })
    }

    /// Configuration from the settings page. The button name is kept elsewhere.
    pub fn from_settings(
        settings: &kinworth_core::OidcClientSettings,
    ) -> Result<Self, OidcConfigError> {
        let issuer_url = strip_discovery_path(&settings.issuer_url);
        let internal_issuer_url = strip_discovery_path(&settings.internal_issuer_url);
        if !plain_address(issuer_url) {
            return Err(OidcConfigError::Issuer);
        }
        if !plain_address(internal_issuer_url) {
            return Err(OidcConfigError::InternalIssuer);
        }
        Self {
            issuer_url: issuer_url.to_string(),
            internal_issuer_url: internal_issuer_url.to_string(),
            client_id: settings.client_id.trim().to_string(),
            client_secret: settings.client_secret.trim().to_string(),
            provider_name: "SSO".to_string(),
            allowed_subjects: Vec::new(),
            allowed_emails: clean_list(&settings.allowed_emails),
            admin_groups: clean_list(&settings.admin_groups),
            member_groups: clean_list(&settings.member_groups),
            viewer_groups: clean_list(&settings.viewer_groups),
            scopes: String::new(),
        }
        .checked()
    }

    /// The part of this configuration that the settings page stores.
    pub fn to_settings(&self) -> kinworth_core::OidcClientSettings {
        let internal = if self.internal_issuer_url == self.issuer_url {
            String::new()
        } else {
            self.internal_issuer_url.clone()
        };
        kinworth_core::OidcClientSettings {
            issuer_url: self.issuer_url.clone(),
            internal_issuer_url: internal,
            client_id: self.client_id.clone(),
            client_secret: self.client_secret.clone(),
            admin_groups: self.admin_groups.clone(),
            member_groups: self.member_groups.clone(),
            viewer_groups: self.viewer_groups.clone(),
            allowed_emails: self.allowed_emails.clone(),
        }
    }

    /// Fill in defaults and refuse settings nobody, or everybody, could sign in with.
    fn checked(mut self) -> Result<Self, OidcConfigError> {
        self.issuer_url = normalize_issuer_url(&self.issuer_url).ok_or(OidcConfigError::Issuer)?;
        self.internal_issuer_url = if self.internal_issuer_url.is_empty() {
            self.issuer_url.clone()
        } else {
            normalize_issuer_url(&self.internal_issuer_url)
                .ok_or(OidcConfigError::InternalIssuer)?
        };
        if self.client_id.is_empty() {
            return Err(OidcConfigError::ClientId);
        }
        if self.client_secret.is_empty() {
            return Err(OidcConfigError::ClientSecret);
        }
        if self.allowed_subjects.is_empty()
            && self.allowed_emails.is_empty()
            && !self.group_mapping_enabled()
        {
            return Err(OidcConfigError::Access);
        }
        for email in &mut self.allowed_emails {
            email.make_ascii_lowercase();
        }
        self.scopes = resolve_scopes(Some(&self.scopes), self.group_mapping_enabled());
        Ok(self)
    }
}

/// Daily auto-snapshot schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotSchedule {
    pub enabled: bool,
    pub time: String,
    pub timezone: String,
}

impl From<&AppSettings> for SnapshotSchedule {
    fn from(settings: &AppSettings) -> Self {
        Self {
            enabled: settings.snapshot_enabled,
            time: settings.snapshot_time.clone(),
            timezone: settings.snapshot_tz.clone(),
        }
    }
}

/// Folder of the automatic backups, and their settings for a ledger without any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupConfig {
    pub dir: PathBuf,
    pub defaults: BackupSettings,
}

impl BackupConfig {
    /// The defaults, with the folder next to the ledger.
    pub fn beside(db_path: &Path) -> Self {
        Self {
            dir: kinworth_core::db_dir(db_path).join("backups"),
            defaults: BackupSettings::default(),
        }
    }
}

/// Live settings that the admin console can change without a restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSettings {
    pub snapshot: SnapshotSchedule,
    pub refresh_interval_hours: u64,
    pub oidc_enabled: bool,
    pub oidc_provider_name: String,
    /// Identity provider from the settings page. Only known while the ledger is
    /// open, because it is stored there. One from the environment wins over it.
    pub oidc_client: Option<OidcConfig>,
}

impl RuntimeSettings {
    pub fn from_config(config: &Config) -> Self {
        let settings = &config.settings;
        Self {
            snapshot: settings.into(),
            refresh_interval_hours: u64::from(settings.refresh_interval_hours),
            oidc_enabled: settings.oidc_enabled,
            oidc_provider_name: settings.oidc_provider_name.clone(),
            oidc_client: None,
        }
    }

    pub fn defaults(&self) -> AppSettings {
        AppSettings {
            oidc_enabled: self.oidc_enabled,
            oidc_provider_name: self.oidc_provider_name.clone(),
            refresh_interval_hours: self.refresh_interval_hours as u32,
            snapshot_enabled: self.snapshot.enabled,
            snapshot_time: self.snapshot.time.clone(),
            snapshot_tz: self.snapshot.timezone.clone(),
        }
    }

    pub fn apply_stored(&mut self, stored: &AppSettings) {
        self.oidc_enabled = stored.oidc_enabled;
        self.oidc_provider_name = stored.oidc_provider_name.clone();
        self.refresh_interval_hours = u64::from(stored.refresh_interval_hours);
        self.snapshot = stored.into();
    }
}

const MIN_SETUP_CODE_LENGTH: usize = 8;

/// Resolved server settings.
#[derive(Debug, Clone)]
pub struct Config {
    pub db_path: PathBuf,
    pub bind: SocketAddr,
    pub static_dir: PathBuf,
    pub setup_code: Option<String>,
    /// Starting values for a ledger without settings of its own.
    pub settings: AppSettings,
    pub backup: BackupConfig,
    pub insecure_no_auth: bool,
    pub oidc: Option<OidcConfig>,
}

impl Config {
    pub fn from_cli(cli: Cli) -> Result<Self, String> {
        let bind = cli
            .bind
            .parse()
            .map_err(|err| format!("invalid KINWORTH_BIND: {err}"))?;
        let backup = BackupConfig {
            dir: cli
                .backup_dir
                .unwrap_or_else(|| BackupConfig::beside(&cli.db_path).dir),
            defaults: kinworth_core::validate_backup_settings(&BackupSettings {
                enabled: parse_enabled(&cli.backup_enabled),
                time: cli.backup_time,
                keep: cli.backup_keep,
            })
            .map_err(|err| {
                format!("invalid KINWORTH_BACKUP_TIME or KINWORTH_BACKUP_KEEP: {err}")
            })?,
        };
        let setup_code = cli
            .setup_code
            .map(|code| code.trim().to_string())
            .filter(|code| !code.is_empty());
        if setup_code.as_deref().is_some_and(|code| {
            code.chars().filter(char::is_ascii_alphanumeric).count() < MIN_SETUP_CODE_LENGTH
        }) {
            return Err(format!(
                "KINWORTH_SETUP_CODE needs at least {MIN_SETUP_CODE_LENGTH} letters or digits"
            ));
        }
        let oidc = OidcConfig::parse(
            cli.oidc_issuer_url.as_deref(),
            cli.oidc_internal_issuer_url.as_deref(),
            cli.oidc_client_id.as_deref(),
            cli.oidc_client_secret.as_deref(),
            cli.oidc_provider_name.as_deref(),
            cli.oidc_allowed_subjects.as_deref(),
            cli.oidc_allowed_emails.as_deref(),
            cli.oidc_admin_groups.as_deref(),
            cli.oidc_member_groups.as_deref(),
            cli.oidc_viewer_groups.as_deref(),
            cli.oidc_scopes.as_deref(),
        )?;
        let hours = cli.refresh_interval_hours.unwrap_or(0);
        let settings = starting_settings(
            &cli.snapshot_enabled,
            cli.snapshot_time,
            cli.snapshot_tz,
            u32::try_from(hours).unwrap_or(u32::MAX),
            oidc.as_ref(),
        )?;
        Ok(Self {
            db_path: cli.db_path,
            bind,
            static_dir: cli.static_dir,
            setup_code,
            settings,
            backup,
            insecure_no_auth: parse_flag(&cli.insecure_no_auth),
            oidc,
        })
    }
}

/// Settings that the first unlock stores.
///
/// A value that the ledger refuses would keep it from opening, so it has to stop
/// the start instead. Each value goes through the check of the ledger on its own,
/// so that the message can name the variable.
fn starting_settings(
    snapshot_enabled: &str,
    snapshot_time: String,
    snapshot_tz: String,
    refresh_interval_hours: u32,
    oidc: Option<&OidcConfig>,
) -> Result<AppSettings, String> {
    let checked = |name: &str, settings: AppSettings| {
        kinworth_core::validate_app_settings(&settings)
            .map_err(|err| format!("invalid {name}: {err}"))
    };
    let mut settings = AppSettings {
        oidc_enabled: oidc.is_some(),
        snapshot_enabled: parse_enabled(snapshot_enabled),
        ..AppSettings::default()
    };
    settings.snapshot_time = snapshot_time;
    settings = checked("KINWORTH_SNAPSHOT_TIME", settings)?;
    settings.snapshot_tz = snapshot_tz;
    settings = checked("KINWORTH_SNAPSHOT_TZ", settings)?;
    settings.refresh_interval_hours = refresh_interval_hours;
    settings = checked("KINWORTH_REFRESH_INTERVAL_HOURS", settings)?;
    if let Some(oidc) = oidc {
        settings.oidc_provider_name = oidc.provider_name.clone();
    }
    checked("KINWORTH_OIDC_PROVIDER_NAME", settings)
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn resolve_scopes(raw: Option<&str>, group_mapping: bool) -> String {
    let mut scopes = nonempty(raw)
        .unwrap_or("openid profile email groups")
        .to_string();
    if group_mapping && !scope_contains(&scopes, "groups") {
        if !scopes.is_empty() {
            scopes.push(' ');
        }
        scopes.push_str("groups");
    }
    scopes
}

pub(crate) fn scope_contains(scopes: &str, wanted: &str) -> bool {
    scopes
        .split_whitespace()
        .any(|scope| scope.eq_ignore_ascii_case(wanted))
}

fn split_csv(value: Option<&str>) -> Vec<String> {
    nonempty(value)
        .map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn normalize_issuer_url(raw: &str) -> Option<String> {
    let value = raw.trim().trim_end_matches('/');
    let host = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))?;
    (!host.is_empty()).then(|| value.to_string())
}

/// People often copy the address of the discovery document instead of the issuer.
fn strip_discovery_path(raw: &str) -> &str {
    let value = raw.trim();
    value
        .strip_suffix("/.well-known/openid-configuration")
        .unwrap_or(value)
}

/// Without credentials, a query, or a typing error in the middle.
fn plain_address(value: &str) -> bool {
    !value.contains(|ch: char| ch.is_whitespace() || matches!(ch, '@' | '?' | '#'))
}

/// Trim every entry and drop empty and repeated ones.
fn clean_list(values: &[String]) -> Vec<String> {
    let mut cleaned: Vec<String> = Vec::new();
    for value in values.iter().map(|value| value.trim()) {
        if !value.is_empty() && !cleaned.iter().any(|known| known == value) {
            cleaned.push(value.to_string());
        }
    }
    cleaned
}

fn parse_enabled(raw: &str) -> bool {
    !matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "0" | "false" | "no" | "off"
    )
}

fn parse_flag(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backups_go_next_to_the_ledger_unless_a_folder_is_set() {
        let config = |args: &[&str]| {
            Config::from_cli(Cli::parse_from(
                [&["kinworth-server", "--db-path=/data/kinworth.db"], args].concat(),
            ))
        };
        let backup = config(&[]).unwrap().backup;
        assert_eq!(backup, BackupConfig::beside(Path::new("/data/kinworth.db")));
        assert_eq!(backup.dir, Path::new("/data/backups"));
        assert_eq!(backup.defaults, BackupSettings::default());

        let backup = config(&[
            "--backup-dir=/mnt/disk",
            "--backup-enabled=0",
            "--backup-keep=3",
        ])
        .unwrap()
        .backup;
        assert_eq!(backup.dir, Path::new("/mnt/disk"));
        assert!(!backup.defaults.enabled);
        assert_eq!(backup.defaults.keep, 3);

        for wrong in ["--backup-keep=0", "--backup-time=25:00"] {
            let err = config(&[wrong]).unwrap_err();
            assert!(err.contains("KINWORTH_BACKUP_"), "{err}");
        }
    }

    #[test]
    fn refuses_values_that_the_ledger_would_not_open_with() {
        let config = |args: &[&str]| {
            Config::from_cli(Cli::parse_from([&["kinworth-server"], args].concat()))
        };
        assert!(config(&["--refresh-interval-hours", "168"]).is_ok());
        let err = config(&["--refresh-interval-hours", "169"]).unwrap_err();
        assert!(err.contains("between 0 and 168"), "{err}");
        for (flag, variable) in [
            (
                "--refresh-interval-hours=4294967296",
                "KINWORTH_REFRESH_INTERVAL_HOURS",
            ),
            ("--snapshot-time=25:00", "KINWORTH_SNAPSHOT_TIME"),
            ("--snapshot-tz=Mars/Olympus", "KINWORTH_SNAPSHOT_TZ"),
        ] {
            let err = config(&[flag]).unwrap_err();
            assert!(err.contains(variable), "{err}");
        }
        let long_name = "x".repeat(41);
        let sso = |name: &str| {
            config(&[
                "--oidc-issuer-url=https://idp.example.com",
                "--oidc-client-id=id",
                "--oidc-client-secret=secret",
                "--oidc-allowed-subjects=sub",
                &format!("--oidc-provider-name={name}"),
            ])
        };
        assert!(sso("Example IdP").is_ok());
        let err = sso(&long_name).unwrap_err();
        assert!(err.contains("KINWORTH_OIDC_PROVIDER_NAME"), "{err}");

        let settings = config(&["--snapshot-time=7:05", "--snapshot-enabled=0"])
            .unwrap()
            .settings;
        assert_eq!(settings.snapshot_time, "07:05");
        assert!(!settings.snapshot_enabled);
        assert_eq!(config(&[]).unwrap().settings, AppSettings::default());
    }

    #[test]
    fn the_log_is_text_unless_json_is_asked_for() {
        let format = |args: &[&str]| {
            Cli::try_parse_from([&["kinworth-server"], args].concat()).map(|cli| cli.log_format)
        };
        assert_eq!(format(&[]).unwrap(), LogFormat::Text);
        assert_eq!(format(&["--log-format=json"]).unwrap(), LogFormat::Json);
        assert!(format(&["--log-format=xml"]).is_err());
    }

    #[test]
    fn oidc_stays_off_when_issuer_is_unset() {
        let parsed = OidcConfig::parse(
            None, None, None, None, None, None, None, None, None, None, None,
        )
        .unwrap();
        assert!(parsed.is_none());
        let parsed = OidcConfig::parse(
            Some("  "),
            None,
            Some("id"),
            Some("secret"),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        assert!(parsed.is_none());
    }

    #[test]
    fn oidc_rejects_missing_secret_or_allowlist() {
        let missing_secret = OidcConfig::parse(
            Some("https://idp.example.com"),
            None,
            Some("kinworth"),
            None,
            None,
            Some("user-1"),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap_err();
        assert!(missing_secret.contains("KINWORTH_OIDC_CLIENT_SECRET"));

        let missing_id = OidcConfig::parse(
            Some("https://idp.example.com"),
            None,
            None,
            Some("secret"),
            None,
            Some("user-1"),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap_err();
        assert!(missing_id.contains("KINWORTH_OIDC_CLIENT_ID"));

        let missing_allowlist = OidcConfig::parse(
            Some("https://idp.example.com"),
            None,
            Some("kinworth"),
            Some("secret"),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap_err();
        assert!(missing_allowlist.contains("KINWORTH_OIDC_ALLOWED_SUBJECTS"));
        assert!(missing_allowlist.contains("KINWORTH_OIDC_ADMIN_GROUPS"));
    }

    #[test]
    fn oidc_accepts_a_complete_allowlisted_configuration() {
        let parsed = OidcConfig::parse(
            Some("https://idp.example.com/"),
            Some("http://dex:5556/"),
            Some("kinworth"),
            Some("secret"),
            None,
            Some(" user-1, user-2 "),
            Some("user.one@example.com"),
            None,
            None,
            None,
            None,
        )
        .unwrap()
        .expect("oidc enabled");
        assert_eq!(parsed.issuer_url, "https://idp.example.com");
        assert_eq!(parsed.internal_issuer_url, "http://dex:5556");
        assert_eq!(parsed.provider_name, "SSO");
        assert_eq!(parsed.scopes, "openid profile email groups");
        assert_eq!(parsed.allowed_subjects, vec!["user-1", "user-2"]);
        assert_eq!(parsed.allowed_emails, vec!["user.one@example.com"]);
        assert!(!parsed.group_mapping_enabled());
    }

    #[test]
    fn settings_become_a_configuration_and_back() {
        let settings = kinworth_core::OidcClientSettings {
            issuer_url: " https://idp.example.com/.well-known/openid-configuration ".to_string(),
            client_id: " kinworth ".to_string(),
            client_secret: "secret".to_string(),
            admin_groups: vec![" admins ".to_string(), "admins".to_string(), String::new()],
            viewer_groups: vec!["guests".to_string()],
            allowed_emails: vec!["Person@Example.com".to_string()],
            ..Default::default()
        };
        let config = OidcConfig::from_settings(&settings).unwrap();
        assert_eq!(config.issuer_url, "https://idp.example.com");
        assert_eq!(config.internal_issuer_url, "https://idp.example.com");
        assert_eq!(config.client_id, "kinworth");
        assert_eq!(config.admin_groups, vec!["admins"]);
        assert_eq!(config.viewer_groups, vec!["guests"]);
        assert_eq!(config.allowed_emails, vec!["person@example.com"]);
        assert_eq!(config.scopes, "openid profile email groups");
        assert!(!format!("{config:?}").contains("client_secret"));
        assert_eq!(
            OidcConfig::from_settings(&config.to_settings()).unwrap(),
            config
        );
        assert_eq!(config.to_settings().internal_issuer_url, "");
        for address in ["idp.example.com", "https://", "https://a@b", "https://a b"] {
            let settings = kinworth_core::OidcClientSettings {
                issuer_url: address.to_string(),
                ..settings.clone()
            };
            let err = OidcConfig::from_settings(&settings).unwrap_err();
            assert_eq!(err, OidcConfigError::Issuer, "{address}");
        }
    }

    #[test]
    fn oidc_accepts_group_mapping_without_an_allowlist() {
        let parsed = OidcConfig::parse(
            Some("https://idp.example.com"),
            None,
            Some("kinworth"),
            Some("secret"),
            None,
            None,
            None,
            Some(" kinworth-admins "),
            Some("kinworth-users"),
            None,
            Some("openid profile email"),
        )
        .unwrap()
        .expect("oidc enabled");
        assert!(parsed.group_mapping_enabled());
        assert_eq!(parsed.admin_groups, vec!["kinworth-admins"]);
        assert_eq!(parsed.member_groups, vec!["kinworth-users"]);
        assert!(parsed.allowed_subjects.is_empty());
        assert!(parsed.allowed_emails.is_empty());
        assert_eq!(parsed.scopes, "openid profile email groups");
    }
}
