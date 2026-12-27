//! A private chat turn can carry one explicitly authored public note. The inbox keeps the reply
//! in the private thread and publishes only the note after the letter has been durably settled.
use super::super::off_tab::Seat;
use super::super::{ClaimedBatch, DeliveryKind, InboxState, MailboxFile, is_public_direct_source};
use super::{CREW_ID, PostBody, group, post_as};
use app_core::{access::Principal, standing};
use app_platform::documents::crew_principal;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Who puts the letters of the board (`shared/task-turns`).
const BOARD: &str = "task-turns";

const BOARD_ACTS: &str = r#"
An answer may carry several JSON blocks, one for each thing you do (a hire, another hire, a change of the board); each is taken by itself. Do everything asked in this very answer: another turn comes only with a new letter. What you say to people stands around the blocks, never inside them.
You change the board as the captain does: answer with a JSON block {"action":"tasks","change":[{"id":"task id","status":"done or cancelled, only when it is so; a person's task is done only when that person, or the captain, says that exactly this was done","detail":"the whole new text, when what the task asks has changed","acceptanceCriteria":"the whole new criteria, then too","remark":"only when the doer has to redo or add something: what exactly, it sends them the task again","reason":"where it stands, in plain words, it sends nothing","responsible":"the person who answers for it from now on","after":["the whole new list, ids or numbers of tasks added here, when it now waits for other tasks: with those done or cancelled it goes out at once"],"files":["ID or name"]}],"add":[{"goalId":"sub-goal id","title":"…","detail":"…","acceptanceCriteria":"…","ownerIds":["member id"],"responsible":"person who answers for it, if not the usual one","after":["id of a task, or the number of one added here"],"code":false,"files":["ID or name"]}],"goals":[{"id":"…","title":"…","reason":"…"}],"lookInHours":24}. "lookInHours" brings the board back to its keeper then; goals are the first officer's. The ids are in "team"; a task shown there with its "detail" was written or changed by a person: new words replace the old whole, so write them from what stands there. Each added task has at least one of them in ownerIds, and code is true when it changes the project's code."#;

const LONG_LETTER: &str = "\n[The rest did not fit: a letter holds 16 KB, hand a long one over as a file (HORNHOOF_FILES).]";

/// A letter as it can go: whole, or its beginning with the words about the rest and room for the files' lines.
fn cut(mut text: String) -> String {
    if text.len() <= super::super::mailbox::MAX_TEXT {
        return text;
    }
    let mut end = super::super::mailbox::MAX_TEXT - 1024;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text + LONG_LETTER
}

const IN_GROUP: &str = r#"
This talk began with a person's words in a group. Words for them reach that group only as {"action":"captain","text":"…"}; plain words here do not."#;

const VOTE: &str = r#"
To vote on a colleague's work: {"action":"crew_vote","target":"peer id","round":0,"decision":"reset","text":"brief public decision and reason"}, with the peer's id and round from "peers"; decision is reset, exclude or keep. A strict majority of all other active agents takes effect at once."#;

const SHARE: &str = r#"
Crew lounge. To share something with the whole crew, end your answer with {"action":"crew","text":"a line for everybody"}: what you write before it stays in this chat; "files":["ID or name"] beside "text" adds files."#;

/// How every agent writes to people, whatever the chat came by; `voice` puts the name and role before it.
const WRITING: &str = "Write to people as that living person in a messenger, in that voice, noticing first what your role answers for.
Speak as one who works here, never about records, data, summaries or what you have not checked. If you do not know something, say so in a few words and ask one question.
Plain and first person, at most six lines, one thought, at most one question. Address the person as they address you (in Russian ты or вы, ты if it does not show).
Greet or ask how they are only when they greet you. An emoji only rarely, most messages have none.
No em or en dashes (use a comma or a period), no angle quotation marks, no headings, bold, lists or official phrases unless asked, no retelling or praising the question.
This is about messages to people, not about code, documents or files.";

fn voice(crew: &Value, agent: &str) -> String {
    let me = crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["id"] == agent);
    let said = |key| me.and_then(|m| m[key].as_str()).unwrap_or("").trim();
    match (said("name"), said("role")) {
        ("", _) => WRITING.to_owned(),
        (name, "") => format!("You are {name}. {WRITING}"),
        (name, role) => format!("You are {name}, {role}. {WRITING}"),
    }
}

pub(in super::super) const PUBLIC_REPLY: &str = "Public crew lounge. Everyone in the crew reads your answer. The line you answer went to everybody here, or to those it names, and \"groups\" shows what has been said since: stay silent unless you add something. Write a line, not a page, in the language that line is written in.";

fn direct(scope: &str, source: &str, sender: &str, kind: DeliveryKind) -> bool {
    matches!(kind, DeliveryKind::Plain | DeliveryKind::Dialogue)
        && is_public_direct_source(source)
        && scope.strip_prefix("direct:") == Some(sender)
}

/// The computers the ship has full access to, as their owner slice words it.
fn computers() -> Option<String> {
    let who = crew_principal("inbox", "Service");
    let resources = super::super::super::resources;
    let asked = app_platform::operations::call(
        "shared/computer-access",
        &who,
        "told",
        json!({}),
        resources(),
    );
    asked.ok()?["text"].as_str().map(str::to_owned)
}

/// Where the departments that have a repository of their own work, and where every other one does; none while
/// no department has one.
fn repositories() -> Option<Value> {
    let who = crew_principal("inbox", "Service");
    let resources = super::super::super::resources;
    // One kept on the ship is a path there, of no use on a joined computer.
    let address = |record: &Value, whose: Value| match record["url"].as_str() {
        Some(url) if !url.is_empty() => Some(url.to_owned()),
        _ => {
            let own = app_platform::operations::call(
                "shared/task-copies",
                &who,
                "own",
                whose,
                resources(),
            );
            Some(format!("on the ship, {}", own.ok()?["url"].as_str()?))
        }
    };
    let asked = json!({ "all": true });
    let said =
        app_platform::operations::call("shared/repository", &who, "source", asked, resources())
            .ok()?;
    let mut list = Vec::new();
    for (id, own) in said["departments"].as_object()? {
        let Some(name) = own["name"].as_str() else {
            continue;
        };
        let Some(address) = address(own, json!({ "department": id, "pathOnly": true })) else {
            continue;
        };
        let mut row = json!({"department": name, "address": address, "branch": own["branch"]});
        // What its head is to hear of what was sent to a newly named address.
        if let Some(why) = own["refused"].as_str() {
            row["news"] = json!(format!("it did not take what the ship had kept: {why}"));
        } else if let Some(branch) = own["aside"].as_str() {
            row["news"] = json!(format!(
                "its main branch would not take the work, which went to the branch {branch}"
            ));
        }
        list.push(row);
    }
    if list.is_empty() {
        return None;
    }
    if let Some(address) = address(&said["ship"], json!({ "pathOnly": true })) {
        let branch = said["ship"]["branch"].as_str().unwrap_or("main");
        list.push(json!({"department": "every other", "address": address, "branch": branch}));
    }
    Some(json!(list))
}

