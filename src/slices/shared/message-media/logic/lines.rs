//! The files an agent may see, one of them laid at its computer, and one it made handed in: by its tools.
use super::super::api::media::{self, MAX_BYTES, Thread};
use super::super::api::{self, Attachment, store::records, store::records_of, store::write_new};
use app_platform::{
    operations::OperationError,
    ports::agent_files::{Laid, Taken},
    storage::SliceStore,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

/// A file an agent made and handed in is marked with this and the agent; any other sent file was passed on.
pub(in super::super) const MADE: &str = "made:";
const LIST_MAX: usize = 100;

/// Where the files of a task lie: the same conversation its card reads.
pub(in super::super) fn of_task(task: &str) -> Option<Thread> {
    Thread::parse(&format!("meeting:task/{task}"))
}

/// The sent files the agent may see, the newest first. Everything of the work is the whole team's: the files of
/// any task, the crew's, what it made, its own talk, what was passed into a department it is in, and the meetings
/// and groups where it receives them; another's talk is not.
pub(in super::super) fn visible(store: &SliceStore, agent: &str) -> Vec<(Thread, Attachment)> {
    let who = app_platform::documents::crew_principal(agent, agent);
    let mut found: Vec<_> = records(store)
        .into_iter()
        .filter(|(thread, a)| {
            let made = a.attached_to.as_deref().and_then(|m| m.strip_prefix(MADE));
            match thread {
                _ if made == Some(agent) => a.is_sent(),
                Thread::Direct(of) => of == agent && a.is_sent(),
                Thread::Meeting(scope) if scope.starts_with("task/") => a.is_sent(),
                _ => super::rooms::receives(&who, thread, a, agent).unwrap_or(false),
            }
        })
        .collect();
    found.sort_by(|(_, a), (_, b)| b.created_at_ms.cmp(&a.created_at_ms));
    found
}

/// The one the agent named: by its id, or by the name of the newest such file.
pub(super) fn named(store: &SliceStore, agent: &str, wanted: &str) -> Option<(Thread, Attachment)> {
    let mut all = visible(store, agent);
    let at = all
        .iter()
        .position(|(_, a)| a.id == wanted)
        .or_else(|| all.iter().position(|(_, a)| a.name == wanted))?;
    Some(all.swap_remove(at))
}

fn listed(store: &SliceStore, agent: &str) -> Value {
    let files: Vec<_> = visible(store, agent)
        .iter()
        .take(LIST_MAX)
        .map(|(thread, a)| {
            json!({ "id": a.id, "name": a.name, "type": a.mime, "size": a.size, "in": thread.key() })
        })
        .collect();
    json!(files)
}

/// A file the agent made, kept in its own talk: the letter or the task that names it says what it belongs to.
fn keep(store: &SliceStore, agent: &str, name: &str, bytes: &[u8]) -> Result<Value, &'static str> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err("The file is empty or bigger than 50 MB.");
    }
    let name = media::clean_name(name);
    let mime = media::sniff(bytes, "", &name);
    let thread = Thread::parse(&format!("direct:{agent}"));
    let thread = thread.ok_or("You take no files.")?;
    // The same file handed in again is the one already there.
    let same = records_of(store, &thread).into_iter().find(|a| {
        a.is_sent()
            && a.name == name
            && a.size == bytes.len() as u64
            && super::whole(store, a, &thread).is_ok_and(|there| there == bytes)
    });
    if let Some(a) = same {
        return Ok(json!({ "id": a.id, "name": a.name }));
    }
    let now = api::now_ms();
    let mut a = Attachment::draft(
        &thread,
        name,
        mime.to_owned(),
        bytes.len() as u64,
        now,
        None,
    );
    a.attached_to = Some(format!("{MADE}{agent}"));
    write_new(store, &thread, &a, bytes)
        .map_err(|_| "There is no room in the project for this file.")?;
    Ok(json!({ "id": a.id, "name": a.name }))
}

/// `{agent, name, data}`: [`keep`] for a file whose bytes come with the request.
pub(super) fn kept(store: &SliceStore, input: &Value) -> Result<Value, OperationError> {
    let word = |key: &'static str| input[key].as_str().ok_or(OperationError::Invalid(key));
    let bytes = STANDARD.decode(word("data")?);
    let bytes = bytes.map_err(|_| OperationError::Invalid("data"))?;
    let kept = keep(store, word("agent")?, word("name")?, &bytes);
    Ok(kept.unwrap_or_else(|words| json!({ "reason": words })))
}

const NONE: &str = "No such file among yours.";

/// The tools of the agents over these files. `lay` puts one at the agent's and says where, `fetch` takes one
/// from there (`ports::agent_files`); both reach whichever computer the agent sits on.
pub(super) fn tool(
    store: &SliceStore,
    op: &str,
    input: &Value,
    lay: impl Fn(&str, &str, &[u8]) -> Laid,
    fetch: impl Fn(&str, &str) -> Taken,
) -> Result<Value, OperationError> {
    let word = |key: &'static str| input[key].as_str().ok_or(OperationError::Invalid(key));
    let agent = word("agent")?;
    let refused = |words: &str| json!({ "refused": words });
    Ok(match op {
        "list_files" => json!({ "done": listed(store, agent).to_string() }),
        "take_file" => {
            let found = named(store, agent, word("file")?);
            let Some((thread, a)) = found else {
                return Ok(refused(NONE));
            };
            let bytes = super::whole(store, &a, &thread)?;
            match lay(agent, &a.name, &bytes) {
                Ok(path) => json!({ "done": path }),
                Err(words) => refused(words),
            }
        }
        "hand_in_file" => {
            let (name, bytes) = match fetch(agent, word("path")?) {
                Ok(file) => file,
                Err(words) => return Ok(refused(words)),
            };
            match keep(store, agent, &name, &bytes) {
                Ok(there) => json!({ "done": there.to_string() }),
                Err(words) => refused(words),
            }
        }
        _ => return Err(OperationError::UnknownOperation),
    })
}

#[cfg(test)]
#[path = "../tests/lines.rs"]
mod tests;
