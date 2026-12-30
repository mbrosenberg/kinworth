use chrono::NaiveDate;
use rust_decimal::Decimal;

/// Unified transaction kind used by storage and position math.
///
/// Broker-specific labels are mapped at parse time. The depot CSV's `Intr`
/// becomes [`TransactionKind::Interest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TransactionKind {
    Buy,
    Sell,
    Dividend,
    Fx,
    Interest,
}

impl TransactionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Buy => "Buy",
            Self::Sell => "Sell",
            Self::Dividend => "Dividend",
            Self::Fx => "Fx",
            Self::Interest => "Interest",
        }
    }

    pub fn from_stored(value: &str) -> Option<Self> {
        match value {
            "Buy" => Some(Self::Buy),
            "Sell" => Some(Self::Sell),
            "Dividend" => Some(Self::Dividend),
            "Fx" => Some(Self::Fx),
            "Interest" => Some(Self::Interest),
            _ => None,
        }
    }
}

/// One normalized ledger row, independent of the source broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedTransaction {
    pub trade_date: NaiveDate,
    pub kind: TransactionKind,
    pub currency: String,
    pub price: Decimal,
    pub shares: Option<Decimal>,
    pub amount: Decimal,
    pub taxes: Option<Decimal>,
    pub fees: Option<Decimal>,
    pub isin: Option<String>,
    pub value: Decimal,
    pub value_currency: String,
    pub security_name: String,
    /// Original type label from the CSV, before mapping.
    pub raw_type: String,
}
