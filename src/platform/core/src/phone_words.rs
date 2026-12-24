//! F70: what every agent is told about the phones, beside what it is told about the vault.

macro_rules! ask {
    () => {
        r#"curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_PHONES_LINE" --json '{"do":"list"}' "$HORNHOOF_PHONES""#
    };
}

pub const HOW: &str = concat!(
    "When HORNHOOF_PHONES is set, you can work with the project's Android phones. This lists them: `",
    ask!(),
    "`. Every other request is the same command with another body: {\"do\":\"take\",\"phone\":\"NAME\"}, work, then {\"do\":\"release\",\"phone\":\"NAME\"} when you are done: the phone is yours until then. {\"do\":\"screen\",\"phone\":\"NAME\"} is a PNG (add `-o screen.png` and look at it; `screencap` in `shell` does not give it). {\"do\":\"shell\",\"phone\":\"NAME\",\"command\":\"...\"} runs any adb shell command on the phone and answers what it printed (cut at 40 KB), then a last line `exit N`, for example: `input tap X Y`; `input swipe X1 Y1 X2 Y2 300`; `input keyevent KEYCODE_ENTER`; `am start -a android.intent.action.VIEW -d URL`; `monkey -p PACKAGE 1`; `uiautomator dump /dev/tty`; `pm list packages`. Coordinates are the pixels of the screen picture. To type, in any language, tap the field and then {\"do\":\"type\",\"phone\":\"NAME\",\"text\":\"...\"}, not `input text`. Several steps may go in one `shell` (`input tap X Y; sleep 1; input keyevent KEYCODE_ENTER`); set a human pace yourself, with `sleep` between steps. A dozing phone is woken with `input keyevent KEYCODE_WAKEUP`. When another computer stands between you and the phone, a command has 15 seconds. An apk file installs only on a phone of the ship's own computer: `curl -sS --fail-with-body -H \"Authorization: Bearer $HORNHOOF_PHONES_LINE\" --data-binary @FILE \"$HORNHOOF_PHONES/install?phone=NAME\"`."
);
