//! READ (F08/F54): what a person has read of their own conversations, kept on the server.
//!
//! - A cursor per person and conversation (`inbox/readers/<person>.json`): the id of the last answer of
//!   the agent (in a group, of the last line) the person was shown in the open conversation. Only
//!   `POST /read-through` moves it, and only forward; the card, the history, the agent's queue
//!   and other chats never do.
//! - `GET /summary`: everything unread of the person in one answer, counted by agent, and the latest answer to show: the
//!   newest by time that the person has not written after, with the text of its history line.
//! - Order is the order of the dialogue: an answer stands after the letters it answers.
//! - An old mailbox has no cursors. What the person answered before this code first ran (the epoch,
//!   `inbox/read-epoch.json`) counts as read; a question they never answered stays unread.
//! - Groups are counted by the same cursors (`groups::unread`). What was said in them before they were first
//!   counted here (`inbox/read-epoch-groups.json`) is read.
use super::*;
use app_core::access::Principal;
use app_platform::documents::{CrewSnapshot, agent_owner};
use axum::extract::rejection::JsonRejection;

const INDEX: &str = "inbox/index.json";
const EPOCH: &str = "inbox/read-epoch.json";
const GROUP_EPOCH: &str = "inbox/read-epoch-groups.json";

pub(super) fn routes() -> Router<InboxState> {
    Router::new()
        .route("/read-through", post(read_through))
        .route("/summary", get(summary))
        .route("/writing", get(writing))
        .route("/{recipient}/recent", get(recent))
}