/// Only a claim gets this briefing. The same server builds it for a foreground or background turn.
pub(in super::super) async fn context(
    state: &InboxState,
    agent: &str,
    batch: &ClaimedBatch,
) -> Option<String> {
    let first = batch.letters.first()?;
    let who = crew_principal(agent, agent);
    let (_, crew) = group(state, CREW_ID, &who).await.ok()?;
    let agent_id = agent.to_owned();
    let people: Vec<String> = humans(&crew).map(|(id, _)| id.to_owned()).collect();
    let officer = state.officer().as_deref() == Some(agent);
    let boards = officer || state.keeper().as_deref() == Some(agent);
    let officers = boards.then(|| crew.clone());
    let waits = match &officers {
        Some(crew) => waiting_for(state, crew).await,
        None => Default::default(),
    };
    let doc = state.load_doc(agent).await.ok();
    let at_work = doc
        .as_ref()
        .and_then(|doc| doc.at_work(&batch.claim_id, state.now()));
    let meeting = batch.scope.strip_prefix("task/");
    let meeting = meeting.map(|task| (task.to_owned(), crew.clone()));
    let (media, reader) = (state.media, who.clone());
    let (project, team) = tokio::task::spawn_blocking(move || {
        let records =
            app_platform::documents::read_records(&["shared/goals", "shared/assignments"])?;
        let get = |key: &str| records.values.get(key).unwrap_or(&Value::Null);
        let project = super::super::memory::project(
            &agent_id,
            get("shared/goals"),
            get("shared/assignments"),
            at_work.as_deref(),
        );
        let people = match officers {
            Some(_) => Vec::new(),
            None => super::super::memory::of_people(&people, get("shared/assignments")),
        };
        let team = officers
            .map(|crew| super::super::memory::team(&crew, get("shared/assignments"), &waits));
        let about = meeting.and_then(|(task, crew)| {
            let thread = json!({ "thread": format!("meeting:task/{task}") });
            let files = media(&reader, "names", thread).unwrap_or_default();
            let board = get("shared/assignments");
            super::super::memory::discussed(&task, board, &crew, &files["names"])
        });
        Some(((project, (people, repositories(), about)), team))
    })
    .await
    .ok()
    .flatten()
    .unzip();
    let team = team.flatten();
    let (project, rest) = project.unzip();
    let (people, repositories, about) = rest.unwrap_or_default();
    let private = batch
        .one_person()
        .is_some_and(|person| batch.scope == format!("direct:{person}"));
    let since = app_core::exclusion::memory_reset_at(agent);
    let mut notes = Vec::new();
    if private {
        notes = doc.as_ref()?.recall(&batch.scope, &first.text);
    }
    let mut groups = Vec::new();
    let active = batch.scope.strip_prefix("group:");
    let sources = super::roster::for_agent(state, &who, &crew, active).await;
    for source in sources.into_iter().take(8) {
        let Ok(file) = super::load(state, &source.id).await else {
            continue;
        };
        let mut messages:Vec<_>=file.lines.iter().rev().filter(|line|line.at>since && !line.body.is_empty())
            .take(if active.is_some() { 16 } else { 4 }).map(|line|json!({"author":line.author.name,"text":line.body.chars().take(240).collect::<String>()})).collect();
        messages.reverse();
        if !messages.is_empty() {
            groups.push(json!({"name":source.name,"messages":messages}));
        }
    }
    let mut data = json!({"agent":agent,"project":project,"dialogue":notes,"groups":groups});
    if let Some(about) = about {
        data["thisMeetingIsAbout"] = about;
    }
    if let Some(repositories) = repositories {
        data["repositories"] = repositories;
    }
    // What each of the two lines needs of the other: the person asks what the agent is doing, and the crew's
    // line goes by what the captain has said.
    if let Some(doc) = &doc {
        match batch.line {
            Seat::Talk => {
                let other = doc.crew_line(state.now());
                if !other.is_null() {
                    data["otherWork"] = other;
                }
            }
            Seat::Crew => {
                let said = doc.recall("direct:captain", &first.text);
                if !said.is_empty() {
                    data["captain"] = Value::Array(said);
                }
            }
            Seat::Work => {}
        }
    }
    if let Some(team) = team {
        data["team"] = team;
    }
    if !people.is_empty() {
        data["peopleTasks"] = Value::Array(people);
    }
    data["peers"]=Value::Array(crew["members"].as_array().into_iter().flatten()
       .filter(|m|m["kind"]=="agent" && m["id"]!=agent && m["excluded"].is_null())
       .map(|m|json!({"id":m["id"],"name":m["name"],"round":m["memoryResetAt"].as_u64().unwrap_or(0),"votes":m["memoryVotes"]})).collect());
    // What stands from letter to letter is marked ([`standing`]) and goes before what is new in this one.
    let orientation = super::super::memory::ORIENTATION;
    let vault = app_core::vault_words::HOW;
    let phones = app_core::phone_words::HOW;
    let files = app_core::file_words::HOW;
    let mut context = standing::mark(&format!("{vault}\n{phones}\n{files}\n{orientation}"));
    // F104: said only while some computer has access.
    if let Some(computers) = computers() {
        context.push('\n');
        context.push_str(&standing::mark(&computers));
    }
    let mut news = None;
    // The letter that sets a hire up asks for JSON alone.
    if officer && !batch.scope.starts_with("plan:hire:") {
        let hiring = super::super::hire_step(state, json!({ "do": "instruction" })).await;
        news = hiring["news"].as_str().map(str::to_owned);
        if let Some(rule) = hiring["instructions"].as_str().filter(|r| !r.is_empty()) {
            context.push('\n');
            context.push_str(&standing::mark(rule));
        }
    }
    if boards {
        context.push('\n');
        context.push_str(&standing::mark(BOARD_ACTS.trim_start()));
    }
    let lounge = batch.scope == super::LOUNGE;
    // Every turn has every act: a colleague, the lounge, the captain, a vote.
    let members = super::roster::agents(&super::roster::lounge(&crew), &crew);
    let colleagues = names(&crew, &members, agent);
    for part in [
        acts(&crew),
        format!("{}{VOTE}", SHARE.trim_start()),
        voice(&crew, agent),
    ] {
        context.push('\n');
        context.push_str(&standing::mark(&part));
    }
    // Who lives aboard: how a person acts there stands, where they are now is news.
    let scene = app_core::living::scene(agent).unwrap_or_default();
    if !scene.how.is_empty() {
        context.push('\n');
        context.push_str(&standing::mark(&scene.how));
    }
    context.push('\n');
    context.push_str(&data.to_string());
    if !scene.now.is_empty() {
        context.push('\n');
        context.push_str(&scene.now);
    }
    // Who is here and where a hire can go change: news, never part of the rules above.
    if let Some(news) = news {
        context.push_str(&format!("\n{news}"));
    }
    if !colleagues.is_empty() {
        context.push_str(&format!("\nColleagues: {colleagues}."));
    }
    if officer
        && let Ok(Some((needed, room, waits))) = tokio::task::spawn_blocking(|| {
            app_platform::storage::Store::configured().storage_shortfall()
        })
        .await
    {
        // In every turn of his, results too; the figures are for the talk with the captain.
        if let Some(waits) = waits {
            context.push_str(&format!("\n{waits}"));
        }
        if private {
            let amounts = json!({"quota":room.quota_bytes,"project":room.data_used_bytes,"private":room.private_used_bytes,"available":room.available_bytes,"requested":needed});
            context.push_str(&format!("\nAn operation could not fit after automatic storage cleanup. Measured bytes: {amounts}. Tell the captain in readable units what did not fit, discuss safe cleanup or a larger quota. Deleting data or changing the quota is the captain's decision. Sizes of single Docker packages are not measured."));
        }
    }
    if let Some(id) = batch.scope.strip_prefix("group:")
        && let Ok((room, crew)) = group(state, id, &who).await
    {
        let others = names(&crew, &super::roster::agents(&room, &crew), agent);
        if !others.is_empty() {
            context.push_str(&format!("\nColleagues in this chat: {others}. To ask one, write @Name in your answer; an answer without @ wakes nobody."));
        }
    }
    let (step, asked_for, held, asked_in) = state.load_doc(agent).await.ok().map_or_else(
        || (0, false, false, None),
        |doc| {
            let metas = batch.letters.iter().filter_map(|l| doc.meta.get(&l.id));
            let (step, origin) = metas.fold((0, None), |(step, origin), m| {
                (m.step.max(step), origin.or(m.origin.clone()))
            });
            let held = origin.as_ref().is_some_and(|id| of_the_board(&doc, id));
            // A group is where a talk returns to, not an answer of this agent's that waits for more words.
            let asked_for = origin.as_ref().is_some_and(|id| !id.starts_with("group:"));
            let asked_in = origin.and_then(|id| id.strip_prefix("group:").map(str::to_owned));
            (step, asked_for, held, asked_in)
        },
    );
    context.push_str(&talk(batch, step, asked_for, held, agent));
    if step > 0
        && let Some(id) = asked_in
        && group(state, &id, &who).await.is_ok()
    {
        context.push_str(IN_GROUP);
    }
    if lounge {
        context.push('\n');
        context.push_str(PUBLIC_REPLY);
    }
    Some(context)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Vote {
    action: String,
    target: String,
    round: u64,
    decision: String,
    text: String,
}
fn parse_vote(raw: &str, voter: &str) -> Option<Vote> {
    let v: Vote = serde_json::from_str(raw).ok()?;
    (v.action == "crew_vote"
        && v.target != voter
        && super::valid_agent_id(&v.target)
        && matches!(v.decision.as_str(), "reset" | "exclude" | "keep")
        && !v.text.trim().is_empty()
        && v.text.len() <= 1024
        && !super::has_disallowed_control(&v.text))
    .then_some(v)
}

/// Called only for a settled, addressed lounge answer. Text and the browser cannot pick the voter.
pub(super) async fn lounge_answer(raw: &str, agent: &str, at: u64) -> String {
    let (words, acts) = commands_of(raw);
    let vote = acts
        .iter()
        .find_map(|act| parse_vote(&act.to_string(), agent));
    let Some(v) = vote else {
        return public_answer(raw);
    };
    let voter = crew_principal(agent, agent);
    let input = json!({"target":v.target,"round":v.round,"decision":v.decision,"event":at});
    let result = tokio::task::spawn_blocking(move || {
        app_platform::operations::call(
            "shared/crew",
            &voter,
            "vote",
            input,
            super::super::super::resources(),
        )
    })
    .await
    .ok()
    .and_then(Result::ok);
    if result.is_some_and(|r| {
        matches!(
            r["outcome"].as_str(),
            Some("recorded" | "reset" | "exclude" | "unchanged")
        )
    }) {
        after(words, v.text.trim())
    } else {
        words.to_owned()
    }
}

/// A group reply may only show plain public text. Never display a direct reply or a tool payload: of an answer that
/// ends with a command, the words before it and a crew note's own line.
pub(super) fn public_answer(text: &str) -> String {
    let (words, commands) = commands_of(text);
    if commands.is_empty() {
        return text.trim().to_owned();
    }
    let mut said = words.to_owned();
    for command in commands.iter().filter(|c| c["action"] == "crew") {
        let note = command["text"].as_str().unwrap_or_default().trim();
        let private = command["reply"].as_str().is_some_and(|s| s.trim() == note)
            || super::super::is_action(note);
        if !private {
            said = after(&said, note);
        }
    }
    said
}

/// Every command an answer ends with, in the order they were written, and the words before the first.
fn commands_of(answer: &str) -> (&str, Vec<Value>) {
    let (mut words, mut commands) = ("", Vec::new());
    let mut rest = answer;
    while let Some((before, command)) = super::super::command_of(rest) {
        commands.insert(0, command);
        (words, rest) = (before, before);
    }
    // A model that repeats its block means it once.
    commands.dedup();
    (words, commands)
}

/// What people read of an answer: the words before its command, then what the command says to them.
fn after(words: &str, said: &str) -> String {
    let parts = [words, said].into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join("\n\n")
}

/// What a private turn sends besides its answer: a note to the lounge, or a letter to a colleague.
pub(in super::super) struct Post {
    pub(in super::super) reply: String,
    /// The public line, and whether its turn answered a colleague.
    note: Option<(String, bool, Vec<String>)>,
    letters: Vec<Ask>,
    /// The person's letter this talk began with, and what its answer gets now.
    origin: Option<String>,
    conclusion: Option<String>,
    /// The turn on a letter of the board asked a colleague: what comes of it is that letter's answer.
    awaits: bool,
    /// What only the captain can help with, said to them by the officer.
    captain: Option<String>,
    /// A message of its own in a person's chat: the same word from the turn on a task somebody else answers for,
    /// or a word to the captain that no group takes.
    theirs: Option<(String, String)>,
    /// A vote cast outside the lounge, as the agent wrote it.
    vote: Option<String>,
    /// Words to the captain that go to the group they last spoke in.
    told: Option<(String, bool, Vec<String>, String)>,
    /// The files named beside the words to the captain.
    files: Vec<String>,
    /// The files named beside the words to the person who asked.
    back: Vec<String>,
}

/// `text` with the lines of the files named beside it, passed into `thread`; a file that is not the agent's is
/// said, never dropped without a word.
fn with_files(
    call: super::super::attachments::Call,
    who: &Principal,
    agent: &str,
    files: &[String],
    thread: &str,
    person: Option<&str>,
    text: &str,
) -> String {
    let (mut text, mut lines) = (text.to_owned(), String::new());
    for file in files.chunks(1) {
        match super::super::attachments::passed(
            call,
            who,
            agent,
            file,
            thread,
            person,
            String::new(),
        ) {
            Ok(line) => lines.push_str(&line),
            Err(file) => text.push_str(&format!("\n(no file «{file}»)")),
        }
    }
    text + &lines
}

fn letter(doc: &MailboxFile, id: &str) -> Option<super::super::Letter> {
    let letters = doc.load_mailbox().ok()?.chronological_letters();
    letters.into_iter().find(|l| l.id == id)
}

/// A letter of the board about no one task: it is the officer's.
fn of_the_officer(doc: &MailboxFile, id: &str) -> bool {
    letter(doc, id).is_some_and(|l| l.task.is_none())
}

/// Who answers for the task of this letter, when it is not the captain.
fn responsible_of(doc: &MailboxFile, id: &str) -> Option<String> {
    letter(doc, id)?.task?["responsible"]
        .as_str()
        .filter(|who| *who != "captain")
        .map(str::to_owned)
}

/// On a task's turn what the answer adds stays in it, for the board to hold the task on it; the rest of the
/// change goes on as ever. `(the rest, what it adds)`.
pub(in super::super) fn apart(act: &str) -> (Option<String>, Option<String>) {
    let tasks = |v: &Value| v["action"] == "tasks";
    let Some((_, blocks)) = app_platform::blocks::cut(act, tasks, &["\"tasks\""]) else {
        return (Some(act.to_owned()), None);
    };
    let (mut rest, mut adds) = (Vec::new(), Vec::new());
    for mut block in blocks.into_iter().flatten() {
        let add = block.as_object_mut().and_then(|b| b.remove("add"));
        adds.extend(
            add.and_then(|add| add.as_array().cloned())
                .unwrap_or_default(),
        );
        if block.as_object().is_some_and(|b| b.len() > 1) {
            rest.push(block.to_string());
        }
    }
    let rest = (!rest.is_empty()).then(|| rest.join("\n"));
    let adds = (!adds.is_empty()).then(|| json!({ "action": "tasks", "add": adds }).to_string());
    (rest, adds)
}

/// A letter the captain wrote into their own talk with this agent.
fn captains_own(meta: &super::super::LetterMeta) -> bool {
    meta.sender_id == "captain" && persons_own(meta)
}

/// A letter a person wrote into their own talk with this agent.
fn persons_own(meta: &super::super::LetterMeta) -> bool {
    meta.public == Some(true)
        && direct(
            &meta.scope,
            &meta.source,
            &meta.sender_id,
            meta.effective_kind(),
        )
}

/// Whether a person wrote any of these letters: the letter says so itself, whoever the crew's records name.
fn from_a_person(doc: &MailboxFile, ids: &[String]) -> bool {
    doc.load_mailbox().ok().is_some_and(|mailbox| {
        let letters = mailbox.chronological_letters();
        letters
            .iter()
            .any(|l| ids.contains(&l.id) && l.sender.kind == "person")
    })
}

/// A letter of the board (a task's turn or the officer's), unless it is a decision.
fn of_the_board(doc: &MailboxFile, id: &str) -> bool {
    let Some(meta) = doc.meta.get(id).filter(|m| m.sender_id == BOARD) else {
        return false;
    };
    match letter(doc, id).and_then(|l| l.task) {
        Some(task) => task["turn"] == "work",
        None => meta.scope == format!("system:{BOARD}"),
    }
}

/// A message of the agent's own in the chat of the one who wrote `origin`, like an opening it speaks
/// unasked: unread, and carried to Telegram and Slack as any other.
fn say(doc: &mut MailboxFile, origin: &str, said: &str, now: u64) -> Option<String> {
    let asked = doc.meta.get(origin)?.clone();
    let person = letter(doc, origin)?.sender;
    let request = format!("said-{}", super::super::new_claim_id().ok()?);
    speak(doc, request, person, asked, said, now)
}

/// The agent's own message in `person`'s chat, unread; `like` gives what such a chat keeps of its letters.
pub(in super::super) fn speak(
    doc: &mut MailboxFile,
    request: String,
    person: super::super::Party,
    like: super::super::LetterMeta,
    said: &str,
    now: u64,
) -> Option<String> {
    let mut mailbox = doc.load_mailbox().ok()?;
    // The label is never shown: only what the agent says is.
    let (letter, _) = mailbox
        .send_about(&request, "A word for you", person, None)
        .ok()?;
    let ids = [letter.id.clone()];
    mailbox.mark_checked(&ids).ok()?;
    doc.sync_mailbox(&mailbox);
    let meta = super::super::LetterMeta {
        request_id: request,
        source: "captain".into(),
        delivery_state: super::super::DeliveryState::Completed,
        delivery_kind: DeliveryKind::Opening,
        has_override: true,
        public: Some(true),
        response_text: Some(said.to_owned()),
        plan: None,
        plan_started: false,
        response_compacted: false,
        owners_word: false,
        completed_at_ms: Some(now),
        received_ms: None,
        batch_id: None,
        origin: None,
        awaits: None,
        ..like
    };
    doc.meta.insert(letter.id.clone(), meta);
    Some(letter.id)
}

/// The people aboard, by id and name.
pub(in super::super) fn humans(crew: &Value) -> impl Iterator<Item = (&str, &str)> {
    crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["kind"] == "human" && m["excluded"].is_null())
        .filter_map(|m| Some((m["id"].as_str()?, m["name"].as_str()?)))
}

