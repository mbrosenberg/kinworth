use std::borrow::Cow;

/// Where a program may begin a new cell inside a text when it does not split at commas.
/// Excel splits at semicolons in many languages, and line breaks begin a new row there.
const OTHER_SEPARATORS: [char; 4] = [';', '\t', '\r', '\n'];

/// Text for a CSV cell that a spreadsheet must not run as a formula.
///
/// Text that begins with `=`, `+`, `-`, `@`, a tab, or a carriage return gets an
/// apostrophe in front, also after a semicolon, a tab, or a line break inside the
/// text. Only for text: a negative number has to stay a number.
/// [`restore_csv_text`] takes the apostrophes away again.
pub fn protect_csv_text(text: &str) -> Cow<'_, str> {
    let mut cell = String::new();
    let mut copied = 0;
    for start in formula_starts(text) {
        cell.push_str(&text[copied..start]);
        cell.push('\'');
        copied = start;
    }
    if cell.is_empty() {
        return Cow::Borrowed(text);
    }
    cell.push_str(&text[copied..]);
    Cow::Owned(cell)
}

/// The text that [`protect_csv_text`] was given.
pub fn restore_csv_text(cell: &str) -> Cow<'_, str> {
    let mut text = String::new();
    let mut copied = 0;
    for start in formula_starts(cell).filter(|&start| cell[start..].starts_with('\'')) {
        text.push_str(&cell[copied..start]);
        copied = start + 1;
    }
    if copied == 0 {
        return Cow::Borrowed(cell);
    }
    text.push_str(&cell[copied..]);
    Cow::Owned(text)
}

/// Every place in the text where a program could read a formula.
fn formula_starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    std::iter::once(0)
        .chain(
            text.match_indices(OTHER_SEPARATORS)
                .map(|(index, separator)| index + separator.len()),
        )
        .filter(|&start| starts_like_a_formula(&text[start..]))
}

/// Quotes and spaces in front do not count, because a program may drop them. Text
/// that already has apostrophes in front counts too, so that restoring is exact.
fn starts_like_a_formula(text: &str) -> bool {
    text.trim_start_matches(['\'', '"', ' ', '\u{a0}'])
        .starts_with(['=', '+', '-', '@', '\t', '\r'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_becomes_text_and_comes_back() {
        for text in ["=1+1", "+1", "-1", "@SUM(A1)", "'=1", "''-1", " =1", "\"=1"] {
            let cell = protect_csv_text(text);
            assert_eq!(cell, format!("'{text}"));
            assert_eq!(restore_csv_text(&cell), text);
        }
        for text in [
            "",
            "Example ETF",
            "A = B",
            "'t Example",
            "'",
            "10-20",
            "a; b",
            "a;'b'",
            "a;",
        ] {
            assert_eq!(protect_csv_text(text), text);
            assert_eq!(restore_csv_text(text), text);
        }
    }

    #[test]
    fn a_formula_after_another_separator_becomes_text_too() {
        for (text, cell) in [
            ("a;=1+1", "a;'=1+1"),
            ("a; -1", "a;' -1"),
            ("a;'=1", "a;''=1"),
            ("=1;b;@c", "'=1;b;'@c"),
            ("\t=1", "'\t'=1"),
            ("\r=1", "'\r'=1"),
            ("a\n=1", "a\n'=1"),
            // The CSV file doubles the quote, which then reads as an empty quoted text.
            ("a;\"=1", "a;'\"=1"),
            ("ä;\u{a0}+1", "ä;'\u{a0}+1"),
        ] {
            assert_eq!(protect_csv_text(text), cell);
            assert_eq!(restore_csv_text(cell), text);
        }
    }
}
