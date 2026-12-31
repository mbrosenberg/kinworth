//! CSV files with everything a household has entered, for use in other programs.

use std::collections::HashMap;

use kinworth_core::{
    canonical_decimal, get_pension_plan, list_account_cash_history, list_all_pillar2_entries,
    list_allocation_targets, list_cashflow_categories, list_family_members, list_ledger_accounts,
    list_manual_items, list_member_incomes, list_net_worth_history_for_scope,
    list_recurring_expenses, list_recurring_savings, list_recurring_taxes, list_saving_goals,
    list_security_profiles, list_transactions, protect_csv_text, snapshot_today, Connection,
    LedgerAccount, RecurringSaving, TransactionKind, BROKER_ACCOUNT_KIND, FREQUENCY_MONTHLY,
    FREQUENCY_QUARTERLY, KIND_EXPENSE, KIND_SAVING, KIND_TAX,
};
use rust_decimal::Decimal;

use crate::{load_dashboard, CommandError};

/// One CSV file in UTF-8 with a byte order mark, so that Excel reads the umlauts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvExport {
    /// ASCII, with the date of today: `kinworth-cash-2026-01-31.csv`.
    pub file_name: String,
    pub bytes: Vec<u8>,
}

impl CsvExport {
    fn new(conn: &Connection, name: &str, bytes: Vec<u8>) -> Result<Self, CommandError> {
        let today = snapshot_today(conn)?;
        Ok(Self {
            file_name: format!("kinworth-{name}-{today}.csv"),
            bytes,
        })
    }
}

/// Everything besides the transactions, which come per depot: `holdings`, `cash`,
/// `net-worth`, `cash-flow`, `other-assets`, `planning`, or
/// `allocation`.
pub fn export_file(conn: &Connection, name: &str) -> Result<CsvExport, CommandError> {
    let bytes = match name {
        "holdings" => holdings(conn),
        "cash" => cash(conn),
        "net-worth" => net_worth(conn),
        "cash-flow" => cash_flow(conn),
        "other-assets" => other_assets(conn),
        "planning" => planning(conn),
        "allocation" => allocation(conn),
        _ => Err(CommandError::new(
            "unknown_export",
            format!("there is no export '{name}'"),
        )),
    }?;
    CsvExport::new(conn, name, bytes)
}

/// The transactions of one depot, in the columns of the depot import.
pub fn export_transactions(
    conn: &Connection,
    account_key: &str,
) -> Result<CsvExport, CommandError> {
    let names = Names::load(conn)?;
    let account = names
        .accounts
        .get(account_key)
        .filter(|account| account.kind == BROKER_ACCOUNT_KIND)
        .ok_or_else(|| {
            CommandError::new("unknown_account", format!("no depot named '{account_key}'"))
        })?;
    let rows = list_transactions(conn)?
        .into_iter()
        .filter(|row| row.account_label == account.label)
        .map(|row| {
            [
                row.trade_date.to_string(),
                import_type(row.kind).to_string(),
                row.currency,
                number(row.price),
                optional(row.shares),
                number(row.amount),
                optional(row.taxes),
                optional(row.fees),
                row.isin.unwrap_or_default(),
                number(row.value),
                row.value_currency,
                text(&row.security_name),
            ]
        });
    let bytes = csv_bytes(
        [
            "date",
            "type",
            "currency",
            "price",
            "shares",
            "amount",
            "taxes",
            "fees",
            "isin",
            "value",
            "value currency",
            "security name",
        ],
        rows,
    )?;
    let name = format!("transactions{}", names.depot_suffix(account));
    CsvExport::new(conn, &name, bytes)
}

