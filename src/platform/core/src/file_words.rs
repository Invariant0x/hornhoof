//! What every agent is told about files, written once: the words go into its common instruction, and the tests of
//! message-media run these very commands against its door.

macro_rules! list {
    () => {
        r#"curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_FILES_LINE" "$HORNHOOF_FILES""#
    };
}
macro_rules! get {
    () => {
        r#"curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_FILES_LINE" -o NAME "$HORNHOOF_FILES/get?id=ID""#
    };
}
macro_rules! put {
    () => {
        r#"curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_FILES_LINE" --data-binary @FILE "$HORNHOOF_FILES/put?name=NAME""#
    };
}

/// Lists the files the agent may see, those of its task first.
pub const LIST: &str = list!();
/// Takes one into the work place.
pub const GET: &str = get!();
/// Hands in one it made.
pub const PUT: &str = put!();

pub const HOW: &str = concat!(
    "When HORNHOOF_FILES is set, `",
    list!(),
    "` lists your files, those of your task first. The same command with `-o NAME \"$HORNHOOF_FILES/get?id=ID\"` takes one into your work folder; with `--data-binary @FILE \"$HORNHOOF_FILES/put?name=NAME\"` it hands in one you made, which stays with your task when your work folder is gone."
);
