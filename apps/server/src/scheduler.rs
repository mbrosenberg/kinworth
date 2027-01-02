//! Daily price refresh, net-worth snapshot, and backup at a fixed local clock time,
//! and the check of open SSO sessions.

use std::time::{Duration, Instant};

use chrono::{DateTime, Duration as ChronoDuration, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use kinworth_app::{CommandError, RefreshView};
use kinworth_core::{
    household_snapshot_before, household_snapshot_exists, ledger_has_snapshot_data,
    record_snapshot_if_complete, snapshot_enabled_at, world_index_history_incomplete, Connection,
    RefreshMode,
};
use tracing::{error, info};

use crate::backup;
use crate::config::SnapshotSchedule;
use crate::notify;
use crate::problems::Problem;
use crate::routes::{refresh_market, AppState};
use crate::sso_check::check_sso_sessions;
use crate::vault::lock_ledger;

const STARTUP_DELAY: Duration = Duration::from_secs(2);

/// How often the loop looks at the schedule and at the vault.
const TICK: Duration = Duration::from_secs(30);

/// A run this late was missed, because the host slept for example. The catch-up
/// then decides whether the day still needs a snapshot.
const MISSED_AFTER: Duration = Duration::from_secs(120);

/// What the snapshot loop does next.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait(Duration),
    Run,
    CatchUp,
}

/// The next run of one schedule.
///
/// The time stays fixed until it has passed. Computed anew after each tick, it
/// would jump to tomorrow as soon as a tick ends after the scheduled time.
#[derive(Debug, Default)]
struct NextRun(Option<(SnapshotSchedule, DateTime<Utc>)>);

impl NextRun {
    fn step(&mut self, schedule: &SnapshotSchedule, now: DateTime<Utc>) -> Result<Step, String> {
        let due = match &self.0 {
            Some((planned, due)) if planned == schedule => *due,
            _ => {
                let wait = duration_until_next(schedule, now)?;
                let due = now + wait;
                self.0 = Some((schedule.clone(), due));
                due
            }
        };
        if now < due {
            let wait = (due - now).to_std().unwrap_or_default();
            return Ok(Step::Wait(wait.min(TICK)));
        }
        self.0 = None;
        let late = (now - due).to_std().unwrap_or_default();
        Ok(if late > MISSED_AFTER {
            Step::CatchUp
        } else {
            Step::Run
        })
    }
}

/// Spawn the daily snapshot loop. HTTP stays available while this task sleeps.
///
/// The loop wakes every [`TICK`], so a changed schedule applies without a
/// restart. While the vault is locked nothing can be recorded. The catch-up
/// therefore runs after every unlock and makes up for a missed snapshot.
pub fn spawn_daily_snapshot(state: AppState) {
    tokio::spawn(async move {
        tokio::time::sleep(STARTUP_DELAY).await;
        let mut caught_up = false;
        let mut next_run = NextRun::default();
        loop {
            let schedule = state.runtime_snapshot();
            if !schedule.enabled {
                state.problems.forget(Problem::SnapshotMissed);
                if state.refresh_interval_hours() == 0 {
                    // Nothing updates prices any more.
                    state.problems.forget(Problem::PricesFailed);
                }
                tokio::time::sleep(TICK).await;
                continue;
            }
            if !state.vault.is_unlocked() {
                caught_up = false;
                next_run = NextRun::default();
                tokio::time::sleep(TICK).await;
                continue;
            }
            if !caught_up {
                caught_up = true;
                let state = state.clone();
                let schedule = schedule.clone();
                run_blocking("snapshot catch-up", move || {
                    let outcome = catch_up_if_needed(&state, &schedule);
                    note_snapshot(&state, &schedule, outcome)
                })
                .await;
                continue;
            }
            match next_run.step(&schedule, Utc::now()) {
                Ok(Step::Wait(wait)) => tokio::time::sleep(wait).await,
                Ok(Step::CatchUp) => caught_up = false,
                Ok(Step::Run) => {
                    let state = state.clone();
                    run_blocking("daily snapshot", move || {
                        let outcome = refresh_and_snapshot(&state);
                        note_snapshot(&state, &schedule, outcome)
                    })
                    .await;
                }
                Err(err) => {
                    error!("daily snapshot schedule failed: {err}");
                    tokio::time::sleep(Duration::from_secs(60)).await;
                }
            }
        }
    });
}

