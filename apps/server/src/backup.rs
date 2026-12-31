//! Backup archives: writing them, the folder of the automatic ones, and their retention.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use chrono::{DateTime, Duration, NaiveDateTime, SecondsFormat, Utc};
use kinworth_core::{AuditAction, BackupResult, BackupSettings, Error, Result};

use crate::audit::Event;
use crate::config::BackupConfig;
use crate::openbao;
use crate::problems::Problem;
use crate::routes::{with_ledger_core, AppState};
use crate::vault::Vault;

const NAME_START: &str = "kinworth-backup-";
const NAME_END: &str = ".tar";
const NAME_STAMP: &str = "%Y%m%dT%H%M%SZ";

/// Name of an archive until it is complete. A crash leaves at most this one in
/// the backup folder.
const PARTIAL_NAME: &str = ".kinworth-backup.partial";

/// Start of the folder next to the ledger that holds its copy while an archive is
/// written. A few random letters and digits follow.
const WORK_START: &str = ".kinworth-backup-";
const WORK_RANDOM: usize = 6;

/// One finished archive in the backup folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BackupFile {
    pub name: String,
    pub at: DateTime<Utc>,
    pub size: u64,
}

/// Live settings and last result of the automatic backups.
pub struct BackupRuntime {
    dir: PathBuf,
    defaults: BackupSettings,
    /// Held while an archive is written, so that two never overlap.
    writing: Mutex<()>,
    live: Mutex<Live>,
}

struct Live {
    settings: BackupSettings,
    /// False while `settings` are only the starting values.
    from_ledger: bool,
    last_result: Option<BackupResult>,
}

impl BackupRuntime {
    pub(crate) fn new(config: &BackupConfig) -> Self {
        Self {
            dir: config.dir.clone(),
            defaults: config.defaults.clone(),
            writing: Mutex::new(()),
            live: Mutex::new(Live {
                settings: config.defaults.clone(),
                from_ledger: false,
                last_result: None,
            }),
        }
    }

