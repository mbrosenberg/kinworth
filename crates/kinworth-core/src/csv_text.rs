use std::borrow::Cow;

/// Text for a CSV cell that a spreadsheet must not run as a formula.
///
/// Text that begins with `=`, `+`, `-`, `@`, a tab, or a carriage return gets an
/// apostrophe in front. Only for text: a negative number has to stay a number.
/// [`restore_csv_text`] takes the apostrophe away again.
pub fn protect_csv_text(text: &str) -> Cow<'_, str> {
    if starts_like_a_formula(text) {
        Cow::Owned(format!("'{text}"))
    } else {
        Cow::Borrowed(text)
    }
}

/// The text that [`protect_csv_text`] was given.
pub fn restore_csv_text(cell: &str) -> &str {
    match cell.strip_prefix('\'') {
        Some(text) if starts_like_a_formula(text) => text,
        _ => cell,
    }
}

/// Text that already has apostrophes in front counts too, so that restoring is exact.
fn starts_like_a_formula(text: &str) -> bool {
    text.trim_start_matches('\'')
        .starts_with(['=', '+', '-', '@', '\t', '\r'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_becomes_text_and_comes_back() {
        for text in [
            "=1+1", "+1", "-1", "@SUM(A1)", "\t=1", "\r=1", "'=1", "''-1",
        ] {
            let cell = protect_csv_text(text);
            assert_eq!(cell, format!("'{text}"));
            assert_eq!(restore_csv_text(&cell), text);
        }
        for text in ["", "Example ETF", "A = B", "'t Example", "'", "10-20"] {
            assert_eq!(protect_csv_text(text), text);
            assert_eq!(restore_csv_text(text), text);
        }
    }
}
