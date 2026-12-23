//! F91: the independent review of a development task (one with a `repository`), bound to one version of
//! its result. Only the owner writes it, the reviewer is neither the author nor an assignee, a new result
//! annuls it, and the final acceptance checks it (see `acceptance.rs`). Nothing here accepts a task.
//!
//! A model is the one that actually ran the member's turn on this task (F46): what the line's CLI reported
//! in that turn (protocol, journal or status line), with its source, read through the platform's fact
//! `ran_model` (providers keeps it), never the model chosen in the crew record and never a `default`. The
//! author's turn is the one since the task was last handed out (`turnAt`, stamped by the server when the
//! task becomes `active`); the reviewer's is the one since the review was put to that reviewer for that
//! result (its `at`, kept while it stays `assigned` or `reviewing`, so `reviewing` or a code written after
//! the turn got its packet does not move the start past it), and
//! when the verdict is checked again, since the time of the result it looked at (the server stamps it, and
//! a verdict names exactly that time, so a client cannot move it). A member whose model is not
//! confirmed so (not in the crew, no turn start known, not reported in that turn, or the crew cannot be
//! read now) gives no independent review: the verdict is refused with that reason, and nothing
//! is taken for "another model". Nor does a reviewer's model reported before its turn got the packet (K0:
//! the turn with the packet failed before the model, so no model saw it; see [`answered_after`]). A
//! verdict records the models of the author and the reviewer as they are when it is written. They must
//! differ, and a change of either annuls the review, just as a new result does.
use super::acceptance::normalize_and_hash;
use app_platform::facts::{PacketQuery, RanModel, RanQuery, ReviewedPacket};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Review {
    reviewer_id: String,
    status: String,
    #[serde(default)]
    version: Option<Version>,
    #[serde(default)]
    notes: Option<String>,
    /// Why a reviewer's turn did not end in a verdict (only with `assigned`): one of [`TURN_CODES`].
    #[serde(default)]
    code: Option<String>,
    /// Why the server refused the reviewer's turn before the model (only with `assigned`, never with a
    /// `code`): one of [`REFUSALS`]. Dropped by a new result, another reviewer, a turn and a verdict (the
    /// stored one carried over by the client is dropped there; a new one off `assigned` is FORMAT).
    #[serde(default)]
    refusal: Option<String>,
    /// Written by the server with a verdict: `{author, reviewer}`, each `{provider, model}`.
    #[serde(default)]
    models: Option<Value>,
    /// Written by the server with a verdict (F91 R3/R4): the packet the server put into the reviewer's
    /// turn, `{commit, packetSha256, since}`.
    #[serde(default)]
    packet: Option<Value>,
    /// Stamped by the server.
    #[serde(default)]
    at: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Version {
    result_hash: String,
    at: u64,
    #[serde(default)]
    commit: Option<String>,
}

pub(super) const FORMAT: &str = "Проверьте ревью задачи";
/// Why a reviewer's turn failed without a verdict (machine codes of §29), the only codes a review
/// (`assigned`) may carry. Frozen: a refusal of the turn is [`REFUSALS`], in its own field.
pub(super) const TURN_CODES: [&str; 3] = ["reviewer_offline", "limit", "paused"];
/// Why the server refused a reviewer's turn before the model (409 `review_refused` / 503 `review_unavailable`),
/// for its packet or because a machine runs no review: the review's `refusal`, only with `assigned` and never
/// beside a `code`.
pub(super) const REFUSALS: [&str; 10] = [
    "no_access",
    "no_packet",
    "sensitive_files",
    "submodule_changes",
    "binary_files",
    "non_text",
    "too_large",
    "copies_unavailable",
    "packet_facts_unavailable",
    "not_on_machine",
];
pub(super) const OWNER_ONLY: &str = "Ревью назначает и записывает владелец";
pub(super) const DEV_ONLY: &str = "Ревью есть только у задачи разработки с репозиторием";
pub(super) const SELF_REVIEW: &str = "Ревьюер не может проверять свою задачу";
pub(super) const OTHER_VERSION: &str = "Вердикт относится к другой версии результата";
pub(super) const MODEL_UNKNOWN: &str =
    "Не удалось определить модель автора или ревьюера по экипажу";
pub(super) const MODEL_UNREPORTED: &str =
    "Модель автора или ревьюера не подтверждена: CLI не сообщил, на какой модели шёл ход";
pub(super) const FACTS_UNAVAILABLE: &str =
    "Сведения о модели автора или ревьюера сейчас недоступны: ревью подождёт";
pub(super) const SAME_MODEL: &str = "Ревьюер работает на той же модели, что и автор";
pub(super) const NOTES_REQUIRED: &str =
    "Опишите, что исправить: замечания ревьюера возвращаются автору";

/// What a member's line really ran one turn on (F46), as the platform's fact tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ran {
    /// The model the line reported for its turn, where that came from (`protocol`, `journal`,
    /// `status-line`) and when the fact was written (ms since the epoch: after the turn's reply).
    Reported {
        model: String,
        source: String,
        at: u64,
    },
    /// No model reported for that turn (or no turn start known): the model is not confirmed.
    NotReported,
}