/// Securities and coins as the dashboard values them now.
fn holdings(conn: &Connection) -> Result<Vec<u8>, CommandError> {
    let names = Names::load(conn)?;
    let dashboard = load_dashboard(conn, None)?;
    let base = &dashboard.headline.base_currency;
    let securities = dashboard.holdings.iter().map(|row| {
        let account = names.account(&row.account_key);
        [
            "security".to_string(),
            account.name,
            names.owner(row.owner_id),
            account.institution,
            account.category,
            text(&row.isin),
            text(&row.security_name),
            row.shares.clone(),
            String::new(),
            String::new(),
            given(&row.price),
            given(&row.price_currency),
            given(&row.price_as_of),
            given(&row.price_source),
            given(&row.market_value),
            given(&row.cost_basis),
            given(&row.unrealized_pnl),
            given(&row.realized_pnl),
            given(&row.dividends),
            base.clone(),
        ]
    });
    let coins = dashboard.crypto.iter().map(|row| {
        [
            "crypto".to_string(),
            text(&row.wallet_label),
            names.owner(row.owner_id),
            text(row.institution.as_deref().unwrap_or_default()),
            names.account(&row.account_key).category,
            text(&row.symbol),
            text(&row.name),
            row.quantity.clone(),
            given(&row.avg_buy_price),
            given(&row.cost_currency),
            given(&row.price),
            given(&row.price_currency),
            given(&row.price_as_of),
            given(&row.price_source),
            given(&row.market_value),
            given(&row.cost_basis),
            given(&row.unrealized_pnl),
            String::new(),
            String::new(),
            base.clone(),
        ]
    });
    csv_bytes(
        [
            "type",
            "account",
            "owner",
            "institution",
            "category",
            "instrument",
            "name",
            "quantity",
            "average_buy_price",
            "buy_currency",
            "price",
            "price_currency",
            "price_date",
            "price_source",
            "value",
            "cost",
            "unrealized_gain",
            "realized_gain",
            "dividends",
            "value_currency",
        ],
        securities.chain(coins),
    )
}

/// Every balance with the day it applies from.
fn cash(conn: &Connection) -> Result<Vec<u8>, CommandError> {
    let names = Names::load(conn)?;
    let entries = list_account_cash_history(conn)?;
    let rows = entries.into_iter().map(|entry| {
        let account = names.account(&entry.account_label);
        [
            entry.valid_from.to_string(),
            account.name,
            account.owner,
            account.institution,
            account.category,
            number(entry.amount),
            entry.currency,
        ]
    });
    csv_bytes(
        [
            "date",
            "account",
            "owner",
            "institution",
            "category",
            "amount",
            "currency",
        ],
        rows,
    )
}

/// The stored net worth of the household, then of each person. The import of
/// earlier years reads this file. A row without an owner is the household.
fn net_worth(conn: &Connection) -> Result<Vec<u8>, CommandError> {
    let names = Names::load(conn)?;
    let mut rows = Vec::new();
    for owner in std::iter::once(None).chain(names.member_ids.iter().copied().map(Some)) {
        let snapshots = list_net_worth_history_for_scope(conn, owner)?;
        rows.extend(snapshots.into_iter().map(|row| {
            [
                row.snapshot_date.to_string(),
                names.owner(row.owner_id),
                number(row.total_net_worth),
                optional(row.free_assets),
                optional(row.pillar_3a),
                optional(row.pillar_2),
                number(row.liabilities),
                row.base_currency,
                yes_no(row.is_monthly_checkin),
                text(&row.source),
                text(row.checkin_note.as_deref().unwrap_or_default()),
            ]
        }));
    }
    csv_bytes(
        [
            "date",
            "owner",
            "total_net_worth",
            "free_assets",
            "pillar_3a",
            "pillar_2",
            "liabilities",
            "currency",
            "monthly_update",
            "source",
            "note",
        ],
        rows,
    )
}

