//! Tells an ntfy topic or a webhook about problems, and when they are solved.
//!
//! The messages are fixed texts without names, amounts, or anything else from
//! the ledger, because they leave the household.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, Utc};
use kinworth_core::{NotificationKind, NotificationSettings};
use serde_json::json;

use crate::problems::{News, Problem};
use crate::routes::{with_ledger_core, AppState};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// First pause after a failed delivery. It doubles with every further failure.
const RETRY_DELAY: Duration = Duration::from_secs(60);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(3600);

/// One message, in ASCII because ntfy takes the title from an HTTP header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Message {
    event: &'static str,
    severity: &'static str,
    title: &'static str,
    text: &'static str,
}

/// Why a message did not arrive. Holds no address, as the log shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SendError {
    /// The receiver answered with this HTTP status.
    Rejected(u16),
    Unreachable,
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(status) => write!(f, "the receiver answered with HTTP {status}"),
            Self::Unreachable => write!(f, "the receiver could not be reached"),
        }
    }
}

pub(crate) const TEST_MESSAGE: Message = Message {
    event: "test",
    severity: "info",
    title: "Kinworth: test",
    text: "Notifications from Kinworth arrive here.",
};

fn message(problem: Problem, news: News) -> Message {
    let (event, title, text) = match (problem, news) {
        (Problem::BackupFailed, News::Started) => (
            "backup_failed",
            "Kinworth: backup failed",
            "The last backup failed. The reason is under Settings > Backups.",
        ),
        (Problem::BackupFailed, News::Solved) => (
            "backup_failed_resolved",
            "Kinworth: backup works again",
            "The last backup was successful.",
        ),
        (Problem::BackupOverdue, News::Started) => (
            "backup_overdue",
            "Kinworth: no recent backup",
            "There was no successful backup for 48 hours.",
        ),
        (Problem::BackupOverdue, News::Solved) => (
            "backup_overdue_resolved",
            "Kinworth: backups are up to date",
            "There is a recent backup again.",
        ),
        (Problem::SnapshotMissed, News::Started) => (
            "snapshot_missed",
            "Kinworth: daily snapshot missing",
            "The last daily snapshot was not recorded.",
        ),
        (Problem::SnapshotMissed, News::Solved) => (
            "snapshot_missed_resolved",
            "Kinworth: daily snapshot works again",
            "The last daily snapshot was recorded.",
        ),
        (Problem::PricesFailed, News::Started) => (
            "prices_failed",
            "Kinworth: prices are out of date",
            "The last three price updates failed.",
        ),
        (Problem::PricesFailed, News::Solved) => (
            "prices_failed_resolved",
            "Kinworth: price updates work again",
            "The last price update was successful.",
        ),
    };
    let severity = match news {
        News::Started => "warning",
        News::Solved => "info",
    };
    Message {
        event,
        severity,
        title,
        text,
    }
}

/// Deliver one message. Blocks on the network.
///
/// The token goes along, so a redirect is not followed. The body of the answer
/// is never read.
pub(crate) fn send(
    settings: &NotificationSettings,
    message: &Message,
    now: DateTime<Utc>,
) -> Result<(), SendError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .user_agent("kinworth-server")
        .max_redirects(0)
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .into();
    let mut request = agent.post(&settings.address);
    if !settings.token.is_empty() {
        request = request.header("Authorization", format!("Bearer {}", settings.token));
    }
    let answer = match settings.kind {
        NotificationKind::Ntfy => {
            let (priority, tags) = match message.severity {
                "warning" => ("high", "warning"),
                _ => ("default", "white_check_mark"),
            };
            request
                .header("Title", message.title)
                .header("Priority", priority)
                .header("Tags", tags)
                .send(message.text)
        }
        NotificationKind::Webhook => request.send_json(json!({
            "app": "kinworth",
            "event": message.event,
            "severity": message.severity,
            "title": message.title,
            "message": message.text,
            "at": now.to_rfc3339_opts(SecondsFormat::Secs, true),
        })),
    };
    // The error of the client can hold the address, so it goes no further.
    let status = answer.map_err(|_| SendError::Unreachable)?.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(SendError::Rejected(status.as_u16()))
    }
}

/// Failed deliveries in a row, and when to try again.
#[derive(Default)]
struct Backoff {
    failures: u32,
    not_before: Option<Instant>,
}

/// Delivery state of the notifications. The settings stay in the ledger.
#[derive(Default)]
pub struct Notifier(Mutex<Backoff>);

impl Notifier {
    fn backoff(&self) -> MutexGuard<'_, Backoff> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// True while the last delivery failed.
    pub(crate) fn is_failing(&self) -> bool {
        self.backoff().failures > 0
    }

    /// Start over, for example with a new receiver.
    pub(crate) fn reset(&self) {
        *self.backoff() = Backoff::default();
    }

    fn may_try(&self, now: Instant) -> bool {
        self.backoff().not_before.is_none_or(|at| now >= at)
    }

    fn failed(&self, now: Instant) {
        let mut backoff = self.backoff();
        let delay = RETRY_DELAY.saturating_mul(1 << backoff.failures.min(10));
        backoff.failures += 1;
        backoff.not_before = Some(now + delay.min(MAX_RETRY_DELAY));
    }
}

