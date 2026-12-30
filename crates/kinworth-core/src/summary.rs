use std::collections::BTreeMap;

use rust_decimal::Decimal;

use crate::decimal_util::canonical_decimal;
use crate::model::TransactionKind;

/// Counts and CHF totals for one transaction kind.
///
/// `chf_total` sums `value` for rows whose value currency is CHF. Sell totals
/// use the absolute value because the depot CSV stores sell values as negative
/// numbers. `Fx` is counted, and its `chf_total` stays at zero: those rows are
/// internal cash conversions, not portfolio flows. The `amount` column is not
/// converted into these totals.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KindTotals {
    pub count: u64,
    pub chf_total: Decimal,
}

/// Per-account aggregate used by the CLI and future UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSummary {
    pub label: String,
    /// Manual CHF cash balance. Exports do not include deposits or withdrawals.
    pub cash_balance_chf: Decimal,
    pub by_kind: BTreeMap<TransactionKind, KindTotals>,
}

impl AccountSummary {
    pub fn empty(label: impl Into<String>) -> Self {
        let mut by_kind = BTreeMap::new();
        for kind in [
            TransactionKind::Buy,
            TransactionKind::Sell,
            TransactionKind::Dividend,
            TransactionKind::Fx,
            TransactionKind::Interest,
        ] {
            by_kind.insert(kind, KindTotals::default());
        }
        Self {
            label: label.into(),
            cash_balance_chf: Decimal::ZERO,
            by_kind,
        }
    }
}

/// One transaction reduced to the fields that affect the summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryInput {
    pub account_label: String,
    pub kind: TransactionKind,
    pub value: Decimal,
    pub value_currency: String,
}

/// Summaries in account order, usually the order accounts were created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortfolioSummary {
    pub accounts: Vec<AccountSummary>,
}

impl PortfolioSummary {
    pub fn combined(&self) -> AccountSummary {
        let mut all = AccountSummary::empty("All accounts");
        for account in &self.accounts {
            all.cash_balance_chf += account.cash_balance_chf;
            for (kind, totals) in &account.by_kind {
                let dest = all
                    .by_kind
                    .get_mut(kind)
                    .expect("combined summary contains every kind");
                dest.count += totals.count;
                dest.chf_total += totals.chf_total;
            }
        }
        all
    }
}

pub fn summarize<L: AsRef<str>>(labels: &[L], rows: &[SummaryInput]) -> PortfolioSummary {
    let mut accounts: Vec<AccountSummary> = labels
        .iter()
        .map(|label| AccountSummary::empty(label.as_ref()))
        .collect();
    for row in rows {
        if !accounts
            .iter()
            .any(|account| account.label == row.account_label)
        {
            accounts.push(AccountSummary::empty(&row.account_label));
        }
        let account = accounts
            .iter_mut()
            .find(|account| account.label == row.account_label)
            .expect("account was just inserted");
        let Some(totals) = account.by_kind.get_mut(&row.kind) else {
            continue;
        };
        totals.count += 1;
        // Fx moves cash between currencies inside the account. It is not a
        // deposit, withdrawal, security trade, or profit-and-loss amount.
        if row.kind == TransactionKind::Fx || row.value_currency != "CHF" {
            continue;
        }
        let contribution = if row.kind == TransactionKind::Sell {
            row.value.abs()
        } else {
            row.value
        };
        totals.chf_total += contribution;
    }
    PortfolioSummary { accounts }
}

pub fn render_summary(summary: &PortfolioSummary) -> String {
    let mut out = String::from(
        "\
CHF totals cover buys, sells, dividends, and interest. They use the value column when value currency is CHF.
Sell totals are absolute amounts. The export stores sell values as negative numbers.
The amount column is kept in the row currency and is not converted into these totals.
Fx rows are internal cash conversions. They stay in the transaction count and are omitted from CHF totals.
Cash balances are manual CHF amounts. Exports do not include deposits or withdrawals, so cash cannot be rebuilt from transactions.
\n",
    );
    if summary.accounts.is_empty() {
        out.push_str("No accounts.\n\n");
    } else {
        for account in &summary.accounts {
            out.push_str(&render_account(account));
            out.push('\n');
        }
    }
    out.push_str(&render_account(&summary.combined()));
    out
}

