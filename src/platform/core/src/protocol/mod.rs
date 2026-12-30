//! The shape of a refusal code.

#[cfg(test)]
mod tests;

/// Whether `code` is a valid refusal code: 1–64 characters of `a-z`, `0-9` and `_`, starting with a letter.
pub fn valid_refusal_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 64
        && code.starts_with(|c: char| c.is_ascii_lowercase())
        && code
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}