/// One member's turn on one task: from `since` on (`None`: the start of the turn is not known).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Turn<'a> {
    pub member: &'a str,
    pub task: &'a str,
    pub since: Option<u64>,
}

/// A crew member's confirmed model for a turn: `{provider, model, source}` as a verdict stores it, and
/// when the line reported it (the time of the fact `ran_model`, ms since the epoch).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Confirmed {
    pub model: Value,
    pub at: u64,
}

/// The confirmed model of a crew member's turn, or why there is none (a refusal).
pub(super) type Models<'a> = &'a dyn Fn(&Turn<'_>) -> Result<Confirmed, &'static str>;

/// F91 R3: what the server put into a reviewer's turn on a task: the commit whose changes the packet
/// carried, the packet's sha-256 and when it was given to the turn (ms since the epoch, before the CLI
/// and the model; providers keeps it beside `ran_model`, by the reviewer's turn).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Packet {
    pub commit: String,
    pub sha256: String,
    pub at: u64,
}

/// K0: whether the reviewer's model answered in the turn that got `packet`: its `ran_model` fact
/// (`answered`) is later than the packet's. Both are ms of one server clock (providers' `now_ms`), and in
/// one turn the packet's fact is written at its start, before the CLI and the model, the model's after
/// the reply; so a turn the model answered has its model fact strictly later. An earlier fact (a turn
/// before, whose model answered on another packet, then a turn that got this packet and failed before the
/// model) or one of the same ms (an earlier turn's, written as this one started) confirms no model of
/// this packet's turn.
pub(super) fn answered_after(answered: u64, packet: &Packet) -> bool {
    answered > packet.at
}

/// The packet the server stored with a verdict (`packet: {commit, packetSha256, since}`): its commit and
/// sha-256.
fn stored_packet(review: &Value) -> Option<(String, String)> {
    let packet = &review["packet"];
    Some((
        packet["commit"].as_str()?.to_owned(),
        packet["packetSha256"].as_str()?.to_owned(),
    ))
}

/// The packet of a member's latest turn on a task since `since` (R3), `Ok(None)` when there is none (or
/// no turn start is known), `Err` when the facts cannot be had now.
pub(super) type Reviewed<'a> = &'a dyn Fn(&Turn<'_>) -> Result<Option<Packet>, &'static str>;

/// F91 R1: the sha-256 of the packet of `(task, commit)` built now, or why there is none (`no_packet`,
/// `too_large`, `sensitive_files`, `no_access`, as task-copies says).
pub(super) type PacketNow<'a> = &'a dyn Fn(&str, &str) -> Result<String, &'static str>;

/// The task a verdict is about and since when its author's turn runs (`turnAt` of the task).
#[derive(Debug, Clone, Copy)]
pub(super) struct Task<'a> {
    pub id: &'a str,
    pub turn_at: Option<u64>,
}

/// The model of `id`: the member and the provider of its subscription from the crew record, the model
/// from what its line reported. The model chosen in the crew record does not count, and nothing stands
/// in for a model that was not reported.
pub(super) fn model_in(
    members: &[Value],
    subscriptions: &[Value],
    id: &str,
    ran: Ran,
) -> Result<Confirmed, &'static str> {
    let member = members
        .iter()
        .find(|m| m["id"].as_str() == Some(id))
        .ok_or(MODEL_UNKNOWN)?;
    let subscription = member["subscriptionId"].as_str().ok_or(MODEL_UNKNOWN)?;
    let provider = subscriptions
        .iter()
        .find(|s| s["id"].as_str() == Some(subscription))
        .and_then(|s| s["provider"].as_str())
        .filter(|p| !p.trim().is_empty())
        .ok_or(MODEL_UNKNOWN)?;
    match ran {
        Ran::Reported { model, source, at } if !model.trim().is_empty() && !source.is_empty() => {
            Ok(Confirmed {
                model: json!({ "provider": provider, "model": model.trim(), "source": source }),
                at,
            })
        }
        Ran::Reported { .. } | Ran::NotReported => Err(MODEL_UNREPORTED),
    }
}

