//! Which listing of a security has the credible daily closes.
//!
//! Yahoo repeats one price for some listings, mixes two currency lines of one
//! ticker under a single label, or stops a chart. This module compares two
//! listings of the same security. It neither fetches nor stores anything.

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::historical_market::{
    relative_gap, FLAT_TAIL_LEN, MATERIAL_LIVE_DIVERGENCE, STALE_CLOSE_DAYS, START_TOLERANCE_DAYS,
};

/// Closes inspected to find a day on which both listings have one.
const COMMON_DAY_SEARCH: usize = 10;
/// Common days on which two listings that still move are compared.
const COMPARED_DAYS: usize = 3;

/// A price with its date and currency.
pub(crate) type DatedClose = (NaiveDate, Decimal, String);

/// The daily closes of one listing and the live quote of the same chart.
pub(crate) struct ListingHistory {
    pub(crate) closes: Vec<DatedClose>,
    /// Days whose close was left out as a misprint.
    pub(crate) misprints: Vec<NaiveDate>,
    pub(crate) live: Option<DatedClose>,
}

/// True when another listing has to confirm the series.
///
/// A series is dead when it ended or repeats one price. A step to the live
/// quote is a real move or two currencies under one label. A listing that was
/// `chosen` before other ones is not asked about its steps again: on such a day
/// a real move can hide the wrong currency of the others.
pub(crate) fn is_doubtful(
    series: &[DatedClose],
    live: Option<&DatedClose>,
    today: NaiveDate,
    chosen: bool,
) -> bool {
    is_dead(series, live, today) || (!chosen && step_to_live(series, live).is_some())
}

/// True when `other` should replace `current`, which is doubtful.
///
/// `other` has to be alive, to reach back to `oldest`, and to confirm the last
/// price of `current` that is known to be right. That is the live quote, the
/// first close of the price that stands still, or the last close of a chart that ended.
/// Against a step it also has to contradict the closes before the live quote. If
/// the price stood still, confirming it and the live quote is enough.
/// When both listings show the same step, the move is real.
///
/// `apart` tells whether two prices of the same day differ materially, or
/// `None` when they cannot be compared.
pub(crate) fn is_better(
    current: &ListingHistory,
    other: &ListingHistory,
    oldest: Option<NaiveDate>,
    today: NaiveDate,
    mut apart: impl FnMut(&DatedClose, &DatedClose) -> Option<bool>,
) -> bool {
    if is_dead(&other.closes, other.live.as_ref(), today) || !reaches_back_to(&other.closes, oldest)
    {
        return false;
    }
    let other_gap = step_to_live(&other.closes, other.live.as_ref()).unwrap_or(Decimal::ZERO);
    if current.closes.is_empty() {
        return other_gap.is_zero();
    }
    let settled = settled_closes(&current.closes, current.live.as_ref());
    let frozen = repeats_one_price(settled);
    let known = if frozen {
        until_standstill(settled)
    } else {
        &current.closes
    };
    let confirms_known = common_days(known, &other.closes)
        .next()
        .and_then(|(known, same_day)| apart(known, same_day))
        == Some(false);
    let step = step_to_live(&current.closes, current.live.as_ref())
        .filter(|_| !has_ended(&current.closes, today));
    let Some(gap) = step else {
        return other_gap.is_zero() && confirms_known;
    };
    let days = if frozen { 1 } else { COMPARED_DAYS };
    let contradicted: Vec<bool> = common_days(settled, &other.closes)
        .take(days)
        .map(|(close, same_day)| apart(close, same_day) == Some(true))
        .collect();
    let confirms_live = match (&current.live, &other.live) {
        (Some(live), Some(quote)) => quote.0 >= live.0 && apart(live, quote) == Some(false),
        _ => false,
    };
    let contradicts =
        !contradicted.is_empty() && contradicted.into_iter().all(|contradicted| contradicted);
    let confirmations = [frozen && confirms_known, confirms_live, contradicts];
    other_gap < gap && confirmations.into_iter().filter(|holds| *holds).count() >= 2
}

/// True when both listings had materially the same closes on the last days.
pub(crate) fn agrees(
    series: &[DatedClose],
    other: &ListingHistory,
    mut apart: impl FnMut(&DatedClose, &DatedClose) -> Option<bool>,
) -> bool {
    let settled = settled_closes(&other.closes, other.live.as_ref());
    let same: Vec<bool> = common_days(series, settled)
        .take(COMPARED_DAYS)
        .map(|(close, same_day)| apart(close, same_day) == Some(false))
        .collect();
    !same.is_empty() && same.into_iter().all(|same| same)
}

/// True when two series in one currency agree on their latest common day.
pub(crate) fn continues(cached: &[DatedClose], closes: &[DatedClose]) -> bool {
    common_days(cached, closes)
        .next()
        .is_some_and(|(old, new)| !materially_apart(new.1, old.1))
}

/// True when the series starts about as early as `oldest`.
pub(crate) fn reaches_back_to(series: &[DatedClose], oldest: Option<NaiveDate>) -> bool {
    match (series.first(), oldest) {
        (Some((first, _, _)), Some(oldest)) => (*first - oldest).num_days() <= START_TOLERANCE_DAYS,
        (first, _) => first.is_some(),
    }
}

pub(crate) fn has_ended(series: &[DatedClose], today: NaiveDate) -> bool {
    series
        .last()
        .is_none_or(|(last, _, _)| (today - *last).num_days() > STALE_CLOSE_DAYS)
}

pub(crate) fn materially_apart(left: Decimal, right: Decimal) -> bool {
    relative_gap(left, right).is_some_and(|gap| gap >= MATERIAL_LIVE_DIVERGENCE)
}

pub(crate) fn is_dead(series: &[DatedClose], live: Option<&DatedClose>, today: NaiveDate) -> bool {
    has_ended(series, today) || repeats_one_price(settled_closes(series, live))
}

/// The closes before the day of the live quote.
///
/// The bar of that day repeats the live quote, so it says nothing about
/// whether the closes before it are right.
fn settled_closes<'a>(series: &'a [DatedClose], live: Option<&DatedClose>) -> &'a [DatedClose] {
    let end = live.map_or(NaiveDate::MAX, |live| live.0);
    &series[..series.partition_point(|(date, _, _)| *date < end)]
}

fn repeats_one_price(series: &[DatedClose]) -> bool {
    series.len() - until_standstill(series).len() + 1 >= FLAT_TAIL_LEN
}

/// The series up to the first close of the price it repeats at the end.
fn until_standstill(series: &[DatedClose]) -> &[DatedClose] {
    let Some((_, repeated, _)) = series.last() else {
        return series;
    };
    let run = series
        .iter()
        .rev()
        .take_while(|(_, price, _)| price == repeated)
        .count();
    &series[..=series.len() - run]
}

/// Relative gap between the last settled close and the live quote, if material.
fn step_to_live(series: &[DatedClose], live: Option<&DatedClose>) -> Option<Decimal> {
    let live = live?;
    let settled = settled_closes(series, Some(live)).last()?;
    relative_gap(live.1, settled.1).filter(|gap| *gap >= MATERIAL_LIVE_DIVERGENCE)
}

/// The closes of both listings on the latest days that both have.
fn common_days<'a>(
    series: &'a [DatedClose],
    other: &'a [DatedClose],
) -> impl Iterator<Item = (&'a DatedClose, &'a DatedClose)> {
    series
        .iter()
        .rev()
        .take(COMMON_DAY_SEARCH)
        .filter_map(|close| {
            let at = other.binary_search_by_key(&close.0, |(date, _, _)| *date);
            Some((close, &other[at.ok()?]))
        })
}
