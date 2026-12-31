//! JSON views for the investment analysis.

use kinworth_core::{
    analyse_depots, canonical_decimal, list_allocation_targets, list_security_profiles,
    save_allocation_targets, save_security_profile, AssetClass, Connection, DepotRange, Error,
    PeriodReturn, SecurityProfile,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::ledger::{parse_amount, CommandError};

/// Returns and costs of the depots, and what the allocation is made of.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InvestmentAnalysisView {
    pub range: String,
    pub owner_id: Option<i64>,
    /// First day of the period, or `null` without a transaction.
    pub from: Option<String>,
    pub as_of: String,
    pub depot_return: Option<PeriodReturnView>,
    pub personal_return: Option<PeriodReturnView>,
    pub index_return: Option<PeriodReturnView>,
    pub points: Vec<AnalysisPointView>,
    pub dividends_chf: String,
    pub trading_fees_chf: String,
    pub trades: u32,
    /// Every security of the ledger, also of other persons.
    pub securities: Vec<SecurityProfileView>,
    pub targets: Vec<AllocationTargetView>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PeriodReturnView {
    pub total_pct: String,
    /// Only for a period longer than a year.
    pub per_year_pct: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisPointView {
    pub date: String,
    pub depot_pct: String,
    pub index_pct: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SecurityProfileView {
    pub isin: String,
    pub asset_class: String,
    /// The class comes from the name and nobody confirmed it.
    pub guessed: bool,
    pub ter_pct: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AllocationTargetView {
    pub asset_class: String,
    pub pct: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityProfileInputView {
    pub asset_class: Option<String>,
    pub ter_pct: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AllocationTargetsInputView {
    pub targets: Vec<AllocationTargetView>,
}

/// Analyse the depots of one person, or of the household with `None`.
pub fn investment_analysis_view(
    conn: &Connection,
    owner_id: Option<i64>,
    range: Option<&str>,
) -> Result<InvestmentAnalysisView, CommandError> {
    let raw = range.unwrap_or(DepotRange::YearToDate.as_str());
    let range = DepotRange::parse(raw)
        .ok_or_else(|| CommandError::new("invalid_request", format!("unknown range '{raw}'")))?;
    let analysis = analyse_depots(conn, owner_id, range)?;
    Ok(InvestmentAnalysisView {
        range: range.as_str().to_string(),
        owner_id,
        from: analysis.from.map(|day| day.to_string()),
        as_of: analysis.as_of.to_string(),
        depot_return: analysis.depot_return.map(return_view),
        personal_return: analysis.personal_return.map(return_view),
        index_return: analysis.index_return.map(return_view),
        points: analysis
            .points
            .into_iter()
            .map(|point| AnalysisPointView {
                date: point.date.to_string(),
                depot_pct: canonical_decimal(point.depot_pct),
                index_pct: point.index_pct.map(canonical_decimal),
            })
            .collect(),
        dividends_chf: canonical_decimal(analysis.dividends_chf),
        trading_fees_chf: canonical_decimal(analysis.trading_fees_chf),
        trades: analysis.trades,
        securities: list_security_profiles(conn)?
            .into_iter()
            .map(profile_view)
            .collect(),
        targets: target_views(conn)?,
    })
}

/// Set the class and the yearly costs of a security. An empty value forgets it.
pub fn save_security_profile_view(
    conn: &Connection,
    isin: &str,
    input: SecurityProfileInputView,
) -> Result<(), CommandError> {
    let given = |raw: Option<String>| raw.filter(|text| !text.trim().is_empty());
    let class = given(input.asset_class)
        .map(|raw| AssetClass::parse(raw.trim()).ok_or(Error::InvalidSecurityProfile))
        .transpose()?;
    let ter = given(input.ter_pct)
        .map(|raw| parse_amount(&raw))
        .transpose()?;
    Ok(save_security_profile(conn, isin, class, ter)?)
}

/// Replace the targets of the household. An empty list removes them.
pub fn save_allocation_targets_view(
    conn: &Connection,
    input: AllocationTargetsInputView,
) -> Result<Vec<AllocationTargetView>, CommandError> {
    let targets = input
        .targets
        .iter()
        .map(|target| {
            let class =
                AssetClass::parse(&target.asset_class).ok_or(Error::InvalidAllocationTargets)?;
            Ok((class, parse_amount(&target.pct)?))
        })
        .collect::<Result<Vec<(AssetClass, Decimal)>, CommandError>>()?;
    save_allocation_targets(conn, &targets)?;
    target_views(conn)
}

fn return_view(value: PeriodReturn) -> PeriodReturnView {
    PeriodReturnView {
        total_pct: canonical_decimal(value.total_pct),
        per_year_pct: value.per_year_pct.map(canonical_decimal),
    }
}

fn profile_view(profile: SecurityProfile) -> SecurityProfileView {
    SecurityProfileView {
        isin: profile.isin,
        asset_class: profile.asset_class.as_str().to_string(),
        guessed: profile.guessed,
        ter_pct: profile.ter_pct.map(canonical_decimal),
    }
}

fn target_views(conn: &Connection) -> Result<Vec<AllocationTargetView>, CommandError> {
    Ok(list_allocation_targets(conn)?
        .into_iter()
        .map(|(class, pct)| AllocationTargetView {
            asset_class: class.as_str().to_string(),
            pct: canonical_decimal(pct),
        })
        .collect())
}