/// Spawn the background price refresh.
///
/// A refresh that is due while the vault is locked runs right after the unlock.
pub fn spawn_refresh(state: AppState) {
    tokio::spawn(async move {
        let mut elapsed = Duration::ZERO;
        let mut index_caught_up = false;
        loop {
            tokio::time::sleep(TICK).await;
            elapsed += TICK;
            let hours = state.refresh_interval_hours();
            if hours == 0 {
                elapsed = Duration::ZERO;
                index_caught_up = false;
                continue;
            }
            if !state.vault.is_unlocked() {
                index_caught_up = false;
                continue;
            }
            if !index_caught_up {
                index_caught_up = true;
                if world_index_missing(&state) {
                    elapsed = Duration::ZERO;
                    let state = state.clone();
                    run_blocking("world index catch-up", move || {
                        let outcome = refresh_market(&state, RefreshMode::Scheduled);
                        note_refresh(&state, &outcome);
                        outcome.map(|_| ()).map_err(|err| err.detail)
                    })
                    .await;
                    continue;
                }
            }
            let due = elapsed >= Duration::from_secs(hours.saturating_mul(3600));
            if !due {
                continue;
            }
            elapsed = Duration::ZERO;
            let state = state.clone();
            run_blocking("background refresh", move || {
                let outcome = refresh_market(&state, RefreshMode::Scheduled);
                note_refresh(&state, &outcome);
                let report = outcome.map_err(|err| err.detail)?;
                info!(
                    "background refresh updated {} prices and {} FX rates",
                    report.prices_updated, report.fx_updated
                );
                Ok(())
            })
            .await;
        }
    });
}

/// Spawn the check of open SSO sessions with the identity provider.
///
/// The loop only wakes every [`TICK`]. Each session has its own time to be checked.
pub fn spawn_sso_check(state: AppState) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            let state = state.clone();
            run_blocking("SSO session check", move || {
                check_sso_sessions(&state, Instant::now())
            })
            .await;
        }
    });
}

/// How often the backup loop looks for a missed backup, or tries a failed one again.
const BACKUP_CHECK: ChronoDuration = ChronoDuration::hours(1);

/// When to write a backup, and when to look whether one is missing.
#[derive(Debug, Default)]
struct BackupClock {
    next_run: NextRun,
    checked_at: Option<DateTime<Utc>>,
}

impl BackupClock {
    fn step(&mut self, schedule: &SnapshotSchedule, now: DateTime<Utc>) -> Result<Step, String> {
        let step = self.next_run.step(schedule, now)?;
        // The clock of the computer can jump in both directions.
        let check_due = self
            .checked_at
            .is_none_or(|at| (now - at).abs() >= BACKUP_CHECK);
        if check_due || !matches!(step, Step::Wait(_)) {
            self.checked_at = Some(now);
        }
        match step {
            Step::Wait(_) if check_due => Ok(Step::CatchUp),
            step => Ok(step),
        }
    }
}

/// Spawn the daily backup loop.
///
/// A backup that was missed is made up for within an hour, or right after the
/// unlock. While the vault is locked nothing runs.
pub fn spawn_daily_backup(state: AppState) {
    tokio::spawn(async move {
        tokio::time::sleep(STARTUP_DELAY).await;
        let mut clock = BackupClock::default();
        loop {
            let settings = if state.vault.is_unlocked() {
                state.backup.schedule()
            } else {
                None
            };
            if settings.as_ref().is_some_and(|settings| !settings.enabled) {
                backup::forget_problems(&state);
            }
            let Some(settings) = settings.filter(|settings| settings.enabled) else {
                clock = BackupClock::default();
                tokio::time::sleep(TICK).await;
                continue;
            };
            let schedule = SnapshotSchedule {
                enabled: true,
                time: settings.time,
                timezone: state.runtime_snapshot().timezone,
            };
            let step = match clock.step(&schedule, Utc::now()) {
                Ok(step) => step,
                Err(err) => {
                    error!("backup schedule failed: {err}");
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    continue;
                }
            };
            let state = state.clone();
            match step {
                Step::Wait(wait) => tokio::time::sleep(wait).await,
                Step::CatchUp => {
                    run_blocking("backup catch-up", move || {
                        backup::catch_up(&state);
                        Ok(())
                    })
                    .await;
                }
                Step::Run => {
                    run_blocking("daily backup", move || {
                        // The failure is logged and kept by the run itself.
                        let _ = backup::run_backup(&state, |event| event);
                        Ok(())
                    })
                    .await;
                }
            }
        }
    });
}

