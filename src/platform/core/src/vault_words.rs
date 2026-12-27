//! What every agent is told about the vault, written once: the words go into its common instruction, and
//! the vault's tests run these very commands against its door.

macro_rules! list {
    () => {
        r#"curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_VAULT_LINE" "$HORNHOOF_VAULT""#
    };
}
macro_rules! take {
    () => {
        r#"curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_VAULT_LINE" --json '{"name":"NAME","reason":"WHY"}' "$HORNHOOF_VAULT/take""#
    };
}

macro_rules! notes_read {
    () => {
        r#"curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_VAULT_LINE" "$HORNHOOF_VAULT/notes""#
    };
}
macro_rules! notes_save {
    () => {
        r#"curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_VAULT_LINE" --data-binary @FILE "$HORNHOOF_VAULT/notes""#
    };
}

/// F99: reads the agent's own notes.
pub const NOTES_READ: &str = notes_read!();
/// Rewrites them whole with what FILE holds.
pub const NOTES_SAVE: &str = notes_save!();
/// Lists the entries.
pub const LIST: &str = list!();
/// Gives the one named NAME, for the reason WHY.
pub const TAKE: &str = take!();

pub const HOW: &str = concat!(
    "When HORNHOOF_VAULT is set, the project's keys and passwords are in its vault, beside notes of your own, the same in every conversation and seen by no other agent. `",
    list!(),
    "` lists the entries. The same command to \"$HORNHOOF_VAULT/take\" with `--json '{\"name\":\"NAME\",\"reason\":\"WHY\"}'` gives one; to \"$HORNHOOF_VAULT/notes\" it reads your notes, and with `--data-binary @FILE` rewrites them whole (up to 32 KB). Never print a key's value or write it down."
);