/// Income, expenses, taxes, and savings, one row per amount.
fn cash_flow(conn: &Connection) -> Result<Vec<u8>, CommandError> {
    let names = Names::load(conn)?;
    let mut rows = Vec::new();
    for income in list_member_incomes(conn)? {
        for (name, amount, payments) in [
            (
                "monthly_gross",
                income.monthly_gross,
                income.salary_months.to_string(),
            ),
            (
                "monthly_net",
                income.monthly_net,
                income.salary_months.to_string(),
            ),
            (
                "monthly_allowance",
                income.monthly_allowance,
                "12".to_string(),
            ),
            (
                "annual_bonus_gross",
                income.annual_bonus_gross,
                "1".to_string(),
            ),
            ("annual_bonus_net", income.annual_bonus_net, "1".to_string()),
        ] {
            if !amount.is_zero() {
                rows.push([
                    "income".to_string(),
                    names.owner(Some(income.member_id)),
                    name.to_string(),
                    String::new(),
                    number(amount),
                    income.currency.clone(),
                    payments,
                    String::new(),
                    String::new(),
                ]);
            }
        }
    }
    let categories = category_names(conn, KIND_EXPENSE)?;
    for expense in list_recurring_expenses(conn)? {
        rows.push([
            "expense".to_string(),
            names.owner(Some(expense.owner_id)),
            text(&expense.name),
            text(
                categories
                    .get(&expense.category)
                    .unwrap_or(&expense.category),
            ),
            number(expense.amount),
            expense.currency,
            payments_per_year(&expense.frequency),
            String::new(),
            text(expense.notes.as_deref().unwrap_or_default()),
        ]);
    }
    for (kind, allocations) in [
        (KIND_TAX, list_recurring_taxes(conn)),
        (KIND_SAVING, list_recurring_savings(conn)),
    ] {
        let categories = category_names(conn, kind)?;
        for row in allocations? {
            rows.push([
                kind.to_string(),
                names.owner(Some(row.owner_id)),
                text(&row.name),
                text(categories.get(&row.category).unwrap_or(&row.category)),
                number(row.amount),
                row.currency.clone(),
                payments_per_year(&row.frequency),
                text(&names.split(&row)),
                text(row.notes.as_deref().unwrap_or_default()),
            ]);
        }
    }
    csv_bytes(
        [
            "type",
            "owner",
            "name",
            "category",
            "amount",
            "currency",
            "payments_per_year",
            "split",
            "notes",
        ],
        rows,
    )
}

/// Real estate, debts, and other assets, then the yearly values of pillar 2.
fn other_assets(conn: &Connection) -> Result<Vec<u8>, CommandError> {
    let names = Names::load(conn)?;
    let items = list_manual_items(conn)?;
    let years = list_all_pillar2_entries(conn)?;
    let items = items.into_iter().map(|item| {
        [
            text(&item.category),
            text(&item.name),
            names.owner(Some(item.owner_id)),
            text(item.institution.as_deref().unwrap_or_default()),
            String::new(),
            number(item.amount),
            item.currency,
            yes_no(item.is_liability),
            text(item.notes.as_deref().unwrap_or_default()),
        ]
    });
    let years = years.into_iter().map(|entry| {
        let account = names.account(&entry.account_label);
        [
            account.category,
            account.name,
            account.owner,
            account.institution,
            entry.year.to_string(),
            number(entry.value_chf),
            "CHF".to_string(),
            yes_no(false),
            String::new(),
        ]
    });
    csv_bytes(
        [
            "category",
            "name",
            "owner",
            "institution",
            "year",
            "amount",
            "currency",
            "liability",
            "notes",
        ],
        items.chain(years),
    )
}

/// The target of each asset class, then the class and the yearly costs of each security.
fn allocation(conn: &Connection) -> Result<Vec<u8>, CommandError> {
    let targets = list_allocation_targets(conn)?
        .into_iter()
        .map(|(class, pct)| {
            [
                "target".to_string(),
                String::new(),
                String::new(),
                class.as_str().to_string(),
                String::new(),
                number(pct),
            ]
        });
    let securities = list_security_profiles(conn)?.into_iter().map(|profile| {
        [
            "security".to_string(),
            text(&profile.isin),
            text(&profile.name),
            profile.asset_class.as_str().to_string(),
            optional(profile.ter_pct),
            String::new(),
        ]
    });
    csv_bytes(
        [
            "type",
            "isin",
            "name",
            "asset_class",
            "yearly_costs_pct",
            "target_pct",
        ],
        targets.chain(securities),
    )
}