/// Spawn the loop that reports problems. It is on its own, so a receiver that
/// does not answer holds up nothing else.
pub fn spawn_notifications(state: AppState) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            let state = state.clone();
            run_blocking("notification", move || notify::report_problems(&state)).await;
        }
    });
}

/// Count a price refresh as failed when it broke off, got no exchange rate, or
/// missed most prices.
///
/// A single security without a price is not a failed refresh. The dashboard shows
/// it, and it can stay like that until someone enters a price.
fn note_refresh(state: &AppState, outcome: &Result<RefreshView, CommandError>) {
    let ok = match outcome {
        Ok(report) => refresh_worked(report),
        Err(err) if err.code == "locked" => return,
        Err(_) => false,
    };
    state.problems.refresh_finished(ok);
}

fn refresh_worked(report: &RefreshView) -> bool {
    let failed = report.prices_failed + report.crypto_failed;
    let known = report.prices_updated
        + report.prices_skipped
        + report.crypto_updated
        + report.crypto_skipped;
    let rates_missing = report.fx_failed > 0 && report.fx_updated == 0;
    failed <= known && !rates_missing
}

/// Say whether the daily snapshots need attention, and pass `outcome` on.
fn note_snapshot(
    state: &AppState,
    schedule: &SnapshotSchedule,
    outcome: Result<(), String>,
) -> Result<(), String> {
    if !state.vault.is_unlocked() {
        return outcome;
    }
    let missing = {
        let ledger = state.vault.ledger().map_err(|err| err.to_string())?;
        let conn = lock_ledger(&ledger);
        last_snapshot_is_missing(&conn, schedule, Utc::now())?
    };
    state
        .problems
        .set(Problem::SnapshotMissed, outcome.is_err() || missing);
    outcome
}

/// True when the day of the last scheduled run has no snapshot.
///
/// Yesterday only counts when there is an older one. Otherwise the ledger was
/// still empty then. Nothing counts from before the daily snapshot was switched on.
fn last_snapshot_is_missing(
    conn: &Connection,
    schedule: &SnapshotSchedule,
    now: DateTime<Utc>,
) -> Result<bool, String> {
    let tz = parse_tz(&schedule.timezone)?;
    let scheduled = parse_time(&schedule.time)?;
    let now = now.with_timezone(&tz);
    let today = now.date_naive();
    let ran_today = now.time() >= scheduled;
    let due = if ran_today {
        today
    } else {
        today - ChronoDuration::days(1)
    };
    let due_at = resolve_local_datetime(tz, due.and_time(scheduled));
    let missing = || -> kinworth_core::Result<bool> {
        let enabled_at = snapshot_enabled_at(conn)?;
        if enabled_at.is_some_and(|enabled| due_at.is_some_and(|due| due < enabled)) {
            return Ok(false);
        }
        Ok(ledger_has_snapshot_data(conn)?
            && !household_snapshot_exists(conn, due)?
            && (ran_today || household_snapshot_before(conn, due)?))
    };
    missing().map_err(|err| err.to_string())
}

/// Run a job that waits on the network or the ledger on the blocking pool,
/// so the async workers stay free to serve requests.
async fn run_blocking(label: &str, job: impl FnOnce() -> Result<(), String> + Send + 'static) {
    match tokio::task::spawn_blocking(job).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => error!("{label} failed: {err}"),
        Err(err) => error!("{label} task failed: {err}"),
    }
}