/// What ran `turn`, asked through `read` (the platform's fact `ran_model`) under the subscription the
/// member has in the crew now. No turn start, or no member or subscription, is nothing reported.
pub(super) fn ran_of(
    members: &[Value],
    turn: &Turn<'_>,
    read: impl Fn(&RanQuery) -> Option<RanModel>,
) -> Ran {
    let subscription = members
        .iter()
        .find(|m| m["id"].as_str() == Some(turn.member))
        .and_then(|m| m["subscriptionId"].as_str());
    let (Some(since), Some(subscription)) = (turn.since, subscription) else {
        return Ran::NotReported;
    };
    let query = RanQuery {
        agent_id: turn.member.to_owned(),
        subscription_id: subscription.to_owned(),
        task_id: turn.task.to_owned(),
        since,
    };
    read(&query).map_or(Ran::NotReported, |ran| Ran::Reported {
        model: ran.model,
        source: ran.source,
        at: ran.at,
    })
}

/// Models from the stored crew record and the platform's fact of what ran each turn, the crew read once
/// per save. A read takes no documents lock (only a write does), so it is safe inside the rule; it sees
/// the crew as stored before this write. A crew that cannot be read now makes the verdict wait.
pub(super) fn live_models() -> impl Fn(&Turn<'_>) -> Result<Confirmed, &'static str> {
    let crew = std::cell::OnceCell::new();
    move |turn: &Turn<'_>| {
        let snapshot = crew.get_or_init(|| {
            app_platform::documents::crew_snapshot(&app_platform::storage::Store::current())
        });
        let snapshot = match snapshot {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => return Err(MODEL_UNKNOWN),
            Err(_) => return Err(FACTS_UNAVAILABLE),
        };
        let ran = ran_of(&snapshot.members, turn, app_platform::facts::ran_model);
        model_in(&snapshot.members, &snapshot.subscriptions, turn.member, ran)
    }
}

/// The packet a member's turn on a task received since its start (R3), read by `read` under the member's
/// subscription now; `None` with no turn start, a member without a subscription, no fact, or a fact from
/// before the turn (the platform compares nothing, so the time is checked here).
pub(super) fn packet_of(
    members: &[Value],
    turn: &Turn<'_>,
    read: impl Fn(&PacketQuery) -> Option<ReviewedPacket>,
) -> Option<Packet> {
    let subscription = members
        .iter()
        .find(|m| m["id"].as_str() == Some(turn.member))
        .and_then(|m| m["subscriptionId"].as_str())?;
    let since = turn.since?;
    let query = PacketQuery {
        agent_id: turn.member.to_owned(),
        subscription_id: subscription.to_owned(),
        task_id: turn.task.to_owned(),
        since,
    };
    read(&query)
        .filter(|fact| fact.at >= since)
        .map(|fact| Packet {
            commit: fact.commit,
            sha256: fact.packet_sha256,
            at: fact.at,
        })
}

/// The packet facts of the reviewers' turns (R3): the platform's `reviewed_packet` (providers' reader, a
/// pure read of its own data). The fact is the packet of the reviewer's last turn: a last turn without a
/// packet leaves none, and then a verdict already stored with its packet stands on what it stored
/// ([`packet_holds`]); a new verdict needs the fact. The crew is read once per question. Nothing here holds a lock of this slice while reading; a crew that cannot be read is
/// `packet_facts_unavailable`.
pub(super) fn live_reviewed() -> impl Fn(&Turn<'_>) -> Result<Option<Packet>, &'static str> {
    let crew = std::cell::OnceCell::new();
    move |turn: &Turn<'_>| {
        let snapshot = crew.get_or_init(|| {
            app_platform::documents::crew_snapshot(&app_platform::storage::Store::current())
        });
        match snapshot {
            Ok(Some(snapshot)) => Ok(packet_of(
                &snapshot.members,
                turn,
                app_platform::facts::reviewed_packet,
            )),
            Ok(None) => Ok(None),
            Err(_) => Err("packet_facts_unavailable"),
        }
    }
}