/// Saving goals, then the pension details of each person, one row per amount.
fn planning(conn: &Connection) -> Result<Vec<u8>, CommandError> {
    let names = Names::load(conn)?;
    let mut rows = Vec::new();
    for goal in list_saving_goals(conn)? {
        let account = goal.account_label.as_deref();
        rows.push([
            "goal".to_string(),
            names.owner(Some(goal.owner_id)),
            text(&goal.name),
            goal.due_month
                .map(|day| day.format("%Y-%m").to_string())
                .unwrap_or_default(),
            number(goal.target_chf),
            number(goal.monthly_chf),
            account
                .map(|label| names.account(label).name)
                .unwrap_or_default(),
            if account.is_none() {
                number(goal.saved_chf)
            } else {
                String::new()
            },
        ]);
    }
    for id in &names.member_ids {
        let plan = get_pension_plan(conn, *id)?;
        let mut details = vec![("birth_year", plan.birth_year, String::new())];
        details.extend(
            [
                ("ahv_monthly", plan.ahv_monthly_chf),
                ("pension_fund_monthly", plan.fund_monthly_chf),
                ("pension_fund_purchase", plan.buy_in_chf),
            ]
            .map(|(name, amount)| (name, None, optional(amount))),
        );
        details.extend(
            plan.pillar3a_payments
                .iter()
                .map(|(year, amount)| ("pillar_3a_payment", Some(*year), number(*amount))),
        );
        for (name, year, amount) in details {
            if year.is_none() && amount.is_empty() {
                continue;
            }
            rows.push([
                "pension".to_string(),
                names.owner(Some(*id)),
                name.to_string(),
                year.map(|year| year.to_string()).unwrap_or_default(),
                amount,
                String::new(),
                String::new(),
                String::new(),
            ]);
        }
    }
    csv_bytes(
        [
            "type",
            "owner",
            "name",
            "date",
            "amount",
            "monthly_saving",
            "account",
            "saved",
        ],
        rows,
    )
}

/// Cells that describe an account.
#[derive(Default)]
struct AccountCells {
    name: String,
    owner: String,
    institution: String,
    category: String,
}

/// People and accounts by the ids that the records hold.
struct Names {
    member_ids: Vec<i64>,
    members: HashMap<i64, String>,
    accounts: HashMap<String, LedgerAccount>,
}

impl Names {
    fn load(conn: &Connection) -> Result<Self, CommandError> {
        let members = list_family_members(conn)?;
        let accounts = list_ledger_accounts(conn)?;
        Ok(Self {
            member_ids: members.iter().map(|member| member.id).collect(),
            members: members
                .into_iter()
                .map(|member| (member.id, member.name))
                .collect(),
            accounts: accounts
                .into_iter()
                .map(|account| (account.label.clone(), account))
                .collect(),
        })
    }

    fn member(&self, id: Option<i64>) -> &str {
        id.and_then(|id| self.members.get(&id))
            .map_or("", String::as_str)
    }

    fn owner(&self, id: Option<i64>) -> String {
        text(self.member(id))
    }

    fn account(&self, label: &str) -> AccountCells {
        self.accounts
            .get(label)
            .map(|account| AccountCells {
                name: text(&account.display_name),
                owner: self.owner(account.owner_id),
                institution: text(account.institution.as_deref().unwrap_or_default()),
                category: text(&account.category),
            })
            .unwrap_or_default()
    }

    /// The part of a file name that tells a depot from every other one:
    /// `-depot-a-broker-alpha-person-a`, with a number behind it when another depot
    /// has the same name, institution, and owner.
    fn depot_suffix(&self, account: &LedgerAccount) -> String {
        let suffix = |account: &LedgerAccount| {
            [
                account.display_name.as_str(),
                account.institution.as_deref().unwrap_or_default(),
                self.member(account.owner_id),
            ]
            .map(ascii_suffix)
            .concat()
        };
        let own = suffix(account);
        let mut same: Vec<&str> = self
            .accounts
            .values()
            .filter(|other| other.kind == BROKER_ACCOUNT_KIND && suffix(other) == own)
            .map(|other| other.label.as_str())
            .collect();
        same.sort_unstable();
        match same.iter().position(|label| *label == account.label) {
            Some(index) if same.len() > 1 => format!("{own}_{}", index + 1),
            _ => own,
        }
    }