    /// Read what the ledger holds. Every unlock calls this once.
    pub(crate) fn load(&self, conn: &kinworth_core::Connection) -> Result<()> {
        let settings = kinworth_core::load_or_seed_backup_settings(conn, &self.defaults)?;
        let stored = kinworth_core::load_backup_result(conn)?;
        let mut live = lock(&self.live);
        live.settings = settings;
        live.from_ledger = true;
        live.last_result = live.last_result.take().or(stored);
        Ok(())
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    pub(crate) fn settings(&self) -> BackupSettings {
        lock(&self.live).settings.clone()
    }

    /// Settings for the automatic backups. Nothing until they were read from the
    /// ledger, which may say something else than the starting values.
    pub(crate) fn schedule(&self) -> Option<BackupSettings> {
        let live = lock(&self.live);
        live.from_ledger.then(|| live.settings.clone())
    }

    pub(crate) fn apply(&self, settings: BackupSettings) {
        let mut live = lock(&self.live);
        live.settings = settings;
        live.from_ledger = true;
    }

    pub(crate) fn last_result(&self) -> Option<BackupResult> {
        lock(&self.live).last_result.clone()
    }

    fn last_failed(&self) -> bool {
        self.last_result().is_some_and(|last| !last.ok)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Write one backup into the folder, then delete the ones that are too old.
///
/// The outcome is kept for the settings page, also when nobody waits for it.
/// `asked_by` adds the user to the audit event, and changes nothing for a run
/// that the server starts by itself.
pub(crate) fn run_backup(
    state: &AppState,
    asked_by: impl FnOnce(Event) -> Event,
) -> Result<BackupFile> {
    let _writing = lock(&state.backup.writing);
    let dir = state.backup.dir();
    let outcome = write_to_folder(&state.vault, dir, Utc::now());
    match &outcome {
        Ok(file) => {
            tracing::info!("wrote backup {}", file.name);
            delete_old(dir, state.backup.settings().keep, &file.name);
        }
        // Someone locked the ledger meanwhile. The next unlock makes up for it.
        Err(_) if !state.vault.is_unlocked() => return outcome,
        Err(err) => tracing::error!("backup failed: {err}"),
    }
    let result = BackupResult {
        ok: outcome.is_ok(),
        at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        detail: outcome.as_ref().err().map(Error::to_string),
    };
    lock(&state.backup.live).last_result = Some(result.clone());
    // On a full disk this fails as well. The result in memory still counts.
    if let Err(err) = with_ledger_core(state, |conn| {
        kinworth_core::save_backup_result(conn, &result)
    }) {
        tracing::warn!("could not store the result of the backup: {err}");
    }
    note_backup_health(state);
    let event = match &outcome {
        Ok(file) => Event::new(AuditAction::BackupCreated).on(&file.name),
        Err(_) => Event::failed(AuditAction::BackupCreated),
    };
    asked_by(event).record(state);
    outcome
}

/// Write a backup when the newest one is older than a day, because the server
/// was down or locked, or when the last run failed.
pub(crate) fn catch_up(state: &AppState) {
    if state.backup.last_failed()
        || newest_is_older_than(state.backup.dir(), Duration::hours(26), Utc::now())
    {
        // The failure is logged and kept by the run itself.
        let _ = run_backup(state, |event| event);
    } else {
        note_backup_health(state);
    }
}

/// Without automatic backups there is nothing to report.
pub(crate) fn forget_problems(state: &AppState) {
    state.problems.forget(Problem::BackupFailed);
    state.problems.forget(Problem::BackupOverdue);
}

/// Say whether the automatic backups need attention.
fn note_backup_health(state: &AppState) {
    if !state.backup.settings().enabled {
        return forget_problems(state);
    }
    state
        .problems
        .set(Problem::BackupFailed, state.backup.last_failed());
    state
        .problems
        .set(Problem::BackupOverdue, is_overdue(state.backup.dir()));
}

/// True when there are backups, but none from the last 48 hours.
pub(crate) fn is_overdue(dir: &Path) -> bool {
    let has_any = list_backups(dir).is_ok_and(|files| !files.is_empty());
    has_any && newest_is_older_than(dir, Duration::hours(48), Utc::now())
}

/// Also true without any backup. One from the future does not count: a computer
/// without a battery for its clock can start with a wrong date.
fn newest_is_older_than(dir: &Path, age: Duration, now: DateTime<Utc>) -> bool {
    let recent = now - age..=now + Duration::minutes(5);
    !list_backups(dir)
        .unwrap_or_default()
        .iter()
        .any(|file| recent.contains(&file.at))
}

/// Time in the name of a backup that the server wrote, or nothing for any other name.
pub(crate) fn parse_name(name: &str) -> Option<DateTime<Utc>> {
    let stamp = name.strip_prefix(NAME_START)?.strip_suffix(NAME_END)?;
    let at = NaiveDateTime::parse_from_str(stamp, NAME_STAMP)
        .ok()?
        .and_utc();
    // The parser also accepts other spellings, such as fewer digits.
    (file_name(at) == name).then_some(at)
}

fn file_name(at: DateTime<Utc>) -> String {
    format!("{NAME_START}{}{NAME_END}", at.format(NAME_STAMP))
}

/// Finished backups in `dir`, the newest first. Links and other files are left out.
pub(crate) fn list_backups(dir: &Path) -> std::io::Result<Vec<BackupFile>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(at) = parse_name(&name) else {
            continue;
        };
        // This does not follow links.
        match entry.metadata() {
            Ok(metadata) if metadata.is_file() => files.push(BackupFile {
                name,
                at,
                size: metadata.len(),
            }),
            _ => {}
        }
    }
    files.sort_by_key(|file| std::cmp::Reverse(file.at));
    Ok(files)
}

/// Keep the newest `keep` backups, and always the one that was just written.
fn delete_old(dir: &Path, keep: u32, written: &str) {
    let files = match list_backups(dir) {
        Ok(files) => files,
        Err(err) => {
            tracing::warn!("could not look for old backups: {err}");
            return;
        }
    };
    for file in files.iter().skip(keep as usize) {
        if file.name == written {
            continue;
        }
        if let Err(err) = std::fs::remove_file(dir.join(&file.name)) {
            tracing::warn!("could not delete the old backup {}: {err}", file.name);
        }
    }
}

/// Write an archive under a temporary name, check it, and give it its final name.
fn write_to_folder(vault: &Vault, dir: &Path, now: DateTime<Utc>) -> Result<BackupFile> {
    let in_folder = |err: std::io::Error| {
        Error::Io(std::io::Error::other(format!(
            "cannot write to {}: {err}",
            dir.display()
        )))
    };
    create_private_dir(dir).map_err(in_folder)?;
    let _ = std::fs::remove_file(dir.join(PARTIAL_NAME));
    // Created with mode 0600 and removed on drop, also after an error.
    let mut partial = tempfile::Builder::new()
        .prefix(PARTIAL_NAME)
        .rand_bytes(0)
        .tempfile_in(dir)
        .map_err(in_folder)?;
    write_archive(vault, partial.as_file_mut())?;
    partial.as_file().sync_all().map_err(in_folder)?;
    check_archive(partial.path(), &required_files(vault))?;

    let mut at = now;
    while dir.join(file_name(at)).exists() {
        at += Duration::seconds(1);
    }
    let name = file_name(at);
    let size = partial.as_file().metadata()?.len();
    partial
        .persist(dir.join(&name))
        .map_err(|err| in_folder(err.error))?;
    // Not every file system can do this, and the backup is complete already.
    let _ = std::fs::File::open(dir).and_then(|dir| dir.sync_all());
    Ok(BackupFile { name, at, size })
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn ledger_name(vault: &Vault) -> PathBuf {
    vault
        .db_path()
        .file_name()
        .map_or_else(|| PathBuf::from("kinworth.db"), PathBuf::from)
}

/// Files without which nobody could restore the ledger.
fn required_files(vault: &Vault) -> Vec<PathBuf> {
    let mut names = vec![ledger_name(vault)];
    // Without a login there is no key file.
    if !vault.insecure() {
        names.push(PathBuf::from(kinworth_core::KEY_FILE_NAME));
    }
    names
}

/// Read an archive to its end and make sure that the `required` files have content.
fn check_archive(path: &Path, required: &[PathBuf]) -> Result<()> {
    let unusable = |detail: String| {
        Error::Io(std::io::Error::other(format!(
            "the written backup is broken: {detail}"
        )))
    };
    let mut found = Vec::new();
    let mut archive = tar::Archive::new(std::fs::File::open(path)?);
    for entry in archive.entries()? {
        let mut entry = entry.map_err(|err| unusable(err.to_string()))?;
        let name = entry.path()?.into_owned();
        let size = entry.size();
        let read = std::io::copy(&mut entry, &mut std::io::sink())?;
        if read != size {
            return Err(unusable(format!("{} is cut off", name.display())));
        }
        if size > 0 {
            found.push(name);
        }
    }
    match required.iter().find(|name| !found.contains(name)) {
        Some(missing) => Err(unusable(format!("{} is missing", missing.display()))),
        None => Ok(()),
    }
}

/// Remove copies of the ledger that a crash or a power failure left next to it.
///
/// Only for the start of the server, when no archive is being written yet.
pub(crate) fn remove_leftovers(db_path: &Path) {
    let Ok(entries) = std::fs::read_dir(kinworth_core::db_dir(db_path)) else {
        return;
    };
    for entry in entries.flatten() {
        // This does not follow links.
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_dir || !entry.file_name().to_str().is_some_and(is_work_dir) {
            continue;
        }
        match std::fs::remove_dir_all(entry.path()) {
            Ok(()) => tracing::info!("removed the rest of an interrupted backup"),
            Err(err) => tracing::warn!("could not remove an interrupted backup: {err}"),
        }
    }
}

fn is_work_dir(name: &str) -> bool {
    name.strip_prefix(WORK_START).is_some_and(|random| {
        random.len() == WORK_RANDOM && random.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}

/// Write one archive with everything a restore needs, except for what OpenBao holds.
///
/// The key file only holds the wrapped key. The OpenBao settings go in without
/// their credentials, because these open the ledger.
pub(crate) fn write_archive<W: Write>(vault: &Vault, out: W) -> Result<W> {
    let db_path = vault.db_path();
    // Created with mode 0700 next to the ledger and removed on drop, also after an error.
    let dir = tempfile::Builder::new()
        .prefix(WORK_START)
        .rand_bytes(WORK_RANDOM)
        .tempdir_in(kinworth_core::db_dir(db_path))?;
    let copy = dir.path().join("ledger.db");
    vault.backup_to(&copy)?;

    let mut archive = tar::Builder::new(out);
    append_file(&mut archive, &ledger_name(vault), &copy)?;
    // Without a login there is no key file.
    if !vault.insecure() {
        append_file(
            &mut archive,
            kinworth_core::KEY_FILE_NAME.as_ref(),
            &kinworth_core::key_file_path(db_path),
        )?;
    }
    let notes = if openbao::kms_mode_active(db_path) {
        let settings = openbao::config_without_credentials(db_path)
            .map_err(|err| Error::Encryption(err.message()))?;
        append_private(
            &mut archive,
            openbao::OPENBAO_FILE_NAME.as_ref(),
            settings.len() as u64,
            settings.as_slice(),
        )?;
        RESTORE_WITH_OPENBAO
    } else {
        RESTORE_WITH_PASSWORD
    };
    append_private(
        &mut archive,
        "RESTORE.txt".as_ref(),
        notes.len() as u64,
        notes.as_bytes(),
    )?;
    Ok(archive.into_inner()?)
}

fn append_file<W: Write>(
    archive: &mut tar::Builder<W>,
    name: &Path,
    source: &Path,
) -> std::io::Result<()> {
    let file = std::fs::File::open(source)?;
    let size = file.metadata()?.len();
    append_private(archive, name, size, file.take(size))
}

/// Add a file that only its owner can read after unpacking.
fn append_private<W: Write>(
    archive: &mut tar::Builder<W>,
    name: &Path,
    size: u64,
    content: impl Read,
) -> std::io::Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(size);
    header.set_mode(0o600);
    archive.append_data(&mut header, name, content)
}

const RESTORE_WITH_PASSWORD: &str = "\
To restore this backup, stop the server and put both files into its data
directory, replacing the ones there. Remove leftover files that end in -wal or
-shm. Then start the server and sign in with the password that was valid when
the backup was made. The recovery key from that time works as well.
";

const RESTORE_WITH_OPENBAO: &str = "\
The key for this ledger is in OpenBao. Back up OpenBao as well.

If the server had a household password before it used OpenBao, the last one and
its recovery key still open kinworth.key.json, and with it this backup. Keep both
secret. To use one of them, leave kinworth.openbao.json out when you restore, and
delete the one in the data directory. Without them and without OpenBao, nobody
can open the ledger.

To restore, stop the server and put the three files into its data directory,
replacing the ones there. Remove leftover files that end in -wal or -shm. The
credentials for OpenBao are not in this archive. Add the one that belongs to
\"auth_mode\" to kinworth.openbao.json before you start the server: \"secret_id\"
for approle, or \"token\" for token.
";

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2024, 6, day, 0, 15, 0).unwrap()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn only_names_that_the_server_writes_are_backups() {
        let name = file_name(at(1));
        assert_eq!(name, "kinworth-backup-20240601T001500Z.tar");
        assert_eq!(parse_name(&name), Some(at(1)));
        for other in [
            "",
            "kinworth-backup-.tar",
            "kinworth-backup-20240601-0215.tar",
            "kinworth-backup-20240601T001500Z.tar.gz",
            "kinworth-backup-20241301T001500Z.tar",
            "kinworth-backup-+2024601T001500Z.tar",
            "kinworth-backup-2024061T001500Z.tar",
            "../kinworth-backup-20240601T001500Z.tar",
            "kinworth-backup-../../etc/passwd.tar",
            "kinworth-20240601T001500Z",
        ] {
            assert_eq!(parse_name(other), None, "{other}");
        }
    }

    #[test]
    fn retention_deletes_old_backups_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        for day in 1..=5 {
            std::fs::write(dir.path().join(file_name(at(day))), "x").unwrap();
        }
        // The backup script keeps its folders in the same place.
        std::fs::create_dir(dir.path().join("kinworth-20240101T001500Z")).unwrap();
        std::fs::create_dir(dir.path().join(file_name(at(6)))).unwrap();
        std::fs::write(dir.path().join("kinworth-backup-20240101-0215.tar"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hostname", dir.path().join(file_name(at(7)))).unwrap();

        // The clock was wrong, so the backup just written looks like the oldest one.
        delete_old(dir.path(), 2, &file_name(at(1)));
        let mut expected = vec![
            "kinworth-20240101T001500Z".to_string(),
            "kinworth-backup-20240101-0215.tar".to_string(),
            file_name(at(1)),
            file_name(at(4)),
            file_name(at(5)),
            file_name(at(6)),
        ];
        #[cfg(unix)]
        expected.push(file_name(at(7)));
        assert_eq!(names(dir.path()), expected);
    }

    #[test]
    fn a_backup_from_the_future_does_not_hide_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        let old = Duration::hours(26);
        assert!(newest_is_older_than(dir.path(), old, at(3)), "no folder");
        assert!(!is_overdue(dir.path()), "there was never one");
        std::fs::write(dir.path().join(file_name(at(2))), "x").unwrap();
        assert!(!newest_is_older_than(dir.path(), old, at(3)));
        assert!(newest_is_older_than(dir.path(), old, at(4)));
        assert!(newest_is_older_than(dir.path(), old, at(1)));
        assert!(is_overdue(dir.path()));
    }

    #[test]
    fn the_schedule_waits_for_the_settings_in_the_ledger() {
        let conn = kinworth_core::open_in_memory().unwrap();
        let off = BackupSettings {
            enabled: false,
            ..BackupSettings::default()
        };
        kinworth_core::save_backup_settings(&conn, &off).unwrap();
        let runtime = BackupRuntime::new(&BackupConfig::beside(Path::new("ledger.db")));
        assert!(runtime.settings().enabled);
        assert_eq!(runtime.schedule(), None);
        runtime.load(&conn).unwrap();
        assert_eq!(runtime.schedule(), Some(off));
    }

    #[test]
    fn a_failed_backup_is_tried_again_although_there_is_a_recent_one() {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::open_test_state(dir.path());
        let written = || list_backups(state.backup.dir()).unwrap().len();
        catch_up(&state);
        assert_eq!(written(), 1);
        catch_up(&state);
        assert_eq!(written(), 1, "the newest one is recent");

        lock(&state.backup.live).last_result = Some(BackupResult {
            ok: false,
            at: "2024-06-01T00:15:00Z".to_string(),
            detail: None,
        });
        catch_up(&state);
        assert_eq!(written(), 2);
        catch_up(&state);
        assert_eq!(written(), 2, "the last one was successful");
    }

    #[test]
    fn a_start_removes_interrupted_backups_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        for name in [".kinworth-backup-a1B2c3", ".kinworth-backup-old", "backups"] {
            std::fs::create_dir(path(name)).unwrap();
            std::fs::write(path(name).join("ledger.db"), "x").unwrap();
        }
        std::fs::write(path(".kinworth-backup-d4E5f6"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(path("backups"), path(".kinworth-backup-g7H8i9")).unwrap();

        crate::open_test_state(dir.path());
        assert!(!path(".kinworth-backup-a1B2c3").exists());
        assert!(path(".kinworth-backup-old/ledger.db").exists());
        assert!(path(".kinworth-backup-d4E5f6").exists());
        assert!(path("backups/ledger.db").exists());
        #[cfg(unix)]
        assert!(path(".kinworth-backup-g7H8i9").is_symlink());

        // What the archive uses today has to match what the start looks for.
        let vault = Vault::open(path("ledger.db"), true).unwrap();
        struct SeesWorkDir<'a>(&'a Path, bool);
        impl Write for SeesWorkDir<'_> {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.1 |= names(self.0)
                    .iter()
                    .any(|name| is_work_dir(name) && self.0.join(name).join("ledger.db").is_file());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        assert!(
            write_archive(&vault, SeesWorkDir(dir.path(), false))
                .unwrap()
                .1
        );
    }

    #[test]
    fn a_broken_archive_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.tar");
        let required = [PathBuf::from("ledger.db"), PathBuf::from("key.json")];
        let write = |files: &[(&str, &str)]| {
            let mut archive = tar::Builder::new(std::fs::File::create(&path).unwrap());
            for (name, content) in files {
                append_private(
                    &mut archive,
                    name.as_ref(),
                    content.len() as u64,
                    content.as_bytes(),
                )
                .unwrap();
            }
            archive.finish().unwrap();
        };
        write(&[("ledger.db", "data"), ("key.json", "key")]);
        check_archive(&path, &required).unwrap();

        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(514)
            .unwrap();
        check_archive(&path, &required).unwrap_err();
        write(&[("ledger.db", "data"), ("key.json", "")]);
        let err = check_archive(&path, &required).unwrap_err().to_string();
        assert!(err.contains("key.json is missing"), "{err}");
    }
}
