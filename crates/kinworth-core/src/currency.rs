use rust_decimal::Decimal;

use crate::error::{Error, Result};

/// Normalize a currency code to three uppercase ASCII letters.
pub fn normalize_currency(raw: &str) -> Result<String> {
    let code = raw.trim().to_ascii_uppercase();
    if code.len() == 3 && code.chars().all(|ch| ch.is_ascii_uppercase()) {
        Ok(code)
    } else {
        Err(Error::InvalidCurrency(raw.trim().to_string()))
    }
}

/// Convert a price quoted in pence to pounds, and normalize the currency code.
///
/// Providers mark pence as `GBp` or `GBX`. The case matters: `GBP` is pounds,
/// so this has to see the code before anything turns it into upper case.
pub fn major_unit(price: Decimal, code: &str) -> Result<(Decimal, String)> {
    let code = code.trim();
    if code == "GBp" || code.eq_ignore_ascii_case("GBX") {
        let pounds = price
            .checked_div(Decimal::from(100))
            .ok_or_else(|| Error::Data("could not convert pence to pounds".to_string()))?;
        return Ok((pounds, "GBP".to_string()));
    }
    Ok((price, normalize_currency(code)?))
}

/// Normalize an ISIN to 12 uppercase ASCII letters or digits.
pub fn normalize_isin(raw: &str) -> Result<String> {
    let isin = raw.trim().to_ascii_uppercase();
    if isin.len() == 12 && isin.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        Ok(isin)
    } else {
        Err(Error::InvalidIsin(raw.trim().to_string()))
    }
}

/// Prefix used when a crypto quote is stored in `market_prices`.
pub const CRYPTO_INSTRUMENT_PREFIX: &str = "CRYPTO:";

/// Normalize a crypto ticker such as `btc` to `BTC`.
pub fn normalize_crypto_symbol(raw: &str) -> Result<String> {
    let symbol = raw.trim().to_ascii_uppercase();
    if (2..=12).contains(&symbol.len()) && symbol.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        Ok(symbol)
    } else {
        Err(Error::InvalidCryptoSymbol(raw.trim().to_string()))
    }
}

/// Instrument key stored in `market_prices` for one crypto symbol.
pub fn crypto_instrument_id(symbol: &str) -> Result<String> {
    Ok(format!(
        "{CRYPTO_INSTRUMENT_PREFIX}{}",
        normalize_crypto_symbol(symbol)?
    ))
}

/// Accept a 12-character ISIN or a `CRYPTO:SYMBOL` cache key.
pub fn normalize_instrument_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    let upper = trimmed.to_ascii_uppercase();
    if let Some(symbol) = upper.strip_prefix(CRYPTO_INSTRUMENT_PREFIX) {
        return crypto_instrument_id(symbol);
    }
    normalize_isin(trimmed)
}

/// Trim a provider id. Empty, overlong, and control-character values are rejected.
pub fn normalize_source(raw: &str) -> Result<String> {
    let source = raw.trim();
    if source.is_empty() || source.chars().count() > 64 || source.chars().any(|ch| ch.is_control())
    {
        return Err(Error::InvalidSource);
    }
    Ok(source.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pence_is_converted_to_pounds() {
        for (code, expected) in [("GBp", "1.5"), ("GBX", "1.5"), ("GBP", "150")] {
            let (price, currency) = major_unit(Decimal::from(150), code).unwrap();
            assert_eq!(currency, "GBP");
            assert_eq!(price, expected.parse::<Decimal>().unwrap(), "{code}");
        }
    }
}
