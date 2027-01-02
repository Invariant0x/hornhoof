//! The one rule of what a secret looks like by its form: every place that shows or keeps text of others hides
//! secrets through [`hide`]. A value the caller already knows is the caller's to replace.

/// A key that says what it is by its beginning.
const KEYS: [&str; 9] = [
    "sk-", // OpenAI, Anthropic, OpenRouter (`sk-or-`)
    "ghp_",
    "github_pat_",
    "xoxa-",
    "xoxb-",
    "xoxp-",
    "xoxr-",
    "xoxs-",
    "xapp-",
];
/// The shortest tail of a key: less is a word or an id.
const KEY_TAIL: usize = 8;
/// What a value is told by: it stays, the value after it goes.
const LABELS: [&str; 12] = [
    "authorization: bearer ",
    "bearer ",
    "access_token=",
    "refresh_token=",
    "api_key=",
    "api-key: ",
    "api-key:",
    "authorization: basic ",
    "authorization: token ",
    "authorization: ",
    "authorization:",
    "user_code=",
];
/// The shortest value after a label.
const VALUE: usize = 4;
/// From this length letters alone after a label are no word.
const WORD: usize = 20;

/// `text` with every secret in it replaced by `mask`.
pub fn hide(text: &str, mask: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if let Some((kept, hidden)) = secret_at(text, &lower, at) {
            out.push_str(&text[at..at + kept]);
            out.push_str(mask);
            at += kept + hidden;
        } else {
            out.push(c);
            at += c.len_utf8();
        }
    }
    out
}

/// The secret that begins at `at`: how many bytes of it stay and how many after them are hidden.
fn secret_at(text: &str, lower: &str, at: usize) -> Option<(usize, usize)> {
    let rest = &lower[at..];
    let labelled = LABELS.iter().find_map(|label| {
        let after = rest
            .strip_prefix(label)
            .map(|_| &text[at + label.len()..])?;
        let quote = usize::from(after.starts_with(['"', '\'']));
        let value = &after[quote..];
        // A full stop or a colon after a value or a key is the sentence's.
        let value = value[..span(value, token)].trim_end_matches(['.', ':']);
        // "Bearer token-based" and "Authorization: required" are words; a long run of letters is not.
        let words = !label.ends_with('=')
            && !label.starts_with("api")
            && value.len() < WORD
            && value.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-');
        (value.len() >= VALUE && !words).then_some((label.len() + quote, value.len()))
    });
    if labelled.is_some() {
        return labelled;
    }
    let before = text[..at].bytes().next_back();
    if !before.is_some_and(|b| b.is_ascii_alphanumeric()) {
        let key = KEYS.iter().find_map(|form| {
            rest.strip_prefix(form)?;
            let tail = &text[at + form.len()..];
            let tail = tail[..span(tail, token)].trim_end_matches(['.', ':']);
            (tail.len() >= KEY_TAIL).then_some((0, form.len() + tail.len()))
        });
        if key.is_some() {
            return key;
        }
    }
    let glued = before.is_some_and(|b| b.is_ascii_digit());
    (!glued).then(|| telegram(&text[at..])).flatten()
}

/// A Telegram bot token: the bot's number, a colon and 35 signs; alone or in a Bot API address.
fn telegram(rest: &str) -> Option<(usize, usize)> {
    let number = span(rest, |b| b.is_ascii_digit());
    let tail = rest[number..].strip_prefix(':')?;
    let tail = span(tail, |b| {
        b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
    });
    ((8..=10).contains(&number) && tail == 35).then_some((0, number + 1 + tail))
}

fn token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-_.+/=:~%".contains(&b)
}

/// The bytes at the start of `text` that are all of `class`.
fn span(text: &str, class: impl Fn(u8) -> bool) -> usize {
    text.bytes().take_while(|&b| class(b)).count()
}

#[cfg(test)]
mod tests {
    use super::hide;

    #[test]
    fn each_form_is_hidden() {
        let tail = "A1b2C3d4E5";
        for form in super::KEYS.iter().chain(&["sk-or-v1-", "sk-ant-oat01-"]) {
            let key = format!("{form}{tail}");
            assert_eq!(hide(&format!("key {key}, then"), "*"), "key *, then");
        }
        let bot = format!("123456789:{}", "Aa0_-".repeat(7));
        assert_eq!(hide(&format!("token {bot}."), "*"), "token *.");
        assert_eq!(hide(&format!("/bot{bot}/getMe"), "*"), "/bot*/getMe");
        for label in super::LABELS {
            assert_eq!(hide(&format!("{label}tok-12345"), "*"), format!("{label}*"));
        }
        assert_eq!(
            hide("> Authorization: Basic dXNlcjpwYXNzd29yZA==", "*"),
            "> Authorization: Basic *"
        );
        assert_eq!(hide("BEARER abc.def1 ü", "*"), "BEARER * ü");
        assert_eq!(hide("Bearer abc.def1.", "*"), "Bearer *.");
        assert_eq!(
            hide("Authorization: Bearer AbCdEfGhIjKlMnOpQrSt", "*"),
            "Authorization: Bearer *"
        );
    }

    #[test]
    fn ordinary_text_and_a_commit_hash_stay() {
        let hash = "c80570c1a4f0e2b9d7a6c5e4f3a2b1c0d9e8f7a6";
        for text in [
            "Check the task-description-long and the risk-assessment",
            "Add bearer authentication; Authorization: required",
            "Add bearer authentication.",
            "Use Bearer token-based auth",
            "Authorization: required.",
            "Authorization: basic access is off",
            &format!("commit {hash}"),
            &format!("at 12345678:{hash}"),
            "мост sk-1 открыт в 12:30",
        ] {
            assert_eq!(hide(text, "*"), text);
        }
    }

    #[test]
    fn quoted_values_after_labels_are_hidden_while_words_stay() {
        assert_eq!(hide("api_key=\"9f8e7d6c5b4a\"", "*"), "api_key=\"*\"");
        assert_eq!(hide("access_token='tok-12345'", "*"), "access_token='*'");
        assert_eq!(hide("user_code=\"ABCD-1234\"", "*"), "user_code=\"*\"");
        assert_eq!(
            hide("Authorization: Bearer \"tok-12345\"", "*"),
            "Authorization: Bearer \"*\""
        );
        assert_eq!(
            hide("Authorization: Bearer \"token-based\"", "*"),
            "Authorization: Bearer \"token-based\""
        );
        assert_eq!(hide("api_key=\"\"", "*"), "api_key=\"\"");
    }

    #[test]
    fn percent_encoded_secrets_are_hidden_whole() {
        assert_eq!(
            hide("refresh_token=1%2F%2F0gAbCdEf1234567890&state=ok", "*"),
            "refresh_token=*&state=ok"
        );
        assert_eq!(
            hide("access_token=abcd%2Fefgh12345%3D%3D&scope=read", "*"),
            "access_token=*&scope=read"
        );
    }
}
