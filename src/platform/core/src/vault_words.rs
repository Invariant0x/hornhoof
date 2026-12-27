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
    "The project's keys and passwords are in its vault, when HORNHOOF_VAULT is set. This lists them: `",
    list!(),
    "`. This gives one, with its name and what it is for: `",
    take!(),
    "`. Never print a key's value or write it down. You also have notes of your own, the same in every conversation and seen by no other agent. This reads them: `",
    notes_read!(),
    "`. This rewrites them whole (up to 32 KB): `",
    notes_save!(),
    "`."
);
