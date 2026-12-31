use std::collections::BTreeMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::error::{Error, Result};
use crate::isin_alias::resolve_isin;
use crate::model::TransactionKind;

/// One stored fill used to rebuild positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fill {
    pub id: i64,
    pub trade_date: NaiveDate,
    pub kind: TransactionKind,
    pub isin: Option<String>,
    pub shares: Option<Decimal>,
    pub value: Decimal,
    pub value_currency: String,
}

/// Holding derived from buys, sells, and dividends for one ISIN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    pub isin: String,
    /// Signed share quantity. Negative means the export sold more shares than it bought.
    pub shares: Decimal,
    /// CHF cost of the open long, or CHF proceeds of the open short.
    ///
    /// Only fills with a CHF `value` add to this sum. When `figures_incomplete`
    /// is set it is a partial sum, and it is zero when no fill had a CHF value.
    /// Read it through [`Position::known_cost_basis_chf`].
    pub cost_basis_chf: Decimal,
    pub realized_pnl_chf: Decimal,
    pub dividends_chf: Decimal,
    /// Set when a fill had no CHF `value`, so cost or dividend figures are partial.
    pub figures_incomplete: bool,
}

impl Position {
    /// The CHF cost basis, or `None` when a fill without a CHF value left it partial.
    ///
    /// A partial sum must not be shown as the cost: a position bought only
    /// through such fills would report zero cost and its whole market value as
    /// profit.
    pub fn known_cost_basis_chf(&self) -> Option<Decimal> {
        known_cost_basis(self.cost_basis_chf, self.figures_incomplete)
    }
}

/// `cost_basis_chf` when every fill carried a CHF value, otherwise `None`.
pub(crate) fn known_cost_basis(
    cost_basis_chf: Decimal,
    figures_incomplete: bool,
) -> Option<Decimal> {
    (!figures_incomplete).then_some(cost_basis_chf)
}

/// Open shares of one security at average cost.
///
/// The position list and the depot history both use it, so the same trades
/// give the same cost and the same gains.
#[derive(Debug, Clone, Default)]
pub(crate) struct CostLot {
    /// Negative for an open short.
    pub(crate) shares: Decimal,
    /// CHF cost of the open long, or CHF proceeds of the open short.
    pub(crate) cost_chf: Decimal,
}

impl CostLot {
    /// Buy cost is added in full. Covering a short closes it at average proceeds first.
    /// Returns the realized gain from covering a short.
    pub(crate) fn buy(&mut self, shares: Decimal, cost: Decimal) -> Result<Decimal> {
        if self.shares.is_sign_negative() {
            let short = self.shares.abs();
            let cover = shares.min(short);
            let proceeds_closed = if cover == short {
                self.cost_chf
            } else {
                portion(self.cost_chf, cover, short)?
            };
            let cost_closed = if cover == shares {
                cost
            } else {
                portion(cost, cover, shares)?
            };
            self.cost_chf -= proceeds_closed;
            self.shares += cover;
            let leftover = shares - cover;
            if leftover.is_zero() && self.shares.is_zero() {
                self.cost_chf = Decimal::ZERO;
            } else if !leftover.is_zero() {
                self.shares += leftover;
                self.cost_chf = cost - cost_closed;
            }
            Ok(proceeds_closed - cost_closed)
        } else {
            self.shares += shares;
            self.cost_chf += cost;
            Ok(Decimal::ZERO)
        }
    }

