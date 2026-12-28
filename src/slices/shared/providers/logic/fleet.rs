//! F69 (providers' side of the work of a fleet machine): what the server tells another installation of an agent's
//! line (`fleet_lane`) and of the model request it relays for it (`relay_model`), and what it keeps of a letter's
//! turn so a repeat is not paid for again (`fleet_done`). The profile is the crew's of this server
//! (`assignment`), never anything the caller says; a profile that signs in never
//! leaves the server (`reaches`: only a sealed point of the runtime does); no key, address or
//! revision is ever in an answer.
use super::{
    assignment::assignment,
    attachments, limits_cache,
    profiles::{self, Target},
    replay::{self, Known, Letter, Replays},
    runtime::{Runtime, filters},
    threshold,
};
use serde_json::{Value, json};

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

/// The request id of the letter a fleet machine's turn is for (`request: {id}`), and where the outcome is
/// kept: under the key a chat of this server keeps the same letter's reply (`replay`), so a repeat finds it
/// also when the agent has moved between the server and a machine.
pub(super) struct Asked<'a> {
    pub(super) replays: &'a Replays,
    pub(super) id: &'a str,
}

impl Asked<'_> {
    /// `None` for an agent with no profile or excluded from the crew: nothing is read or kept for them.
    fn key(&self, crew: &Value, agent: &str) -> Option<String> {
        let assigned = assignment(crew, agent).filter(|a| !a.excluded)?;
        Some(replay::key(&assigned.profile_id, agent, self.id))
    }
}

/// The line of `agent` for a fleet machine: `{lane: null}` when its profile cannot work there, else
/// `{lane: {kind, protocol, model}}`: no address, no key, no revision. The machine asks once before each of its
/// turns; at the project's threshold it is `{refused: {code: "limit"}}`. `message` is the letter of the turn asked for, when
/// the caller says it: one that names files is answered with `message`, the letter with the command that takes
/// each of them (`attachments::taken`); a file
/// the agent may not have is `{refused: {code: "attachments_unsupported", error}}` before the turn is given.
///
/// With `asked`, what is kept of that letter answers first, before anything of a lane: `{reply}`, or
/// `{refused: {code: "request_mismatch" | "outcome_unknown", error}}`. A lane is given only
/// once the letter is marked started (`{refused: {code: "unavailable"}}` when it or the profiles file cannot be written), and any refusal
/// leaves no mark.
pub(super) fn lane(
    crew: &Value,
    agent: &str,
    message: Option<&str>,
    asked: Option<Asked>,
    runtime: &Runtime,
) -> Value {
    // A turn on a task never goes to a machine this way.
    let plain = Letter::default();
    let asked = asked.and_then(|a| Some((a.key(crew, agent)?, a.replays)));
    if let Some((key, replays)) = &asked
        && let Some(known) = replays.known(key, &plain)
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
        return refused("limit");
    }
    let letter = match message.map_or(Ok(None), |message| attachments::taken(agent, message)) {
        Ok(letter) => letter,
        Err(error) => {
            return json!({ "refused": { "code": "attachments_unsupported", "error": error } });
        }
    };
    if let Some((key, replays)) = &asked
        && replays.mark(key, &plain).is_err()
    {
        return refused("unavailable");
    }
    if profiles::set_connected(&target.id, true).is_err() {
        if let Some((key, replays)) = &asked {
            replays.unmark(key, &plain);
        }
        return refused("unavailable");
    }
    let mut given =
        json!({ "lane": { "kind": target.kind, "protocol": protocol, "model": model } });
    if let Some(letter) = letter {
        given["message"] = json!(letter);
    }
    given
}

/// How the turn of a fleet machine ended: `{kept}`. A `reply` within the bounds of a reply takes the place of the
/// letter's mark; one past them leaves the mark. No reply takes the mark off, so the letter may be asked again.
/// Safe to call again, and for a letter never marked.
pub(super) fn done(crew: &Value, agent: &str, asked: &Asked, reply: Option<&str>) -> Value {
    let kept = asked.key(crew, agent).is_some_and(|now| {
        // The agent may have left the profile the turn was sent under: the attempt that was sent is settled.
        let sent = asked.replays.begun_on(agent, asked.id);
        let key = sent.map_or(now, |profile| replay::key(&profile, agent, asked.id));
        let plain = Letter::default();
        match reply {
            Some(reply) => {
                filters::reply_within_bounds(reply) && asked.replays.answer(&key, &plain, reply)
            }
            None => {
                asked.replays.unmark(&key, &plain);
                false
            }
        }
    });
    json!({ "kept": kept })
}

/// One model request of an agent's line on a fleet machine, relayed to the sealed point of the agent's profile
/// and answered whole: `{status, contentType, body}`, or `{refused: {code}}` (`sign-in-profile`: this agent's
/// line is not one a fleet machine may have; `invalid`, `too-large`, `unavailable`).
pub(super) async fn relay(crew: &Value, agent: &str, request: &Value, runtime: &Runtime) -> Value {
    match reachable(crew, agent) {
        None => refused("sign-in-profile"),
        Some(target) => match runtime.relay(&target, agent, request).await {
            Ok(answer) => json!({
                "status": answer.status, "contentType": answer.content_type, "body": answer.body,
            }),
            Err(why) => refused(why.code()),
        },
    }
}

pub(super) fn refused(code: &str) -> Value {
    json!({ "refused": { "code": code } })
}