/// The packet of a task's commit as task-copies built it for the branch's head and gave it with
/// `review_state` (R1; this slice calls no other): a packet only of `head`, so a review of any other commit
/// is `other_commit`; no head given, no packet.
pub(super) fn given_packet<'a>(
    head: Option<&'a str>,
    packet: &'a Value,
) -> impl Fn(&str, &str) -> Result<String, &'static str> + 'a {
    move |_task: &str, commit: &str| {
        let head = head.ok_or("no_packet")?;
        if commit != head {
            return Err("other_commit");
        }
        packet_answer(packet, head)
    }
}

/// The sha-256 of the packet task-copies built for `commit` (`{outcome: "built", commit, mergeBase,
/// packetSha256}`; the sha is of the packet text before any redaction,
/// as providers records it in the fact), or why there is none: the reason it names (`no_access`,
/// `sensitive_files`, `submodule_changes`, `binary_files`, `non_text`, `too_large`), `no_packet` for anything else
/// (another commit, no sha, an unknown outcome).
pub(super) fn packet_answer(answer: &Value, commit: &str) -> Result<String, &'static str> {
    match answer["outcome"].as_str() {
        Some("built") => {
            let sha = answer["packetSha256"].as_str().filter(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            });
            match sha {
                Some(sha) if answer["commit"].as_str() == Some(commit) => Ok(sha.to_owned()),
                _ => Err("no_packet"),
            }
        }
        Some("no_access") => Err("no_access"),
        Some("sensitive_files") => Err("sensitive_files"),
        // Code a reviewer would not see (a gitlink, or text hidden as binary): no packet is built.
        Some("submodule_changes") => Err("submodule_changes"),
        Some("binary_files") => Err("binary_files"),
        // The packet's log or diff is not valid UTF-8: no text a reviewer could read.
        Some("non_text") => Err("non_text"),
        Some("too_large") => Err("too_large"),
        _ => Err("no_packet"),
    }
}

/// The models a verdict about `author`'s turn on `task` by `reviewer`'s turn since `reviewed_since`
/// stands on, if both are confirmed now (`{author, reviewer}`), and when the reviewer's line reported its
/// model. Both sides are asked: a member the crew does not know is refused as unknown first, whatever the
/// other side's facts, and only then a missing fact.
fn pair(
    models: Models<'_>,
    task: Task<'_>,
    author: &str,
    reviewer: &str,
    reviewed_since: Option<u64>,
) -> Result<(Value, u64), &'static str> {
    let turn = |member, since| Turn {
        member,
        task: task.id,
        since,
    };
    let author = models(&turn(author, task.turn_at));
    let reviewer = models(&turn(reviewer, reviewed_since));
    if [&author, &reviewer]
        .iter()
        .any(|side| matches!(side, Err(why) if *why == MODEL_UNKNOWN))
    {
        return Err(MODEL_UNKNOWN);
    }
    let (author, reviewer) = (author?, reviewer?);
    Ok((
        json!({ "author": author.model, "reviewer": reviewer.model }),
        reviewer.at,
    ))
}

/// Whether author and reviewer ran on one model: the same name (any case), whatever the provider or the
/// source. A reseller's name carries the maker in front (`anthropic/…` of OpenRouter): the maker is left out on
/// both sides.
fn same_model(models: &Value) -> bool {
    let name = |side: &str| {
        let full = models[side]["model"].as_str()?;
        Some(full.rsplit('/').next().unwrap_or(full).to_lowercase())
    };
    name("author").is_some() && name("author") == name("reviewer")
}

/// The acceptance journal's word for a model that is not confirmed now.
fn unconfirmed(why: &'static str) -> &'static str {
    if why == FACTS_UNAVAILABLE {
        "model_facts_unavailable"
    } else {
        "model_unconfirmed"
    }
}

/// Back to `assigned`: nothing said about another version or by other models counts.
fn annul(review: &mut Value) {
    let fields = review.as_object_mut().expect("a review is an object");
    fields.insert("status".into(), json!("assigned"));
    for key in ["version", "notes", "models", "code", "refusal", "packet"] {
        fields.remove(key);
    }
}

/// One task in one save, as the review rule sees it.
pub(super) struct Item<'a> {
    pub task: Task<'a>,
    pub is_owner: bool,
    pub stamp: u64,
    pub has_repository: bool,
    pub owner_ids: &'a [String],
    pub old_review: Option<&'a Value>,
    pub new_review: Option<&'a Value>,
    pub prev_output: Option<&'a Value>,
    pub new_output: Option<&'a Value>,
    pub models: Models<'a>,
    pub reviewed: Reviewed<'a>,
}