/// Which agents are at a letter of the person's own talk right now: the summary's `writing` alone, for a
/// messenger that asks every few seconds.
async fn writing(
    State(state): State<InboxState>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, Failure> {
    let person = signed_in(access)?;
    let (own, now) = (format!("direct:{}", person.id), state.now());
    let mut writing = Vec::new();
    for agent in recipients(&state).await? {
        if may_reach(&state, &person, &agent).await
            && state.load_doc(&agent).await?.writing(&own, now)
        {
            writing.push(agent);
        }
    }
    Ok(Json(json!({ "writing": writing })))
}

/// The person's own talk with the agent, and the box it was read from.
async fn dialogue(
    state: &InboxState,
    access: Option<Extension<Access>>,
    recipient: &str,
) -> Result<(MailboxFile, Vec<ConversationTurn>), Failure> {
    let user = signed_in(access)?;
    if !valid_agent_id(recipient) || (state.excluded)(&user.id) || (state.excluded)(recipient) {
        return Err(not_member());
    }
    let scope = format!("direct:{}", user.id);
    let _guard = state.locks.lock(recipient).await?;
    let doc = state.load_doc(recipient).await?;
    let mailbox = doc.load_mailbox()?;
    let turns = doc.direct_talk_by_time(&mailbox, Some(&user.id), Some(&scope));
    Ok((doc, turns))
}

/// The newest turns of that talk, for a messenger: what fits into one answer of its port, so a long
/// talk never turns into a refusal.
async fn recent(
    State(state): State<InboxState>,
    access: Option<Extension<Access>>,
    Path(recipient): Path<String>,
) -> Result<Json<Vec<ConversationTurn>>, Failure> {
    const TURNS: usize = 40;
    const BYTES: usize = 256 * 1024;
    let (doc, mut turns) = dialogue(&state, access, &recipient).await?;
    let locale = (state.seats)().and_then(|crew| crew.locale);
    for turn in &mut turns {
        turn.text = shortened(&turn.text).to_owned();
        if turn.role == "assistant" {
            let meta = doc.meta.get(&turn.letter_id);
            turn.text = with_plan(&turn.text, meta, locale.as_deref());
        }
    }
    let mut size = 0;
    let newest = turns.iter().rev().take(TURNS);
    let kept = newest
        .take_while(|turn| {
            size += serde_json::to_vec(turn).map_or(BYTES, |v| v.len());
            size <= BYTES
        })
        .count();
    turns.drain(..turns.len() - kept);
    Ok(Json(turns))
}

/// An answer as a messenger gets it: under the words the plan in short, its goal, its sub-goals with their
/// number of tasks and its roles, so nobody says yes to what they have not seen; the whole stands on the card.
pub(super) fn with_plan(text: &str, meta: Option<&LetterMeta>, locale: Option<&str>) -> String {
    let plan = meta.and_then(LetterMeta::shown_plan);
    let Some(plan) = plan.and_then(|block| serde_json::from_str::<Value>(block).ok()) else {
        return text.to_owned();
    };
    let word = |english: &str, values: &[&str]| {
        let locale = locale.unwrap_or_default();
        app_platform::words::said_from(super::port::SAID, english, locale, values)
    };
    let of = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().trim().to_owned();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut parts = vec![text.to_owned()];
    // A plan shown without words is told by its title already.
    let title = of(&plan, "title");
    if text.trim() != title {
        parts.push(format!("\n{title}"));
    }
    parts.push(of(&plan, "result"));
    let mut roles: Vec<String> = Vec::new();
    for (at, branch) in list(&plan["branches"]).iter().enumerate() {
        let tasks = list(&branch["tasks"]);
        let gap = if at == 0 { "\n" } else { "" };
        let count = word("tasks: {}", &[&tasks.len().to_string()]);
        parts.push(format!(
            "{gap}{:02} {} · {count}",
            at + 1,
            of(branch, "title")
        ));
        for role in tasks.iter().map(|task| of(task, "role")) {
            if !role.is_empty() && !roles.contains(&role) {
                roles.push(role);
            }
        }
    }
    if !roles.is_empty() {
        parts.push(word("Roles: {}", &[&roles.join(", ")]));
    }
    if meta.is_some_and(|meta| !meta.plan_started) {
        parts.push(word("To start, answer yes.", &[]));
    }
    parts.retain(|part| !part.is_empty());
    parts.join("\n")
}

/// How long a letter waits for a busy agent before that is told.
const BUSY_TOLD_MS: u64 = 15_000;

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Readers {
    #[serde(default)]
    conversations: BTreeMap<String, Cursor>,
    /// The answer whose plan an earlier version closed here, by conversation; now the box marks it
    /// (`plan_started`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    closed: BTreeMap<String, String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cursor {
    through: String,
    position: usize,
    at_ms: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    recipients: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Epoch {
    since_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadThroughBody {
    conversation: String,
    through: String,
}

/// An answer of the agent in the person's dialogue.
struct Answer {
    id: String,
    /// The position of the last letter it answers, or of one an earlier line stands after.
    position: usize,
    body: String,
    at_ms: u64,
    plan: Option<String>,
}

/// The answer the bridge shows: the newest one by time among the person's conversations.
struct Latest {
    at_ms: u64,
    agent: String,
    id: String,
    body: String,
    unread: bool,
}

/// The person's dialogue with one agent, as the bridge shows it.
struct Dialogue {
    /// In the order they are shown, by time: an answer's place here says what was read before it.
    answers: Vec<Answer>,
    /// The position of the person's last letter, in any state.
    last_own: Option<usize>,
    /// The position of the person's last letter written before the epoch.
    own_before_epoch: Option<usize>,
}

impl Dialogue {
    fn of(doc: &MailboxFile, mailbox: &Mailbox, person: &str, epoch_ms: u64) -> Self {
        let scope = format!("direct:{person}");
        let mut answers = Vec::new();
        let mut asked: Option<usize> = None;
        for turn in doc.direct_talk_by_time(mailbox, Some(person), Some(&scope)) {
            let Some(at) = mailbox.order_index(&turn.letter_id) else {
                continue;
            };
            if turn.role != "assistant" {
                asked = asked.max(Some(at));
                continue;
            }
            let before = answers.last().map_or(0, |a: &Answer| a.position);
            let position = asked.take().map_or(at, |asked| asked.max(at)).max(before);
            let meta = doc.meta.get(&turn.letter_id);
            let at_ms = meta.and_then(|m| m.completed_at_ms);
            answers.push(Answer {
                plan: meta.and_then(|m| m.shown_plan().cloned()),
                // The text of the history line itself: the host cleans it and shows its beginning.
                body: turn.text,
                id: turn.letter_id,
                position,
                at_ms: at_ms.unwrap_or(0),
            });
        }
        let mut last_own = None;
        let mut own_before_epoch = None;
        for letter in mailbox.chronological_letters() {
            let own = doc
                .meta
                .get(&letter.id)
                .is_some_and(|m| m.scope == scope && !m.unsaid())
                && letter.sender.kind == "person"
                && letter.sender.id == person;
            let Some(at) = own.then(|| mailbox.order_index(&letter.id)).flatten() else {
                continue;
            };
            last_own = last_own.max(Some(at));
            if received_ms(&letter.received_at).is_none_or(|ms| ms < epoch_ms) {
                own_before_epoch = own_before_epoch.max(Some(at));
            }
        }
        Self {
            answers,
            last_own,
            own_before_epoch,
        }
    }

    fn is_empty(&self) -> bool {
        self.answers.is_empty() && self.last_own.is_none()
    }

    /// The place of the answer read last, found by its id; old letters leave the box, and one that is no
    /// answer any more counts for what stands before its position.
    fn seen(&self, cursor: Option<&Cursor>, mailbox: &Mailbox) -> Option<usize> {
        let through = &cursor?.through;
        self.place(through).or_else(|| {
            let at = mailbox.order_index(through)?;
            self.answers.iter().rposition(|a| a.position <= at)
        })
    }

    fn place(&self, id: &str) -> Option<usize> {
        self.answers.iter().position(|a| a.id == id)
    }

    fn unread(&self, place: usize, seen: Option<usize>) -> bool {
        let shown = seen.is_some_and(|seen| place <= seen);
        let answered_before_epoch = self
            .own_before_epoch
            .is_some_and(|own| own > self.answers[place].position);
        !shown && !answered_before_epoch
    }

    fn unread_count(&self, seen: Option<usize>) -> usize {
        let places = 0..self.answers.len();
        places.filter(|place| self.unread(*place, seen)).count()
    }

    /// The last answer, when the person has not written after it.
    fn waiting(&self) -> Option<&Answer> {
        let last = self.answers.last()?;
        self.last_own
            .is_none_or(|own| own <= last.position)
            .then_some(last)
    }
}

async fn read_through(
    State(state): State<InboxState>,
    access: Option<Extension<Access>>,
    body: Result<Json<ReadThroughBody>, JsonRejection>,
) -> Result<Json<Value>, Failure> {
    let person = reader(&state, access)?.ok_or_else(not_member)?;
    let Json(body) =
        body.map_err(|_| refusal(StatusCode::BAD_REQUEST, "bad_request", "Invalid request."))?;
    if let Some(group) = body.conversation.strip_prefix(groups::SCOPE_PREFIX) {
        let since = epoch(&state, GROUP_EPOCH, state.now()).await?;
        let (number, shown) = groups::shown(&state, &person, group, &body.through, since).await?;
        let cursor = keep(&state, &person, &body, number, |c| Some(c.position)).await?;
        return Ok(Json(json!({
            "conversation": body.conversation,
            "through": cursor.through,
            "unread": shown.unread(&state, cursor.position),
        })));
    }
    let agent = body
        .conversation
        .strip_prefix("direct:")
        .filter(|agent: &&str| valid_agent_id(agent) && !(state.excluded)(agent))
        .ok_or_else(unknown_conversation)?;
    if !may_reach(&state, &person, agent).await {
        return Err(not_member());
    }
    let epoch_ms = epoch(&state, EPOCH, now_ms()).await?;
    let doc = state.load_doc(agent).await?;
    let mailbox = doc.load_mailbox()?;
    let dialogue = Dialogue::of(&doc, &mailbox, &person.id, epoch_ms);
    if dialogue.is_empty() {
        return Err(unknown_conversation());
    }
    let shown = dialogue.place(&body.through).ok_or_else(|| {
        refusal(
            StatusCode::BAD_REQUEST,
            "bad_through",
            "No such line was shown in this conversation",
        )
    })?;

    let stands = |cursor: &Cursor| dialogue.seen(Some(cursor), &mailbox);
    let cursor = keep(&state, &person, &body, shown, stands).await?;
    Ok(Json(json!({
        "conversation": body.conversation,
        "through": cursor.through,
        "unread": dialogue.unread_count(dialogue.seen(Some(&cursor), &mailbox)),
    })))
}

/// Moves the person's cursor of a conversation to the line they were shown, never backwards. `stands` tells
/// where the kept cursor is now.
async fn keep(
    state: &InboxState,
    person: &Principal,
    body: &ReadThroughBody,
    position: usize,
    stands: impl Fn(&Cursor) -> Option<usize>,
) -> Result<Cursor, Failure> {
    let key = readers_path(&person.id);
    let _guard = state.locks.lock(&format!("reader:{key}")).await?;
    let mut readers: Readers = read_json(state, &key).await?.unwrap_or_default();
    let new = || Cursor {
        through: body.through.clone(),
        position,
        at_ms: now_ms(),
    };
    let cursor = readers
        .conversations
        .entry(body.conversation.clone())
        .or_insert_with(new);
    if stands(cursor).is_none_or(|seen| position > seen) {
        *cursor = new();
    }
    let cursor = cursor.clone();
    write_json(state, &key, &readers).await?;
    Ok(cursor)
}

/// When the last started plan of this talk was shown: it and the ones before it are closed. `kept` names
/// what an earlier version closed in the person's readers file.
fn started_until<'a>(
    doc: &MailboxFile,
    scope: &str,
    kept: impl Iterator<Item = &'a String>,
) -> Option<u64> {
    doc.meta
        .values()
        .filter(|m| m.scope == scope && m.plan_started)
        .chain(kept.filter_map(|id| doc.meta.get(id)))
        .filter_map(|m| m.completed_at_ms)
        .max()
}

/// The last plan shown in this talk: `Some(None)` when it is started already.
pub(super) async fn plan_open(
    state: &InboxState,
    doc: &MailboxFile,
    scope: &str,
) -> Result<Option<Option<(String, String)>>, Failure> {
    let Some(person) = scope.strip_prefix("direct:") else {
        return Ok(None);
    };
    let readers: Readers = read_json(state, &readers_path(person))
        .await?
        .unwrap_or_default();
    let shown = doc
        .meta
        .iter()
        .filter(|(_, m)| m.scope == scope)
        .filter_map(|(id, m)| Some((m.completed_at_ms?, id, m.shown_plan()?)))
        .max();
    // What was kept beside the box is named by conversation: any of it that is here.
    let closed = started_until(doc, scope, readers.closed.values());
    Ok(shown.map(|(at, id, block)| {
        closed
            .is_none_or(|closed| at > closed)
            .then(|| (id.clone(), block.clone()))
    }))
}

async fn summary(
    State(state): State<InboxState>,
    access: Option<Extension<Access>>,
) -> Result<Json<Value>, Failure> {
    let Some(person) = reader(&state, access)? else {
        return Ok(Json(json!({ "unreadBy": {} })));
    };
    let epoch_ms = epoch(&state, EPOCH, now_ms()).await?;
    let readers: Readers = read_json(&state, &readers_path(&person.id))
        .await?
        .unwrap_or_default();
    let recipients = recipients(&state).await?;
    let mut unread_by = serde_json::Map::new();
    let mut latest: Option<Latest> = None;
    let mut writing = Vec::new();
    // Why a letter of the person still waits for the agent: the code of the last failed turn.
    let mut why = serde_json::Map::new();
    let mut said = serde_json::Map::new();
    // The newest plan shown to the person, however many words were said after it.
    let mut plan: Option<(u64, String, String)> = None;
    let (own, now) = (format!("direct:{}", person.id), state.now());
    // Whom a person may write to: the page asks here and keeps no rule of its own.
    let mut reach = BTreeSet::new();
    for agent in &recipients {
        if !may_reach(&state, &person, agent).await {
            continue;
        }
        reach.insert(agent.clone());
        let doc = state.load_doc(agent).await?;
        if doc.writing(&own, now) {
            writing.push(agent);
        }
        let waits = |m: &&LetterMeta| m.scope == own && m.delivery_state == DeliveryState::Pending;
        // A box held by a letter of another conversation: the waiting one is not even tried.
        let elsewhere = doc.held_by(now).is_some_and(|scope| scope != own);
        if let Some(code) = doc.meta.values().filter(waits).find_map(|m| {
            // A busy agent is asked again every few seconds: a letter soon taken says nothing.
            let soon = m
                .received_ms
                .is_none_or(|at| now.saturating_sub(at) < BUSY_TOLD_MS);
            let code = m.error_code.as_deref();
            match soon {
                true => code.filter(|code| *code != "busy"),
                false => code.or(elsewhere.then_some("busy")),
            }
        }) {
            why.insert((*agent).clone(), json!(code));
        }
        let words = doc.meta.values().filter(waits);
        if let Some(words) = words.filter_map(|m| m.error_said.as_ref()).next() {
            said.insert((*agent).clone(), json!(words));
        }
        let mailbox = doc.load_mailbox()?;
        let dialogue = Dialogue::of(&doc, &mailbox, &person.id, epoch_ms);
        let cursor = readers.conversations.get(&format!("direct:{agent}"));
        let seen = dialogue.seen(cursor, &mailbox);
        let count = dialogue.unread_count(seen);
        if count > 0 {
            unread_by.insert((*agent).clone(), json!(count));
        }
        let kept = readers.closed.get(&format!("direct:{agent}"));
        let closed = started_until(&doc, &own, kept.into_iter()).unwrap_or(0);
        for answer in dialogue.answers.iter().filter(|a| a.at_ms > closed) {
            let newer = plan.as_ref().is_none_or(|p| answer.at_ms > p.0);
            if let (true, Some(block)) = (newer, &answer.plan) {
                plan = Some((answer.at_ms, answer.id.clone(), block.clone()));
            }
        }
        if let Some(answer) = dialogue.waiting() {
            let unread = dialogue
                .place(&answer.id)
                .is_some_and(|place| dialogue.unread(place, seen));
            if latest.as_ref().is_none_or(|best| answer.at_ms > best.at_ms) {
                latest = Some(Latest {
                    at_ms: answer.at_ms,
                    agent: agent.clone(),
                    id: answer.id.clone(),
                    body: answer.body.clone(),
                    unread,
                });
            }
        }
    }
    let since = epoch(&state, GROUP_EPOCH, state.now()).await?;
    let seen = |key: &str| readers.conversations.get(key).map_or(0, |c| c.position);
    // Without the rosters the groups have no marks for now; the agents keep theirs.
    let in_groups = groups::unread(&state, &person, since, seen).await;
    for (key, count) in in_groups.unwrap_or_default() {
        unread_by.insert(key, json!(count));
    }
    let mut out = json!({ "unreadBy": unread_by, "writing": writing });
    if !person.owner {
        // Their own agents are reached before the first letter opens a mailbox.
        if let Some(crew) = (state.seats)() {
            for id in crew.members.iter().filter_map(|m| m["id"].as_str()) {
                if !reach.contains(id) && may_reach(&state, &person, id).await {
                    reach.insert(id.to_owned());
                }
            }
        }
        out["reach"] = json!(reach);
    }
    if !why.is_empty() {
        out["why"] = why.into();
    }
    if !said.is_empty() {
        out["said"] = said.into();
    }
    if let Some((_, id, block)) = plan {
        out["plan"] = json!({ "id": id, "block": block });
    }
    if let Some(latest) = latest {
        out["latest"] = json!({
            "agentId": latest.agent,
            "id": latest.id,
            "body": latest.body,
            "unread": latest.unread,
        });
    }
    Ok(Json(out))
}

/// The signed-in person, or `None` when they are excluded. A sign-in gives the same rights from any address.
fn reader(
    state: &InboxState,
    access: Option<Extension<Access>>,
) -> Result<Option<Principal>, Failure> {
    let user = signed_in(access)?;
    Ok((!(state.excluded)(&user.id)).then_some(user))
}

fn signed_in(access: Option<Extension<Access>>) -> Result<Principal, Failure> {
    let Some(user) = access.and_then(|Extension(a)| a.user) else {
        return Err(refusal(
            StatusCode::UNAUTHORIZED,
            "sign_in",
            "Sign in to the project",
        ));
    };
    Ok(user)
}

/// Refuses a member who asks for an agent that is not theirs, or who left the crew.
pub(super) async fn own_talk(
    state: &InboxState,
    person: &Principal,
    agent: &str,
) -> Result<(), Failure> {
    if (state.excluded)(&person.id) || !may_reach(state, person, agent).await {
        return Err(not_member());
    }
    Ok(())
}

/// Who may talk with an agent directly: the captain with every agent, a person with their own and with one
/// that wrote to them.
pub(super) async fn may_reach(state: &InboxState, person: &Principal, agent: &str) -> bool {
    allows(state, person, agent).await.unwrap_or(false)
}

/// [`may_reach`], for one who has to tell a mailbox that cannot be read from a no.
pub(super) async fn allows(
    state: &InboxState,
    person: &Principal,
    agent: &str,
) -> Result<bool, Failure> {
    if !valid_agent_id(agent) || (state.excluded)(agent) {
        return Ok(false);
    }
    let own = |crew: CrewSnapshot| {
        agent_owner(&crew.members, &crew.subscriptions, agent) == Some(person.id.as_str())
    };
    Ok(person.owner || (state.seats)().is_some_and(own) || wrote(state, agent, &person.id).await?)
}

/// The agent said something to this person on its own (`tell`): that line stands in their own talk.
pub(super) async fn wrote(state: &InboxState, agent: &str, person: &str) -> Result<bool, Failure> {
    let scope = format!("direct:{person}");
    // Only looked at: asking about an agent opens it no mailbox.
    let doc = state.read_doc(agent).await?;
    let mut lines = doc.meta.values();
    Ok(lines.any(|m| m.scope == scope && m.delivery_kind == DeliveryKind::Opening))
}

/// The durable mailbox index is shared by unread summaries and the worker's startup scan.
pub(super) async fn recipients(state: &InboxState) -> Result<Vec<String>, Failure> {
    Ok(read_json::<Index>(state, INDEX)
        .await?
        .unwrap_or_default()
        .recipients)
}

/// Remembers that `recipient` has a mailbox, so the summary finds it without listing files.
pub(super) async fn index(state: &InboxState, recipient: &str) -> Result<(), Failure> {
    if state
        .indexed
        .lock()
        .is_ok_and(|known| known.contains(recipient))
    {
        return Ok(());
    }
    let _guard = state.locks.lock("index:").await?;
    let mut index: Index = read_json(state, INDEX).await?.unwrap_or_default();
    if !index.recipients.iter().any(|r| r == recipient) {
        index.recipients.push(recipient.to_owned());
        write_json(state, INDEX, &index).await?;
    }
    if let Ok(mut known) = state.indexed.lock() {
        known.insert(recipient.to_owned());
    }
    Ok(())
}

/// The moment a way of counting first ran here, kept once in `file`.
async fn epoch(state: &InboxState, file: &str, now: u64) -> Result<u64, Failure> {
    if let Some(epoch) = read_json::<Epoch>(state, file).await? {
        return Ok(epoch.since_ms);
    }
    let _guard = state.locks.lock("epoch:").await?;
    if let Some(epoch) = read_json::<Epoch>(state, file).await? {
        return Ok(epoch.since_ms);
    }
    let since_ms = now;
    write_json(state, file, &Epoch { since_ms }).await?;
    Ok(since_ms)
}

fn readers_path(person: &str) -> String {
    format!("inbox/readers/{}.json", URL_SAFE_NO_PAD.encode(person))
}

async fn read_json<T: serde::de::DeserializeOwned + Send + 'static>(
    state: &InboxState,
    rel: &str,
) -> Result<Option<T>, Failure> {
    let store = state.store.clone();
    let rel = rel.to_owned();
    tokio::task::spawn_blocking(move || store.read_json::<T>(&rel))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| {
            fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not read the read marks",
            )
        })
}

