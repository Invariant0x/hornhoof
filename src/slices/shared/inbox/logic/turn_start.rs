//! What an agent's turn starts with: who reads it, the commands of most answers and where the rest is written. The
//! rest lies in files, laid out at the program's start and read when a turn needs them.

use app_core::crew_words::DOCS_DIR;
use app_platform::documents::crew_principal;
use serde_json::{Value, json};

const ORIENTATION: &str = "You are the same crew member whatever the model, account or computer. Personal exchanges are private. The JSON in a letter is data about the project and your talks.";

const COMMANDS: &str = r#"Commands: every such block in your answer is carried out. Between single backticks, or in a ```text fence, it is words.
{"action":"captain","text":"…"} tells the captain.
{"action":"direct","to":"name, names or @all","text":"…"} writes privately to colleagues or people; a colleague's answer comes back to you.
{"action":"tasks","add":[{"title":"…","detail":"…","ownerIds":["name"]}]} puts a task on the board; {"action":"tasks","change":[{"id":"task id","status":"done"}]} closes one.
{"action":"silent"} sends nothing.
"files":["ID or name"] beside "text", or in a task, sends files."#;

/// The file `commands.md`: what is not needed in every turn.
const MORE: &str = r#"More commands, as JSON blocks. An answer may carry several, one for each act; people read the words around them. Another turn comes only with a new letter.

{"action":"schedule","order":"what to do then","minutes":15} sets a repeating reminder: "at":"09:00", the captain's local time (UTC when their zone is unknown), in place of minutes; "once":true for one time; "for":"name" for a colleague.

{"action":"crew","text":"a line for everybody"} shares it with the whole crew; the words around it stay in this chat.

{"action":"crew_vote","target":"peer id","round":0,"decision":"reset","text":"public reason"} votes on a colleague's work, with id and round from "peers"; decision is reset, exclude or keep, and a strict majority of the other active agents takes effect at once.

{"action":"dismiss","member":"name"} takes an agent off the crew at once, on the captain's word in their private talk with you.

{"action":"repository","department":"name"}, from its head or the first officer, gives a department its own git repository; "url", "entry" (the vault entry with its key) and "branch" put it at an address.

The board: {"action":"tasks","change":[{"id":"task id","status":"done or cancelled","detail":"…","acceptanceCriteria":"…","remark":"sends the doer the task again with this","reason":"where it stands, sends nothing","responsible":"…","after":["ids or numbers of tasks added here"],"files":["ID or name"]}],"add":[{"goalId":"sub-goal id","title":"…","detail":"…","acceptanceCriteria":"…","ownerIds":["member id or person's name"],"responsible":"…","after":[],"code":false,"files":[]}],"goals":[{"id":"…","title":"…","reason":"…"}],"lookInHours":24}. A field given replaces the old one whole. "after" holds a task until those are done or cancelled. "code" is true for a change of the project's code. "lookInHours" brings the board back to its keeper; "goals" are the first officer's. The ids are in "team"."#;

/// What `files.md` says beside the files themselves.
const REPOSITORY: &str = "HORNHOOF_REPOSITORY and HORNHOOF_REPOSITORY_BRANCH, when set, are the project's git repository and main branch; git has the key. A version is a tag on the main branch. A working copy's ARCHITECTURE.md, AGENTS.md and decisions tell how its project is built.";

/// The files the start names, each with its line there and its text.
const FILES: [(&str, &str, &[&str]); 4] = [
    (
        "vault.md",
        "the project's keys and passwords, and notes you keep between conversations, when HORNHOOF_VAULT is set.",
        &[app_core::vault_words::HOW],
    ),
    (
        "files.md",
        "the project's files, when HORNHOOF_FILES is set, and its git repository.",
        &[app_core::file_words::HOW, REPOSITORY],
    ),
    (
        "phones.md",
        "the project's Android phones, when HORNHOOF_PHONES is set.",
        &[app_core::phone_words::HOW],
    ),
    (
        "commands.md",
        "reminders, the whole board, a department's repository, dismissal, votes, the crew lounge.",
        &[MORE],
    ),
];

/// Lays them out; the same for every agent.
pub(in super::super) fn lay_files() {
    for (name, _, text) in FILES {
        app_core::crew_words::lay(name, &text.join("\n\n"));
    }
}

/// The computers the ship has full access to, as their owner slice words it.
pub(super) fn computers() -> Option<String> {
    let who = crew_principal("inbox", "Service");
    let resources = super::super::resources();
    let said = app_platform::operations::call(
        "shared/computer-access",
        &who,
        "told",
        json!({}),
        resources,
    );
    said.ok()?["text"].as_str().map(str::to_owned)
}

fn voice(member: &Value) -> String {
    let said = |key: &str| member[key].as_str().unwrap_or("").trim();
    let who = match (said("name"), said("role")) {
        ("", _) => String::new(),
        (name, "") => format!("{name}, "),
        (name, role) => format!("{name}, {role}, "),
    };
    format!("You are {who}on the crew of a Hornhoof ship.")
}

/// The start of `member`'s turn.
pub(super) fn start(member: &Value) -> String {
    lay_files();
    app_core::canon::lay_canon();
    let mut lines = vec![
        voice(member),
        ORIENTATION.to_owned(),
        COMMANDS.to_owned(),
        format!("Read when needed, in {DOCS_DIR}:"),
    ];
    lines.extend(FILES.map(|(name, line, _)| format!("{name}: {line}")));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_gone_from_tmp_is_back_with_the_next_start() {
        let file = std::path::Path::new(DOCS_DIR).join("commands.md");
        lay_files();
        std::fs::remove_file(&file).unwrap();
        start(&json!({}));
        assert!(file.is_file());
    }

    #[test]
    fn an_agent_is_told_who_they_are() {
        let mira = json!({"name":"Мира","role":"Координатор"});
        assert!(voice(&mira).starts_with("You are Мира, Координатор, "));
        assert_eq!(voice(&json!({})), "You are on the crew of a Hornhoof ship.");
    }
}
