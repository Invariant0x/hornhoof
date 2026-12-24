//! F69 (providers' side of the work of a fleet machine): what the server tells another installation of an agent's
//! line (`fleet_lane`) and of the model request it relays for it (`relay_model`), and what it keeps of a letter's
//! turn so a repeat is not paid for again (`fleet_done`). The profile is the crew's of this server
//! (`lane::assignment`), never anything the caller says; a profile that signs in never
//! leaves the server (`reaches`: only a sealed point of the runtime does); no key, address or
//! revision is ever in an answer.
use super::{
    attachments,
    lane::assignment::assignment,
    limits_cache,
    profiles::{self, Target},
    replay::{self, Known, Letter, Replays},
    runtime::{Runtime, filters},
    threshold,
};
use app_core::activity::{self, Source, State};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Mutex};

/// Turns [`lane`] gave whose first model request is still to come: the turn's own charge covers it, every
/// further request is counted as it comes, like the lane's gateway on this server counts.
static PAID: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());

fn paid() -> std::sync::MutexGuard<'static, BTreeSet<(String, String)>> {
    PAID.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the agent on this profile reaches its model only through a sealed point of the runtime (an API
/// profile, GLM, a custom API, a local model, with the address and key sealed in the runtime's store). A
/// profile that signs in (Claude, Codex, Kimi, the plan) keeps its sign-in files, which must not leave the
/// host. The label of the subscription in the crew is not looked at: it is what the owner confirms, not how
/// the model is reached.
fn reaches(profile: &str, agent: &str) -> bool {
    profiles::target(Some(profile)).ok().is_some_and(|t| {
        super::runtime::handles(&t.kind) && Runtime::default().profile_model(&t, agent).is_some()
    })
}

/// The profile of `agent` that a fleet machine may be told of: the crew's own (never the caller's), the agent
/// not excluded, and its model reached only through a sealed point (the rule is `reaches`).
fn reachable(crew: &Value, agent: &str) -> Option<Target> {
    let assigned = assignment(crew, agent)?;
    if assigned.excluded || !reaches(&assigned.profile_id, agent) {
        return None;
    }
    profiles::target(Some(assigned.profile_id.as_str())).ok()
}

/// The request id of the letter a fleet machine's turn is for (`request: {id, task?}`), and where the outcome is
/// kept: under the key a chat of this server keeps the same letter's reply (`replay`), so a repeat finds it
/// also when the agent has moved between the server and a machine.
pub(super) struct Asked<'a> {
    pub(super) replays: &'a Replays,
    pub(super) id: &'a str,
    pub(super) task: Option<&'a str>,
}

impl Asked<'_> {
    /// `None` for an agent with no profile or excluded from the crew: nothing is read or kept for them.
    fn key(&self, crew: &Value, agent: &str) -> Option<String> {
        let assigned = assignment(crew, agent).filter(|a| !a.excluded)?;
        Some(replay::key(&assigned.profile_id, agent, self.id))
    }

    /// A task's turn of a fleet machine is its work turn, as `begin_replay` names a chat's.
    fn letter(&self) -> Letter {
        Letter::of(self.task, self.task.map(|_| "work"))
    }
}

