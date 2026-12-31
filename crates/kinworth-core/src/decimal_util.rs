use std::str::FromStr;

use rust_decimal::Decimal;

/// Canonical decimal text: no exponent, no trailing zeros, exact magnitude.
///
/// Values are stored and hashed in this form so `10.00` and `10` are the same
/// quantity while significant digits such as `0.00018338` are preserved.
pub fn canonical_decimal(value: Decimal) -> String {
    if value.is_zero() {
        return "0".to_string();
    }
    let negative = value.is_sign_negative();
    let mut scale = value.scale();
    let mut mantissa = value.mantissa().unsigned_abs();
    while scale > 0 && mantissa.is_multiple_of(10) {
        mantissa /= 10;
        scale -= 1;
    }
    let digits = mantissa.to_string();
    let body = if scale == 0 {
        digits
    } else {
        let scale = scale as usize;
        if digits.len() > scale {
            let split = digits.len() - scale;
            format!("{}.{}", &digits[..split], &digits[split..])
        } else {
            format!("0.{:0>width$}", digits, width = scale)
        }
    };
    if negative {
        format!("-{body}")
    } else {
        body
    }
}

/// Largest amount, quantity, or price that is accepted. The product of two still
/// fits into a [`Decimal`], whose operators panic when it does not.
const MAX_AMOUNT: i64 = 1_000_000_000_000;

/// Whether a typed or imported number is small enough to calculate with.
pub fn amount_in_range(value: Decimal) -> bool {
    value.abs() <= Decimal::from(MAX_AMOUNT)
}

/// Parse an amount written with Swiss or other European number formatting.
///
/// Spaces, non-breaking spaces, and apostrophes are grouping marks and are
/// dropped, so `10'000.00` is ten thousand. When the text holds both a comma
/// and a dot, the one written last is the decimal mark: `1,234.50` and
/// `1.234,50` are the same amount. A single comma without a dot is a decimal
/// comma, and several commas without a dot are grouping marks. Returns `None`
/// when the rest is not a plain decimal, or when it is above 10^12.
pub fn parse_localized_decimal(raw: &str) -> Option<Decimal> {
    let compact: String = raw
        .trim()
        .chars()
        .filter(|ch| {
            !matches!(
                ch,
                ' ' | '\'' | '\u{2019}' | '\u{00a0}' | '\u{202f}' | '\u{2009}'
            )
        })
        .collect();
    if compact.is_empty() {
        return None;
    }
    let normalized = match (compact.rfind(','), compact.rfind('.')) {
        (Some(comma), Some(dot)) if comma > dot => compact.replace('.', "").replace(',', "."),
        (Some(_), Some(_)) => compact.replace(',', ""),
        (Some(_), None) if compact.matches(',').count() > 1 => compact.replace(',', ""),
        (Some(_), None) => compact.replace(',', "."),
        (None, _) => compact,
    };
    Decimal::from_str(&normalized)
        .ok()
        .filter(|value| amount_in_range(*value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(text: &str) -> Decimal {
        Decimal::from_str(text).unwrap()
    }

    #[test]
    fn parses_swiss_grouping_and_decimal_commas() {
        assert_eq!(parse_localized_decimal("10'000.00"), Some(dec("10000")));
        assert_eq!(
            parse_localized_decimal("12\u{2019}345.67"),
            Some(dec("12345.67"))
        );
        assert_eq!(parse_localized_decimal(" 1 500,50 "), Some(dec("1500.5")));
        assert_eq!(parse_localized_decimal("1,234.50"), Some(dec("1234.5")));
        assert_eq!(parse_localized_decimal("1.234,50"), Some(dec("1234.5")));
        assert_eq!(parse_localized_decimal("-10,90"), Some(dec("-10.9")));
        assert_eq!(parse_localized_decimal("1,234,567"), Some(dec("1234567")));
        assert_eq!(
            parse_localized_decimal("0.00018338"),
            Some(dec("0.00018338"))
        );
        assert_eq!(parse_localized_decimal(""), None);
        assert_eq!(parse_localized_decimal("abc"), None);
        assert_eq!(parse_localized_decimal("1.2.3"), None);
    }

    #[test]
    fn refuses_amounts_that_are_too_large_to_calculate_with() {
        let largest = Some(dec("1000000000000"));
        assert_eq!(parse_localized_decimal("1'000'000'000'000.00"), largest);
        assert_eq!(parse_localized_decimal("1000000000000.01"), None);
        assert_eq!(parse_localized_decimal("-1000000000001"), None);
        assert_eq!(parse_localized_decimal("7e28"), None);
    }

    #[test]
    fn strips_trailing_zeros_and_keeps_fractional_shares() {
        assert_eq!(canonical_decimal(dec("10.00")), "10");
        assert_eq!(canonical_decimal(dec("10")), "10");
        assert_eq!(canonical_decimal(dec("-10.90")), "-10.9");
        assert_eq!(canonical_decimal(dec("0.00018338")), "0.00018338");
        assert_eq!(canonical_decimal(dec("0")), "0");
        assert_eq!(canonical_decimal(dec("-0.00")), "0");
        assert_eq!(
            canonical_decimal(dec("915.4000000000001")),
            "915.4000000000001"
        );
    }
}
