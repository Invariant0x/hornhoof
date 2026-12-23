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
    "You pass files yourself, as a person does, when HORNHOOF_FILES is set. This lists the files you have, those of your task first (look when you are given a task): `",
    list!(),
    "`. This takes one into your work folder: `",
    get!(),
    "`. Hand in every file you make for a person or a colleague, so that it stays with your task when your work folder is gone: `",
    put!(),
    "`. Files go to a colleague with your {\"action\":\"direct\",\"to\",\"text\",\"files\":[\"ID or name\"]} answer, and to a task you give in its \"files\"."
);
