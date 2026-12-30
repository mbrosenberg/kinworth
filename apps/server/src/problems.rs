//! Which problems last right now, and which of them were already reported.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Pause before a problem that lasts is reported again. An hour more than a day,
/// so that the next daily run can solve the problem first.
const REMIND_AFTER_SECS: i64 = 25 * 3600;

/// A single failed price refresh happens. Several in a row are a problem.
const REFRESHES_UNTIL_PROBLEM: u32 = 3;

/// Something that an administrator has to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Problem {
    BackupFailed,
    BackupOverdue,
    SnapshotMissed,
    PricesFailed,
}

/// What there is to say about a problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum News {
    Started,
    Solved,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    lasts: bool,
    /// Unix time of the last report, until the solution is reported as well.
    reported_at: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Log {
    entries: BTreeMap<Problem, Entry>,
    failed_refreshes: u32,
}

#[derive(Default)]
struct Inner {
    log: Log,
    /// A price refresh worked since the start, so older failures no longer count.
    refreshed: bool,
    /// The log as the ledger holds it. Nothing until it was read.
    stored: Option<Log>,
}

/// Shared by the jobs that find problems and the loop that reports them.
#[derive(Default)]
pub struct Problems(Mutex<Inner>);

impl Problems {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn set(&self, problem: Problem, lasts: bool) {
        self.inner().log.entries.entry(problem).or_default().lasts = lasts;
    }

    /// Drop a problem without a word, because its job is switched off.
    pub(crate) fn forget(&self, problem: Problem) {
        self.inner().log.entries.remove(&problem);
    }

    /// Count price refreshes that failed in a row.
    pub(crate) fn refresh_finished(&self, ok: bool) {
        let failed = {
            let mut inner = self.inner();
            inner.refreshed |= ok;
            let log = &mut inner.log;
            log.failed_refreshes = if ok { 0 } else { log.failed_refreshes + 1 };
            log.failed_refreshes
        };
        self.set(Problem::PricesFailed, failed >= REFRESHES_UNTIL_PROBLEM);
    }

    /// The next thing to report, if there is any.
    pub(crate) fn news(&self, now: DateTime<Utc>) -> Option<(Problem, News)> {
        self.inner()
            .log
            .entries
            .iter()
            .find_map(|(problem, entry)| {
                let news = match (entry.lasts, entry.reported_at) {
                    (true, None) => News::Started,
                    // A clock that was set back must not silence a problem for long.
                    (true, Some(at)) if (now.timestamp() - at).abs() >= REMIND_AFTER_SECS => {
                        News::Started
                    }
                    (false, Some(_)) => News::Solved,
                    _ => return None,
                };
                Some((*problem, news))
            })
    }

    pub(crate) fn reported(&self, problem: Problem, news: News, now: DateTime<Utc>) {
        if let Some(entry) = self.inner().log.entries.get_mut(&problem) {
            entry.reported_at = match news {
                News::Started => Some(now.timestamp()),
                News::Solved => None,
            };
        }
    }

    pub(crate) fn is_loaded(&self) -> bool {
        self.inner().stored.is_some()
    }

    /// Continue with the log from before a restart. What this process has found
    /// out already is newer.
    pub(crate) fn load(&self, stored: Option<&str>) {
        let mut inner = self.inner();
        let stored: Log = stored
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_default();
        for (problem, before) in &stored.entries {
            let entry = inner
                .log
                .entries
                .entry(*problem)
                .or_insert_with(|| before.clone());
            entry.reported_at = entry.reported_at.or(before.reported_at);
        }
        if !inner.refreshed {
            inner.log.failed_refreshes += stored.failed_refreshes;
            // A failure since the start continues the ones from before.
            let failed = inner.log.failed_refreshes;
            if let Some(entry) = inner.log.entries.get_mut(&Problem::PricesFailed) {
                entry.lasts = failed >= REFRESHES_UNTIL_PROBLEM;
            }
        }
        inner.stored = Some(stored);
    }

