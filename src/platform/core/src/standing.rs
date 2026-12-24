//! The part of a letter that stays the same from one letter to the next (the rules, the ways to answer, the
//! profile). Who writes the letter marks it where it writes it; the turn takes it out into the system place of
//! the client, so it never piles up in the conversation. A client with no such place gets the letter whole.
//! The browser marks its parts with the same two characters (`standing` of `#api`).

const OPEN: char = '\u{E000}';
const CLOSE: char = '\u{E001}';

pub fn mark(text: &str) -> String {
    format!("{OPEN}{text}{CLOSE}")
}

/// `text` with every marked part unmarked where `keep` says so and left out where it does not.
pub fn sift(text: &str, mut keep: impl FnMut(&str) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(OPEN) {
        let inside = &rest[at + OPEN.len_utf8()..];
        let Some(end) = inside.find(CLOSE) else { break };
        out.push_str(&rest[..at]);
        rest = &inside[end + CLOSE.len_utf8()..];
        if keep(&inside[..end]) {
            out.push_str(&inside[..end]);
        } else {
            rest = rest.trim_start_matches('\n');
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marked_part_is_taken_out_or_left_in_its_place() {
        let letter = format!("{}\nnews\n{}\nletter", mark("rules"), mark("voice"));
        let mut parts = Vec::new();
        let rest = sift(&letter, |part| {
            parts.push(part.to_owned());
            false
        });
        assert_eq!(parts, ["rules", "voice"]);
        assert_eq!(rest, "news\nletter");
        assert_eq!(sift(&letter, |_| true), "rules\nnews\nvoice\nletter");
        // A mark a person typed alone is text.
        let typed = format!("a {OPEN} b");
        assert_eq!(sift(&typed, |_| false), typed);
    }
}
