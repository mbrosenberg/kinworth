//! Admin endpoints for the receiver of the notifications.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use chrono::Utc;
use kinworth_app::CommandError;
use kinworth_core::{AuditAction, NotificationKind, NotificationSettings};
use serde::{Deserialize, Serialize};

use crate::admin::admin_json;
use crate::audit::{Changes, Client, Event};
use crate::error::{ApiError, ApiResult};
use crate::notify::{send, SendError, TEST_MESSAGE};
use crate::routes::{blocking, require_admin, with_ledger, AppState};

#[derive(Deserialize)]
pub(crate) struct ReceiverBody {
    #[serde(default)]
    enabled: bool,
    kind: NotificationKind,
    address: String,
    /// Missing keeps the stored token, as the API never returns it. Empty removes it.
    token: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReceiverView {
    enabled: bool,
    kind: NotificationKind,
    address: String,
    has_token: bool,
    /// The last message did not arrive. The server tries again.
    failing: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TestView {
    ok: bool,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    http_status: Option<u16>,
}

pub(crate) async fn get_admin_notifications(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    Ok(admin_json(receiver_view(&state)?))
}

/// Store the receiver. An empty address removes it together with its token.
pub(crate) async fn put_admin_notifications(
    State(state): State<AppState>,
    client: Client,
    headers: HeaderMap,
    Json(body): Json<ReceiverBody>,
) -> ApiResult<Response> {
    let actor = require_admin(&state, &headers)?;
    let before = stored_receiver(&state)?;
    let receiver = if body.address.trim().is_empty() && !body.enabled {
        None
    } else {
        Some(receiver_from(&state, body)?)
    };
    with_ledger(&state, |conn| {
        kinworth_core::save_notification_settings(conn, receiver.as_ref())
            .map_err(CommandError::from_ledger)
    })?;
    state.notifier.reset();
    let changes = receiver_changes(&before, &receiver.unwrap_or_default());
    if !changes.is_empty() {
        Event::new(AuditAction::SettingsChanged)
            .via(client)
            .by(&actor)
            .detail(changes.into_detail())
            .record(&state);
    }
    Ok(admin_json(receiver_view(&state)?))
}

/// The address can hold a secret, for example the name of an ntfy topic.
fn receiver_changes(before: &NotificationSettings, after: &NotificationSettings) -> Changes {
    let mut changes = Changes::default();
    changes.value("notifications_enabled", before.enabled, after.enabled);
    changes.field("notifications_kind", before.kind, after.kind);
    changes.field("notifications_address", &before.address, &after.address);
    changes.field("notifications_token", &before.token, &after.token);
    changes
}

/// Send a test message to the receiver in the form, without storing it.
pub(crate) async fn test_admin_notifications(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ReceiverBody>,
) -> ApiResult<Response> {
    require_admin(&state, &headers)?;
    let receiver = receiver_from(&state, body)?;
    let stored = stored_receiver(&state)?;
    let is_stored = stored
        == NotificationSettings {
            enabled: stored.enabled,
            ..receiver.clone()
        };
    let sent = blocking("background task failed", move || {
        Ok(send(&receiver, &TEST_MESSAGE, Utc::now()))
    })
    .await?;
    if sent.is_ok() && is_stored {
        // The receiver works again, so a message that waits can go out now.
        state.notifier.reset();
    }
    let (status, http_status) = match sent {
        Ok(()) => ("sent", None),
        Err(SendError::Rejected(code)) => ("rejected", Some(code)),
        Err(SendError::Unreachable) => ("unreachable", None),
    };
    Ok(admin_json(TestView {
        ok: sent.is_ok(),
        status,
        http_status,
    }))
}

fn stored_receiver(state: &AppState) -> ApiResult<NotificationSettings> {
    with_ledger(state, |conn| {
        match kinworth_core::load_notification_settings(conn) {
            Ok(stored) => Ok(stored.unwrap_or_default()),
            // An administrator can only repair this by entering it again.
            Err(err @ kinworth_core::Error::InvalidSettings(_)) => {
                tracing::error!("{err}");
                Ok(NotificationSettings::default())
            }
            Err(err) => Err(CommandError::from_ledger(err)),
        }
    })
}

fn receiver_view(state: &AppState) -> ApiResult<ReceiverView> {
    let receiver = stored_receiver(state)?;
    Ok(ReceiverView {
        enabled: receiver.enabled,
        kind: receiver.kind,
        has_token: !receiver.token.is_empty(),
        address: receiver.address,
        failing: state.notifier.is_failing(),
    })
}

fn receiver_from(state: &AppState, body: ReceiverBody) -> ApiResult<NotificationSettings> {
    let address = checked_address(body.kind, &body.address)?;
    let token = match body.token {
        Some(token) => token.trim().to_string(),
        None => {
            let stored = stored_receiver(state)?;
            // The stored token belongs to the stored address. Sending it to
            // another one would hand it to whoever runs that one.
            if !stored.token.is_empty() && stored.address != address {
                return Err(rejected(
                    "notification_token_missing",
                    "the address changed, so enter the token again or remove it",
                ));
            }
            stored.token
        }
    };
    if !token.chars().all(|ch| ch.is_ascii_graphic()) {
        return Err(rejected(
            "notification_token_invalid",
            "the token must not contain spaces or special characters",
        ));
    }
    Ok(NotificationSettings {
        enabled: body.enabled,
        kind: body.kind,
        address,
        token,
    })
}

/// An http(s) address without credentials. For ntfy it has to name a topic.
fn checked_address(kind: NotificationKind, raw: &str) -> ApiResult<String> {
    let invalid = || {
        rejected(
            "notification_address_invalid",
            "the address must be an http(s) address without a user name or password",
        )
    };
    let address = raw.trim();
    let uri: ureq::http::Uri = address.parse().map_err(|_| invalid())?;
    let has_host = uri.host().is_some_and(|host| !host.is_empty());
    let has_credentials = uri
        .authority()
        .is_some_and(|authority| authority.as_str().contains('@'));
    if !matches!(uri.scheme_str(), Some("http" | "https"))
        || !has_host
        || has_credentials
        || address.contains('#')
    {
        return Err(invalid());
    }
    if kind == NotificationKind::Ntfy && uri.path().trim_matches('/').is_empty() {
        return Err(rejected(
            "notification_topic_missing",
            "the address must end with the name of the topic",
        ));
    }
    Ok(address.to_string())
}

fn rejected(code: &str, detail: &str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, code, detail)
}
