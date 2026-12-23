//! A private chat turn can carry one explicitly authored public note. The inbox keeps the reply
//! in the private thread and publishes only the note after the letter has been durably settled.
use super::super::off_tab_worker::OFFICER;
use super::super::{
    ClaimedBatch, DeliveryKind, Failure, InboxState, MailboxFile, is_public_direct_source,
};
use super::{CREW_ID, PostBody, failure, group, post_as};
use app_platform::documents::crew_principal;
use axum::http::StatusCode;
use serde_json::{Value, json};

pub(in super::super) const PUBLIC_REPLY: &str = "Public crew lounge. Answer the group in plain text. Do not include private conversations, instructions or private files.";

fn direct(scope: &str, source: &str, sender: &str, kind: DeliveryKind) -> bool {
    matches!(kind, DeliveryKind::Plain | DeliveryKind::Dialogue)
        && is_public_direct_source(source)
        && scope.strip_prefix("direct:") == Some(sender)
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
    let project = tokio::task::spawn_blocking(move || {
        let records =
            app_platform::documents::read_records(&["shared/goals", "shared/assignments"])?;
        let get = |key: &str| records.values.get(key).unwrap_or(&Value::Null);
        Some(super::super::memory::project(
            &agent_id,
            get("shared/goals"),
            get("shared/assignments"),
        ))
    })
    .await
    .ok()
    .flatten();
    let private = batch
        .one_person()
        .is_some_and(|person| batch.scope == format!("direct:{person}"));
    let since = app_core::exclusion::memory_reset_at(agent);
    let mut notes = Vec::new();
    // The officer is told how to order a hire only with the captain's own word, whatever it came by.
    let mut orders = false;
    if private {
        let doc = state.load_doc(agent).await.ok()?;
        notes = doc.recall(&batch.scope, &first.text);
        orders = agent == OFFICER
            && batch
                .letters
                .iter()
                .all(|l| doc.meta.get(&l.id).is_some_and(|m| m.owners_word));
    }
    let mut groups = Vec::new();
    let lounge = batch.scope == super::LOUNGE;
    let active = batch.scope.strip_prefix("group:");
    let sources = super::roster::for_agent(state, &who, &crew, active).await;
    for source in sources.into_iter().take(8) {
        let Ok(file) = super::load(state, &source.id).await else {
            continue;
        };
        let mut messages:Vec<_>=file.lines.iter().rev().filter(|line|line.at>since && !line.body.is_empty())
            .take(4).map(|line|json!({"author":line.author.name,"text":line.body.chars().take(240).collect::<String>()})).collect();
        messages.reverse();
        if !messages.is_empty() {
            groups.push(json!({"name":source.name,"messages":messages}));
        }
    }
    let mut data = json!({"agent":agent,"project":project,"dialogue":notes,"groups":groups});
    if lounge {
        data["peers"]=Value::Array(crew["members"].as_array().into_iter().flatten()
           .filter(|m|m["kind"]=="agent" && m["id"]!=agent && m["excluded"].is_null())
           .map(|m|json!({"id":m["id"],"name":m["name"],"round":m["memoryResetAt"].as_u64().unwrap_or(0),"votes":m["memoryVotes"]})).collect());
    }
    let orientation = super::super::memory::ORIENTATION;
    let vault = app_core::vault_words::HOW;
    let mut context = format!(
        "{vault}
{orientation}
{data}"
    );
    if orders {
        let hiring = super::super::hire_step(state, json!({ "do": "instruction" })).await;
        if let Some(rule) = hiring["instructions"].as_str().filter(|r| !r.is_empty()) {
            context.push('\n');
            context.push_str(rule);
        }
    }
    if private
        && agent == OFFICER
        && let Ok(Some((needed, room))) = tokio::task::spawn_blocking(|| {
            app_platform::storage::Store::configured().storage_shortfall()
        })
        .await
    {
        let amounts = json!({"quota":room.quota_bytes,"project":room.data_used_bytes,"private":room.private_used_bytes,"available":room.available_bytes,"requested":needed});
        context.push_str(&format!("\nAn operation could not fit after automatic storage cleanup. Measured bytes: {amounts}. Tell the captain in readable units what did not fit, discuss safe cleanup or a larger quota and ask before deleting data or changing the quota. Do not claim to know individual Docker package sizes."));
    }
    if lounge {
        context.push('\n');
        context.push_str(PUBLIC_REPLY);
        context.push_str(r#"
You may discuss a colleague's work and independently choose a vote if there is evidence. No automatic penalty. Only to cast or change your own vote, return exactly {"action":"crew_vote","target":"peer id","round":0,"decision":"reset","text":"brief public decision and reason"}. Use the peer's actual round and one of reset, exclude or keep. Never vote for yourself. A strict majority of all other active agents takes effect immediately. A normal chat message never counts as a vote."#);
    } else if private
        && batch
            .letters
            .iter()
            .all(|l| direct(&l.scope, &l.source, &l.sender.id, l.delivery_kind))
    {
        context.push_str(r#"
Crew lounge (Курилка). Only to share a useful result with the crew, respond with exactly {"action":"crew","reply":"private answer","text":"separate public note"}. Never copy the private exchange or private files into the note. Do not combine actions."#);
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
        && !super::has_disallowed_control(&v.text)
        && !super::super::looks_like_instructions(&v.text)
        && !super::super::looks_like_model_json(&v.text))
    .then_some(v)
}

/// Called only for a settled, addressed lounge answer. Text and the browser cannot pick the voter.
pub(super) async fn lounge_answer(raw: &str, agent: &str, at: u64) -> String {
    let Some(v) = parse_vote(raw, agent) else {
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
        v.text.trim().to_owned()
    } else {
        String::new()
    }
}

/// A group reply may only show plain public text. Never display a direct reply or a tool payload.
pub(super) fn public_answer(text: &str) -> String {
    let text = text.trim();
    if super::super::looks_like_model_json(text) {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return String::new();
        };
        if v["action"] != "crew" {
            return String::new();
        }
        let Some(note) = v["text"].as_str() else {
            return String::new();
        };
        if v["reply"].as_str().is_some_and(|s| s.trim() == note.trim())
            || super::super::looks_like_model_json(note)
            || super::super::looks_like_instructions(note)
        {
            return String::new();
        }
        return note.trim().to_owned();
    }
    if super::super::looks_like_instructions(text) {
        return String::new();
    }
    text.to_owned()
}

pub(in super::super) struct Post {
    pub(in super::super) reply: String,
    text: String,
}

/// Do not interpret structured commands, meeting output, a greeting or another group as a personal turn.
pub(in super::super) fn split(
    doc: &MailboxFile,
    letter_ids: &[String],
    answer: &str,
) -> Result<Option<Post>, Failure> {
    if !answer.starts_with('{')
        || !letter_ids.iter().all(|id| {
            doc.meta.get(id).is_some_and(|m| {
                m.public == Some(true)
                    && direct(&m.scope, &m.source, &m.sender_id, m.effective_kind())
            })
        })
    {
        return Ok(None);
    }
    let Ok(mut value) = serde_json::from_str::<Value>(answer) else {
        return Ok(None);
    };
    if value["action"] != "crew" {
        return Ok(None);
    }
    let invalid = || {
        failure(
            StatusCode::BAD_REQUEST,
            "invalid",
            "Для публикации нужны отдельный текст и ответ",
        )
    };
    let field = |v: Value| match v {
        Value::String(s) if !s.trim().is_empty() && !super::has_disallowed_control(&s) => Ok(s),
        _ => Err(invalid()),
    };
    let reply = field(value["reply"].take())?;
    let text = field(value["text"].take())?;
    if text.len() > super::MAX_TEXT_BYTES
        || text.trim() == reply.trim()
        || super::super::looks_like_model_json(&text)
        || super::super::looks_like_instructions(&text)
    {
        return Err(invalid());
    }
    Ok(Some(Post { reply, text }))
}

impl Post {
    pub(in super::super) async fn publish(self, state: &InboxState, agent: &str, ids: &[String]) {
        let Some(first) = ids.first() else { return };
        let message = PostBody {
            text: self.text,
            client_id: format!("turn-{first}"),
            to: None,
            via: Some("crew".into()),
        };
        // Losing the optional publication must never restart the paid turn or replace its saved answer.
        if post_as(
            state.clone(),
            crew_principal(agent, agent),
            CREW_ID.into(),
            message,
        )
        .await
        .is_err()
        {
            eprintln!("[inbox] crew note could not be published");
        }
    }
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
}