/// Record a snapshot that was missed while the server was down or locked.
///
/// "Today" is the local date in the schedule time zone, the same calendar the
/// ledger uses to date a snapshot.
fn catch_up_if_needed(state: &AppState, schedule: &SnapshotSchedule) -> Result<(), String> {
    let tz = parse_tz(&schedule.timezone)?;
    let now = Utc::now().with_timezone(&tz);
    let today = now.date_naive();
    let yesterday = today - ChronoDuration::days(1);
    let scheduled = parse_time(&schedule.time)?;
    if !state.vault.is_unlocked() {
        return Ok(());
    }
    let ledger = state.vault.ledger().map_err(|err| err.to_string())?;
    let conn = lock_ledger(&ledger);
    if !ledger_has_snapshot_data(&conn).map_err(|err| err.to_string())? {
        return Ok(());
    }
    let today_exists = household_snapshot_exists(&conn, today).map_err(|err| err.to_string())?;
    if today_exists {
        let missing_index = world_index_history_incomplete(&conn).map_err(|err| err.to_string())?;
        drop(conn);
        if missing_index {
            info!("backfilling world index history");
            let refreshed = refresh_market(state, RefreshMode::Scheduled);
            note_refresh(state, &refreshed);
            if let Err(err) = refreshed {
                error!("world index catch-up refresh failed: {}", err.detail);
            }
        }
        return Ok(());
    }
    let yesterday_exists =
        household_snapshot_exists(&conn, yesterday).map_err(|err| err.to_string())?;
    let past_schedule = now.time() >= scheduled;
    if past_schedule || !yesterday_exists {
        drop(conn);
        info!("running snapshot catch-up");
        refresh_and_snapshot(state)?;
    }
    Ok(())
}

/// True when depot trades exist and the world index still has no usable history.
fn world_index_missing(state: &AppState) -> bool {
    let Ok(ledger) = state.vault.ledger() else {
        return false;
    };
    let conn = lock_ledger(&ledger);
    world_index_history_incomplete(&conn).unwrap_or(false)
}

/// Refresh market data, then record today's snapshot.
///
/// The refresh runs on the refresh connection. The request connection is
/// locked only afterwards, for the snapshot write.
fn refresh_and_snapshot(state: &AppState) -> Result<(), String> {
    if !state.vault.is_unlocked() {
        return Ok(());
    }
    let refreshed = refresh_market(state, RefreshMode::Scheduled);
    note_refresh(state, &refreshed);
    match refreshed {
        Ok(report) => info!(
            "daily snapshot refresh updated {} prices and {} FX rates",
            report.prices_updated, report.fx_updated
        ),
        Err(err) => error!("daily snapshot refresh failed: {}", err.detail),
    }
    let ledger = state.vault.ledger().map_err(|err| err.to_string())?;
    let conn = lock_ledger(&ledger);
    match record_snapshot_if_complete(&conn) {
        Ok(Some(snapshot)) => info!("recorded daily snapshot for {}", snapshot.snapshot_date),
        Ok(None) => info!("daily snapshot skipped because the book could not be valued"),
        Err(err) => return Err(err.to_string()),
    }
    Ok(())
}

/// Time until the next `HH:MM` in `timezone`.
pub fn duration_until_next(
    schedule: &SnapshotSchedule,
    now: DateTime<Utc>,
) -> Result<Duration, String> {
    let tz = parse_tz(&schedule.timezone)?;
    let local_now = now.with_timezone(&tz);
    let scheduled = parse_time(&schedule.time)?;
    let mut next_date = local_now.date_naive();
    if local_now.time() >= scheduled {
        next_date += ChronoDuration::days(1);
    }
    let next_local = next_date.and_time(scheduled);
    let next = resolve_local_datetime(tz, next_local)
        .ok_or_else(|| format!("could not resolve {} {}", schedule.timezone, schedule.time))?;
    let delta = next.with_timezone(&Utc) - now;
    Ok(delta.to_std().unwrap_or(Duration::from_secs(1)))
}

/// Resolve a local clock time, including a spring-forward gap.
///
/// When `HH:MM` does not exist on that date, the next valid local instant is
/// used so the daily job still runs instead of failing the schedule.
fn resolve_local_datetime(tz: Tz, local: chrono::NaiveDateTime) -> Option<DateTime<Tz>> {
    if let Some(resolved) = tz.from_local_datetime(&local).earliest() {
        return Some(resolved);
    }
    let mut candidate = local;
    for _ in 0..180 {
        candidate += ChronoDuration::minutes(1);
        if let Some(resolved) = tz.from_local_datetime(&candidate).earliest() {
            return Some(resolved);
        }
    }
    None
}

fn parse_tz(name: &str) -> Result<Tz, String> {
    name.parse::<Tz>()
        .map_err(|_| format!("invalid snapshot timezone '{name}'"))
}