    /// A partial sell removes average cost. Proceeds do not change the remaining basis.
    /// Returns the realized gain on the closed long.
    pub(crate) fn sell(&mut self, shares: Decimal, proceeds: Decimal) -> Result<Decimal> {
        if self.shares.is_sign_positive() {
            let close = shares.min(self.shares);
            let cost_closed = if close == self.shares {
                self.cost_chf
            } else {
                portion(self.cost_chf, close, self.shares)?
            };
            let proceeds_closed = if close == shares {
                proceeds
            } else {
                portion(proceeds, close, shares)?
            };
            self.cost_chf -= cost_closed;
            self.shares -= close;
            let leftover = shares - close;
            if leftover.is_zero() && self.shares.is_zero() {
                self.cost_chf = Decimal::ZERO;
            } else if !leftover.is_zero() {
                self.shares -= leftover;
                self.cost_chf = proceeds - proceeds_closed;
            }
            Ok(proceeds_closed - cost_closed)
        } else {
            self.shares -= shares;
            self.cost_chf += proceeds;
            Ok(Decimal::ZERO)
        }
    }

    /// Apply a fill without a CHF value. Shares move, the cost sum does not.
    pub(crate) fn unpriced(&mut self, kind: TransactionKind, shares: Decimal) {
        match kind {
            TransactionKind::Buy => self.shares += shares,
            TransactionKind::Sell => self.shares -= shares,
            _ => {}
        }
        if self.shares.is_zero() {
            self.cost_chf = Decimal::ZERO;
        }
    }
}

/// The share of `amount` that belongs to `part` of `whole`.
fn portion(amount: Decimal, part: Decimal, whole: Decimal) -> Result<Decimal> {
    amount
        .checked_mul(part)
        .and_then(|product| product.checked_div(whole))
        .ok_or_else(|| Error::Data("a transaction is too large to calculate with".to_string()))
}

#[derive(Debug, Clone, Default)]
struct Acc {
    lot: CostLot,
    realized_pnl_chf: Decimal,
    dividends_chf: Decimal,
    figures_incomplete: bool,
}

/// Rewrite each fill ISIN through `aliases` before positions are grouped.
///
/// Chains resolve to the canonical successor. Fills without an ISIN stay unchanged.
pub fn remap_fill_isins(fills: &mut [Fill], aliases: &BTreeMap<String, String>) -> Result<()> {
    if aliases.is_empty() {
        return Ok(());
    }
    for fill in fills {
        if let Some(isin) = fill.isin.as_deref() {
            fill.isin = Some(resolve_isin(isin, aliases)?);
        }
    }
    Ok(())
}