/// Report what is new, then store what was reported. Blocks on the network, but
/// holds no lock meanwhile.
pub(crate) fn report_problems(state: &AppState) -> Result<(), String> {
    if !state.vault.is_unlocked() {
        return Ok(());
    }
    if !state.problems.is_loaded() {
        let stored = with_ledger_core(state, kinworth_core::load_notification_log)
            .map_err(|err| err.to_string())?;
        state.problems.load(stored.as_deref());
    }
    let delivered = deliver(state);
    state
        .problems
        .save(|log| {
            with_ledger_core(state, |conn| {
                kinworth_core::save_notification_log(conn, log)
            })
        })
        .map_err(|err| err.to_string())?;
    delivered
}

fn deliver(state: &AppState) -> Result<(), String> {
    let now = Utc::now();
    if state.problems.news(now).is_none() {
        // What did not arrive was solved meanwhile, so nothing is pending.
        state.notifier.reset();
        return Ok(());
    }
    if !state.notifier.may_try(Instant::now()) {
        return Ok(());
    }
    let settings = with_ledger_core(state, kinworth_core::load_notification_settings)
        .map_err(|err| err.to_string())?;
    let Some(settings) = settings.filter(|settings| settings.enabled) else {
        return Ok(());
    };
    while let Some((problem, news)) = state.problems.news(now) {
        if let Err(err) = send(&settings, &message(problem, news), now) {
            state.notifier.failed(Instant::now());
            return Err(err.to_string());
        }
        state.problems.reported(problem, news, now);
        state.notifier.reset();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_test_state as open_state;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU16, Ordering};
    use std::sync::{mpsc, Arc};

    /// Answers every request with `status`, and passes on what it received.
    struct Receiver {
        address: String,
        status: Arc<AtomicU16>,
        requests: mpsc::Receiver<String>,
    }

    fn start_receiver(status: u16) -> Receiver {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/topic", listener.local_addr().unwrap());
        let status = Arc::new(AtomicU16::new(status));
        let (sender, requests) = mpsc::channel();
        std::thread::spawn({
            let status = Arc::clone(&status);
            move || {
                for stream in listener.incoming() {
                    let mut reader = BufReader::new(stream.unwrap());
                    let mut head = String::new();
                    while !head.ends_with("\r\n\r\n") {
                        reader.read_line(&mut head).unwrap();
                    }
                    let length = head
                        .to_ascii_lowercase()
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok())
                        .unwrap_or(0);
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    sender
                        .send(head + &String::from_utf8(body).unwrap())
                        .unwrap();
                    let status = status.load(Ordering::SeqCst);
                    write!(
                        reader.get_mut(),
                        "HTTP/1.1 {status} X\r\nLocation: /other\r\nContent-Length: 0\r\n\
                         Connection: close\r\n\r\n"
                    )
                    .unwrap();
                }
            }
        });
        Receiver {
            address,
            status,
            requests,
        }
    }

    fn settings(kind: NotificationKind, address: &str) -> NotificationSettings {
        NotificationSettings {
            enabled: true,
            kind,
            address: address.to_string(),
            token: "tk_secret".to_string(),
        }
    }

    fn store(state: &AppState, settings: &NotificationSettings) {
        with_ledger_core(state, |conn| {
            kinworth_core::save_notification_settings(conn, Some(settings))
        })
        .unwrap();
    }

    #[test]
    fn every_message_fits_into_a_header() {
        for problem in [
            Problem::BackupFailed,
            Problem::BackupOverdue,
            Problem::SnapshotMissed,
            Problem::PricesFailed,
        ] {
            let started = message(problem, News::Started);
            let solved = message(problem, News::Solved);
            assert_eq!(solved.event, format!("{}_resolved", started.event));
            for text in [started.title, started.text, solved.title, solved.text] {
                assert!(text.bytes().all(|byte| (b' '..=b'~').contains(&byte)));
            }
        }
    }

    #[test]
    fn ntfy_gets_headers_and_a_webhook_gets_json() {
        let receiver = start_receiver(200);
        let failed = message(Problem::BackupFailed, News::Started);
        let ntfy = settings(NotificationKind::Ntfy, &receiver.address);
        send(&ntfy, &failed, Utc::now()).unwrap();
        let request = receiver.requests.recv().unwrap();
        assert!(request.starts_with("POST /topic HTTP/1.1"), "{request}");
        let lower = request.to_ascii_lowercase();
        for header in [
            "title: kinworth: backup failed\r\n",
            "priority: high\r\n",
            "tags: warning\r\n",
            "authorization: bearer tk_secret\r\n",
        ] {
            assert!(lower.contains(header), "{header} in {request}");
        }
        assert!(request.ends_with(failed.text), "{request}");

        let mut webhook = settings(NotificationKind::Webhook, &receiver.address);
        webhook.token.clear();
        send(&webhook, &failed, Utc::now()).unwrap();
        let request = receiver.requests.recv().unwrap();
        assert!(!request.to_ascii_lowercase().contains("authorization"));
        let body: serde_json::Value =
            serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["app"], "kinworth");
        assert_eq!(body["event"], "backup_failed");
        assert_eq!(body["severity"], "warning");
        assert_eq!(body["message"], failed.text);
        assert!(body["at"].as_str().unwrap().ends_with('Z'));
    }

    #[test]
    fn a_redirect_is_not_followed_and_an_error_shows_no_address() {
        let receiver = start_receiver(302);
        let webhook = settings(NotificationKind::Webhook, &receiver.address);
        let err = send(&webhook, &TEST_MESSAGE, Utc::now()).unwrap_err();
        assert_eq!(err, SendError::Rejected(302));
        receiver.requests.recv().unwrap();
        assert!(receiver.requests.try_recv().is_err());

        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let webhook = settings(
            NotificationKind::Webhook,
            &format!("http://{closed}/private"),
        );
        let err = send(&webhook, &TEST_MESSAGE, Utc::now()).unwrap_err();
        assert_eq!(err, SendError::Unreachable);
        assert!(!err.to_string().contains("private"));
    }

    #[test]
    fn a_problem_arrives_once_also_after_a_failed_delivery_and_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let state = open_state(dir.path());
        let receiver = start_receiver(500);
        state.problems.set(Problem::BackupFailed, true);

        // Without a receiver nothing happens, and nothing counts as reported.
        report_problems(&state).unwrap();
        let mut stored = settings(NotificationKind::Ntfy, &receiver.address);
        stored.enabled = false;
        store(&state, &stored);
        report_problems(&state).unwrap();
        assert!(receiver.requests.try_recv().is_err());

        stored.enabled = true;
        store(&state, &stored);
        let err = report_problems(&state).unwrap_err();
        assert!(err.contains("HTTP 500") && !err.contains("topic"), "{err}");
        receiver.requests.recv().unwrap();
        assert!(state.notifier.is_failing());

        receiver.status.store(200, Ordering::SeqCst);
        report_problems(&state).unwrap();
        assert!(
            receiver.requests.try_recv().is_err(),
            "waits before it retries"
        );
        state.notifier.reset();
        report_problems(&state).unwrap();
        assert!(receiver.requests.recv().unwrap().contains("backup failed"));
        report_problems(&state).unwrap();
        assert!(receiver.requests.try_recv().is_err(), "reported already");
        drop(state);

        let state = open_state(dir.path());
        state.problems.set(Problem::BackupFailed, true);
        report_problems(&state).unwrap();
        assert!(receiver.requests.try_recv().is_err(), "known from before");
        state.problems.set(Problem::BackupFailed, false);
        report_problems(&state).unwrap();
        assert!(receiver.requests.recv().unwrap().contains("works again"));
    }

    #[tokio::test]
    async fn a_failed_delivery_is_forgotten_once_nothing_waits_or_the_receiver_works() {
        let dir = tempfile::tempdir().unwrap();
        let state = open_state(dir.path());
        let receiver = start_receiver(500);
        let stored = settings(NotificationKind::Ntfy, &receiver.address);
        store(&state, &stored);
        let fail = || {
            state.problems.set(Problem::BackupFailed, true);
            report_problems(&state).unwrap_err();
            receiver.requests.recv().unwrap();
            assert!(state.notifier.is_failing());
        };
        fail();
        state.problems.set(Problem::BackupFailed, false);
        report_problems(&state).unwrap();
        assert!(!state.notifier.is_failing(), "solved before it was sent");

        let test = |address: String| {
            let body = json!({ "kind": "ntfy", "address": address, "token": stored.token });
            let request = axum::http::Request::post("/api/admin/notifications/test")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(body.to_string()))
                .unwrap();
            tower::ServiceExt::oneshot(crate::app(state.clone()), request)
        };
        fail();
        assert!(test(receiver.address.clone())
            .await
            .unwrap()
            .status()
            .is_success());
        assert!(state.notifier.is_failing(), "the test failed as well");
        receiver.requests.recv().unwrap();

        receiver.status.store(200, Ordering::SeqCst);
        let other = start_receiver(200);
        test(other.address.clone()).await.unwrap();
        assert!(state.notifier.is_failing(), "another receiver says nothing");
        test(receiver.address.clone()).await.unwrap();
        assert!(!state.notifier.is_failing());
        receiver.requests.recv().unwrap();
        report_problems(&state).unwrap();
        assert!(receiver.requests.recv().unwrap().contains("backup failed"));
    }

    #[test]
    fn the_pause_after_a_failed_delivery_grows_up_to_an_hour() {
        let notifier = Notifier::default();
        let start = Instant::now();
        assert!(notifier.may_try(start));
        notifier.failed(start);
        assert!(!notifier.may_try(start + Duration::from_secs(59)));
        assert!(notifier.may_try(start + Duration::from_secs(60)));
        for _ in 0..40 {
            notifier.failed(start);
        }
        assert!(!notifier.may_try(start + Duration::from_secs(3599)));
        assert!(notifier.may_try(start + Duration::from_secs(3600)));
        notifier.reset();
        assert!(notifier.may_try(start) && !notifier.is_failing());
    }
}
