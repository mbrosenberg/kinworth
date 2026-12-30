//! JSON views for the persisted planning horizon.

use kinworth_core::{get_projection_horizon, set_projection_horizon, Connection};
use serde::{Deserialize, Serialize};

use crate::ledger::CommandError;

/// Saved or default planning horizon returned to the dashboard.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionHorizonView {
    pub horizon_years: u8,
    pub persisted: bool,
}

/// Horizon selected in the planning view.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionHorizonInput {
    pub horizon_years: i64,
}

/// Read the saved planning horizon, defaulting to five years.
pub fn get_projection_horizon_view(
    conn: &Connection,
) -> Result<ProjectionHorizonView, CommandError> {
    let horizon = get_projection_horizon(conn).map_err(CommandError::from_ledger)?;
    Ok(ProjectionHorizonView {
        horizon_years: horizon.years,
        persisted: horizon.persisted,
    })
}

/// Persist a planning horizon in `1..=20`.
pub fn set_projection_horizon_view(
    conn: &Connection,
    input: ProjectionHorizonInput,
) -> Result<ProjectionHorizonView, CommandError> {
    let horizon =
        set_projection_horizon(conn, input.horizon_years).map_err(CommandError::from_ledger)?;
    Ok(ProjectionHorizonView {
        horizon_years: horizon.years,
        persisted: horizon.persisted,
    })
}