/// Rebuild positions from fills.
///
/// Fills are applied in `(trade_date, id)` order. `id` follows import order,
/// which is the row order of the file. Buys add shares and CHF cost. Sells
/// remove shares at average cost. A sell larger than the current holding
/// closes the long and opens a short for the remainder. Dividends add the CHF
/// `value` and do not change shares. Fx and interest do not change positions.
///
/// CHF amounts come only from `value` when `value_currency` is CHF. Sell values
/// are negative in the depot CSV; the magnitude is the proceeds.
///
/// A buy or sell without a CHF `value` still moves the share count, but its
/// cost is unknown. The position is flagged `figures_incomplete` and its cost
/// basis is then unknown as well, not zero.
pub fn compute_positions(fills: &[Fill]) -> Result<Vec<Position>> {
    let mut ordered: Vec<&Fill> = fills.iter().collect();
    ordered.sort_by(|left, right| {
        left.trade_date
            .cmp(&right.trade_date)
            .then(left.id.cmp(&right.id))
    });

    let mut by_isin: BTreeMap<String, Acc> = BTreeMap::new();
    for fill in ordered {
        let chf = if fill.value_currency == "CHF" {
            Some(fill.value)
        } else {
            None
        };
        match fill.kind {
            TransactionKind::Buy | TransactionKind::Sell => {
                let Some(isin) = fill.isin.clone() else {
                    continue;
                };
                let acc = by_isin.entry(isin).or_default();
                let Some(shares) = fill.shares else {
                    acc.figures_incomplete = true;
                    continue;
                };
                if shares <= Decimal::ZERO {
                    acc.figures_incomplete = true;
                    continue;
                }
                match chf {
                    Some(value) => {
                        acc.realized_pnl_chf += if fill.kind == TransactionKind::Buy {
                            acc.lot.buy(shares, value.abs())?
                        } else {
                            acc.lot.sell(shares, value.abs())?
                        };
                    }
                    None => {
                        acc.lot.unpriced(fill.kind, shares);
                        acc.figures_incomplete = true;
                    }
                }
            }
            TransactionKind::Dividend => {
                let Some(isin) = fill.isin.clone() else {
                    continue;
                };
                let acc = by_isin.entry(isin).or_default();
                match chf {
                    Some(value) => acc.dividends_chf += value,
                    None => acc.figures_incomplete = true,
                }
            }
            TransactionKind::Fx | TransactionKind::Interest => {}
        }
    }

    Ok(by_isin
        .into_iter()
        .map(|(isin, acc)| Position {
            isin,
            shares: acc.lot.shares,
            cost_basis_chf: acc.lot.cost_chf,
            realized_pnl_chf: acc.realized_pnl_chf,
            dividends_chf: acc.dividends_chf,
            figures_incomplete: acc.figures_incomplete,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    fn fill(
        id: i64,
        date: (i32, u32, u32),
        kind: TransactionKind,
        isin: &str,
        shares: Option<&str>,
        value: &str,
        value_currency: &str,
    ) -> Fill {
        Fill {
            id,
            trade_date: NaiveDate::from_ymd_opt(date.0, date.1, date.2).unwrap(),
            kind,
            isin: Some(isin.to_string()),
            shares: shares.map(dec),
            value: dec(value),
            value_currency: value_currency.to_string(),
        }
    }

    #[test]
    fn a_stored_trade_that_is_too_large_is_an_error() {
        let large = "70000000000000000000000000000";
        for (first, second) in [
            (TransactionKind::Buy, TransactionKind::Sell),
            (TransactionKind::Sell, TransactionKind::Buy),
        ] {
            let trade = |id, kind, shares| {
                let isin = "CH0000000001";
                fill(id, (2024, 1, 2), kind, isin, Some(shares), large, "CHF")
            };
            let fills = [trade(1, first, "3"), trade(2, second, "2")];
            assert!(matches!(compute_positions(&fills), Err(Error::Data(_))));
        }
    }

    #[test]
    fn average_cost_dividend_and_short_cover() {
        let fills = vec![
            fill(
                1,
                (2024, 1, 1),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("10"),
                "100",
                "CHF",
            ),
            fill(
                2,
                (2024, 1, 2),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("10"),
                "300",
                "CHF",
            ),
            fill(
                3,
                (2024, 1, 3),
                TransactionKind::Sell,
                "IE00SYNTH001",
                Some("5"),
                "-150",
                "CHF",
            ),
            fill(
                4,
                (2024, 1, 4),
                TransactionKind::Dividend,
                "IE00SYNTH001",
                None,
                "7",
                "CHF",
            ),
            fill(
                5,
                (2024, 1, 5),
                TransactionKind::Sell,
                "IE00SYNTH001",
                Some("15"),
                "-360",
                "CHF",
            ),
            fill(
                6,
                (2024, 1, 6),
                TransactionKind::Sell,
                "IE00SYNTH001",
                Some("4"),
                "-40",
                "CHF",
            ),
            fill(
                7,
                (2024, 1, 7),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("10"),
                "80",
                "CHF",
            ),
            fill(
                8,
                (2024, 1, 1),
                TransactionKind::Fx,
                "IE00SYNTH001",
                Some("50"),
                "45",
                "CHF",
            ),
            fill(
                9,
                (2024, 1, 2),
                TransactionKind::Interest,
                "IE00SYNTH001",
                None,
                "1",
                "CHF",
            ),
        ];
        let positions = compute_positions(&fills).unwrap();
        assert_eq!(positions.len(), 1);
        let position = &positions[0];
        assert_eq!(position.shares, dec("6"));
        assert_eq!(position.cost_basis_chf, dec("48"));
        assert_eq!(position.realized_pnl_chf, dec("118"));
        assert_eq!(position.dividends_chf, dec("7"));
        assert!(!position.figures_incomplete);
    }

    #[test]
    fn closing_a_position_uses_the_remaining_cost() {
        let fills = vec![
            fill(
                1,
                (2024, 1, 1),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("3"),
                "10",
                "CHF",
            ),
            fill(
                2,
                (2024, 1, 2),
                TransactionKind::Sell,
                "IE00SYNTH001",
                Some("3"),
                "-12",
                "CHF",
            ),
        ];
        let position = &compute_positions(&fills).unwrap()[0];
        assert_eq!(position.shares, Decimal::ZERO);
        assert_eq!(position.cost_basis_chf, Decimal::ZERO);
        assert_eq!(position.realized_pnl_chf, dec("2"));
    }

    #[test]
    fn missing_chf_value_flags_the_position() {
        let fills = vec![
            fill(
                1,
                (2024, 1, 1),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("10"),
                "100",
                "CHF",
            ),
            fill(
                2,
                (2024, 1, 2),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("5"),
                "40",
                "USD",
            ),
        ];
        let position = &compute_positions(&fills).unwrap()[0];
        assert_eq!(position.shares, dec("15"));
        assert_eq!(position.cost_basis_chf, dec("100"));
        assert!(position.figures_incomplete);
        assert_eq!(position.known_cost_basis_chf(), None);
    }

    #[test]
    fn a_position_bought_without_chf_values_has_no_known_cost() {
        let fills = vec![fill(
            1,
            (2024, 1, 1),
            TransactionKind::Buy,
            "IE00SYNTH001",
            Some("5"),
            "40",
            "USD",
        )];
        let position = &compute_positions(&fills).unwrap()[0];
        assert_eq!(position.shares, dec("5"));
        assert_eq!(position.cost_basis_chf, Decimal::ZERO);
        assert!(position.figures_incomplete);
        assert_eq!(position.known_cost_basis_chf(), None);

        let complete = vec![fill(
            1,
            (2024, 1, 1),
            TransactionKind::Buy,
            "IE00SYNTH001",
            Some("5"),
            "40",
            "CHF",
        )];
        let position = &compute_positions(&complete).unwrap()[0];
        assert_eq!(position.known_cost_basis_chf(), Some(dec("40")));
    }

    #[test]
    fn same_day_id_order_is_the_tie_break() {
        let sell_between = vec![
            fill(
                1,
                (2024, 1, 1),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("1"),
                "10",
                "CHF",
            ),
            fill(
                2,
                (2024, 1, 1),
                TransactionKind::Sell,
                "IE00SYNTH001",
                Some("1"),
                "-15",
                "CHF",
            ),
            fill(
                3,
                (2024, 1, 1),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("1"),
                "40",
                "CHF",
            ),
        ];
        let buys_first = vec![
            fill(
                1,
                (2024, 1, 1),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("1"),
                "10",
                "CHF",
            ),
            fill(
                2,
                (2024, 1, 1),
                TransactionKind::Buy,
                "IE00SYNTH001",
                Some("1"),
                "40",
                "CHF",
            ),
            fill(
                3,
                (2024, 1, 1),
                TransactionKind::Sell,
                "IE00SYNTH001",
                Some("1"),
                "-15",
                "CHF",
            ),
        ];

        let between = &compute_positions(&sell_between).unwrap()[0];
        assert_eq!(between.shares, dec("1"));
        assert_eq!(between.cost_basis_chf, dec("40"));
        assert_eq!(between.realized_pnl_chf, dec("5"));

        let averaged = &compute_positions(&buys_first).unwrap()[0];
        assert_eq!(averaged.shares, dec("1"));
        assert_eq!(averaged.cost_basis_chf, dec("25"));
        assert_eq!(averaged.realized_pnl_chf, dec("-10"));
    }
}
