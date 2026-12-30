//! Net worth over time as the dashboard charts it.

use kinworth_core::{canonical_decimal, list_wealth_history, Connection, WealthGapKind};
use rust_decimal::Decimal;
use serde::Serialize;

use crate::ledger::CommandError;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WealthHistoryView {
    pub points: Vec<WealthPointView>,
    pub gaps: Vec<WealthGapView>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WealthPointView {
    pub snapshot_date: String,
    pub total_net_worth: String,
    pub free_assets: String,
    pub pillar_3a: String,
    pub pillar_2: String,
    pub is_monthly_checkin: bool,
    pub complete: bool,
}

/// An amount that is not known before `known_from`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WealthGapView {
    /// `account`, `crypto`, or `property`.
    pub kind: &'static str,
    pub account_key: Option<String>,
    pub name: Option<String>,
    pub known_from: String,
}

pub fn list_wealth_history_view(
    conn: &Connection,
    owner_id: Option<i64>,
) -> Result<WealthHistoryView, CommandError> {
    let history = list_wealth_history(conn, owner_id).map_err(CommandError::from_ledger)?;
    Ok(WealthHistoryView {
        points: history
            .points
            .iter()
            .map(|point| {
                // Round each layer once and derive the rest, so that the
                // layers still add up to the total.
                let total = cents(point.total());
                let pillar_3a = cents(point.pillar_3a);
                let pillar_2 = cents(point.pillar_2);
                let property_net = cents(point.property_net);
                WealthPointView {
                    snapshot_date: point.date.to_string(),
                    total_net_worth: canonical_decimal(total),
                    free_assets: canonical_decimal(total - pillar_3a - pillar_2 - property_net),
                    pillar_3a: canonical_decimal(pillar_3a),
                    pillar_2: canonical_decimal(pillar_2),
                    is_monthly_checkin: point.is_monthly_checkin,
                    complete: point.complete,
                }
            })
            .collect(),
        gaps: history
            .gaps
            .into_iter()
            .map(|gap| {
                let (kind, account_key, name) = match gap.kind {
                    WealthGapKind::Account { key, name } => ("account", Some(key), Some(name)),
                    WealthGapKind::Crypto => ("crypto", None, None),
                    WealthGapKind::Property => ("property", None, None),
                };
                WealthGapView {
                    kind,
                    account_key,
                    name,
                    known_from: gap.known_from.to_string(),
                }
            })
            .collect(),
    })
}

/// A chart point needs no more than cents.
fn cents(value: Decimal) -> Decimal {
    value.round_dp(2)
}