struct Ask {
    /// An id or a name, as the agent wrote it.
    to: String,
    text: String,
    step: u8,
    origin: Option<String>,
    /// The files that go with it, as the agent named them.
    files: Vec<String>,
    /// Silence: it goes only to who holds their own answer for it.
    quiet: bool,
}

/// The files an agent names in its answer, by id or name.
fn files(value: &Value) -> Vec<String> {
    let named = value["files"].as_array().into_iter().flatten();
    named
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// The colleagues an act names: one name, several (in a list or in one string, by commas), or "@all".
fn addressed(to: &Value) -> Option<String> {
    let names: Vec<&str> = match to {
        Value::String(one) => one.split(',').collect(),
        Value::Array(several) => several.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let names: Vec<&str> = names
        .into_iter()
        .map(|n| n.trim().trim_start_matches('@'))
        .filter(|n| !n.is_empty())
        .collect();
    (!names.is_empty()).then(|| names.join(" @"))
}

/// What a turn sends besides its answer: the acts an agent writes, in whatever turn.
pub(in super::super) fn split(
    doc: &MailboxFile,
    letter_ids: &[String],
    answer: &str,
    people: &[String],
) -> Option<Post> {
    let metas = letter_ids
        .iter()
        .map(|id| doc.meta.get(id))
        .collect::<Option<Vec<_>>>()?;
    let sender = metas.first().map(|m| m.sender_id.clone())?;
    // A meeting turn's JSON is read by the meeting itself, which the page runs.
    if metas.iter().any(|m| m.source == "meeting") {
        return None;
    }
    let step = metas.iter().map(|m| m.step).max().unwrap_or(0);
    let colleague = metas
        .iter()
        .all(|m| m.step > 0 && m.scope == format!("direct:{}", m.sender_id));
    let own = metas.iter().all(|m| persons_own(m));
    let board = letter_ids.first().is_some_and(|id| of_the_board(doc, id));
    let group = metas.iter().all(|m| m.scope.starts_with("group:"));
    let lounge = metas.iter().all(|m| m.scope == super::LOUNGE);
    // A talk begun on a person's word carries where it came from: their letter, or the group they asked in. A talk
    // agents begin themselves stays theirs.
    let carried = if colleague {
        metas.iter().find_map(|m| m.origin.clone())
    } else if group && from_a_person(doc, letter_ids) {
        metas.first().map(|m| m.scope.clone())
    } else {
        (own || board)
            .then(|| letter_ids.first().cloned())
            .flatten()
    };
    let room = carried.as_deref().and_then(|o| o.strip_prefix("group:"));
    let origin = carried.clone().filter(|_| room.is_none());
    // The talk was begun by a letter of the board, which waits for what comes of it.
    let held = colleague && origin.as_ref().is_some_and(|id| of_the_board(doc, id));
    let heard_back = colleague && step.is_multiple_of(2);
    let (words_before, commands) = commands_of(answer);
    let of = |act: &'static str| commands.iter().filter(move |c| c["action"] == act);
    let plain = |v: &Value| match v {
        Value::String(s) if !s.trim().is_empty() && !super::has_disallowed_control(s) => {
            Some(s.clone())
        }
        _ => None,
    };
    // What goes to somebody else is not longer than a line; of a longer one goes the beginning, saying so, and the
    // sender's own line keeps the whole.
    let field = |v: &Value| plain(v).map(cut);
    let joined = |parts: Vec<String>| (!parts.is_empty()).then(|| parts.join("\n\n"));
    // Files sent to the captain without a word go under their names.
    let told = |c: &Value| {
        let named = Some(files(c)).filter(|named| !named.is_empty());
        plain(&c["text"]).or_else(|| named.map(|named| named.join(", ")))
    };
    let to_captain = joined(of("captain").filter_map(told).collect());
    // Whom, what goes to them, what the sender's line keeps, and the files.
    let questions: Vec<_> = of("direct")
        .filter_map(|c| {
            let to = addressed(&c["to"])?;
            Some((to, field(&c["text"])?, plain(&c["text"])?, files(c)))
        })
        .collect();
    // A lounge turn's note is its own line there.
    let crew: Vec<&Value> = of("crew").filter(|_| !group).collect();
    // A line of the lounge is no letter: it goes whole. With none, nothing goes there.
    let text = joined(crew.iter().filter_map(|c| plain(&c["text"])).collect());
    // With no reply, what is there answers: the words before the blocks, else the text.
    let reply = joined(crew.iter().filter_map(|c| plain(&c["reply"])).collect()).or_else(|| {
        text.clone()
            .filter(|_| words_before.is_empty() && questions.is_empty())
    });
    let shares = !crew.is_empty() && (reply.is_some() || !words_before.is_empty());
    let files: Vec<String> = commands.iter().flat_map(files).collect();
    let note = text.map(|text| {
        let files = crew.iter().flat_map(|c| self::files(c)).collect();
        (text, colleague, files)
    });
    let mut post = Post {
        reply: String::new(),
        note,
        letters: Vec::new(),
        origin: None,
        conclusion: None,
        awaits: false,
        captain: None,
        theirs: None,
        vote: None,
        told: None,
        files: of("captain").flat_map(self::files).collect(),
        back: Vec::new(),
    };
    // Whoever asked, by id or by name.
    let asked = |to: &str| {
        let to = to.to_lowercase();
        let first = letter_ids.first().and_then(|id| letter(doc, id));
        to == sender.to_lowercase() || first.is_some_and(|l| l.sender.name.to_lowercase() == to)
    };
    let ask = |to: String, text: String, step: u8, files: Vec<String>| Ask {
        to,
        text,
        step,
        origin: carried.clone(),
        files,
        quiet: false,
    };
    // A vote alone in a lounge turn is counted with its line; any other, here.
    let vote = of("crew_vote").find_map(|c| Some((field(&c["text"])?, c)));
    // Whoever was asked answers who asked, and may ask others on the way.
    if colleague && step % 2 == 1 {
        // What goes back, and what the sender's own line keeps of it.
        let (mut back, mut mine) = (Vec::new(), Vec::new());
        // Words to the captain go from this turn too, and who asked hears that they went: they ask no second time.
        let said = to_captain;
        if let Some(said) = &said {
            post.tell(doc, said, room, false, colleague);
        }
        for (to, text, whole, files) in questions {
            if asked(&to) {
                back.push(text);
                mine.push(whole);
            } else {
                let said = format!("I asked @{to}: {text}");
                post.letters.push(ask(to, text, next(next(step)), files));
                back.push(said.clone());
                mine.push(said);
            }
        }
        if let Some(reply) = reply {
            back.push(reply.clone());
            mine.push(reply);
        }
        // Silence: its block is cut out before, so the answer comes empty.
        let quiet = answer.trim().is_empty();
        let (mut back, mut mine) = (back.join("\n\n"), mine.join("\n\n"));
        // With one of these the words before go to the sender's line; `public_answer` has them in already.
        if back.is_empty() {
            back = match shares {
                true => words_before.to_owned(),
                false => public_answer(answer),
            };
            mine.clone_from(&back);
        } else {
            mine = after(words_before, &mine);
        }
        // Beside what answers the colleague, never instead of it.
        if let Some(said) = said {
            back = after(&back, &format!("I told the captain: {said}"));
            mine = after(&mine, &said);
        }
        // A vote is what they answered: the colleague hears it, and it counts.
        if let Some((text, raw)) = vote {
            let decision = raw["decision"].as_str().unwrap_or_default();
            let line = format!("I voted {decision}: {text}");
            back = after(&back, &line);
            mine = after(&mine, &line);
            post.vote = Some(raw.to_string());
        }
        if back.is_empty() {
            back = "No answer came.".to_owned();
            mine.clone_from(&back);
        }
        post.reply = if quiet { String::new() } else { mine };
        let with = if post.letters.is_empty() {
            files
        } else {
            Vec::new()
        };
        post.letters.push(Ask {
            quiet,
            ..ask(sender, back, next(step), with)
        });
        return Some(post);
    }
    // Asked by the board, or finishing what it asked: a word to the captain.
    // The officer's words on a letter of the board reach the captain: nothing ends in silence.
    let words = !answer.contains('{')
        && (board || held)
        && origin.as_ref().is_some_and(|id| of_the_officer(doc, id));
    // An act that lacks what it needs is read as words, so that who waits still hears.
    let said = if words {
        plain(&Value::String(answer.to_owned()))
    } else {
        to_captain
    };
    if said.is_some() || !questions.is_empty() || (vote.is_some() && !lounge) || shares {
        let mut shown = Vec::new();
        post.origin = origin.clone().filter(|_| board || held);
        let responsible = board
            .then(|| responsible_of(doc, letter_ids.first()?))
            .flatten();
        if let Some(said) = said {
            if let Some(person) = responsible {
                post.theirs = Some((person, said.clone()));
                shown.push(said);
            } else {
                // A group turn's words are its line there already.
                if !group {
                    post.tell(doc, &said, room, own && sender == "captain", colleague);
                }
                post.conclusion = held.then(|| said.clone());
                // Another person who asked reads what was said to them.
                let answered = !words_before.is_empty()
                    || reply.is_some()
                    || questions.iter().any(|(to, ..)| asked(to));
                if !own || sender == "captain" || !answered {
                    shown.push(said);
                }
            }
        }
        if shares {
            let told = reply.clone().unwrap_or_else(|| words_before.to_owned());
            post.conclusion = post.conclusion.or_else(|| heard_back.then_some(told));
            post.origin = origin.clone();
            shown.extend(reply);
        }
        // A person writes when they do: only a colleague's answer is waited for.
        let person = |name: &str| people.iter().any(|p| *p == name.trim().to_lowercase());
        let awaited = questions.iter().any(|(to, ..)| !to.split(" @").all(person));
        for (to, text, whole, files) in questions {
            // Words to the person who asked are the answer itself: they read them once.
            if own && asked(&to) {
                shown.push(whole);
                post.back.extend(files);
                continue;
            }
            // In a group the private question is not shown.
            if !group {
                shown.push(format!("@{to}: {whole}"));
            }
            post.letters.push(ask(to, text, next(step), files));
        }
        // The tasks it asks for are read off the answer itself, which then waits for them.
        let tasks: Vec<String> = of("tasks").map(Value::to_string).collect();
        post.awaits = awaited && (board || held) && tasks.is_empty();
        if let Some((text, raw)) = vote {
            post.vote = Some(raw.to_string());
            shown.push(text);
        }
        post.reply = after(words_before, &shown.join("\n\n"));
        if board {
            post.reply = tasks
                .iter()
                .fold(post.reply, |reply, block| after(&reply, block));
        }
        return Some(post);
    }
    // The board reads its own answers, JSON or words.
    if board {
        return None;
    }
    let told = if held {
        answer.to_owned()
    } else {
        public_answer(answer)
    };
    // An act with no words beside it still ends what the board waits for.
    if !(heard_back && origin.is_some() && (held || !told.is_empty())) {
        return None;
    }
    post.reply = answer.to_owned();
    post.origin = origin;
    post.conclusion = Some(told);
    Some(post)
}

impl Post {
    /// The conclusion of a talk the person asked for is a message of the agent's own in their chat, like an
    /// opening it speaks unasked: unread, and carried to Telegram and Slack as any other.
    pub(in super::super) fn conclude(
        &self,
        doc: &mut MailboxFile,
        leased: &[String],
        now: u64,
    ) -> Option<String> {
        // The id returned is the letter that now carries the officer's words to the captain.
        let mut added = None;
        if let Some(said) = &self.captain {
            // Added to the talk of the captain's last own letter here.
            let letters = doc.load_mailbox().map(|m| m.chronological_letters());
            let theirs = letters
                .unwrap_or_default()
                .into_iter()
                .rev()
                .find(|l| doc.meta.get(&l.id).is_some_and(captains_own));
            if let Some(theirs) = theirs {
                added = say(doc, &theirs.id, said, now);
            }
        }
        let Some(origin) = self.origin.as_ref() else {
            return added;
        };
        if self.awaits {
            let to = self.letters.first()?.to.clone();
            doc.meta.get_mut(origin)?.awaits = Some(to);
            return added;
        }
        let Some(said) = self.conclusion.as_ref() else {
            return added;
        };
        let hand_in = leased
            .first()
            .and_then(|id| doc.meta.get(id)?.hand_in.clone());
        match doc.meta.get_mut(origin)? {
            asked if asked.awaits.is_some() => {
                asked.awaits = None;
                asked.response_text = Some(said.clone());
                asked.hand_in = hand_in;
                Some(origin.clone())
            }
            _ => say(doc, origin, said, now),
        }
    }

    /// Words to the captain go back to where the question came from: the group they asked in, else their talk
    /// here, begun or not when another person talks with this agent, and with neither the lounge.
    fn tell(
        &mut self,
        doc: &MailboxFile,
        said: &str,
        room: Option<&str>,
        own: bool,
        colleague: bool,
    ) {
        if let Some(room) = room {
            let files = std::mem::take(&mut self.files);
            self.told = Some((said.to_owned(), colleague, files, room.to_owned()));
            return;
        }
        let talked = doc.meta.values().any(captains_own);
        if !talked && doc.meta.values().any(persons_own) {
            self.theirs = Some(("captain".to_owned(), said.to_owned()));
            return;
        }
        if !talked {
            let mut files = std::mem::take(&mut self.files);
            self.note = Some(match self.note.take() {
                Some((text, to, with)) => {
                    files.extend(with);
                    (after(&text, said), to, files)
                }
                None => (said.to_owned(), false, files),
            });
        }
        self.captain = (talked && !own).then(|| said.to_owned());
    }

    /// A group this agent is not in takes no words of theirs: they go to the captain's private talk with the
    /// agent, begun or not, and never before the whole crew.
    pub(in super::super) async fn reach(&mut self, state: &InboxState, agent: &str) {
        let Some((.., room)) = &self.told else {
            return;
        };
        if group(state, room, &crew_principal(agent, agent))
            .await
            .is_ok()
        {
            return;
        }
        if let Some((said, _, files, _)) = self.told.take() {
            self.files = files;
            self.theirs = Some(("captain".to_owned(), said));
        }
    }

    /// The files named beside words to the captain go with those words: their lines are added where the words
    /// stand. `scope` is the conversation of the turn.
    pub(in super::super) fn attach(
        &mut self,
        call: super::super::attachments::Call,
        agent: &str,
        scope: &str,
    ) {
        // Somebody else who answers for a task cannot open them there: theirs stay in the answer.
        let theirs = self
            .theirs
            .as_mut()
            .filter(|(person, _)| person == "captain");
        let theirs = theirs.map(|(_, said)| said);
        let (said, thread, person) = match self.captain.as_mut().or(theirs) {
            Some(said) => (said, format!("direct:{agent}"), None),
            None if scope.starts_with("group:") => (&mut self.reply, scope.to_owned(), None),
            // The answer to a person: the files are passed to them.
            None => {
                let person = scope.strip_prefix("direct:");
                (&mut self.reply, format!("direct:{agent}"), person)
            }
        };
        let who = crew_principal(agent, agent);
        let files = std::mem::take(&mut self.files);
        *said = with_files(call, &who, agent, &files, &thread, person, said);
        let back = std::mem::take(&mut self.back);
        let (thread, person) = (format!("direct:{agent}"), scope.strip_prefix("direct:"));
        self.reply = with_files(call, &who, agent, &back, &thread, person, &self.reply);
    }

    pub(in super::super) async fn publish(self, state: &InboxState, agent: &str, ids: &[String]) {
        let Some(first) = ids.first() else { return };
        if let Some((person, said)) = self.theirs {
            let id = format!("theirs-{first}");
            if super::super::port::to_person(state, agent, &person, &id, &said)
                .await
                .is_err()
            {
                eprintln!("[inbox] a word to a person was not put");
            }
        }
        let note = self.note.map(|(text, answers, files)| {
            let room = CREW_ID.to_owned();
            (format!("turn-{first}"), text, answers, files, room)
        });
        let told = self.told.map(|(text, answers, files, room)| {
            (format!("told-{first}"), text, answers, files, room)
        });
        for (client_id, text, answers, files, room) in note.into_iter().chain(told) {
            let who = crew_principal(agent, agent);
            let thread = format!("group:{room}");
            let message = PostBody {
                text: with_files(state.media, &who, agent, &files, &thread, None, &text),
                client_id,
                via: Some("crew".into()),
                answers,
            };
            // Losing the optional publication must never restart the paid turn or replace its saved answer.
            if post_as(state.clone(), who, room, message).await.is_err() {
                eprintln!("[inbox] crew note could not be published");
            }
        }
        for (n, ask) in self.letters.into_iter().enumerate() {
            ask.send(state, agent, format!("ask{n}-{first}")).await;
        }
        if let Some(raw) = self.vote {
            lounge_answer(&raw, agent, state.now()).await;
        }
    }
}

impl Ask {
    async fn send(self, state: &InboxState, agent: &str, request: String) {
        let who = crew_principal(agent, agent);
        let Ok((room, crew)) = group(state, CREW_ID, &who).await else {
            return;
        };
        let members = super::roster::agents(&room, &crew);
        let name = format!("@{}", self.to.trim_start_matches('@'));
        let mut named = super::roster::named(&name, &members, &crew, true).unwrap_or_default();
        named.retain(|to| to != agent);
        let mut missing = None;
        let mut sent = false;
        let people: Vec<String> = humans(&crew).map(|(id, _)| id.to_owned()).collect();
        let persons = super::roster::named(&name, &people, &crew, false).unwrap_or_default();
        for (n, person) in persons.iter().enumerate() {
            let text = self.text.clone();
            let thread = format!("direct:{agent}");
            match super::super::attachments::passed(
                state.media,
                &who,
                agent,
                &self.files,
                &thread,
                Some(person),
                text,
            ) {
                Ok(text) => {
                    let request = format!("{request}-p{n}");
                    sent |= super::super::port::to_person(state, agent, person, &request, &text)
                        .await
                        .is_ok();
                }
                Err(file) => missing = Some(file),
            }
        }
        for (n, to) in named.iter().enumerate() {
            let thread = format!("direct:{to}");
            let text = self.text.clone();
            match super::super::attachments::passed(
                state.media,
                &who,
                agent,
                &self.files,
                &thread,
                None,
                text,
            ) {
                Ok(text) => {
                    let request = format!("{request}-{n}");
                    sent |= self
                        .write(state, &crew, agent, to, self.step, request, text)
                        .await;
                }
                Err(file) => missing = Some(file),
            }
        }
        // A question that did not leave comes back to who asked, as an answer would.
        if !sent && self.step % 2 == 1 {
            let why = match missing {
                Some(file) => format!("you have no file «{file}»"),
                None => "nobody of that name is aboard now, and who was here before has left or was taken off the crew; or they take no letters now".to_owned(),
            };
            let text = format!("Your message to «{}» was not delivered: {why}.", self.to);
            let request = format!("{request}-no");
            let back = self.write(state, &crew, agent, agent, self.step + 1, request, text);
            if !back.await {
                eprintln!("[inbox] a letter to a colleague could not be written");
            }
        }
    }

    /// The letter lies in the talk of the two: scope `direct:<who wrote>` in the reader's mailbox.
    #[allow(clippy::too_many_arguments)]
    async fn write(
        &self,
        state: &InboxState,
        crew: &Value,
        from: &str,
        to: &str,
        step: u8,
        request: String,
        text: String,
    ) -> bool {
        let Ok(binding) = super::binding_of(crew, to).normalized() else {
            return false;
        };
        let sender = super::colleague(crew, from);
        // The answer to a letter of the board is a turn on the same work.
        let held = match &self.origin {
            Some(origin) if step.is_multiple_of(2) => held_work(state, to, origin).await,
            _ => None,
        };
        if self.quiet && held.is_none() {
            return true;
        }
        let (task, text) = match held {
            Some((task, asked)) => (task, format!("{asked}\n\n{}: {text}", sender.name)),
            None => (None, text),
        };
        let letter = super::Delivery {
            step,
            origin: self.origin.clone(),
            request,
            text,
            sender,
            source: "colleague".into(),
            scope: format!("direct:{from}"),
            binding,
            delivery_kind: DeliveryKind::Plain,
            has_override: false,
            instruction: None,
            task,
            once: true,
            owners_word: false,
        };
        super::deliver(state, to, letter).await.is_ok()
    }
}

/// The task and the words of the letter of the board that `agent` asked from.
async fn held_work(state: &InboxState, agent: &str, id: &str) -> Option<(Option<Value>, String)> {
    let _guard = state.locks.lock(agent).await.ok()?;
    let doc = state.load_doc(agent).await.ok()?;
    doc.meta.get(id).filter(|m| m.awaits.is_some())?;
    letter(&doc, id).map(|l| (l.task, l.text))
}

/// The same, apart: the caller holds the lock of the box.
pub(in super::super) fn bounce_later(state: &InboxState, reader: &str) {
    let (state, reader) = (state.clone(), reader.to_owned());
    tokio::spawn(async move { bounce(&state, &reader).await });
}

/// F93: a question whose turn was given up, or whose reader left the crew, comes back to who asked, who
/// goes on without the answer or asks another.
pub(in super::super) async fn bounce(state: &InboxState, reader: &str) {
    let lost: Vec<(String, String, u8, Option<String>)> = {
        let Ok(_guard) = state.locks.lock(reader).await else {
            return;
        };
        let Ok(mut doc) = state.load_doc(reader).await else {
            return;
        };
        let gone = state.is_excluded(reader);
        let now = state.now();
        let lost: Vec<_> = doc
            .meta
            .iter()
            .filter(|(_, m)| m.step % 2 == 1)
            // Of one that left, what still waits is taken off; otherwise what was already.
            .filter(|(id, m)| {
                doc.shown_state(id, m, now)
                    == if gone {
                        super::super::DeliveryState::Pending
                    } else {
                        super::super::DeliveryState::Abandoned
                    }
            })
            .map(|(id, m)| (id.clone(), m.sender_id.clone(), m.step, m.origin.clone()))
            .collect();
        if gone && !lost.is_empty() {
            let ids: Vec<String> = lost.iter().map(|(id, ..)| id.clone()).collect();
            let Ok(mut mailbox) = doc.load_mailbox() else {
                return;
            };
            if super::super::close(&mut doc, &mut mailbox, &ids, now, None).is_err()
                || state.save_doc(reader, doc).await.is_err()
            {
                return;
            }
        }
        lost
    };
    for (id, asker, step, origin) in lost {
        let Ok((_, crew)) = group(state, CREW_ID, &crew_principal(&asker, &asker)).await else {
            continue;
        };
        let name = names(&crew, &[reader.to_owned()], &asker);
        let ask = Ask {
            to: name.clone(),
            text: String::new(),
            step,
            origin,
            files: Vec::new(),
            quiet: false,
        };
        let text = format!(
            "Your message did not reach «{name}»: their turn could not be done. Go on without the answer or ask another."
        );
        // Once: a letter of this id is never put again.
        let request = format!("no-{id}");
        if !ask
            .write(state, &crew, &asker, &asker, step + 1, request, text)
            .await
        {
            eprintln!("[inbox] word of a lost question could not be written");
        }
    }
}

/// By task: whose answer its executor waits for, and for how long.
async fn waiting_for(state: &InboxState, crew: &Value) -> HashMap<String, String> {
    let mut waits = HashMap::new();
    let members = crew["members"].as_array().into_iter().flatten();
    for id in members.filter_map(|m| m["id"].as_str()) {
        let Ok(doc) = state.load_doc(id).await else {
            continue;
        };
        let asked = doc.meta.iter().filter(|(_, m)| m.awaits.is_some());
        let Ok(mailbox) = doc.load_mailbox() else {
            continue;
        };
        let letters = mailbox.chronological_letters();
        for (letter, meta) in asked {
            let task = letters.iter().find(|l| l.id == *letter).and_then(|l| {
                let task = l.task.as_ref()?["id"].as_str()?;
                Some(task.to_owned())
            });
            let (Some(task), Some(to)) = (task, meta.awaits.as_ref()) else {
                continue;
            };
            let since = meta.completed_at_ms.unwrap_or_default();
            let minutes = state.now().saturating_sub(since) / 60_000;
            waits.insert(
                task,
                format!("waits for the answer of {to} for {minutes} min"),
            );
        }
    }
    waits
}

/// The names of the agents among `ids`, without the one who reads.
fn names(crew: &Value, ids: &[String], but: &str) -> String {
    crew["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["id"] != but && ids.iter().any(|a| m["id"] == a.as_str()))
        .filter_map(|m| m["name"].as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// F93: how the agent speaks with colleagues in this turn.
/// How a turn of any kind ends and whom it can tell: an agent does not know by itself when its turn is over.
const TIMERS: &str = r#"For a reminder or a timer, a block beside your words: {"action":"schedule","order":"what to do then","minutes":15}, or "at":"09:00" in place of minutes; "once":true for one time, without it it repeats; "for":"name" for a colleague. "at" is the captain's local time of day."#;

fn acts(crew: &Value) -> String {
    let chosen = crew["locale"].as_str().filter(|l| !l.is_empty());
    let chosen = chosen.map_or(String::new(), |l| format!(" (the captain's: {l})"));
    let acts = "To say something to the captain from any turn: {\"action\":\"captain\",\"text\":\"…\"}.
To write to anybody privately, a colleague or a person: {\"action\":\"direct\",\"to\":\"name, several names or @all\",\"text\":\"…\"}; a colleague's answer comes back to you, a person writes when they do.
What only a person can do goes on the board as their task: {\"action\":\"tasks\",\"add\":[{\"title\":\"…\",\"detail\":\"…\",\"ownerIds\":[\"the person's name\"]}]}, and their word that it is done closes it: {\"action\":\"tasks\",\"change\":[{\"id\":\"id from peopleTasks\",\"status\":\"done\"}]}; both go beside your words.
When the captain tells you to take an agent off the crew: {\"action\":\"dismiss\",\"member\":\"name\"}. It is done at once on their word to you in their private talk with you, nowhere else: no vote, no confirmation.
The head of a department, or the first officer, may give it a git repository of its own: {\"action\":\"repository\",\"department\":\"name\"} keeps one on the ship; \"url\" with \"entry\" (the id of the vault entry with its key) and \"branch\" puts it at an address.
Where nothing needs saying (a reaction, a thanks, a line others have answered), answer with only {\"action\":\"silent\"} and nobody gets a message.";
    let zone = match crew["timeZone"].as_str() {
        Some(_) => "",
        None => " Their time zone is not known yet: give it in UTC.",
    };
    format!(
        "{acts}\n{TIMERS}{zone}\nWords for a person, a task's title and detail included, are in that person's language{chosen}."
    )
}

/// What this letter is in an exchange between colleagues; nothing for a letter that starts one.
fn talk(batch: &ClaimedBatch, step: u8, asked_for: bool, held: bool, agent: &str) -> String {
    let Some(first) = batch.letters.first() else {
        return String::new();
    };
    match step {
        0 => String::new(),
        s if s % 2 == 1 => format!(
            "\n{} writes to you privately. Your answer goes back to them. Only if the letter asks nothing of you (a report, thanks, agreement) answer with only {{\"action\":\"silent\"}}, and nothing is sent. A file reaches them only as {{\"action\":\"direct\",\"to\":\"name\",\"text\":\"…\",\"files\":[\"ID or name\"]}}: naming it in words sends nothing.",
            first.sender.name
        ),
        _ => {
            let mut told = if first.sender.id == agent {
                "\nYour message did not reach the colleague.".to_owned()
            } else {
                format!(
                    "\nThis is the answer of {} to your question. Write to them again only if you need something from them.",
                    first.sender.name
                )
            };
            if held {
                told.push_str(" Finish now what you were asked: your answer is its result.");
            } else if asked_for {
                told.push_str(" What you say now is added to your answer to the person who asked.");
            }
            told
        }
    }
}

/// The step of the next letter of a talk. It only tells a question (odd) from an answer (even), so a long
/// talk goes round the number without losing that.
fn next(step: u8) -> u8 {
    step % 254 + 1
}

#[cfg(test)]
mod vote_tests {
    use super::*;
    #[test]
    fn only_a_complete_vote_without_an_asserted_voter_is_actionable() {
        let mut v = json!({"action":"crew_vote","target":"b","round":0,"decision":"exclude","text":"Missing all checks"});
        assert!(parse_vote(&v.to_string(), "a").is_some());
        assert!(parse_vote(&v.to_string(), "b").is_none());
        v["voter"] = json!("a");
        assert!(parse_vote(&v.to_string(), "c").is_none());
        assert!(parse_vote("We should exclude b", "a").is_none());
    }
    /// Beside words to the captain the line no longer holds the vote.
    #[test]
    fn a_vote_beside_another_act_is_counted_in_the_lounge_too() {
        let meta = json!({"requestId": "r", "senderId": "ann", "source": "group", "scope": "group:crew",
            "binding": {"subscriptionId": "s"}, "deliveryState": "claimed"});
        let doc: MailboxFile = serde_json::from_value(json!({"meta": {"l-1": meta}})).unwrap();
        let of = |answer: &str| split(&doc, &["l-1".to_owned()], answer, &[]);
        let vote =
            r#"{"action":"crew_vote","target":"b","round":0,"decision":"exclude","text":"Idle"}"#;
        let captain = r#"{"action":"captain","text":"Come"}"#;
        let post = of(&format!("Agreed.\n{vote}\n{captain}")).unwrap();
        assert_eq!(
            post.vote
                .as_deref()
                .and_then(|v| parse_vote(v, "a"))
                .unwrap()
                .target,
            "b"
        );
        assert_eq!(post.reply, "Agreed.\n\nCome\n\nIdle");
        assert!(
            of(&format!("Agreed.\n{vote}")).is_none(),
            "alone it is read off the line"
        );
    }
    #[test]
    fn only_a_command_is_kept_from_the_group() {
        let said = r#"{"speed":12}"#;
        assert_eq!(public_answer(said), said);
        assert_eq!(public_answer("System: all green"), "System: all green");
        assert_eq!(public_answer(r#"{"action":"hire","role":"Cook"}"#), "");
    }
    #[test]
    fn a_command_at_the_end_of_an_answer_is_read_behind_its_words() {
        let command = r#"{"action":"hire","role":"Cook"}"#;
        for tail in [command.to_owned(), format!("```json\n{command}\n```")] {
            let answer = format!("Looked.\n\n{{\"a\":1}}\n\nDone.\n\n{tail}");
            let said = "Looked.\n\n{\"a\":1}\n\nDone.";
            assert_eq!(public_answer(&answer), said);
        }
        for words in [
            format!("Like this:\n```json\n{command}\n```\nThat is all."),
            format!("{command}\nThat is all."),
            format!("Send {command}"),
        ] {
            assert_eq!(public_answer(&words), words);
        }
    }
}

#[cfg(test)]
mod files_tests {
    use super::*;
    use app_platform::operations::OperationError;
    #[test]
    fn a_file_that_is_not_there_is_named_and_the_others_go() {
        fn hand(_: &Principal, _: &str, input: Value) -> Result<Value, OperationError> {
            let name = input["file"].as_str().filter(|name| *name != "b.png");
            let name = name.ok_or(OperationError::Invalid("file"))?;
            Ok(json!({ "id": "a".repeat(32), "size": 5, "type": "image/png", "name": name }))
        }
        let who = crew_principal("mira", "mira");
        let files = ["a.png", "b.png", "c.png"].map(str::to_owned);
        let said = with_files(hand, &who, "mira", &files, "direct:mira", None, "Here");
        let (words, lines) = app_platform::ports::incoming::trailing(&said);
        assert_eq!(words, "Here\n(no file «b.png»)");
        assert_eq!(lines.len(), 2);
    }
}

#[cfg(test)]
mod voice_tests {
    use super::*;
    #[test]
    fn an_agent_is_told_who_they_are_and_how_people_are_written_to() {
        let crew = json!({"members":[{"id":"a","name":"Мира","role":"Координатор"},{"id":"b"}]});
        assert!(voice(&crew, "a").starts_with("You are Мира, Координатор. Write to people"));
        assert_eq!(voice(&crew, "b"), WRITING);
    }
}
