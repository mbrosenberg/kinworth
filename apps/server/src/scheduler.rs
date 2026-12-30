//! Daily price refresh and net-worth snapshot at a fixed local clock time.

use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use kinworth_core::{
    household_snapshot_exists, ledger_has_snapshot_data, record_snapshot_if_complete,
};
use tracing::{error, info};

use crate::config::SnapshotSchedule;
use crate::routes::{refresh_market, AppState};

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
                    catch_up_if_needed(&state, &schedule)
                })
                .await;
                continue;
            }
            match next_run.step(&schedule, Utc::now()) {
                Ok(Step::Wait(wait)) => tokio::time::sleep(wait).await,
                Ok(Step::CatchUp) => caught_up = false,
                Ok(Step::Run) => {
                    let state = state.clone();
                    run_blocking("daily snapshot", move || refresh_and_snapshot(&state)).await;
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
        loop {
            tokio::time::sleep(TICK).await;
            elapsed += TICK;
            let hours = state.refresh_interval_hours();
            if hours == 0 {
                elapsed = Duration::ZERO;
                continue;
            }
            let due = elapsed >= Duration::from_secs(hours.saturating_mul(3600));
            if !due || !state.vault.is_unlocked() {
                continue;
            }
            elapsed = Duration::ZERO;
            let state = state.clone();
            run_blocking("background refresh", move || {
                let report = refresh_market(&state).map_err(|err| err.detail)?;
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
    let conn = ledger
        .lock()
        .map_err(|_| "ledger lock poisoned".to_string())?;
    if !ledger_has_snapshot_data(&conn).map_err(|err| err.to_string())? {
        return Ok(());
    }
    let today_exists = household_snapshot_exists(&conn, today).map_err(|err| err.to_string())?;
    if today_exists {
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

/// Refresh market data, then record today's snapshot.
///
/// The refresh runs on the refresh connection. The request connection is
/// locked only afterwards, for the snapshot write.
fn refresh_and_snapshot(state: &AppState) -> Result<(), String> {
    if !state.vault.is_unlocked() {
        return Ok(());
    }
    match refresh_market(state) {
        Ok(report) => info!(
            "daily snapshot refresh updated {} prices and {} FX rates",
            report.prices_updated, report.fx_updated
        ),
        Err(err) => error!("daily snapshot refresh failed: {}", err.detail),
    }
    let ledger = state.vault.ledger().map_err(|err| err.to_string())?;
    let conn = ledger
        .lock()
        .map_err(|_| "ledger lock poisoned".to_string())?;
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