fn parse_time(value: &str) -> Result<NaiveTime, String> {
    NaiveTime::parse_from_str(value, "%H:%M")
        .map_err(|_| format!("invalid snapshot time '{value}'"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn schedule() -> SnapshotSchedule {
        SnapshotSchedule {
            enabled: true,
            time: "22:30".to_string(),
            timezone: "Europe/Zurich".to_string(),
        }
    }

    #[test]
    fn a_tick_that_ends_after_the_scheduled_time_still_runs_the_snapshot() {
        let tz: Tz = "Europe/Zurich".parse().unwrap();
        let at = |hour, minute, second| {
            tz.with_ymd_and_hms(2024, 6, 1, hour, minute, second)
                .unwrap()
                .with_timezone(&Utc)
        };
        let mut next = NextRun::default();
        assert_eq!(next.step(&schedule(), at(22, 29, 29)), Ok(Step::Wait(TICK)));
        assert_eq!(next.step(&schedule(), at(22, 30, 1)), Ok(Step::Run));
        assert_eq!(next.step(&schedule(), at(22, 30, 5)), Ok(Step::Wait(TICK)));

        let mut slept = NextRun::default();
        assert_eq!(slept.step(&schedule(), at(21, 0, 0)), Ok(Step::Wait(TICK)));
        assert_eq!(slept.step(&schedule(), at(23, 45, 0)), Ok(Step::CatchUp));

        let mut moved = NextRun::default();
        assert_eq!(moved.step(&schedule(), at(22, 0, 0)), Ok(Step::Wait(TICK)));
        let later = SnapshotSchedule {
            time: "23:00".to_string(),
            ..schedule()
        };
        assert_eq!(moved.step(&later, at(22, 30, 1)), Ok(Step::Wait(TICK)));
    }

    #[test]
    fn the_backup_loop_looks_for_a_missed_backup_at_the_start_and_every_hour() {
        let at = |hour, minute| Utc.with_ymd_and_hms(2024, 6, 1, hour, minute, 0).unwrap();
        let schedule = schedule(); // 22:30 in Zurich is 20:30 UTC
        let mut clock = BackupClock::default();
        let mut step = |now| clock.step(&schedule, now).unwrap();
        assert_eq!(step(at(18, 0)), Step::CatchUp);
        assert_eq!(step(at(18, 0)), Step::Wait(TICK));
        assert_eq!(step(at(18, 59)), Step::Wait(TICK));
        assert_eq!(step(at(19, 0)), Step::CatchUp);
        assert_eq!(step(at(20, 0)), Step::CatchUp);
        assert_eq!(step(at(20, 30)), Step::Run);
        assert_eq!(step(at(21, 1)), Step::Wait(TICK));
        assert_eq!(step(at(21, 30)), Step::CatchUp);
        // The clock of the computer was set back.
        assert_eq!(step(at(12, 0)), Step::CatchUp);
    }

    #[test]
    fn a_day_without_a_snapshot_is_noticed_once_there_is_something_to_record() {
        let conn = kinworth_core::open_in_memory().unwrap();
        let tz: Tz = "Europe/Zurich".parse().unwrap();
        let missing = |day, hour| {
            let now = tz.with_ymd_and_hms(2024, 6, day, hour, 0, 0).unwrap();
            last_snapshot_is_missing(&conn, &schedule(), now.with_timezone(&Utc)).unwrap()
        };
        assert!(!missing(2, 23), "an empty ledger has no snapshot");
        kinworth_core::create_manual_item(
            &conn,
            kinworth_core::ManualItemInput {
                name: "Sample".to_string(),
                category: kinworth_core::CATEGORY_OTHER_ASSET.to_string(),
                is_liability: None,
                amount: 100.into(),
                currency: "CHF".to_string(),
                owner_id: None,
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        assert!(!missing(2, 12), "the ledger is new, so yesterday is fine");
        assert!(missing(2, 23), "the run today recorded nothing");
        let record = |day| {
            let date = chrono::NaiveDate::from_ymd_opt(2024, 6, day).unwrap();
            kinworth_core::record_net_worth_snapshot_on(&conn, date).unwrap();
        };
        record(2);
        assert!(!missing(2, 23) && !missing(3, 12));
        assert!(missing(4, 12), "the third was missed");
        record(4);
        assert!(!missing(4, 23));
    }

    #[test]
    fn only_a_day_with_a_scheduled_snapshot_can_miss_it() {
        let conn = kinworth_core::open_in_memory().unwrap();
        let tz: Tz = "Europe/Zurich".parse().unwrap();
        let schedule = schedule();
        let missing = |day, hour| {
            let now = tz.with_ymd_and_hms(2024, 6, day, hour, 0, 0).unwrap();
            last_snapshot_is_missing(&conn, &schedule, now.with_timezone(&Utc)).unwrap()
        };
        let csv = "date,free_assets,pillar_3a,pillar_2,note\n2024-05-31,100,,,\n";
        kinworth_core::import_history_csv(&conn, csv).unwrap();
        assert!(!missing(2, 12), "the history is imported");

        kinworth_core::create_manual_item(
            &conn,
            kinworth_core::ManualItemInput {
                name: "Sample".to_string(),
                category: kinworth_core::CATEGORY_OTHER_ASSET.to_string(),
                is_liability: None,
                amount: 100.into(),
                currency: "CHF".to_string(),
                owner_id: None,
                notes: None,
                institution: None,
            },
        )
        .unwrap();
        let first = chrono::NaiveDate::from_ymd_opt(2024, 6, 1).unwrap();
        kinworth_core::record_net_worth_snapshot_on(&conn, first).unwrap();
        assert!(missing(3, 12));
        conn.execute(
            "INSERT INTO app_settings (key, value)
             VALUES ('snapshot_enabled_at', '2024-06-03T08:00:00Z')",
            [],
        )
        .unwrap();
        assert!(!missing(3, 12), "it was off on the second");
        assert!(missing(3, 23) && missing(4, 12));
    }

    #[test]
    fn a_refresh_fails_when_most_prices_or_all_rates_are_missing() {
        let report = |updated, skipped, failed, fx_updated, fx_failed| RefreshView {
            listings_resolved: 0,
            prices_updated: updated,
            prices_skipped: skipped,
            prices_failed: failed,
            crypto_updated: 0,
            crypto_skipped: 0,
            crypto_failed: 0,
            fx_updated,
            fx_failed,
            prices_as_of: None,
            fx_as_of: None,
            failed_prices: Vec::new(),
            failed_crypto: Vec::new(),
            fx_ok: fx_failed == 0,
            fx_error: None,
        };
        assert!(refresh_worked(&report(0, 0, 0, 0, 0)), "nothing to fetch");
        assert!(refresh_worked(&report(3, 0, 1, 1, 0)), "one is unknown");
        assert!(refresh_worked(&report(0, 3, 1, 1, 0)), "up to date");
        assert!(!refresh_worked(&report(0, 1, 4, 1, 0)));
        assert!(!refresh_worked(&report(4, 0, 0, 0, 1)));
        assert!(refresh_worked(&report(4, 0, 0, 2, 1)));
    }

    #[test]
    fn waits_until_later_the_same_day() {
        let tz: Tz = "Europe/Zurich".parse().unwrap();
        let now = tz
            .with_ymd_and_hms(2024, 6, 1, 21, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        let wait = duration_until_next(&schedule(), now).unwrap();
        assert_eq!(wait, Duration::from_secs(90 * 60));
    }

    #[test]
    fn waits_until_the_next_day_after_the_clock_time() {
        let tz: Tz = "Europe/Zurich".parse().unwrap();
        let now = tz
            .with_ymd_and_hms(2024, 6, 1, 23, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        let wait = duration_until_next(&schedule(), now).unwrap();
        assert_eq!(wait, Duration::from_secs((23 * 60 + 30) * 60));
    }

    #[test]
    fn spring_forward_gap_advances_to_the_next_valid_local_instant() {
        let tz: Tz = "Europe/Zurich".parse().unwrap();
        let gap_schedule = SnapshotSchedule {
            enabled: true,
            time: "02:30".to_string(),
            timezone: "Europe/Zurich".to_string(),
        };
        // 2024-03-31 02:00 CET jumps to 03:00 CEST, so 02:30 does not exist.
        let now = tz
            .with_ymd_and_hms(2024, 3, 31, 1, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        let wait = duration_until_next(&gap_schedule, now).unwrap();
        assert_eq!(wait, Duration::from_secs(60 * 60));
        let next = now + chrono::Duration::from_std(wait).unwrap();
        let local = next.with_timezone(&tz);
        assert_eq!(
            local.naive_local(),
            tz.with_ymd_and_hms(2024, 3, 31, 3, 0, 0)
                .unwrap()
                .naive_local()
        );
    }
}