    /// Hand the log to `store` when the ledger holds an older one.
    pub(crate) fn save(
        &self,
        store: impl FnOnce(&str) -> kinworth_core::Result<()>,
    ) -> kinworth_core::Result<()> {
        let log = {
            let inner = self.inner();
            if inner.stored.as_ref() == Some(&inner.log) {
                return Ok(());
            }
            inner.log.clone()
        };
        let raw = serde_json::to_string(&log)
            .map_err(|err| kinworth_core::Error::Data(err.to_string()))?;
        store(&raw)?;
        self.inner().stored = Some(log);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn noon() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2024, 6, 1, 12, 0, 0).unwrap()
    }

    /// Report everything there is to say, as a working receiver would allow.
    fn report(problems: &Problems, now: DateTime<Utc>) -> Vec<(Problem, News)> {
        let mut said = Vec::new();
        while let Some((problem, news)) = problems.news(now) {
            problems.reported(problem, news, now);
            said.push((problem, news));
        }
        said
    }

    #[test]
    fn a_problem_is_reported_once_then_daily_and_once_more_when_it_is_solved() {
        let problems = Problems::default();
        let failed = Problem::BackupFailed;
        assert_eq!(report(&problems, noon()), []);
        problems.set(failed, true);
        assert_eq!(report(&problems, noon()), [(failed, News::Started)]);
        problems.set(failed, true);
        assert_eq!(report(&problems, noon() + Duration::hours(24)), []);
        let next = noon() + Duration::hours(25);
        assert_eq!(report(&problems, next), [(failed, News::Started)]);
        problems.set(failed, false);
        assert_eq!(report(&problems, next), [(failed, News::Solved)]);
        assert_eq!(report(&problems, next + Duration::days(3)), []);
    }

    #[test]
    fn a_problem_nobody_heard_of_is_solved_in_silence() {
        let problems = Problems::default();
        problems.set(Problem::SnapshotMissed, true);
        problems.set(Problem::SnapshotMissed, false);
        assert_eq!(report(&problems, noon()), []);

        problems.set(Problem::BackupOverdue, true);
        report(&problems, noon());
        problems.forget(Problem::BackupOverdue);
        assert_eq!(report(&problems, noon()), []);
    }

    #[test]
    fn three_failed_refreshes_in_a_row_are_a_problem() {
        let problems = Problems::default();
        for ok in [false, false, true, false, false] {
            problems.refresh_finished(ok);
        }
        assert_eq!(report(&problems, noon()), []);
        problems.refresh_finished(false);
        let prices = Problem::PricesFailed;
        assert_eq!(report(&problems, noon()), [(prices, News::Started)]);
        problems.refresh_finished(true);
        assert_eq!(report(&problems, noon()), [(prices, News::Solved)]);
    }

    /// The log of an outage, as the ledger holds it at the next start.
    fn log_with_failed_refreshes(count: u32) -> String {
        let before = Problems::default();
        before.load(None);
        for _ in 0..count {
            before.refresh_finished(false);
        }
        report(&before, noon());
        let mut stored = String::new();
        before
            .save(|raw| {
                stored = raw.to_string();
                Ok(())
            })
            .unwrap();
        stored
    }

    #[test]
    fn failures_from_before_a_restart_only_count_until_a_refresh_works() {
        let prices = Problem::PricesFailed;
        let after = Problems::default();
        after.refresh_finished(true);
        after.load(Some(&log_with_failed_refreshes(3)));
        assert_eq!(report(&after, noon()), [(prices, News::Solved)]);
        after.refresh_finished(false);
        assert_eq!(report(&after, noon()), [], "a single failure");

        let after = Problems::default();
        after.refresh_finished(false);
        after.load(Some(&log_with_failed_refreshes(3)));
        assert_eq!(report(&after, noon()), [], "still the same outage");
        after.refresh_finished(true);
        assert_eq!(report(&after, noon()), [(prices, News::Solved)]);

        let after = Problems::default();
        after.refresh_finished(false);
        after.load(Some(&log_with_failed_refreshes(2)));
        assert_eq!(report(&after, noon()), [(prices, News::Started)]);
    }

    #[test]
    fn a_restart_repeats_nothing_and_still_reports_the_solution() {
        let before = Problems::default();
        before.load(None);
        before.set(Problem::BackupFailed, true);
        before.set(Problem::SnapshotMissed, true);
        report(&before, noon());
        let mut stored = String::new();
        before
            .save(|raw| {
                stored = raw.to_string();
                Ok(())
            })
            .unwrap();
        before
            .save(|_| panic!("nothing changed since the last save"))
            .unwrap();

        let after = Problems::default();
        // This run was successful before the log was read.
        after.set(Problem::BackupFailed, false);
        assert!(!after.is_loaded());
        after.load(Some(&stored));
        assert!(after.is_loaded());
        assert_eq!(
            report(&after, noon()),
            [(Problem::BackupFailed, News::Solved)]
        );
        assert_eq!(report(&after, noon()), []);
        let broken = Problems::default();
        broken.load(Some("{"));
        assert_eq!(report(&broken, noon()), []);
    }
}