    /// `Person A: 100; Person B: 50`
    fn split(&self, row: &RecurringSaving) -> String {
        row.splits
            .iter()
            .map(|split| {
                format!(
                    "{}: {}",
                    self.member(Some(split.member_id)),
                    number(split.amount)
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

fn category_names(conn: &Connection, kind: &str) -> Result<HashMap<String, String>, CommandError> {
    Ok(list_cashflow_categories(conn, kind)?
        .into_iter()
        .map(|category| (category.slug, category.name))
        .collect())
}

/// The word that the depot import expects in the `type` column.
fn import_type(kind: TransactionKind) -> &'static str {
    match kind {
        TransactionKind::Buy => "Buy",
        TransactionKind::Sell => "Sell",
        TransactionKind::Dividend => "Dividend",
        TransactionKind::Fx => "Fx",
        TransactionKind::Interest => "Intr",
    }
}

fn payments_per_year(frequency: &str) -> String {
    match frequency {
        FREQUENCY_MONTHLY => "12",
        FREQUENCY_QUARTERLY => "4",
        _ => "1",
    }
    .to_string()
}

fn yes_no(value: bool) -> String {
    if value { "yes" } else { "no" }.to_string()
}

fn text(value: &str) -> String {
    protect_csv_text(value).into_owned()
}

/// Exact, with a decimal point. A minus in front stays, because it is a number.
fn number(value: Decimal) -> String {
    canonical_decimal(value)
}

fn optional(value: Option<Decimal>) -> String {
    value.map(number).unwrap_or_default()
}

/// A figure, date, or code that the dashboard already formatted.
fn given(value: &Option<String>) -> String {
    value.clone().unwrap_or_default()
}

/// `-depot-a` for a depot named "Depot A", or nothing without a letter or digit.
fn ascii_suffix(name: &str) -> String {
    name.split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| format!("-{}", word.to_ascii_lowercase()))
        .collect()
}

fn csv_bytes<const N: usize>(
    header: [&str; N],
    rows: impl IntoIterator<Item = [String; N]>,
) -> Result<Vec<u8>, CommandError> {
    let mut writer = csv::Writer::from_writer("\u{feff}".as_bytes().to_vec());
    let write = |writer: &mut csv::Writer<Vec<u8>>| -> csv::Result<()> {
        writer.write_record(header)?;
        for row in rows {
            writer.write_record(row)?;
        }
        Ok(())
    };
    write(&mut writer).map_err(|err| CommandError::new("database", err.to_string()))?;
    writer
        .into_inner()
        .map_err(|err| CommandError::new("database", err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_csv_bytes;
    use kinworth_core::{
        create_account, create_crypto_holding, create_manual_item, create_recurring_expense,
        create_recurring_saving, create_saving_goal, import_history_csv, open_in_memory,
        parse_month, save_pension_plan, set_account_cash_on, upsert_member_income,
        upsert_pillar2_entry, AccountInput, CryptoHoldingInput, ManualItemInput, MemberIncomeInput,
        PensionPlan, RecurringExpenseInput, RecurringSavingInput, SavingGoalInput,
        SavingSplitInput,
    };

    const DEPOT: &str =
        "date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
2024-01-15,Buy,CHF,100.25,10,1002.5,1.5,5,XX0000000001,1009,CHF,=Example ETF
2024-02-15,Sell,CHF,110,4,440,0.66,5,XX0000000001,-434.34,CHF,\"Example, \"\"A\"\" ETF\"
2024-03-15,Dividend,USD,12.3456789,,12.3456789,,,XX0000000001,10.9,CHF,Example ETF
2024-03-31,Intr,CHF,0.05,,0.05,,,,0.05,CHF,Interest
2024-04-15,Fx,USD,0.9,1000,900,,,,900,CHF,USD
";

    fn account(conn: &Connection, name: &str, kind: &str, category: &str) -> String {
        create_account(
            conn,
            AccountInput {
                name: name.to_string(),
                kind: kind.to_string(),
                owner_id: None,
                category: Some(category.to_string()),
                institution: Some("Broker Alpha".to_string()),
            },
        )
        .unwrap()
        .label
    }

    fn records(export: &CsvExport) -> Vec<Vec<String>> {
        let body = export.bytes.strip_prefix("\u{feff}".as_bytes()).unwrap();
        csv::ReaderBuilder::new()
            .has_headers(false)
            .from_reader(body)
            .records()
            .map(|row| row.unwrap().iter().map(str::to_string).collect())
            .collect()
    }

    /// The row whose first cells are `start`.
    fn row<'a>(rows: &'a [Vec<String>], start: &[&str]) -> &'a [String] {
        rows.iter()
            .find(|row| row.iter().zip(start).all(|(cell, want)| cell == want))
            .unwrap_or_else(|| panic!("no row {start:?} in {rows:?}"))
    }

    fn dec(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    fn export(conn: &Connection, name: &str) -> Vec<Vec<String>> {
        records(&export_file(conn, name).unwrap())
    }

    /// What the ledger keeps of a transaction, without its row id and its account.
    fn stored(conn: &Connection) -> Vec<impl PartialEq + std::fmt::Debug> {
        list_transactions(conn)
            .unwrap()
            .into_iter()
            .map(|row| {
                (
                    (row.trade_date, row.kind, row.isin, row.security_name),
                    (row.currency, row.price, row.shares, row.amount),
                    (row.taxes, row.fees, row.value, row.value_currency),
                )
            })
            .collect()
    }

    #[test]
    fn the_import_reads_exported_transactions_again() {
        let mut conn = open_in_memory().unwrap();
        let key = account(&conn, "Example Depot #1", "broker", "free_assets");
        import_csv_bytes(&mut conn, &key, None, DEPOT.as_bytes()).unwrap();
        let other = account(&conn, "Other", "broker", "pillar3a");
        let export = export_transactions(&conn, &key).unwrap();
        assert!(export
            .file_name
            .starts_with("kinworth-transactions-example-depot-1-broker-alpha-joint-20"));
        assert!(export.file_name.ends_with(".csv"));

        let rows = records(&export);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[1][11], "'=Example ETF");
        assert_eq!(rows[2][9], "-434.34");
        assert_eq!(rows[3][3], "12.3456789");

        // The same depot knows every row, and a new ledger gets the same ones.
        let again = import_csv_bytes(&mut conn, &key, None, &export.bytes).unwrap();
        assert_eq!((again.inserted, again.duplicates_skipped), (0, 5));
        let mut fresh = open_in_memory().unwrap();
        let fresh_key = account(&fresh, "Moved", "broker", "free_assets");
        let moved = import_csv_bytes(&mut fresh, &fresh_key, None, &export.bytes).unwrap();
        assert_eq!((moved.inserted, moved.skipped_rows.len()), (5, 0));
        assert_eq!(stored(&fresh), stored(&conn));

        assert_eq!(
            records(&export_transactions(&conn, &other).unwrap()).len(),
            1
        );
        let cash = account(&conn, "Savings", "cash", "free_assets");
        for unknown in [cash.as_str(), "nobody"] {
            let err = export_transactions(&conn, unknown).unwrap_err();
            assert_eq!(err.code, "unknown_account");
        }
    }

    #[test]
    fn depots_of_the_same_name_get_different_file_names() {
        let conn = open_in_memory().unwrap();
        let create = |name: &str, owner_id| {
            let input = AccountInput {
                name: name.to_string(),
                kind: "broker".to_string(),
                owner_id: Some(owner_id),
                category: Some("pillar3a".to_string()),
                institution: Some("Broker Alpha".to_string()),
            };
            create_account(&conn, input).unwrap().label
        };
        let person = |name: &str| {
            let members = list_family_members(&conn).unwrap();
            members
                .iter()
                .find(|member| member.name == name)
                .unwrap()
                .id
        };
        let (a, b) = (person("Person A"), person("Person B"));
        let keys = [
            create("3a", a),
            create("3a", b),
            create("3a", b),
            create("???", b),
            create("!!!", b),
        ];
        let today = snapshot_today(&conn).unwrap();
        assert_eq!(
            keys.map(|key| export_transactions(&conn, &key).unwrap().file_name),
            [
                "3a-broker-alpha-person-a",
                "3a-broker-alpha-person-b_1",
                "3a-broker-alpha-person-b_2",
                "broker-alpha-person-b_2",
                "broker-alpha-person-b_1",
            ]
            .map(|name| format!("kinworth-transactions-{name}-{today}.csv"))
        );
    }

    #[test]
    fn the_history_import_reads_exported_net_worth_again() {
        let history = "date,owner,total_net_worth,free_assets,pillar_3a,pillar_2,note
2022-12-31,,144000.55,50000.55,14000,80000,-20% in March;=1+1
2022-12-31,Person A,-1200,,,,
2023-12-31,,150000,,,,
";
        let conn = open_in_memory().unwrap();
        let fresh = open_in_memory().unwrap();
        assert_eq!(import_history_csv(&conn, history).unwrap().imported, 3);
        let file = export_file(&conn, "net-worth").unwrap();
        let rows = records(&file);
        assert_eq!(rows.len(), 4);
        let noted = row(&rows, &["2022-12-31", "", "144000.55", "50000.55"]);
        assert_eq!(noted.last().unwrap(), "'-20% in March;'=1+1");
        assert_eq!(row(&rows, &["2022-12-31", "Person A"])[2], "-1200");

        let text = std::str::from_utf8(&file.bytes).unwrap();
        let outcome = import_history_csv(&fresh, text).unwrap();
        assert_eq!((outcome.imported, outcome.skipped), (3, 0));
        assert_eq!(export(&fresh, "net-worth"), rows);
    }

    #[test]
    fn every_kind_of_entry_is_in_a_file() {
        let mut conn = open_in_memory().unwrap();
        let person = list_family_members(&conn).unwrap()[0].id;
        let depot = account(&conn, "Depot", "broker", "pillar3a");
        import_csv_bytes(&mut conn, &depot, None, DEPOT.as_bytes()).unwrap();
        create_crypto_holding(
            &conn,
            CryptoHoldingInput {
                symbol: "BTC".to_string(),
                name: None,
                quantity: dec("0.00012345"),
                avg_buy_price: Some(dec("20000.5")),
                cost_currency: Some("USD".to_string()),
                account_key: None,
                wallet_label: Some("+Wallet".to_string()),
                coingecko_id: None,
                owner_id: Some(person),
                institution: None,
            },
        )
        .unwrap();
        let savings = account(&conn, "Savings", "cash", "free_assets");
        for (day, amount) in [("2023-01-01", "100.05"), ("2024-01-01", "-20")] {
            let day = day.parse().unwrap();
            set_account_cash_on(&conn, &savings, "EUR", dec(amount), day).unwrap();
        }
        let pension = account(&conn, "Pension", "cash", "pillar2");
        upsert_pillar2_entry(&conn, &pension, 2023, "50000.10").unwrap();
        create_manual_item(
            &conn,
            ManualItemInput {
                name: "Example house".to_string(),
                category: "mortgage".to_string(),
                is_liability: None,
                amount: dec("300000"),
                currency: "CHF".to_string(),
                owner_id: Some(person),
                notes: Some("=HYPERLINK(\"https://example.com\")".to_string()),
                institution: Some("Bank Alpha".to_string()),
            },
        )
        .unwrap();
        upsert_member_income(
            &conn,
            person,
            MemberIncomeInput {
                monthly_gross: dec("6000"),
                monthly_net: dec("5000.35"),
                monthly_allowance: Decimal::ZERO,
                salary_months: 13,
                annual_bonus_gross: Decimal::ZERO,
                annual_bonus_net: dec("1000"),
                currency: "CHF".to_string(),
            },
        )
        .unwrap();
        create_recurring_expense(
            &conn,
            RecurringExpenseInput {
                name: "Rent".to_string(),
                category: "housing".to_string(),
                amount: dec("1500"),
                currency: "CHF".to_string(),
                frequency: "monthly".to_string(),
                owner_id: Some(person),
                notes: None,
            },
        )
        .unwrap();
        create_recurring_saving(
            &conn,
            RecurringSavingInput {
                name: "Fund".to_string(),
                category: kinworth_core::CATEGORY_ETF.to_string(),
                amount: dec("600"),
                currency: "CHF".to_string(),
                frequency: "quarterly".to_string(),
                owner_id: Some(person),
                notes: Some("a, \"b\"".to_string()),
                splits: vec![SavingSplitInput {
                    member_id: person,
                    amount: dec("600"),
                }],
            },
        )
        .unwrap();

        let holdings = export(&conn, "holdings");
        let etf = row(&holdings, &["security", "Depot"]);
        assert_eq!(etf[4..6], ["pillar3a", "XX0000000001"]);
        assert_eq!(etf[7], "6");
        let coin = row(&holdings, &["crypto", "'+Wallet", "Person A"]);
        assert_eq!(
            coin[4..10],
            [
                "free_assets",
                "BTC",
                "Bitcoin",
                "0.00012345",
                "20000.5",
                "USD"
            ]
        );

        let cash = export(&conn, "cash");
        let start = [
            "2023-01-01",
            "Savings",
            "Joint",
            "Broker Alpha",
            "free_assets",
        ];
        assert_eq!(row(&cash, &start)[5..], ["100.05", "EUR"]);
        assert_eq!(row(&cash, &["2024-01-01", "Savings"])[5..], ["-20", "EUR"]);

        let flow = export(&conn, "cash-flow");
        let net = row(&flow, &["income", "Person A", "monthly_net"]);
        assert_eq!(net[4..7], ["5000.35", "CHF", "13"]);
        assert!(!flow.iter().any(|row| row[2] == "monthly_allowance"));
        let rent = row(&flow, &["expense", "Person A", "Rent"]);
        assert_eq!(rent[4..7], ["1500", "CHF", "12"]);
        let fund = row(&flow, &["saving", "Person A", "Fund"]);
        assert_eq!(fund[4..], ["600", "CHF", "4", "Person A: 600", "a, \"b\""]);

        let other = export(&conn, "other-assets");
        let mortgage = row(&other, &["mortgage", "Example house", "Person A"]);
        assert_eq!(mortgage[5..8], ["300000", "CHF", "yes"]);
        assert_eq!(mortgage[8], "'=HYPERLINK(\"https://example.com\")");
        let year = row(&other, &["pillar2", "Pension"]);
        assert_eq!(year[4..8], ["2023", "50000.1", "CHF", "no"]);

        create_saving_goal(
            &conn,
            SavingGoalInput {
                name: "Journey".to_string(),
                target_chf: dec("45000"),
                monthly_chf: dec("900"),
                due_month: parse_month("2028-12").ok(),
                account_label: Some("Savings".to_string()),
                saved_chf: Decimal::ZERO,
                owner_id: None,
            },
        )
        .unwrap();
        let plan = PensionPlan {
            birth_year: Some(1988),
            ahv_monthly_chf: Some(dec("2300")),
            pillar3a_payments: vec![(2025, Decimal::ZERO)],
            ..PensionPlan::default()
        };
        save_pension_plan(&conn, person, &plan).unwrap();
        let planning = export(&conn, "planning");
        let goal = row(&planning, &["goal", "Joint", "Journey", "2028-12"]);
        assert_eq!(goal[4..], ["45000", "900", "Savings", ""]);
        let year = row(&planning, &["pension", "Person A", "birth_year"]);
        assert_eq!(year[3..5], ["1988", ""]);
        let ahv = row(&planning, &["pension", "Person A", "ahv_monthly"]);
        assert_eq!(ahv[3..5], ["", "2300"]);
        let paid = row(&planning, &["pension", "Person A", "pillar_3a_payment"]);
        assert_eq!(paid[3..5], ["2025", "0"]);
        assert!(!planning.iter().any(|row| row[2] == "pension_fund_monthly"));

        let err = export_file(&conn, "users").unwrap_err();
        assert_eq!(err.code, "unknown_export");
    }
}
