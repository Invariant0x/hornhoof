//! F70: what every agent is told about the phones, beside what it is told about the vault.

macro_rules! ask {
    () => {
        r#"curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_PHONES_LINE" --json '{"do":"list"}' "$HORNHOOF_PHONES""#
    };
}

pub const HOW: &str = concat!(
    "When HORNHOOF_PHONES is set, you can work with the project's Android phones. `",
    ask!(),
    "` lists them; the other requests are the same command with another body and \"phone\":\"NAME\". {\"do\":\"take\"} holds a phone until {\"do\":\"release\"}. {\"do\":\"screen\"} is a PNG (`-o screen.png`; `screencap` in `shell` does not give it). {\"do\":\"shell\",\"command\":\"...\"} runs an adb shell command and answers its output (cut at 40 KB) and `exit N`; taps take the pixels of that picture. {\"do\":\"type\",\"text\":\"...\"} types into the focused field, in any language. Through another computer a command has 15 seconds. The same command to \"$HORNHOOF_PHONES/install?phone=NAME\" with `--data-binary @FILE` installs an apk, only on a phone of the ship's own computer."
);