fn render_account(account: &AccountSummary) -> String {
    let mut out = String::new();
    if account.label == "All accounts" {
        out.push_str("All accounts\n");
    } else {
        out.push_str(&format!("Account: {}\n", account.label));
    }
    out.push_str(&format!(
        "  Cash balance (CHF): {}\n",
        canonical_decimal(account.cash_balance_chf)
    ));
    out.push_str("  Transactions:\n");
    for (kind, totals) in &account.by_kind {
        out.push_str(&format!("    {:<16}{}\n", kind.as_str(), totals.count));
    }
    out.push_str("  CHF totals:\n");
    for (kind, totals) in &account.by_kind {
        if *kind == TransactionKind::Fx {
            continue;
        }
        out.push_str(&format!(
            "    {:<16}{}\n",
            chf_label(*kind),
            canonical_decimal(totals.chf_total)
        ));
    }
    out
}

fn chf_label(kind: TransactionKind) -> &'static str {
    match kind {
        TransactionKind::Buy => "buys",
        TransactionKind::Sell => "sells",
        TransactionKind::Dividend => "dividends",
        TransactionKind::Fx => "fx",
        TransactionKind::Interest => "interest",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    #[test]
    fn sell_totals_are_absolute_and_fx_is_omitted_from_chf_totals() {
        let mut summary = summarize(
            &["Sample"],
            &[
                SummaryInput {
                    account_label: "Sample".to_string(),
                    kind: TransactionKind::Sell,
                    value: dec("-10.90"),
                    value_currency: "CHF".to_string(),
                },
                SummaryInput {
                    account_label: "Sample".to_string(),
                    kind: TransactionKind::Buy,
                    value: dec("20.15"),
                    value_currency: "CHF".to_string(),
                },
                SummaryInput {
                    account_label: "Sample".to_string(),
                    kind: TransactionKind::Fx,
                    value: dec("45"),
                    value_currency: "CHF".to_string(),
                },
                SummaryInput {
                    account_label: "Sample".to_string(),
                    kind: TransactionKind::Fx,
                    value: dec("95"),
                    value_currency: "EUR".to_string(),
                },
            ],
        );
        summary.accounts[0].cash_balance_chf = dec("1500.50");
        let account = &summary.accounts[0];
        assert_eq!(
            account.by_kind[&TransactionKind::Sell].chf_total,
            dec("10.9")
        );
        assert_eq!(
            account.by_kind[&TransactionKind::Buy].chf_total,
            dec("20.15")
        );
        assert_eq!(account.by_kind[&TransactionKind::Fx].count, 2);
        assert_eq!(
            account.by_kind[&TransactionKind::Fx].chf_total,
            Decimal::ZERO
        );

        let text = render_summary(&summary);
        assert!(text.contains(
            "CHF totals cover buys, sells, dividends, and interest. They use the value column when value currency is CHF."
        ));
        assert!(text.contains(
            "Sell totals are absolute amounts. The export stores sell values as negative numbers."
        ));
        assert!(text.contains(
            "The amount column is kept in the row currency and is not converted into these totals."
        ));
        assert!(text.contains(
            "Fx rows are internal cash conversions. They stay in the transaction count and are omitted from CHF totals."
        ));
        assert!(text.contains("Cash balance (CHF): 1500.5"));
        assert!(!text.contains("Excluded from CHF totals"));
        assert!(!text
            .lines()
            .any(|line| line.trim_start().starts_with("fx ")));
        assert_eq!(summary.combined().cash_balance_chf, dec("1500.50"));
        assert_eq!(
            summary.combined().by_kind[&TransactionKind::Sell].chf_total,
            dec("10.9")
        );
        assert_eq!(
            summary.combined().by_kind[&TransactionKind::Fx].chf_total,
            Decimal::ZERO
        );
    }
}