/// Whether this save gives the task back to its author: a new verdict `changes` (E of the plan). The
/// task goes back to `active` with its assignees, result and work kept; the letter to the author (copy
/// to the manager) is sent by the owner's client (`returnLetter` in `ui/web/review.ts`), request id
/// `rl1-<first 32 hex of SHA-256 of taskId\nresultHash\nat>` (its copy: that id with `:cc`), so a repeat is
/// no second letter. The server never reads or compares that id.
pub(super) fn returns(old: Option<&Value>, stored: Option<&Value>) -> bool {
    stored.is_some_and(|r| {
        r["status"] == "changes"
            && old.is_none_or(|o| o["status"] != "changes" || o["version"] != r["version"])
    })
}

/// The review to store for the task (`None` = no review), or the refusal.
///
/// `assigned` is no verdict and keeps nothing of one. `reviewing`, `changes` and `approved` are checked as
/// verdicts: the version names the stored result (`OTHER_VERSION`), the models that ran are confirmed and
/// differ (`SAME_MODEL`, unconfirmed), and models, packet and commit are the server's (from `ran_model` and
/// `reviewed_packet`), never a client's. With the models checked, `reviewing` is set only after the turn
/// confirmed its model; at the start of the turn it is refused as unconfirmed. The UI does not set
/// `reviewing` now. `reviewing` never approves: `review_state` is not `valid` and acceptance refuses it.
pub(super) fn check(item: Item<'_>) -> Result<Option<Value>, &'static str> {
    if !item.is_owner && item.new_review != item.old_review {
        return Err(OWNER_ONLY);
    }
    let Some(raw) = item.new_review else {
        return Ok(None);
    };
    if !raw.is_object() {
        return Err(FORMAT);
    }
    let mut stored = raw.clone();
    // A previously saved permission refusal is obsolete. Keep the assignment and its timestamp.
    if matches!(
        raw["refusal"].as_str(),
        Some("no_consent" | "consent_lapsed")
    ) && item
        .old_review
        .is_some_and(|old| old["refusal"] == raw["refusal"])
    {
        stored.as_object_mut().ok_or(FORMAT)?.remove("refusal");
    }
    let review: Review = serde_json::from_value(stored.clone()).map_err(|_| FORMAT)?;
    // Server-written fields: kept as stored, checked only for their shape.
    let _ = (&review.models, review.at, &review.packet);
    let id = review.reviewer_id.as_str();
    if id.trim().is_empty()
        || id.trim() != id
        || id.chars().count() > 100
        || id.chars().any(char::is_control)
        || !matches!(
            review.status.as_str(),
            "assigned" | "reviewing" | "changes" | "approved"
        )
        || review
            .notes
            .as_ref()
            .is_some_and(|n| n.chars().count() > 8000)
        || review
            .code
            .as_ref()
            .is_some_and(|c| review.status != "assigned" || !TURN_CODES.contains(&c.as_str()))
        || review.refusal.as_ref().is_some_and(|r| {
            // Off `assigned` or beside a code only the stored refusal, carried over by the client, is let
            // through (and dropped below); a new one there is a forgery.
            let carried = item
                .old_review
                .is_some_and(|old| old["refusal"].as_str() == Some(r.as_str()));
            ((review.status != "assigned" || review.code.is_some()) && !carried)
                || !REFUSALS.contains(&r.as_str())
        })
        || review.version.as_ref().is_some_and(|v| {
            v.at == 0
                || v.result_hash.len() != 64
                || !v
                    .result_hash
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                || v.commit
                    .as_ref()
                    .is_some_and(|c| c.trim().is_empty() || c.chars().count() > 100)
        })
    {
        return Err(FORMAT);
    }
    if !item.has_repository {
        return Err(DEV_ONLY);
    }
    let author = item.new_output.and_then(|o| o["agentId"].as_str());
    if item.owner_ids.iter().any(|o| o == id) || author == Some(id) {
        return Err(SELF_REVIEW);
    }
    fn core(o: Option<&Value>) -> Option<(Option<&str>, Option<&str>)> {
        o.map(|o| (o["text"].as_str(), o["agentId"].as_str()))
    }
    let changed = item.new_review != item.old_review;
    if core(item.prev_output) != core(item.new_output) {
        // A new result (or none) is a new version: whatever was said about the old one no longer counts.
        annul(&mut stored);
    } else if review.status == "assigned" {
        // Put to the reviewer, nothing said yet: it names no version and carries nothing the server writes
        // with a verdict; whatever a client or an older document has there is dropped. `reviewing` is not
        // this: it is checked as a verdict below (the version, models that ran and differ), only it never
        // approves anything.
        if let Some(fields) = stored.as_object_mut() {
            for key in ["version", "models", "packet"] {
                fields.remove(key);
            }
            // A refusal is of this reviewer's turn: put to another reviewer, or to one who had no review
            // here, there is none to carry.
            if item
                .old_review
                .is_none_or(|old| old["reviewerId"].as_str() != Some(id))
            {
                fields.remove("refusal");
            }
        }
    } else if changed {
        // A changed verdict names the stored version and is said by another model than the author's.
        let current = item.prev_output.filter(|o| o.is_object()).map(|o| {
            (
                normalize_and_hash(o["text"].as_str().unwrap_or("")),
                o["at"].as_u64().unwrap_or(0),
            )
        });
        let matches = match (&review.version, &current) {
            (Some(v), Some((hash, at))) => v.result_hash == *hash && v.at == *at,
            _ => false,
        };
        if !matches {
            return Err(OTHER_VERSION);
        }
        let author = author.ok_or(OTHER_VERSION)?;
        // The reviewer's turn: since the review was stored before this verdict (assigned or reviewing).
        let reviewed_since = item.old_review.and_then(|old| old["at"].as_u64());
        let (models, answered) = pair(item.models, item.task, author, id, reviewed_since)?;
        if same_model(&models) {
            return Err(SAME_MODEL);
        }
        if review.status == "changes" && review.notes.as_deref().is_none_or(|n| n.trim().is_empty())
        {
            return Err(NOTES_REQUIRED);
        }
        stored["models"] = models;
        // R3/R4: the commit the review looked at is the one whose packet the server put into the
        // reviewer's turn since the review was stored; what a client says of it is never taken.
        let packet = match reviewed_since {
            Some(_) => (item.reviewed)(&Turn {
                member: id,
                task: item.task.id,
                since: reviewed_since,
            })
            .ok()
            .flatten(),
            None => None,
        };
        // K0: a packet the reviewer's model never answered on (its model fact is of an earlier turn)
        // confirms no model of the turn: the verdict waits, as for a model not reported.
        if packet
            .as_ref()
            .is_some_and(|p| !answered_after(answered, p))
        {
            return Err(MODEL_UNREPORTED);
        }
        let fields = stored.as_object_mut().ok_or(FORMAT)?;
        let version = fields
            .get_mut("version")
            .and_then(Value::as_object_mut)
            .ok_or(OTHER_VERSION)?;
        match packet {
            Some(packet) => {
                version.insert("commit".into(), json!(packet.commit));
                fields.insert(
                    "packet".into(),
                    json!({
                        "commit": packet.commit,
                        "packetSha256": packet.sha256,
                        "since": reviewed_since,
                    }),
                );
            }
            None => {
                version.remove("commit");
                fields.remove("packet");
            }
        }
    } else if let Some(now) = author.and_then(|author| {
        // The time of the result, as the server stamped it (a verdict names exactly that time).
        let result_at = item.prev_output.and_then(|o| o["at"].as_u64());
        pair(item.models, item.task, author, id, result_at)
            .ok()
            .map(|(models, _)| models)
    }) && stored.get("models") != Some(&now)
    {
        // Left as stored, but a model changed since the verdict: the verdict no longer counts. When a
        // model is not confirmed now nothing is annulled here; the acceptance then refuses it by itself.
        annul(&mut stored);
    }
    // A refusal is of a turn that never started: the start of a turn, a verdict or a later turn that
    // failed (a code) leaves none, whatever the client carried over from the stored review.
    if (review.status != "assigned" || review.code.is_some())
        && let Some(fields) = stored.as_object_mut()
    {
        fields.remove("refusal");
    }
    let unchanged = item.old_review.is_some_and(|old| {
        let mut a = old.clone();
        let mut b = stored.clone();
        for side in [&mut a, &mut b] {
            if let Some(fields) = side.as_object_mut() {
                fields.remove("at");
            }
        }
        a == b
    });
    // The reviewer's turn runs since this time (Q1): while the same reviewer has said nothing yet about the
    // same result (`assigned` or `reviewing`, with or without a code), the time stays, so nothing written
    // between the turn that got the packet and its verdict moves the turn's start past the packet's fact.
    let pending = |status: Option<&str>| matches!(status, Some("assigned" | "reviewing"));
    let same_round = item.old_review.is_some_and(|old| {
        old["reviewerId"].as_str() == Some(id)
            && pending(old["status"].as_str())
            && pending(Some(review.status.as_str()))
            && core(item.prev_output) == core(item.new_output)
    });
    stored["at"] = match item.old_review {
        Some(old) if unchanged || same_round => old["at"].clone(),
        _ => json!(item.stamp),
    };
    Ok(Some(stored))
}

/// Whether the stored review approves exactly this result of `task` (`hash` of its text, `at` its time,
/// by `author`), with the models of now (the reviewer's turn since that version). `Ok` is when the
/// reviewer's line reported its model (the time of its `ran_model` fact); `Err` names why not, for the
/// acceptance journal: `none`, `not_approved`, `stale`, `model_unconfirmed` or `model_facts_unavailable`.
pub(super) fn approves(
    review: Option<&Value>,
    hash: &str,
    at: u64,
    author: &str,
    task: Task<'_>,
    models: Models<'_>,
) -> Result<u64, &'static str> {
    let review = review.ok_or("none")?;
    if review["status"] != "approved" {
        return Err("not_approved");
    }
    let version = &review["version"];
    if version["resultHash"].as_str() != Some(hash) || version["at"].as_u64() != Some(at) {
        return Err("stale");
    }
    let reviewer = review["reviewerId"].as_str().unwrap_or("");
    let stored = review
        .get("models")
        .filter(|stored| !same_model(stored))
        .ok_or("stale")?;
    // Both models were confirmed when the verdict was stored. A fact that is no longer there (another
    // subscription, newer turns) says nothing changed; only a fact that differs does.
    let mut answered = review["at"].as_u64().unwrap_or(0);
    for (side, member, since) in [
        ("author", author, task.turn_at),
        ("reviewer", reviewer, Some(at)),
    ] {
        let turn = Turn {
            member,
            task: task.id,
            since,
        };
        match models(&turn) {
            Ok(now) if stored[side] != now.model => return Err("stale"),
            Ok(now) if side == "reviewer" => answered = now.at,
            Ok(_) | Err(MODEL_UNREPORTED) => {}
            Err(why) => return Err(unconfirmed(why)),
        }
    }
    Ok(answered)
}