/// The line of `agent` for a fleet machine: `{lane: null}` when its profile cannot work there, else
/// `{lane: {kind, protocol, model}}`: no address, no key, no revision. A lane given is one turn of the profile,
/// counted against its limit as a chat's turn is (the machine asks once before each of its turns); past the limit
/// it is `{refused: {code: "limit"}}`. No lane counts nothing. `message` is the letter of the turn asked for, when
/// the caller says it: one that names files is answered with `message`, the letter with the text of those that fit
/// and the command that takes each of the others, and `files`, the ids of the former (`attachments::inlined`); a file
/// the agent may not have is `{refused: {code: "attachments_unsupported", error}}` before the turn is counted.
///
/// With `asked`, what is kept of that letter answers first, before anything of a lane: `{reply}`, or
/// `{refused: {code: "request_mismatch" | "outcome_unknown", error}}`, with nothing counted. A lane is given only
/// once the letter is marked started (`{refused: {code: "unavailable"}}` when it cannot be), and any refusal
/// leaves no mark.
pub(super) fn lane(
    crew: &Value,
    agent: &str,
    message: Option<&str>,
    asked: Option<Asked>,
    runtime: &Runtime,
) -> Value {
    let asked = asked.and_then(|a| Some((a.key(crew, agent)?, a.letter(), a.replays)));
    if let Some((key, letter, replays)) = &asked
        && let Some(known) = replays.known(key, letter)
    {
        let (code, error) = match known {
            Known::Reply(reply) => return json!({ "reply": reply }),
            Known::Mismatch => replay::MISMATCH,
            Known::Unknown => replay::UNKNOWN,
        };
        return json!({ "refused": { "code": code, "error": error } });
    }
    let found = reachable(crew, agent).and_then(|target| {
        let (protocol, model) = runtime.profile_lane(&target, agent)?;
        Some((target, protocol, model))
    });
    let Some((target, protocol, model)) = found else {
        return json!({ "lane": null });
    };
    // F45: a fleet machine's turn is held at the project's threshold as a chat's is.
    if threshold::holds(Some(crew), &limits_cache::shared(), &target) {
        activity::report(Source::Subscription, &target.id, State::Limit);
        return refused("limit");
    }
    let letter = match message.map_or(Ok(None), |message| attachments::inlined(agent, message)) {
        Ok(letter) => letter,
        Err(error) => {
            return json!({ "refused": { "code": "attachments_unsupported", "error": error } });
        }
    };
    if let Some((key, letter, replays)) = &asked
        && replays.mark(key, letter).is_err()
    {
        return refused("unavailable");
    }
    if profiles::charge(&target.id).is_err() {
        if let Some((key, letter, replays)) = &asked {
            replays.unmark(key, letter);
        }
        activity::report(Source::Subscription, &target.id, State::Limit);
        return refused("limit");
    }
    paid().insert((target.id.clone(), agent.to_owned()));
    let mut given =
        json!({ "lane": { "kind": target.kind, "protocol": protocol, "model": model } });
    if let Some(letter) = letter {
        given["message"] = json!(letter.message);
        given["files"] = json!(letter.files);
    }
    given
}

/// How the turn of a fleet machine ended: `{kept}`. A `reply` within the bounds of a reply takes the place of the
/// letter's mark; one past them leaves the mark. No reply takes the mark off, so the letter may be asked again.
/// Safe to call again, and for a letter never marked. `unsent`: the machine never got the order, so the turn whose
/// mark this call takes off is given back to the profile; a repeat finds no mark and gives nothing more.
pub(super) fn done(
    crew: &Value,
    agent: &str,
    asked: &Asked,
    reply: Option<&str>,
    unsent: bool,
) -> Value {
    let kept = asked.key(crew, agent).is_some_and(|key| {
        let letter = asked.letter();
        match reply {
            Some(reply) => {
                filters::reply_within_bounds(reply) && asked.replays.answer(&key, &letter, reply)
            }
            None => {
                if let Some(at) = asked.replays.unmark(&key, &letter)
                    && unsent
                    && let Some(assigned) = assignment(crew, agent)
                {
                    profiles::uncharge(&assigned.profile_id, at);
                }
                false
            }
        }
    });
    json!({ "kept": kept })
}

/// One model request of an agent's line on a fleet machine, relayed to the sealed point of the agent's profile
/// and answered whole: `{status, contentType, body}`, or `{refused: {code}}` (`sign-in-profile`: this agent's
/// line is not one a fleet machine may have; `limit`: the profile's; `invalid`, `too-large`, `unavailable`). `files` are those `lane` put
/// into the letter: what this request came to is told of each it holds, and an answer with a `status` says
/// `received: true` once all of them are received.
pub(super) async fn relay(
    crew: &Value,
    agent: &str,
    request: &Value,
    files: &[String],
    runtime: &Runtime,
) -> Value {
    let mut answer = match reachable(crew, agent) {
        None => refused("sign-in-profile"),
        Some(target) => {
            // Past the captain's limit nothing is sent.
            let charge = || {
                paid().remove(&(target.id.clone(), agent.to_owned()))
                    || profiles::charge(&target.id).is_ok()
            };
            match runtime.relay(&target, agent, request, charge).await {
                Ok(answer) => json!({
                    "status": answer.status, "contentType": answer.content_type, "body": answer.body,
                }),
                Err(why) => {
                    if why.code() == "limit" {
                        activity::report(Source::Subscription, &target.id, State::Limit);
                    }
                    refused(why.code())
                }
            }
        }
    };
    if files.is_empty() {
        return answer;
    }
    let answered = answer["status"]
        .as_u64()
        .is_some_and(|status| (200..300).contains(&status));
    let all = attachments::relayed(agent, files.to_vec(), request.to_string(), answered).await;
    if all && answer.get("status").is_some() {
        answer["received"] = json!(true);
    }
    answer
}

pub(super) fn refused(code: &str) -> Value {
    json!({ "refused": { "code": code } })
}