async fn write_json(state: &InboxState, rel: &str, value: &impl Serialize) -> Result<(), Failure> {
    let value = serde_json::to_value(value).map_err(|_| {
        fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not save the read marks",
        )
    })?;
    let store = state.store.clone();
    let rel = rel.to_owned();
    tokio::task::spawn_blocking(move || store.write_json(&rel, &value))
        .await
        .map_err(|e| StoreError::Io(std::io::Error::other(e)))
        .and_then(|result| result)
        .map_err(map_store_error)
}

/// Milliseconds of a mailbox time; `None` when it is not one.
pub(super) fn received_ms(at: &str) -> Option<u64> {
    let at = chrono::DateTime::parse_from_rfc3339(at).ok()?;
    u64::try_from(at.timestamp_millis()).ok()
}

fn refusal(status: StatusCode, code: &str, message: &str) -> Failure {
    fail_code(status, code, message, Value::Null)
}

fn not_member() -> Failure {
    refusal(
        StatusCode::FORBIDDEN,
        "not_member",
        "You have no access to this conversation.",
    )
}

fn unknown_conversation() -> Failure {
    refusal(
        StatusCode::NOT_FOUND,
        "unknown_conversation",
        "There is no such conversation",
    )
}

#[cfg(test)]
#[path = "../tests/read_tests.rs"]
pub(super) mod tests;