/// F91 R4: whether the reviewer's turn really carried the changes of the commit the review names: the
/// packet the server put into it, the commit named, and the packet built now agree. `Ok` is the packet of
/// that turn (its commit is the one named); `Err` names why not (the `reason` of `review_unverified`).
pub(super) fn packet_holds(
    review: &Value,
    task: &str,
    reviewed: Reviewed<'_>,
    now: PacketNow<'_>,
) -> Result<Packet, &'static str> {
    let (commit, sha256) = stored_packet(review).ok_or("no_packet_turn")?;
    if review["version"]["commit"].as_str() != Some(commit.as_str()) {
        return Err("other_commit");
    }
    let turn = Turn {
        member: review["reviewerId"].as_str().unwrap_or(""),
        task,
        since: review["packet"]["since"].as_u64(),
    };
    // As with the models: the fact may be gone since the verdict was stored with it.
    let since = turn.since.ok_or("no_packet_turn")?;
    let fact = reviewed(&turn)
        .map_err(|_| "packet_facts_unavailable")?
        .unwrap_or_else(|| Packet {
            commit: commit.clone(),
            sha256: sha256.clone(),
            at: since,
        });
    if fact.commit != commit {
        return Err("other_commit");
    }
    if fact.sha256 != sha256 || now(task, &commit)? != sha256 {
        return Err("packet_changed");
    }
    Ok(fact)
}
