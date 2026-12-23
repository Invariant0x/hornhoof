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

/// Lists the entries.
pub const LIST: &str = list!();
/// Gives the one named NAME, for the reason WHY.
pub const TAKE: &str = take!();

pub const HOW: &str = concat!(
    "The project's keys and passwords are in its vault, when HORNHOOF_VAULT is set. This lists them: `",
    list!(),
    "`. This gives one, with its name and what it is for: `",
    take!(),
    "`. Put the value straight into the command that needs it, and never print it or write it into chat, files or commits."
);
