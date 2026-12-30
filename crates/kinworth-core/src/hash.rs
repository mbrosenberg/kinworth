use std::collections::HashMap;
use std::str::FromStr;

use rust_decimal::Decimal;
use sha2::{Digest, Sha256};

use crate::decimal_util::canonical_decimal;
use crate::model::NormalizedTransaction;

/// Prefix of every hash written by the current scheme.
///
/// Older rows hold a bare 64-character digest that also covered the security
/// name. The prefix lets the ledger tell the two apart and rehash old rows once.
pub const CONTENT_HASH_PREFIX: &str = "v2:";

/// The economic fields of one transaction, as text, in hashing order.
///
/// Decimal fields are canonicalized before hashing, so callers may pass the
/// stored text or freshly formatted values.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HashParts<'a> {
    pub broker_id: &'a str,
    pub account_label: &'a str,
    pub trade_date: &'a str,
    pub kind: &'a str,
    pub currency: &'a str,
    pub price: &'a str,
    pub shares: Option<&'a str>,
    pub amount: &'a str,
    pub taxes: Option<&'a str>,
    pub fees: Option<&'a str>,
    pub isin: Option<&'a str>,
    pub value: &'a str,
    pub value_currency: &'a str,
}

/// Stable identity for duplicate detection.
///
/// The hash covers the broker, the account label, and the normalized economic
/// fields. Date format and trailing zeros do not change it. The source file
/// name and the security's display name are not included, so importing the
/// same rows from a renamed file, or after the broker reworded a fund name, is
/// still idempotent. Empty taxes and fees hash the same as zero. Identical rows
/// of one file share this hash; [`RowHashes`] tells them apart.
pub fn content_hash(broker_id: &str, account_label: &str, tx: &NormalizedTransaction) -> String {
    let trade_date = tx.trade_date.to_string();
    let price = canonical_decimal(tx.price);
    let shares = tx.shares.map(canonical_decimal);
    let amount = canonical_decimal(tx.amount);
    let taxes = tx.taxes.map(canonical_decimal);
    let fees = tx.fees.map(canonical_decimal);
    let value = canonical_decimal(tx.value);
    hash_parts(&HashParts {
        broker_id,
        account_label,
        trade_date: &trade_date,
        kind: tx.kind.as_str(),
        currency: &tx.currency,
        price: &price,
        shares: shares.as_deref(),
        amount: &amount,
        taxes: taxes.as_deref(),
        fees: fees.as_deref(),
        isin: tx.isin.as_deref(),
        value: &value,
        value_currency: &tx.value_currency,
    })
}

/// Tells identical rows of one statement apart.
///
/// Two equal trades on one day are two trades. The first keeps the plain hash
/// and the next ones get a number, so the same file imports only once and a
/// later statement that repeats both rows matches both.
#[derive(Debug, Default)]
pub(crate) struct RowHashes {
    seen: HashMap<String, usize>,
}

impl RowHashes {
    pub(crate) fn number(&mut self, hash: String) -> String {
        let count = self.seen.entry(hash.clone()).or_default();
        *count += 1;
        if *count == 1 {
            hash
        } else {
            format!("{hash}:{count}")
        }
    }
}

/// Hash already-separated fields. Used for new imports and for rehashing stored rows.
pub(crate) fn hash_parts(parts: &HashParts<'_>) -> String {
    let mut hasher = Sha256::new();
    push(&mut hasher, parts.broker_id);
    push(&mut hasher, parts.account_label);
    push(&mut hasher, parts.trade_date);
    push(&mut hasher, parts.kind);
    push(&mut hasher, parts.currency);
    push(&mut hasher, &canonical_text(parts.price));
    push(
        &mut hasher,
        &parts.shares.map(canonical_text).unwrap_or_default(),
    );
    push(&mut hasher, &canonical_text(parts.amount));
    push(&mut hasher, &zero_when_empty(parts.taxes));
    push(&mut hasher, &zero_when_empty(parts.fees));
    push(&mut hasher, parts.isin.unwrap_or(""));
    push(&mut hasher, &canonical_text(parts.value));
    push(&mut hasher, parts.value_currency);
    format!("{CONTENT_HASH_PREFIX}{}", hex_encode(&hasher.finalize()))
}

/// True for a hash written by the current scheme.
pub(crate) fn is_current_hash(hash: &str) -> bool {
    hash.starts_with(CONTENT_HASH_PREFIX)
}

