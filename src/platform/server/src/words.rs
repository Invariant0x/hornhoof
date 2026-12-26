//! The server's own lines in the ship's language, from the same English-keyed file the page reads.

const SAID: &str = include_str!("../../core/said.json");

/// `english` in `locale` (`ru…`, `pt…`, else as it is), each `{}` filled with the next of `values`.
pub fn said(english: &str, locale: &str, values: &[&str]) -> String {
    said_from(SAID, english, locale, values)
}

/// [`said`] from a slice's own `contract/said.json`, given as its text.
pub fn said_from(table: &str, english: &str, locale: &str, values: &[&str]) -> String {
    let locale = locale.to_lowercase();
    let tongue = match locale.get(..2) {
        Some("ru") => "ru",
        Some("pt") => "pt-BR",
        _ => "en",
    };
    let line = serde_json::from_str::<serde_json::Value>(table)
        .ok()
        .and_then(|table| table[english][tongue].as_str().map(str::to_owned))
        .unwrap_or_else(|| english.to_owned());
    fill(&line, values)
}

/// `{}` takes the next value; a translation says `{2}` for the second value of the English sentence.
fn fill(line: &str, values: &[&str]) -> String {
    let mut parts = line.split('{');
    let mut out = parts.next().unwrap_or_default().to_owned();
    let mut next = 0;
    for part in parts {
        let blank = part
            .split_once('}')
            .filter(|(n, _)| n.bytes().all(|b| b.is_ascii_digit()));
        let Some((number, rest)) = blank else {
            out.push('{');
            out.push_str(part);
            continue;
        };
        let at = number.parse::<usize>().map_or_else(
            |_| {
                next += 1;
                next - 1
            },
            |n| n.saturating_sub(1),
        );
        out.push_str(values.get(at).copied().unwrap_or_default());
        out.push_str(rest);
    }
    out
}

#[cfg(test)]
#[test]
fn a_line_is_said_in_the_ship_language_with_its_values_as_they_came() {
    let line = "{}: sign-in needed.";
    assert_eq!(said(line, "ru-RU", &["{}"]), "{}: нужен вход.");
    assert_eq!(said(line, "de", &["Mira"]), "Mira: sign-in needed.");
    assert_eq!(said("No such line {}", "ru", &["x"]), "No such line x");
    assert_eq!(
        fill("{1}: на {3} нажата {2} {m}.", &["a", "b", "c"]),
        "a: на c нажата b {m}."
    );
}