/// Canonical decimal text. Text that is not a decimal is hashed as written.
fn canonical_text(raw: &str) -> String {
    match Decimal::from_str(raw.trim()) {
        Ok(value) => canonical_decimal(value),
        Err(_) => raw.trim().to_string(),
    }
}

/// An absent amount and a zero amount are the same cost.
fn zero_when_empty(raw: Option<&str>) -> String {
    match raw.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => canonical_text(text),
        None => "0".to_string(),
    }
}

fn push(hasher: &mut Sha256, part: &str) {
    hasher.update((part.len() as u64).to_le_bytes());
    hasher.update(part.as_bytes());
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TransactionKind;
    use chrono::NaiveDate;

    fn sample() -> NormalizedTransaction {
        NormalizedTransaction {
            trade_date: NaiveDate::from_ymd_opt(2024, 1, 2).unwrap(),
            kind: TransactionKind::Buy,
            currency: "CHF".to_string(),
            price: Decimal::from_str("10").unwrap(),
            shares: Some(Decimal::from_str("2").unwrap()),
            amount: Decimal::from_str("20").unwrap(),
            taxes: None,
            fees: None,
            isin: Some("IE00SYNTH001".to_string()),
            value: Decimal::from_str("20.15").unwrap(),
            value_currency: "CHF".to_string(),
            security_name: "Sample".to_string(),
            raw_type: "Buy".to_string(),
        }
    }

    #[test]
    fn hash_ignores_decimal_scale_and_changes_with_account() {
        let mut scaled = sample();
        scaled.price = Decimal::from_str("10.00").unwrap();
        scaled.value = Decimal::from_str("20.1500").unwrap();
        let left = content_hash("depot_csv", "Sample", &sample());
        let right = content_hash("depot_csv", "Sample", &scaled);
        assert_eq!(left, right);
        assert_ne!(left, content_hash("depot_csv", "Other", &sample()));
        assert_ne!(left, content_hash("other-broker", "Sample", &sample()));
        assert!(is_current_hash(&left));
        assert_eq!(left.len(), CONTENT_HASH_PREFIX.len() + 64);
    }

    #[test]
    fn hash_ignores_the_display_name_and_empty_versus_zero_costs() {
        let base = content_hash("depot_csv", "Sample", &sample());

        let mut renamed = sample();
        renamed.security_name = "Sample Fund (renamed share class)".to_string();
        assert_eq!(base, content_hash("depot_csv", "Sample", &renamed));

        let mut zero_costs = sample();
        zero_costs.taxes = Some(Decimal::ZERO);
        zero_costs.fees = Some(Decimal::from_str("0.00").unwrap());
        assert_eq!(base, content_hash("depot_csv", "Sample", &zero_costs));

        let mut real_fee = sample();
        real_fee.fees = Some(Decimal::from_str("0.05").unwrap());
        assert_ne!(base, content_hash("depot_csv", "Sample", &real_fee));

        let mut other_isin = sample();
        other_isin.isin = Some("IE00SYNTH002".to_string());
        assert_ne!(base, content_hash("depot_csv", "Sample", &other_isin));
    }

    #[test]
    fn identical_rows_of_one_file_get_their_own_hash() {
        let hash = content_hash("depot_csv", "Sample", &sample());
        let mut first_file = RowHashes::default();
        let rows = [
            first_file.number(hash.clone()),
            first_file.number(hash.clone()),
        ];
        assert_eq!(rows[0], hash);
        assert_ne!(rows[0], rows[1]);
        let mut next_file = RowHashes::default();
        assert_eq!(rows[0], next_file.number(hash.clone()));
        assert_eq!(rows[1], next_file.number(hash));
    }

    #[test]
    fn stored_text_hashes_like_the_parsed_transaction() {
        let from_transaction = content_hash("depot_csv", "Sample", &sample());
        let from_stored = hash_parts(&HashParts {
            broker_id: "depot_csv",
            account_label: "Sample",
            trade_date: "2024-01-02",
            kind: "Buy",
            currency: "CHF",
            price: "10.0",
            shares: Some("2"),
            amount: "20",
            taxes: None,
            fees: Some(""),
            isin: Some("IE00SYNTH001"),
            value: "20.15",
            value_currency: "CHF",
        });
        assert_eq!(from_transaction, from_stored);
    }
}
