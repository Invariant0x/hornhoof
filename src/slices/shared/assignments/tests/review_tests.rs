//! F91: the review of a development task is bound to one version of its result, written only by the
//! owner, never by the author or an assignee, and only the owner accepts. A mark of acceptance without a
//! valid review is a record of the owner's manual decision; it never makes the review pass.
use super::*;
use serde_json::json;

/// A crew record. The models chosen here never count, only what the lines reported (below): `a` and `b`
/// (the assignees) and `same` chose opus, `r` and `alt` chose gpt on another provider, `fresh` chose
/// opus, `twin` chose nothing, `plain` a blank, `nobody` has no subscription.
fn crew() -> (Vec<Value>, Vec<Value>) {
    let member = |id: &str, sub: Option<&str>, model: Option<&str>| {
        let mut m = json!({"id": id, "kind": "agent"});
        if let Some(sub) = sub {
            m["subscriptionId"] = json!(sub);
        }
        if let Some(model) = model {
            m["model"] = json!(model);
        }
        m
    };
    (
        vec![
            member("a", Some("s1"), Some("opus")),
            member("b", Some("s1"), Some("opus")),
            member("r", Some("s2"), Some("gpt")),
            member("same", Some("s1"), Some("opus")),
            member("twin", Some("s1"), None),
            member("plain", Some("s1"), Some(" ")),
            member("nobody", None, Some("opus")),
            member("alt", Some("s2"), Some("gpt")),
            member("fresh", Some("s1"), Some("opus")),
        ],
        vec![
            json!({"id": "s1", "provider": "anthropic", "enabled": true}),
            json!({"id": "s2", "provider": "openai", "enabled": true}),
        ],
    )
}

/// What a line reported for its turn, at 3600: after the packet the reviewer's turn got at 3500 (K0).
fn reported(model: &str, source: &str) -> review::Ran {
    review::Ran::Reported {
        model: model.into(),
        source: source.into(),
        at: 3600,
    }
}

/// The crew and what each line reported for its turns (F46). `a`, `b` and `same` ran claude-opus-4;
/// `r` ran gpt-5; `alt` ran Claude-Opus-4 although it chose gpt; `fresh` ran claude-sonnet-4 although it
/// chose opus like `a`. Anyone else has reported nothing. Which turn is asked (task, since) is the
/// business of the live lookup, tested with the facts on their own below.
struct World {
    crew: (Vec<Value>, Vec<Value>),
    ran: Vec<(String, review::Ran)>,
    /// Members whose model cannot be had now (the crew record cannot be read).
    offline: Vec<String>,
}

impl World {
    fn reports(mut self, id: &str, ran: review::Ran) -> Self {
        self.ran.retain(|(member, _)| member != id);
        self.ran.push((id.into(), ran));
        self
    }

    fn offline(mut self, id: &str) -> Self {
        self.offline.push(id.into());
        self
    }

    fn models(&self, turn: &review::Turn<'_>) -> Result<review::Confirmed, &'static str> {
        if self.offline.iter().any(|m| m == turn.member) {
            return Err(review::FACTS_UNAVAILABLE);
        }
        let ran = self
            .ran
            .iter()
            .find(|(member, _)| member == turn.member)
            .map_or(review::Ran::NotReported, |(_, ran)| ran.clone());
        review::model_in(&self.crew.0, &self.crew.1, turn.member, ran)
    }
}

fn world() -> World {
    World {
        crew: crew(),
        ran: vec![],
        offline: vec![],
    }
    .reports("a", reported("claude-opus-4", "journal"))
    .reports("b", reported("claude-opus-4", "journal"))
    .reports("same", reported("claude-opus-4", "journal"))
    .reports("r", reported("gpt-5", "protocol"))
    .reports("alt", reported("anthropic/Claude-Opus-4", "protocol"))
    .reports("fresh", reported("claude-sonnet-4", "journal"))
}

fn save_in(
    world: &World,
    actor: &Principal,
    old: &Value,
    value: Value,
) -> Result<Change, &'static str> {
    super::save_with(actor, old, value, &|turn| world.models(turn))
}

/// The rule with the world above (the live lookup is tested on its own below).
fn save(actor: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    save_in(&world(), actor, old, value)
}

/// The models a verdict of `r` on the result of `a` records in the world above.
fn models_a_r() -> Value {
    json!({"author": {"provider": "anthropic", "model": "claude-opus-4", "source": "journal"},
           "reviewer": {"provider": "openai", "model": "gpt-5", "source": "protocol"}})
}

fn actor(id: &str, owner: bool) -> Principal {
    Principal {
        id: id.into(),
        name: id.into(),
        email: String::new(),
        owner,
    }
}

fn owner() -> Principal {
    actor("owner-1", true)
}

/// A stored board: one development task with a saved result of agent `a` (the repository is already
/// chosen, so no save below asks the departments again), and one ordinary task.
fn stored() -> Value {
    json!({
        "scope": "ship",
        "subgoals": [],
        "items": [{
            "id": "t1",
            "title": "Build",
            "detail": "",
            "ownerIds": ["a", "b"],
            "status": "active",
            "acceptanceCriteria": "Tests pass",
            "repository": {"departmentId": "d1", "repositoryId": "r1"},
            "output": {"text": "Patch v1", "agentId": "a", "at": 1000}
        }, {
            "id": "t2",
            "title": "Ask",
            "detail": "",
            "ownerIds": ["a"],
            "status": "active",
            "output": {"text": "Answer", "agentId": "a", "at": 1000}
        }]
    })
}

fn v1() -> Value {
    json!({"resultHash": acceptance::normalize_and_hash("Patch v1"), "at": 1000})
}

fn with_review(board: &Value, task: usize, review: Value) -> Value {
    let mut next = board.clone();
    next["items"][task]["review"] = review;
    next
}

fn approved() -> Value {
    with_review(
        &stored(),
        0,
        json!({"reviewerId": "r", "status": "approved", "version": v1()}),
    )
}

fn saved(board: Value) -> Value {
    save(&owner(), &stored(), board).unwrap().value
}

fn accept(board: &Value, mark: Option<&str>) -> Value {
    let mut next = board.clone();
    next["items"][0]["status"] = json!("done");
    let at = board["items"][0]["output"]["at"].clone();
    next["items"][0]["acceptance"] = json!({"outputAgentId": "a", "outputAt": at});
    if let Some(reason) = mark {
        next["items"][0]["acceptance"]["acceptedWithoutReview"] = json!({"reason": reason});
    }
    next
}

#[test]
fn only_the_owner_writes_a_review() {
    let next = with_review(
        &stored(),
        0,
        json!({"reviewerId": "r", "status": "assigned"}),
    );
    assert_eq!(
        save(&actor("a", false), &stored(), next.clone()).err(),
        Some(review::OWNER_ONLY)
    );
    let kept = saved(next);
    // A member's save that carries the stored review unchanged goes through.
    let mut edit = kept.clone();
    edit["items"][0]["detail"] = json!("more");
    assert!(save(&actor("a", false), &kept, edit).is_ok());
    // A member may not change or drop it.
    let mut drop = kept.clone();
    drop["items"][0].as_object_mut().unwrap().remove("review");
    assert_eq!(
        save(&actor("a", false), &kept, drop).err(),
        Some(review::OWNER_ONLY)
    );
}

#[test]
fn a_review_belongs_only_to_a_development_task() {
    let next = with_review(
        &stored(),
        1,
        json!({"reviewerId": "r", "status": "assigned"}),
    );
    assert_eq!(
        save(&owner(), &stored(), next).err(),
        Some(review::DEV_ONLY)
    );
}

#[test]
fn the_author_or_an_assignee_never_reviews_the_task() {
    for reviewer in ["a", "b"] {
        let next = with_review(
            &stored(),
            0,
            json!({"reviewerId": reviewer, "status": "assigned"}),
        );
        assert_eq!(
            save(&owner(), &stored(), next).err(),
            Some(review::SELF_REVIEW),
            "{reviewer}"
        );
    }
    // The author stays the author after leaving the assignees.
    let mut next = with_review(
        &stored(),
        0,
        json!({"reviewerId": "a", "status": "assigned"}),
    );
    next["items"][0]["ownerIds"] = json!(["b"]);
    assert_eq!(
        save(&owner(), &stored(), next).err(),
        Some(review::SELF_REVIEW)
    );
}

#[test]
fn a_verdict_names_the_stored_version_of_the_result() {
    let other = json!({"resultHash": acceptance::normalize_and_hash("Patch v0"), "at": 1000});
    let late = json!({"resultHash": acceptance::normalize_and_hash("Patch v1"), "at": 999});
    for (status, version) in [
        ("approved", other.clone()),
        ("approved", late),
        ("changes", other),
        ("approved", Value::Null),
        ("reviewing", Value::Null),
    ] {
        let mut review = json!({"reviewerId": "r", "status": status});
        if !version.is_null() {
            review["version"] = version;
        }
        let next = with_review(&stored(), 0, review);
        assert_eq!(
            save(&owner(), &stored(), next).err(),
            Some(review::OTHER_VERSION),
            "{status}"
        );
    }
    let changes = with_review(
        &stored(),
        0,
        json!({"reviewerId": "r", "status": "changes", "version": v1(), "notes": "Add a test"}),
    );
    assert_eq!(saved(changes)["items"][0]["review"]["status"], "changes");
}

#[test]
fn a_new_result_annuls_the_review() {
    let old = saved(approved());
    let mut next = old.clone();
    next["items"][0]["output"]["text"] = json!("Patch v2");
    let review = &save(&owner(), &old, next).unwrap().value["items"][0]["review"];
    assert_eq!(review["status"], "assigned");
    assert_eq!(review["reviewerId"], "r");
    assert!(review.get("version").is_none() && review.get("notes").is_none());
}

#[test]
fn the_server_stamps_the_time_of_a_review() {
    let forged = with_review(
        &stored(),
        0,
        json!({"reviewerId": "r", "status": "assigned", "at": 5}),
    );
    let old = saved(forged);
    let at = old["items"][0]["review"]["at"].as_u64().unwrap();
    assert!(at > 5);
    let mut again = old.clone();
    again["items"][0]["review"]["at"] = json!(7);
    assert_eq!(
        save(&owner(), &old, again).unwrap().value["items"][0]["review"]["at"],
        at
    );
}

#[test]
fn an_approval_never_accepts_or_closes_the_task() {
    let task = &saved(approved())["items"][0];
    assert_eq!(task["status"], "active");
    assert!(task.get("acceptance").is_none());
}

#[test]
fn a_development_task_is_accepted_on_a_valid_review() {
    // F07 (97): a task with a repository is accepted on its valid review once its integration is marked
    // and its checks are confirmed (the mark and the review of its head are the preparation).
    let old = integration_tests::confirmed();
    let acc = &save(&owner(), &old, accept(&old, None)).unwrap().value["items"][0]["acceptance"];
    assert_eq!(acc["review"]["reviewerId"], "r");
    assert!(acc.get("acceptedWithoutReview").is_none());
}

#[test]
fn without_a_valid_review_only_a_marked_manual_acceptance_by_the_owner() {
    let assigned = saved(with_review(
        &stored(),
        0,
        json!({"reviewerId": "r", "status": "assigned"}),
    ));
    let annulled = {
        let old = saved(approved());
        let mut next = old.clone();
        next["items"][0]["output"]["text"] = json!("Patch v2");
        save(&owner(), &old, next).unwrap().value
    };
    for (board, why) in [
        (stored(), "none"),
        (assigned, "not_approved"),
        (annulled, "not_approved"),
    ] {
        assert_eq!(
            save(&owner(), &board, accept(&board, None)).err(),
            Some(acceptance::REVIEW_REQUIRED),
            "{why}"
        );
        for blank in ["", "   "] {
            assert_eq!(
                save(&owner(), &board, accept(&board, Some(blank))).err(),
                Some(acceptance::REASON_REQUIRED)
            );
        }
        // F07 (103): a task with a repository has no acceptance by hand past the review, with a reason too.
        assert_eq!(
            save(
                &owner(),
                &board,
                accept(&board, Some("Hotfix, reviewed by hand"))
            )
            .err(),
            Some(acceptance::NOT_INTEGRATED),
            "{why}"
        );
        // The review has not passed: its state is what the acceptance by hand used to record.
        assert_eq!(state(&world(), &board, "t1")["outcome"], why);
        assert_ne!(board["items"][0]["review"]["status"], "approved");
    }
    // A member never accepts, marked or not.
    let board = stored();
    assert!(save(&actor("a", false), &board, accept(&board, Some("because"))).is_err());
}

#[test]
fn an_approval_of_an_older_version_does_not_count() {
    // Stored as it was before a result changed outside this rule (older data).
    let mut board = saved(approved());
    board["items"][0]["output"] = json!({"text": "Patch v2", "agentId": "a", "at": 2000});
    assert_eq!(
        save(&owner(), &board, accept(&board, Some("Checked by hand"))).err(),
        Some(acceptance::NOT_INTEGRATED)
    );
    assert_eq!(state(&world(), &board, "t1")["outcome"], "stale");
}

#[test]
fn the_mark_is_refused_where_it_is_not_needed() {
    let old = saved(approved());
    assert_eq!(
        save(&owner(), &old, accept(&old, Some("why not"))).err(),
        Some(acceptance::MARK_NOT_NEEDED)
    );
    let mut ask = stored();
    ask["items"][1]["status"] = json!("done");
    ask["items"][1]["acceptance"] =
        json!({"outputAgentId": "a", "outputAt": 1000, "acceptedWithoutReview": {"reason": "x"}});
    assert_eq!(
        save(&owner(), &stored(), ask).err(),
        Some(acceptance::MARK_NOT_NEEDED)
    );
}

#[test]
fn an_ordinary_task_is_accepted_as_before() {
    let mut next = stored();
    next["items"][1]["status"] = json!("done");
    next["items"][1]["acceptance"] = json!({"outputAgentId": "a", "outputAt": 1000});
    let acc = &save(&owner(), &stored(), next).unwrap().value["items"][1]["acceptance"];
    assert!(acc.get("review").is_none() && acc.get("acceptedWithoutReview").is_none());
}

fn verdict(reviewer: &str, status: &str) -> Value {
    with_review(
        &stored(),
        0,
        json!({"reviewerId": reviewer, "status": status, "version": v1()}),
    )
}

#[test]
fn the_rule_reads_the_actual_models_from_the_stored_crew_inside_a_save() {
    // F91 risk: the crew is read inside the assignments rule. A read takes no documents lock; a hang
    // here (a deadlock) fails the test instead of stopping the run.
    super::super::ensure_catalog();
    let dir =
        std::env::temp_dir().join(format!("hh-f91-review-{}-{}", std::process::id(), now_ms()));
    std::fs::create_dir_all(dir.join("state")).unwrap();
    let (members, subscriptions) = crew();
    let project = json!({"revision": 1, "records": {"shared/crew": {"revision": 1,
        "value": {"members": members, "subscriptions": subscriptions}}}});
    std::fs::write(dir.join("state/project.json"), project.to_string()).unwrap();
    let store = app_platform::storage::Store::new(dir.clone(), 8 * 1024 * 1024);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let saved = store.scoped(|| {
            let known = super::save(&owner(), &stored(), approved()).map(|c| c.value);
            let stranger =
                super::save(&owner(), &stored(), verdict("stranger", "approved")).map(|c| c.value);
            (known, stranger)
        });
        let _ = tx.send(saved);
    });
    let saved = rx.recv_timeout(std::time::Duration::from_secs(30));
    let _ = std::fs::remove_dir_all(&dir);
    let (known, stranger) = saved.expect("the saves finish");
    // A member the crew does not know is unknown in any composition: membership is checked before any fact.
    assert_eq!(stranger.err(), Some(review::MODEL_UNKNOWN));
    // What the rule can read of the crew depends on the composition: `shared/crew` is read through its
    // owner, the crew slice. The full build has it; a selective build (APP_SLICE, e.g. the isolated check
    // `npm run check -- shared/assignments`) has it only when it selects it.
    let with_crew =
        option_env!("APP_SLICE").is_none_or(|ids| ids.split(',').any(|id| id == "shared/crew"));
    if with_crew {
        // With crew, the stored record is read and the author is a member, but no turn of the author is
        // known on this task (no `turnAt`) and no line reported a model: not confirmed, and the models
        // chosen in the crew record do not stand in.
        assert_eq!(known.err(), Some(review::MODEL_UNREPORTED));
    } else {
        // Without crew, no one reads the crew record: the author is not known as a member either, so the
        // refusal is the membership one, never taken on trust.
        assert_eq!(known.err(), Some(review::MODEL_UNKNOWN));
    }
}

#[test]
fn a_verdict_records_the_actual_models_not_what_the_client_says() {
    let mut forged = verdict("r", "approved");
    forged["items"][0]["review"]["models"] = json!({"author": "x", "reviewer": "y"});
    assert_eq!(saved(forged)["items"][0]["review"]["models"], models_a_r());
}

#[test]
fn the_same_model_that_ran_is_one_model_whatever_was_chosen() {
    for status in ["reviewing", "changes", "approved"] {
        // Chosen alike and ran alike.
        assert_eq!(
            save(&owner(), &stored(), verdict("same", status)).err(),
            Some(review::SAME_MODEL)
        );
        // Chosen differently (gpt on another provider) but ran the author's model: the same model.
        assert_eq!(
            save(&owner(), &stored(), verdict("alt", status)).err(),
            Some(review::SAME_MODEL),
            "{status}"
        );
    }
}

#[test]
fn another_model_that_ran_is_another_model_even_when_the_same_was_chosen() {
    // `fresh` chose opus like the author but ran claude-sonnet-4: the verdict stands, with what ran.
    let review = saved(verdict("fresh", "approved"))["items"][0]["review"].clone();
    assert_eq!(review["status"], "approved");
    assert_eq!(
        review["models"]["reviewer"],
        json!({"provider": "anthropic", "model": "claude-sonnet-4", "source": "journal"})
    );
    assert_eq!(
        saved(approved())["items"][0]["review"]["models"],
        models_a_r()
    );
}

#[test]
fn a_model_not_confirmed_on_one_side_is_no_other_model() {
    // The reviewer's line reported nothing: its chosen model (or none, or a blank) does not stand in.
    for quiet in ["twin", "plain"] {
        assert_eq!(
            save(&owner(), &stored(), verdict(quiet, "approved")).err(),
            Some(review::MODEL_UNREPORTED),
            "{quiet}"
        );
    }
    let silent_reviewer = world().reports("r", review::Ran::NotReported);
    assert_eq!(
        save_in(&silent_reviewer, &owner(), &stored(), approved()).err(),
        Some(review::MODEL_UNREPORTED)
    );
    let blank_report = world().reports("r", reported(" ", "protocol"));
    assert_eq!(
        save_in(&blank_report, &owner(), &stored(), approved()).err(),
        Some(review::MODEL_UNREPORTED)
    );
    // The author's line reported nothing: the same.
    let silent_author = world().reports("a", review::Ran::NotReported);
    assert_eq!(
        save_in(&silent_author, &owner(), &stored(), approved()).err(),
        Some(review::MODEL_UNREPORTED)
    );
    // A member the crew does not know is not taken on trust.
    for unknown in ["nobody", "stranger"] {
        assert_eq!(
            save(&owner(), &stored(), verdict(unknown, "approved")).err(),
            Some(review::MODEL_UNKNOWN),
            "{unknown}"
        );
    }
    // Being assigned does not need a model yet.
    assert!(
        save(
            &owner(),
            &stored(),
            with_review(
                &stored(),
                0,
                json!({"reviewerId": "nobody", "status": "assigned"})
            )
        )
        .is_ok()
    );
}

#[test]
fn a_model_confirmed_on_neither_side_is_no_other_model_nor_the_same() {
    // Chosen differently (opus and gpt), reported by neither: not independent, and not "the same" either.
    let silent = world()
        .reports("a", review::Ran::NotReported)
        .reports("r", review::Ran::NotReported);
    assert_eq!(
        save_in(&silent, &owner(), &stored(), approved()).err(),
        Some(review::MODEL_UNREPORTED)
    );
    // Neither chose a model and neither reported one: no default is assumed for either.
    let defaults = world().reports("a", review::Ran::NotReported);
    assert_eq!(
        save_in(&defaults, &owner(), &stored(), verdict("twin", "approved")).err(),
        Some(review::MODEL_UNREPORTED)
    );
}

#[test]
fn without_the_facts_of_the_live_lines_the_review_waits() {
    for side in ["a", "r"] {
        let offline = world().offline(side);
        assert_eq!(
            save_in(&offline, &owner(), &stored(), approved()).err(),
            Some(review::FACTS_UNAVAILABLE),
            "{side}"
        );
    }
    // A stored approval is not valid while the facts cannot be had or a model is not reported, and the
    // acceptance journal says which.
    let board = saved(approved());
    let offline = world().offline("r");
    assert_eq!(
        state(&offline, &board, "t1")["outcome"],
        "model_facts_unavailable"
    );
    assert_eq!(
        save_in(
            &offline,
            &owner(),
            &board,
            accept(&board, Some("Checked by hand"))
        )
        .err(),
        Some(acceptance::NOT_INTEGRATED)
    );
    assert_eq!(
        save_in(&offline, &owner(), &board, accept(&board, None)).err(),
        Some(acceptance::REVIEW_REQUIRED)
    );
}

#[test]
fn an_approval_stands_when_the_fact_of_a_turn_is_gone() {
    // The author or the reviewer moved to another subscription: nothing about the turns changed.
    let old = handed_out();
    let board = save_checked(
        &owner(),
        &old,
        approve(&old),
        &|turn| world().models(turn),
        &packets(vec![("r", "t1", 3500, "c1", SHA_C1)]),
    )
    .unwrap()
    .value;
    for side in ["a", "r"] {
        let moved = world().reports(side, review::Ran::NotReported);
        let told = review_state(
            &board,
            "t1",
            &|turn| moved.models(turn),
            &packets(vec![]),
            &built(SHA_C1),
        );
        assert_eq!(told["outcome"], "valid", "{side}");
    }
    let marked = integration_tests::confirmed();
    let moved = world().reports("a", review::Ran::NotReported);
    assert!(save_in(&moved, &owner(), &marked, accept(&marked, None)).is_ok());
}

#[test]
fn a_changed_model_annuls_the_review_like_a_new_result() {
    let old = saved(approved());
    for (who, model) in [("r", "gpt-5-mini"), ("a", "claude-sonnet-4")] {
        let changed = world().reports(who, reported(model, "journal"));
        let mut edit = old.clone();
        edit["items"][0]["detail"] = json!("unrelated edit");
        let review =
            save_in(&changed, &owner(), &old, edit).unwrap().value["items"][0]["review"].clone();
        assert_eq!(review["status"], "assigned", "{model}");
        assert!(review.get("models").is_none() && review.get("version").is_none());
        // Accepting in the same save finds no valid review either.
        assert_eq!(
            save_in(&changed, &owner(), &old, accept(&old, None)).err(),
            Some(acceptance::REVIEW_REQUIRED)
        );
    }
    // The crew unread: nothing is annulled in the save, but the acceptance does not take it on trust.
    let blind = World {
        crew: (vec![], vec![]),
        ..world()
    };
    let kept = save_in(&blind, &owner(), &old, old.clone()).unwrap().value;
    assert_eq!(kept["items"][0]["review"]["status"], "approved");
    assert_eq!(
        save_in(
            &blind,
            &owner(),
            &old,
            accept(&old, Some("Crew offline, checked by hand"))
        )
        .err(),
        Some(acceptance::NOT_INTEGRATED)
    );
    assert_eq!(state(&blind, &old, "t1")["outcome"], "model_unconfirmed");
    // An unchanged crew keeps it, and the acceptance records the models (the integration marked and the
    // checks confirmed, F07).
    let marked = integration_tests::confirmed();
    let acc = &save(&owner(), &marked, accept(&marked, None))
        .unwrap()
        .value["items"][0]["acceptance"];
    assert_eq!(acc["review"]["models"]["reviewer"]["provider"], "openai");
}

fn state(world: &World, board: &Value, task: &str) -> Value {
    review_state(
        board,
        task,
        &|turn| world.models(turn),
        &packets(vec![("r", "t1", 3500, "c1", SHA_C1)]),
        &built(SHA_C1),
    )
}

#[test]
fn review_state_tells_task_copies_whether_the_review_is_valid_now() {
    let old = handed_out();
    let board = save_checked(
        &owner(),
        &old,
        approve(&old),
        &|turn| world().models(turn),
        &packets(vec![("r", "t1", 3500, "c1", SHA_C1)]),
    )
    .unwrap()
    .value;
    assert_eq!(
        state(&world(), &board, "t1"),
        json!({"outcome": "valid", "reviewerId": "r", "commit": "c1", "executorIds": ["a", "b"]})
    );
    assert_eq!(state(&world(), &stored(), "t1")["outcome"], "none");
    assert_eq!(
        state(&world(), &stored(), "t2")["outcome"],
        "not_development"
    );
    assert_eq!(state(&world(), &stored(), "t9")["outcome"], "no_task");
    // Another model ran since the verdict: stale. A crew that cannot be read confirms no model.
    let changed = world().reports("r", reported("gpt-5-mini", "protocol"));
    assert_eq!(state(&changed, &board, "t1")["outcome"], "stale");
    let blind = World {
        crew: (vec![], vec![]),
        ..world()
    };
    assert_eq!(state(&blind, &board, "t1")["outcome"], "model_unconfirmed");
}

#[test]
fn a_manual_acceptance_without_review_never_makes_the_review_valid() {
    let assigned = saved(with_review(
        &stored(),
        0,
        json!({"reviewerId": "r", "status": "assigned"}),
    ));
    assert_eq!(
        save(&owner(), &assigned, accept(&assigned, Some("Owner's call"))).err(),
        Some(acceptance::NOT_INTEGRATED)
    );
    assert_eq!(state(&world(), &assigned, "t1")["outcome"], "not_approved");
}

#[test]
fn only_the_owner_asks_for_the_review_state() {
    let member = actor("a", false);
    assert!(matches!(
        super::super::operations::handle(&member, "review_state", json!({"taskId": "t1"})),
        Err(app_platform::operations::OperationError::Forbidden)
    ));
}

#[test]
fn a_verdict_of_changes_gives_the_task_back_to_its_author_with_notes() {
    let mut done = stored();
    done["items"][0]["status"] = json!("done");
    let old = save(&owner(), &stored(), done).unwrap().value;
    let changes = with_review(
        &old,
        0,
        json!({"reviewerId": "r", "status": "changes", "version": v1(), "notes": "Add a test"}),
    );
    let task = &save(&owner(), &old, changes).unwrap().value["items"][0];
    assert_eq!(task["status"], "active");
    assert_eq!(task["ownerIds"], json!(["a", "b"]));
    assert_eq!(task["output"]["text"], "Patch v1");
    // Saved again as it is, it does not move the task a second time.
    let mut later = save(
        &owner(),
        &old,
        with_review(
            &old,
            0,
            json!({"reviewerId": "r", "status": "changes", "version": v1(), "notes": "Add a test"}),
        ),
    )
    .unwrap()
    .value;
    later["items"][0]["status"] = json!("blocked");
    later["items"][0]["reason"] = json!("Waiting for the fixture");
    let kept = save(&owner(), &later.clone(), later).unwrap().value;
    assert_eq!(kept["items"][0]["status"], "blocked");
    // Changes need notes for the author.
    for notes in [Value::Null, json!(""), json!("  ")] {
        let mut review = json!({"reviewerId": "r", "status": "changes", "version": v1()});
        if !notes.is_null() {
            review["notes"] = notes;
        }
        assert_eq!(
            save(&owner(), &stored(), with_review(&stored(), 0, review)).err(),
            Some(review::NOTES_REQUIRED)
        );
    }
}

#[test]
fn a_reviewer_turn_that_failed_goes_back_to_assigned_with_a_code_and_no_verdict() {
    for code in ["reviewer_offline", "limit", "paused"] {
        let review = json!({"reviewerId": "r", "status": "assigned", "code": code});
        let task = &saved(with_review(&stored(), 0, review))["items"][0];
        assert_eq!(task["review"]["code"], code);
        assert!(task.get("acceptance").is_none());
    }
    for (status, code) in [("approved", "limit"), ("assigned", "tired")] {
        let mut review =
            json!({"reviewerId": "r", "status": status, "version": v1(), "code": code});
        if status == "assigned" {
            review.as_object_mut().unwrap().remove("version");
        }
        assert_eq!(
            save(&owner(), &stored(), with_review(&stored(), 0, review)).err(),
            Some(review::FORMAT)
        );
    }
}

/// The live lookup over facts kept as providers keeps them: `(member, task, at, model)`, answered for the
/// member's subscription now, the same task and a turn not before `since` (as `providers::ran::read`).
/// Providers keeps one fact per member and task, its last turn's: of several here the latest counts.
fn facts(
    kept: Vec<(&'static str, &'static str, u64, &'static str)>,
) -> impl Fn(&review::Turn<'_>) -> Result<review::Confirmed, &'static str> {
    let (members, subscriptions) = crew();
    move |turn: &review::Turn<'_>| {
        let ran = review::ran_of(&members, turn, |q: &app_platform::facts::RanQuery| {
            kept.iter()
                .filter(|f| f.0 == q.agent_id && f.1 == q.task_id)
                .max_by_key(|f| f.2)
                .filter(|f| f.2 >= q.since)
                .map(|f| app_platform::facts::RanModel {
                    provider: "ignored".into(),
                    model: f.3.into(),
                    source: "protocol".into(),
                    at: f.2,
                })
        });
        review::model_in(&members, &subscriptions, turn.member, ran)
    }
}

/// `t1` handed out at 500, its result at 1000, the reviewer's review stored (reviewing) at 3000.
fn handed_out() -> Value {
    let mut board = stored();
    board["items"][0]["turnAt"] = json!(500);
    board["items"][0]["review"] = json!({"reviewerId": "r", "status": "reviewing", "at": 3000});
    board
}

fn approve(old: &Value) -> Value {
    with_review(
        old,
        0,
        json!({"reviewerId": "r", "status": "approved", "version": v1()}),
    )
}

#[test]
fn the_turn_asked_is_the_members_own_on_this_task_since_it_was_handed_out() {
    let (members, _) = crew();
    let asked = std::cell::RefCell::new(vec![]);
    let turn = review::Turn {
        member: "r",
        task: "t1",
        since: Some(3000),
    };
    let ran = review::ran_of(&members, &turn, |q: &app_platform::facts::RanQuery| {
        asked.borrow_mut().push(q.clone());
        None
    });
    assert_eq!(ran, review::Ran::NotReported);
    assert_eq!(
        asked.into_inner(),
        vec![app_platform::facts::RanQuery {
            agent_id: "r".into(),
            subscription_id: "s2".into(),
            task_id: "t1".into(),
            since: 3000,
        }]
    );
    // No turn start known, or a member without a subscription: nothing is asked, nothing is confirmed.
    for (member, since) in [("r", None), ("nobody", Some(1))] {
        let turn = review::Turn {
            member,
            task: "t1",
            since,
        };
        let ran = review::ran_of(&members, &turn, |_: &app_platform::facts::RanQuery| {
            panic!("not asked")
        });
        assert_eq!(ran, review::Ran::NotReported);
    }
}

#[test]
fn a_model_reported_before_the_turn_was_handed_out_is_not_this_turns() {
    let old = handed_out();
    let both_now = facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", 3600, "gpt-5"),
    ]);
    let review = super::save_with(&owner(), &old, approve(&old), &both_now)
        .unwrap()
        .value["items"][0]["review"]
        .clone();
    assert_eq!(review["status"], "approved");
    assert_eq!(review["models"]["author"]["model"], "claude-opus-4");
    // The author's fact is older than `turnAt`, or the reviewer's older than the stored review.
    for stale in [
        facts(vec![
            ("a", "t1", 400, "claude-opus-4"),
            ("r", "t1", 3600, "gpt-5"),
        ]),
        facts(vec![
            ("a", "t1", 600, "claude-opus-4"),
            ("r", "t1", 2900, "gpt-5"),
        ]),
        facts(vec![
            ("a", "t2", 600, "claude-opus-4"),
            ("r", "t1", 3600, "gpt-5"),
        ]),
    ] {
        assert_eq!(
            super::save_with(&owner(), &old, approve(&old), &stale).err(),
            Some(review::MODEL_UNREPORTED)
        );
    }
    // A stored document without `turnAt` knows no turn of the author: not confirmed either.
    let mut older = old.clone();
    older["items"][0].as_object_mut().unwrap().remove("turnAt");
    assert_eq!(
        super::save_with(&owner(), &older, approve(&older), &both_now).err(),
        Some(review::MODEL_UNREPORTED)
    );
    // Checked again later, the reviewer's turn counts since the version it looked at.
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let board = super::save_checked(&owner(), &old, approve(&old), &both_now, &turns)
        .unwrap()
        .value;
    let state_with =
        |models: review::Models<'_>| review_state(&board, "t1", models, &turns, &built(SHA_C1));
    assert_eq!(state_with(&both_now)["outcome"], "valid");
    let early = facts(vec![
        ("a", "t1", 400, "claude-opus-4"),
        ("r", "t1", 3600, "gpt-5"),
    ]);
    // A fact from before the turn says nothing about it: what the verdict was stored with stands.
    assert_eq!(state_with(&early)["outcome"], "valid");
}

#[test]
fn a_version_time_sent_by_a_client_is_not_taken() {
    // The reviewer's turn is counted later since the result's time, which the server stamps: a verdict
    // must name exactly that time, so a client cannot move it back to let an older turn count.
    let old = handed_out();
    let both_now = facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", 3600, "gpt-5"),
    ]);
    for at in [1, 999, 1001] {
        let mut moved = approve(&old);
        moved["items"][0]["review"]["version"]["at"] = json!(at);
        assert_eq!(
            super::save_with(&owner(), &old, moved, &both_now).err(),
            Some(review::OTHER_VERSION),
            "{at}"
        );
    }
    // Nor in a stored approval afterwards: the save refuses it, and a stored one that names another
    // time is no valid review.
    let board = super::save_with(&owner(), &old, approve(&old), &both_now)
        .unwrap()
        .value;
    let mut moved = board.clone();
    moved["items"][0]["review"]["version"]["at"] = json!(1);
    assert_eq!(
        super::save_with(&owner(), &board, moved.clone(), &both_now).err(),
        Some(review::OTHER_VERSION)
    );
    assert_eq!(
        review_state(
            &moved,
            "t1",
            &both_now,
            &packets(vec![("r", "t1", 3500, "c1", SHA_C1)]),
            &built(SHA_C1)
        )["outcome"],
        "stale"
    );
}

fn pending() -> Value {
    let mut board = stored();
    board["items"][0]["status"] = json!("pending");
    board
}

fn turn_at(board: &Value) -> Option<u64> {
    board["items"][0]["turnAt"].as_u64()
}

#[test]
fn a_task_that_becomes_active_is_handed_out_now() {
    let before = now_ms();
    let mut next = pending();
    next["items"][0]["status"] = json!("active");
    let active = save(&owner(), &pending(), next).unwrap().value;
    let at = turn_at(&active).expect("stamped");
    assert!(at >= before && at <= now_ms());
    // A new task that starts active is handed out too; one that waits is not.
    let mut fresh = stored();
    fresh["items"].as_array_mut().unwrap().clear();
    let mut added = stored();
    // No repository is chosen anew, so the departments are not asked.
    added["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("repository");
    added["items"][1]["status"] = json!("pending");
    let saved = save(&owner(), &fresh, added).unwrap().value;
    assert!(saved["items"][0]["turnAt"].as_u64().is_some());
    assert!(saved["items"][1].get("turnAt").is_none());
}

#[test]
fn saving_an_active_task_again_does_not_move_its_turn() {
    let mut next = pending();
    next["items"][0]["status"] = json!("active");
    let active = save(&owner(), &pending(), next).unwrap().value;
    let at = turn_at(&active);
    let mut edit = active.clone();
    edit["items"][0]["detail"] = json!("more");
    let again = save(&owner(), &active, edit).unwrap().value;
    assert_eq!(turn_at(&again), at);
    // Done, it keeps the turn it was done in (the acceptance checks the review with it).
    let mut done = again.clone();
    done["items"][0]["status"] = json!("done");
    assert_eq!(turn_at(&save(&owner(), &again, done).unwrap().value), at);
    // An older document without one gets none: nothing is made up for the past.
    let mut edit = stored();
    edit["items"][0]["detail"] = json!("more");
    let kept = save(&owner(), &stored(), edit).unwrap().value;
    assert!(kept["items"][0].get("turnAt").is_none());
    assert!(kept["items"][1].get("turnAt").is_none());
}

#[test]
fn a_task_given_back_after_changes_is_handed_out_anew() {
    let mut done = stored();
    done["items"][0]["status"] = json!("done");
    let mut old = save(&owner(), &stored(), done).unwrap().value;
    old["items"][0]["turnAt"] = json!(1);
    let before = now_ms();
    let changes = with_review(
        &old,
        0,
        json!({"reviewerId": "r", "status": "changes", "version": v1(), "notes": "Add a test"}),
    );
    let task = &save(&owner(), &old, changes).unwrap().value["items"][0];
    assert_eq!(task["status"], "active");
    assert!(task["turnAt"].as_u64().is_some_and(|at| at >= before));
}

#[test]
fn a_turn_start_sent_by_a_client_is_not_taken() {
    // Set, moved or dropped by the client: the server's value stands.
    let mut next = pending();
    next["items"][0]["status"] = json!("active");
    next["items"][0]["turnAt"] = json!(5);
    let active = save(&owner(), &pending(), next).unwrap().value;
    let at = turn_at(&active);
    assert_ne!(at, Some(5));
    let mut moved = active.clone();
    moved["items"][0]["turnAt"] = json!(9_999_999_999_999u64);
    assert_eq!(turn_at(&save(&owner(), &active, moved).unwrap().value), at);
    let mut dropped = active.clone();
    dropped["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("turnAt");
    assert_eq!(
        turn_at(&save(&owner(), &active, dropped).unwrap().value),
        at
    );
    // A task that is not handed out gets none from a client either.
    let mut invented = stored();
    invented["items"][1]["turnAt"] = json!(5);
    assert!(
        save(&owner(), &stored(), invented).unwrap().value["items"][1]
            .get("turnAt")
            .is_none()
    );
    // A member's save is no different.
    let mut member = active.clone();
    member["items"][0]["turnAt"] = json!(5);
    assert_eq!(
        turn_at(&save(&actor("a", false), &active, member).unwrap().value),
        at
    );
}

/// The stored board with the result of `t1` by a member the crew does not know.
fn by_stranger() -> Value {
    let mut board = stored();
    board["items"][0]["ownerIds"] = json!(["stranger", "b"]);
    board["items"][0]["output"]["agentId"] = json!("stranger");
    board
}

#[test]
fn a_member_the_crew_does_not_know_is_refused_as_unknown_before_any_fact() {
    let silent_a = world().reports("a", review::Ran::NotReported);
    let silent_r = world().reports("r", review::Ran::NotReported);
    let reported_stranger = world().reports("stranger", reported("claude-opus-4", "journal"));
    let offline_a = world().offline("a");
    let offline_r = world().offline("r");
    let cases: [(&str, &World, Value, Value, &str); 6] = [
        // A stranger author, though a fact is there for it.
        (
            "stranger author, fact present",
            &reported_stranger,
            by_stranger(),
            approve(&by_stranger()),
            review::MODEL_UNKNOWN,
        ),
        // A stranger reviewer, while the author has no fact: unknown, not "unreported".
        (
            "stranger reviewer, author without a fact",
            &silent_a,
            stored(),
            verdict("stranger", "approved"),
            review::MODEL_UNKNOWN,
        ),
        (
            "stranger reviewer, author's facts unavailable",
            &offline_a,
            stored(),
            verdict("stranger", "approved"),
            review::MODEL_UNKNOWN,
        ),
        // Both in the crew, one without a fact.
        (
            "author without a fact",
            &silent_a,
            stored(),
            approved(),
            review::MODEL_UNREPORTED,
        ),
        (
            "reviewer without a fact",
            &silent_r,
            stored(),
            approved(),
            review::MODEL_UNREPORTED,
        ),
        (
            "reviewer's facts unavailable",
            &offline_r,
            stored(),
            approved(),
            review::FACTS_UNAVAILABLE,
        ),
    ];
    for (case, world, old, next, refusal) in cases {
        assert_eq!(
            save_in(world, &owner(), &old, next).err(),
            Some(refusal),
            "{case}"
        );
    }
}

// ---- F91 R4: a review is valid only for the changes its reviewer's turn really carried ----------------

/// The packet the server builds for `t1` at commit `c1`, as a sha-256.
const SHA_C1: &str = "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1";
const SHA_OTHER: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The packet facts as providers keeps them (R3): `(member, task, at, commit, sha)`, answered for the
/// member's latest turn on that task not before `since`; no turn start known, no packet.
fn packets(
    kept: Vec<(&'static str, &'static str, u64, &'static str, &'static str)>,
) -> impl Fn(&review::Turn<'_>) -> Result<Option<review::Packet>, &'static str> {
    move |turn: &review::Turn<'_>| {
        let Some(since) = turn.since else {
            return Ok(None);
        };
        Ok(kept
            .iter()
            .filter(|f| f.0 == turn.member && f.1 == turn.task && f.2 >= since)
            .max_by_key(|f| f.2)
            .map(|f| review::Packet {
                commit: f.3.into(),
                sha256: f.4.into(),
                at: f.2,
            }))
    }
}

/// task-copies building the packet of `t1` at `c1` now (R1): `sha`; of anything else, none.
fn built(sha: &'static str) -> impl Fn(&str, &str) -> Result<String, &'static str> {
    move |task: &str, commit: &str| {
        if task == "t1" && commit == "c1" {
            Ok(sha.to_owned())
        } else {
            Err("no_packet")
        }
    }
}

/// The models of `a` (handed out at 500, reported at 600) and `r` (reported at 3600, after its packet at
/// 3500).
fn both_now() -> impl Fn(&review::Turn<'_>) -> Result<review::Confirmed, &'static str> {
    facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", 3600, "gpt-5"),
    ])
}

/// `r`'s approval of `t1` stored over [`handed_out`] (reviewing at 3000), with the packet facts given.
fn approved_with(
    turns: &dyn Fn(&review::Turn<'_>) -> Result<Option<review::Packet>, &'static str>,
    client_commit: Option<&str>,
) -> Value {
    let old = handed_out();
    let mut verdict = approve(&old);
    if let Some(commit) = client_commit {
        verdict["items"][0]["review"]["version"]["commit"] = json!(commit);
    }
    save_checked(&owner(), &old, verdict, &both_now(), turns)
        .unwrap()
        .value
}

fn outcome_of(
    board: &Value,
    turns: &dyn Fn(&review::Turn<'_>) -> Result<Option<review::Packet>, &'static str>,
    now: &dyn Fn(&str, &str) -> Result<String, &'static str>,
) -> Value {
    review_state(board, "t1", &both_now(), turns, now)
}

#[test]
fn an_approval_without_a_turn_that_carried_the_changes_is_not_valid() {
    // The reviewer ran (its model is confirmed) and was approved, but no packet went into its turn: the
    // models alone make no valid review, and the commit a client names is not stored.
    let none = packets(vec![]);
    let board = approved_with(&none, Some("c1"));
    let review = &board["items"][0]["review"];
    assert_eq!(review["status"], "approved");
    assert!(review["version"].get("commit").is_none(), "{review}");
    assert!(review.get("packet").is_none(), "{review}");
    assert_eq!(
        outcome_of(&board, &none, &built(SHA_C1)),
        json!({"outcome": "review_unverified", "reason": "no_packet_turn"})
    );
    // A packet only from before the review was stored (3000) is not the reviewer's turn on it.
    let before = packets(vec![("r", "t1", 2900, "c1", SHA_C1)]);
    let board = approved_with(&before, None);
    assert!(
        board["items"][0]["review"]["version"]
            .get("commit")
            .is_none()
    );
    assert_eq!(
        outcome_of(&board, &before, &built(SHA_C1))["outcome"],
        "review_unverified"
    );
}

#[test]
fn the_commit_of_a_review_is_the_servers_from_the_packet_never_the_clients() {
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    for client in [None, Some("c1"), Some("evil")] {
        let board = approved_with(&turns, client);
        let review = &board["items"][0]["review"];
        assert_eq!(review["version"]["commit"], "c1", "{client:?}");
        assert_eq!(
            review["packet"],
            json!({"commit": "c1", "packetSha256": SHA_C1, "since": 3000})
        );
        assert_eq!(
            outcome_of(&board, &turns, &built(SHA_C1)),
            json!({"outcome": "valid", "reviewerId": "r", "commit": "c1", "executorIds": ["a", "b"]}),
            "{client:?}"
        );
    }
    // A client that changes the stored commit (or the packet) gets the server's back. The verdict is
    // checked anew then, since the approval was stored (now): the reviewer's turn here is a later one.
    let late = u64::MAX - 1;
    let late_turns = packets(vec![("r", "t1", late, "c1", SHA_C1)]);
    let late_models = facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", late + 1, "gpt-5"),
    ]);
    let old = handed_out();
    let board = save_checked(&owner(), &old, approve(&old), &late_models, &late_turns)
        .unwrap()
        .value;
    let mut moved = board.clone();
    moved["items"][0]["review"]["version"]["commit"] = json!("evil");
    moved["items"][0]["review"]["packet"]["commit"] = json!("evil");
    let again = save_checked(&owner(), &board, moved, &late_models, &late_turns)
        .unwrap()
        .value;
    assert_eq!(again["items"][0]["review"]["version"]["commit"], "c1");
    assert_eq!(again["items"][0]["review"]["packet"]["commit"], "c1");
    // A stored review whose commit is not its packet's (written past the rule) is not valid.
    let board = approved_with(&turns, None);
    let mut forged = board.clone();
    forged["items"][0]["review"]["version"]["commit"] = json!("evil");
    assert_eq!(
        outcome_of(&forged, &turns, &built(SHA_C1)),
        json!({"outcome": "review_unverified", "reason": "other_commit"})
    );
}

#[test]
fn a_later_turn_on_another_commit_or_another_packet_does_not_count() {
    let board = approved_with(&packets(vec![("r", "t1", 3500, "c1", SHA_C1)]), None);
    // The reviewer's latest turn since then carried another commit: the review is not of it.
    let later = packets(vec![
        ("r", "t1", 3500, "c1", SHA_C1),
        ("r", "t1", 4000, "c2", SHA_OTHER),
    ]);
    assert_eq!(
        outcome_of(&board, &later, &built(SHA_C1)),
        json!({"outcome": "review_unverified", "reason": "other_commit"})
    );
    // The same commit, but the packet in the turn is not the one stored.
    let other = packets(vec![("r", "t1", 3500, "c1", SHA_OTHER)]);
    assert_eq!(
        outcome_of(&board, &other, &built(SHA_C1)),
        json!({"outcome": "review_unverified", "reason": "packet_changed"})
    );
    // The packet built now for that commit is not the one the reviewer got.
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    assert_eq!(
        outcome_of(&board, &turns, &built(SHA_OTHER)),
        json!({"outcome": "review_unverified", "reason": "packet_changed"})
    );
    // No fact of the turn any more (another subscription, newer turns): what was stored stands.
    assert_eq!(
        outcome_of(&board, &packets(vec![]), &built(SHA_C1))["outcome"],
        "valid"
    );
}

#[test]
fn without_a_packet_now_or_the_facts_the_review_stays_unverified() {
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let board = approved_with(&turns, None);
    // task-copies builds no packet (too large, sensitive files, no access).
    for reason in ["no_packet", "too_large", "sensitive_files", "no_access"] {
        let refused = move |_: &str, _: &str| -> Result<String, &'static str> { Err(reason) };
        assert_eq!(
            outcome_of(&board, &turns, &refused),
            json!({"outcome": "review_unverified", "reason": reason})
        );
    }
    // The facts of the turns cannot be had now.
    let offline =
        |_: &review::Turn<'_>| -> Result<Option<review::Packet>, &'static str> { Err("offline") };
    assert_eq!(
        outcome_of(&board, &offline, &built(SHA_C1)),
        json!({"outcome": "review_unverified", "reason": "packet_facts_unavailable"})
    );
    // And on the live facts, with no head and no packet given, no review is valid.
    assert_eq!(
        outcome_of(
            &board,
            &review::live_reviewed(),
            &review::given_packet(None, &Value::Null)
        )["outcome"],
        "review_unverified"
    );
}

#[test]
fn a_new_result_or_a_return_to_assigned_drops_the_packet() {
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let board = approved_with(&turns, None);
    let mut next = board.clone();
    next["items"][0]["output"] = json!({"text": "Patch v2", "agentId": "a", "at": 5000});
    let review = save_checked(&owner(), &board, next, &both_now(), &turns)
        .unwrap()
        .value["items"][0]["review"]
        .clone();
    assert_eq!(review["status"], "assigned");
    assert!(review.get("packet").is_none(), "{review}");
    assert!(review.get("version").is_none(), "{review}");
    let assigned = with_review(
        &board,
        0,
        json!({"reviewerId": "r", "status": "assigned", "packet": board["items"][0]["review"]["packet"]}),
    );
    let review = save_checked(&owner(), &board, assigned, &both_now(), &turns)
        .unwrap()
        .value["items"][0]["review"]
        .clone();
    assert!(review.get("packet").is_none(), "{review}");
}

// ---- F91: the hand-in a client writes is shown only: the server checks its shape and drops it with a new
// result or a new turn, and nothing it decides stands on it ---------------------------------------------

const HAND_IN_FORMAT: &str = "Проверьте сведения о сдаче работы";

fn with_hand_in(board: &Value, hand_in: Value) -> Value {
    let mut next = board.clone();
    next["items"][0]["handIn"] = hand_in;
    next
}

#[test]
fn a_hand_in_is_parsed_strictly_like_any_field_of_a_task() {
    for good in [
        json!({"outcome": "taken", "commit": "c1"}),
        json!({"outcome": "unchanged"}),
        json!({"outcome": "refused", "reason": "boundary_unavailable"}),
    ] {
        let after = save(&owner(), &stored(), with_hand_in(&stored(), good.clone())).unwrap();
        assert_eq!(after.value["items"][0]["handIn"], good);
    }
    for bad in [
        json!({"outcome": "maybe"}),
        json!({"outcome": "taken", "commit": ""}),
        json!({"outcome": "taken", "commit": "x".repeat(101)}),
        json!({"outcome": "taken", "commit": "c 1"}),
        json!({"outcome": "refused", "reason": "Not A Code"}),
        json!({"outcome": "refused", "reason": "r".repeat(65)}),
        json!({"outcome": "taken", "extra": 1}),
        json!({"reason": "busy"}),
        json!("taken"),
        json!(["taken"]),
        json!([]),
        json!(["taken", null, "c1"]),
        json!(1),
        json!(true),
    ] {
        let refused = save(&owner(), &stored(), with_hand_in(&stored(), bad.clone()));
        assert!(refused.is_err(), "{bad}");
    }
    assert_eq!(
        save(
            &owner(),
            &stored(),
            with_hand_in(&stored(), json!({"outcome": "maybe"}))
        )
        .err(),
        Some(HAND_IN_FORMAT)
    );
}

/// Every nested part of a task is an object or nothing: the same fields by position in an array are not
/// read as it (serde would take them), so the board is refused as unreadable; the objects pass as before.
#[test]
fn a_nested_part_of_a_task_given_as_an_array_is_refused() {
    for (field, array) in [
        ("output", json!(["Patch v1", "a", 1000])),
        ("repository", json!(["d1", "r1"])),
        ("handoff", json!(["a", "b", 1000, "Передаю"])),
        ("acceptance", json!(["x1", "owner-1", 1000, "h", "a", 1000])),
        ("handIn", json!(["taken"])),
    ] {
        let mut next = stored();
        next["items"][0][field] = array.clone();
        assert_eq!(
            save(&owner(), &stored(), next).err(),
            Some("Проверьте список задач и подцелей"),
            "{field}: {array}"
        );
    }
    let unchanged = save(&owner(), &stored(), stored()).unwrap();
    assert_eq!(
        unchanged.value["items"][0]["output"],
        stored()["items"][0]["output"]
    );
    assert_eq!(
        unchanged.value["items"][0]["repository"],
        stored()["items"][0]["repository"]
    );
}

#[test]
fn a_new_result_or_a_new_turn_drops_the_hand_in() {
    let old = save(
        &owner(),
        &stored(),
        with_hand_in(
            &stored(),
            json!({"outcome": "refused", "reason": "no_room"}),
        ),
    )
    .unwrap()
    .value;
    // A new result: the hand-in was about the old one, even when the same save brings one.
    let mut next = old.clone();
    next["items"][0]["output"]["text"] = json!("Patch v2");
    let after = save(&owner(), &old, next.clone()).unwrap().value;
    assert!(
        after["items"][0].get("handIn").is_none(),
        "{}",
        after["items"][0]
    );
    next["items"][0]["handIn"] = json!({"outcome": "taken", "commit": "c2"});
    let after = save(&owner(), &old, next).unwrap().value;
    assert!(after["items"][0].get("handIn").is_none());
    // A new turn: the task becomes active again.
    let mut waiting = old.clone();
    waiting["items"][0]["status"] = json!("pending");
    let waiting = save(&owner(), &old, waiting).unwrap().value;
    assert_eq!(waiting["items"][0]["handIn"]["reason"], "no_room");
    let mut again = waiting.clone();
    again["items"][0]["status"] = json!("active");
    let again = save(&owner(), &waiting, again).unwrap().value;
    assert!(again["items"][0].get("handIn").is_none());
    // The same result keeps it, and a hand-in written over the same result (a retry) is taken as written.
    let kept = save(&owner(), &old, old.clone()).unwrap().value;
    assert_eq!(kept["items"][0]["handIn"]["reason"], "no_room");
    let retried = with_hand_in(&old, json!({"outcome": "taken", "commit": "c1"}));
    let retried = save(&owner(), &old, retried).unwrap().value;
    assert_eq!(retried["items"][0]["handIn"]["outcome"], "taken");
    assert_eq!(retried["items"][0]["output"]["at"], 1000);
}

#[test]
fn a_forged_hand_in_makes_no_review_valid_and_a_refused_one_blocks_nothing_of_the_server() {
    // `taken` written by a client, but no packet in the reviewer's turn: not valid (R4 decides).
    let none = packets(vec![]);
    let old = with_hand_in(&handed_out(), json!({"outcome": "taken", "commit": "c1"}));
    let board = save_checked(&owner(), &old, approve(&old), &both_now(), &none)
        .unwrap()
        .value;
    assert_eq!(
        outcome_of(&board, &none, &built(SHA_C1)),
        json!({"outcome": "review_unverified", "reason": "no_packet_turn"})
    );
    // `refused` written by a client, with the packet of c1 in the reviewer's turn: valid, the hand-in
    // is not the server's word.
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let old = with_hand_in(
        &handed_out(),
        json!({"outcome": "refused", "reason": "boundary_unavailable"}),
    );
    let board = save_checked(&owner(), &old, approve(&old), &both_now(), &turns)
        .unwrap()
        .value;
    assert_eq!(
        outcome_of(&board, &turns, &built(SHA_C1)),
        json!({"outcome": "valid", "reviewerId": "r", "commit": "c1", "executorIds": ["a", "b"]})
    );
}

/// R1: the packet task-copies built and gives with `review_state`, as `packet_answer` reads it.
#[test]
fn the_packet_built_now_is_read_from_task_copies_answer_strictly() {
    let c = "c".repeat(40);
    let sha = "ab".repeat(32);
    let built = json!({"outcome": "built", "commit": c, "packet": "diff …", "packetSha256": sha});
    assert_eq!(review::packet_answer(&built, &c), Ok(sha.clone()));
    for reason in [
        "no_access",
        "sensitive_files",
        "submodule_changes",
        "binary_files",
        "non_text",
        "too_large",
        "no_packet",
    ] {
        assert_eq!(
            review::packet_answer(&json!({"outcome": reason}), &c),
            Err(reason)
        );
    }
    // Another commit, a sha that is not one, an unknown outcome or no answer at all: no packet.
    let mut other = built.clone();
    other["commit"] = json!("d".repeat(40));
    let mut short = built.clone();
    short["packetSha256"] = json!("ab");
    let mut upper = built.clone();
    upper["packetSha256"] = json!("AB".repeat(32));
    for answer in [
        other,
        short,
        upper,
        json!({"outcome": "maybe"}),
        json!(null),
    ] {
        assert_eq!(
            review::packet_answer(&answer, &c),
            Err("no_packet"),
            "{answer}"
        );
    }
}

/// R1/R4: the packet comes with the question, only for the branch's head; a review of another commit is not
/// of the head task-copies would integrate.
#[test]
fn the_packet_given_with_the_question_counts_only_for_the_head() {
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let board = approved_with(&turns, None);
    let built =
        json!({"outcome": "built", "commit": "c1", "mergeBase": "b0", "packetSha256": SHA_C1});
    assert_eq!(
        outcome_of(&board, &turns, &review::given_packet(Some("c1"), &built)),
        json!({"outcome": "valid", "reviewerId": "r", "commit": "c1", "executorIds": ["a", "b"]})
    );
    // A new head since the review: the review is of another commit.
    let newer = json!({"outcome": "built", "commit": "c2", "packetSha256": SHA_C1});
    assert_eq!(
        outcome_of(&board, &turns, &review::given_packet(Some("c2"), &newer)),
        json!({"outcome": "review_unverified", "reason": "other_commit"})
    );
    // A packet of another commit than the head given with it, no head, no packet, a refusal.
    for (head, packet, reason) in [
        (Some("c1"), newer.clone(), "no_packet"),
        (None, built.clone(), "no_packet"),
        (Some("c1"), Value::Null, "no_packet"),
        (Some("c1"), json!("built"), "no_packet"),
        (
            Some("c1"),
            json!({"outcome": "binary_files"}),
            "binary_files",
        ),
    ] {
        assert_eq!(
            outcome_of(&board, &turns, &review::given_packet(head, &packet)),
            json!({"outcome": "review_unverified", "reason": reason}),
            "{head:?} {packet}"
        );
    }
}

/// assignments asks no other slice for a packet or a fact of a turn: what it needs comes with the question
/// (task-copies) or from the platform's facts (providers), so no ring of slices can form through it.
#[test]
fn assignments_calls_neither_task_copies_nor_providers() {
    let sources = [
        ("acceptance.rs", include_str!("../logic/acceptance.rs")),
        ("api.rs", include_str!("../logic/api.rs")),
        ("boot.rs", include_str!("../logic/boot.rs")),
        ("document.rs", include_str!("../logic/document.rs")),
        ("facts.rs", include_str!("../logic/facts.rs")),
        ("integration.rs", include_str!("../logic/integration.rs")),
        ("operations.rs", include_str!("../logic/operations.rs")),
        ("review.rs", include_str!("../logic/review.rs")),
        ("tasks.rs", include_str!("../logic/tasks.rs")),
    ];
    for (name, source) in sources {
        for other in ["\"shared/task-copies\"", "\"shared/providers\""] {
            assert!(!source.contains(other), "{name} names {other}");
        }
    }
}

/// R3: the reviewer's turn fact is asked under the member's subscription now and since the turn's start;
/// a fact from before the turn is not this turn's, and without a turn start or a subscription nothing is
/// asked.
#[test]
fn the_packet_of_a_turn_is_asked_for_that_turn_and_read_only_from_it() {
    let (members, _) = crew();
    let turn = review::Turn {
        member: "r",
        task: "t1",
        since: Some(3000),
    };
    let fact = |at: u64| app_platform::facts::ReviewedPacket {
        commit: "c1".into(),
        merge_base: "b0".into(),
        packet_sha256: SHA_C1.into(),
        redacted: 0,
        at,
    };
    let asked = std::cell::RefCell::new(vec![]);
    let packet = review::packet_of(&members, &turn, |q: &app_platform::facts::PacketQuery| {
        asked.borrow_mut().push(q.clone());
        Some(fact(3500))
    });
    assert_eq!(
        packet,
        Some(review::Packet {
            commit: "c1".into(),
            sha256: SHA_C1.into(),
            at: 3500,
        })
    );
    assert_eq!(
        asked.into_inner(),
        vec![app_platform::facts::PacketQuery {
            agent_id: "r".into(),
            subscription_id: "s2".into(),
            task_id: "t1".into(),
            since: 3000,
        }]
    );
    assert_eq!(
        review::packet_of(
            &members,
            &turn,
            |_: &app_platform::facts::PacketQuery| Some(fact(2999))
        ),
        None
    );
    assert_eq!(
        review::packet_of(&members, &turn, |_: &app_platform::facts::PacketQuery| None),
        None
    );
    for (member, since) in [("r", None), ("nobody", Some(1))] {
        let turn = review::Turn {
            member,
            task: "t1",
            since,
        };
        let packet = review::packet_of(&members, &turn, |_: &app_platform::facts::PacketQuery| {
            panic!("not asked")
        });
        assert_eq!(packet, None);
    }
}

/// Q1: the reviewer's turn runs since the review was put to that reviewer for that result; `reviewing`, a
/// code or notes written after the turn got its packet do not move that start, so the honest verdict is
/// valid: assigned (3000) → packet given to the turn (3500) → reviewing → approved.
#[test]
fn reviewing_set_after_the_packet_does_not_move_the_turn_past_it() {
    let mut assigned = stored();
    assigned["items"][0]["turnAt"] = json!(500);
    assigned["items"][0]["review"] = json!({"reviewerId": "r", "status": "assigned", "at": 3000});
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    // reviewing as the reviewer's turn writes it: with the version it looks at, after its model ran.
    let reviewing = save_checked(
        &owner(),
        &assigned,
        with_review(
            &assigned,
            0,
            json!({"reviewerId": "r", "status": "reviewing", "version": v1(), "at": 3000}),
        ),
        &both_now(),
        &turns,
    )
    .unwrap()
    .value;
    assert_eq!(reviewing["items"][0]["review"]["at"], 3000);
    // A failed turn back to assigned with its code keeps it too.
    let failed = save(
        &owner(),
        &reviewing,
        with_review(
            &reviewing,
            0,
            json!({"reviewerId": "r", "status": "assigned", "code": "limit", "at": 3000}),
        ),
    )
    .unwrap()
    .value;
    assert_eq!(failed["items"][0]["review"]["at"], 3000);
    for old in [reviewing, failed] {
        let board = save_checked(&owner(), &old, approve(&old), &both_now(), &turns)
            .unwrap()
            .value;
        assert_eq!(board["items"][0]["review"]["packet"]["since"], 3000);
        assert_eq!(
            outcome_of(&board, &turns, &built(SHA_C1)),
            json!({"outcome": "valid", "reviewerId": "r", "commit": "c1", "executorIds": ["a", "b"]})
        );
    }
}

/// Q1, the other side: a review put to the reviewer anew after the packet was given (another reviewer and
/// back) starts a new turn, stamped now; the packet of the earlier turn is not that turn's.
#[test]
fn a_review_put_anew_after_the_packet_is_a_new_turn_without_it() {
    let mut assigned = stored();
    assigned["items"][0]["turnAt"] = json!(500);
    assigned["items"][0]["review"] = json!({"reviewerId": "r", "status": "assigned", "at": 3000});
    let other = save(
        &owner(),
        &assigned,
        with_review(
            &assigned,
            0,
            json!({"reviewerId": "r2", "status": "assigned"}),
        ),
    )
    .unwrap()
    .value;
    let back = save(
        &owner(),
        &other,
        with_review(&other, 0, json!({"reviewerId": "r", "status": "assigned"})),
    )
    .unwrap()
    .value;
    let since = back["items"][0]["review"]["at"].as_u64().unwrap();
    assert!(since > 3500, "{since}");
    // The models are confirmed for the new turn; only the packet is of the earlier one.
    let late = facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", u64::MAX - 1, "gpt-5"),
    ]);
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let board = save_checked(&owner(), &back, approve(&back), &late, &turns)
        .unwrap()
        .value;
    assert!(board["items"][0]["review"].get("packet").is_none());
    assert_eq!(
        review_state(&board, "t1", &late, &turns, &built(SHA_C1)),
        json!({"outcome": "review_unverified", "reason": "no_packet_turn"})
    );
}

/// Q1, the decision (c): the fact is the packet of the reviewer's last turn (providers keeps it so). Turn 1
/// carried the packet of c1 and failed (back to assigned with a code); turn 2 carried none, so the fact is
/// gone: its verdict is no_packet_turn, though turn 1's packet was of the same commit.
#[test]
fn a_last_turn_without_a_packet_leaves_no_fact_for_its_verdict() {
    let mut assigned = stored();
    assigned["items"][0]["turnAt"] = json!(500);
    assigned["items"][0]["review"] = json!({"reviewerId": "r", "status": "assigned", "at": 3000});
    // Turn 1 (packet of c1 at 3500) failed.
    let failed = save(
        &owner(),
        &assigned,
        with_review(
            &assigned,
            0,
            json!({"reviewerId": "r", "status": "assigned", "code": "limit"}),
        ),
    )
    .unwrap()
    .value;
    let turn_one = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    // Turn 2 carried no packet: the last turn's fact is none.
    let turn_two =
        |_: &review::Turn<'_>| -> Result<Option<review::Packet>, &'static str> { Ok(None) };
    let board = save_checked(&owner(), &failed, approve(&failed), &both_now(), &turn_two)
        .unwrap()
        .value;
    assert!(board["items"][0]["review"].get("packet").is_none());
    let readers: [review::Reviewed<'_>; 2] = [&turn_two, &turn_one];
    for facts_now in readers {
        assert_eq!(
            outcome_of(&board, facts_now, &built(SHA_C1)),
            json!({"outcome": "review_unverified", "reason": "no_packet_turn"})
        );
    }
}

/// Neither `assigned` nor `reviewing` is a verdict: a failed turn goes from `reviewing` back to `assigned`
/// with its code, nothing of a verdict is kept and the turn's start stays.
#[test]
fn a_reviewing_turn_that_failed_goes_back_to_assigned_with_its_code() {
    let mut reviewing = stored();
    reviewing["items"][0]["turnAt"] = json!(500);
    reviewing["items"][0]["review"] = json!({"reviewerId": "r", "status": "reviewing", "at": 3000});
    let failed = save(
        &owner(),
        &reviewing,
        with_review(
            &reviewing,
            0,
            json!({"reviewerId": "r", "status": "assigned", "code": "reviewer_offline"}),
        ),
    )
    .unwrap()
    .value;
    assert_eq!(
        failed["items"][0]["review"],
        json!({"reviewerId": "r", "status": "assigned", "code": "reviewer_offline", "at": 3000})
    );
}

/// (3) An older document with `reviewing` of the stored version, with the models that ran: it is read and
/// saved again as it was, its time kept, and the verdict after it is checked as any other.
#[test]
fn an_older_document_with_reviewing_of_the_stored_version_is_read_as_it_was() {
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let mut old = handed_out();
    old["items"][0]["review"] = json!({
        "reviewerId": "r",
        "status": "reviewing",
        "version": v1(),
        "models": approved_with(&turns, None)["items"][0]["review"]["models"],
        "at": 3000
    });
    for next in [old.clone(), {
        let mut other = old.clone();
        other["items"][1]["title"] = json!("Ask again");
        other
    }] {
        let saved = save_checked(&owner(), &old, next, &both_now(), &turns)
            .unwrap()
            .value;
        assert_eq!(saved["items"][0]["review"], old["items"][0]["review"]);
    }
    let board = save_checked(&owner(), &old, approve(&old), &both_now(), &turns)
        .unwrap()
        .value;
    assert_eq!(
        outcome_of(&board, &turns, &built(SHA_C1)),
        json!({"outcome": "valid", "reviewerId": "r", "commit": "c1", "executorIds": ["a", "b"]})
    );
}

/// (1)/(2) A client's `reviewing` is checked as a verdict: of another version, on the author's model or on
/// a model not confirmed it is refused with the same codes; with made-up models, packet and commit only the
/// server's are stored (models from `ran_model`, packet and commit from `reviewed_packet`, none without a
/// fact), and its time follows the turn.
#[test]
fn a_forged_reviewing_is_no_verdict_and_carries_nothing_of_one() {
    let old = handed_out();
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let none = packets(vec![]);
    let mut version = v1();
    version["commit"] = json!("c9");
    let forged = json!({
        "reviewerId": "r",
        "status": "reviewing",
        "version": version,
        "models": {"author": {"provider": "x", "model": "m1"}, "reviewer": {"provider": "y", "model": "m2"}},
        "packet": {"commit": "c9", "packetSha256": SHA_OTHER, "since": 1},
        "at": 1
    });
    let server_models = approved_with(&turns, None)["items"][0]["review"]["models"].clone();
    let review = save_checked(
        &owner(),
        &old,
        with_review(&old, 0, forged.clone()),
        &both_now(),
        &turns,
    )
    .unwrap()
    .value["items"][0]["review"]
        .clone();
    assert_eq!(review["status"], "reviewing");
    assert_eq!(review["models"], server_models);
    assert_eq!(review["version"]["commit"], "c1");
    assert_eq!(
        review["packet"],
        json!({"commit": "c1", "packetSha256": SHA_C1, "since": 3000})
    );
    assert_eq!(review["at"], 3000);
    // Without a fact of the turn: no packet and no commit at all.
    let review = save_checked(
        &owner(),
        &old,
        with_review(&old, 0, forged.clone()),
        &both_now(),
        &none,
    )
    .unwrap()
    .value["items"][0]["review"]
        .clone();
    assert!(review.get("packet").is_none(), "{review}");
    assert!(review["version"].get("commit").is_none(), "{review}");
    // Of another version, on the author's model, on a model not reported: refused as any verdict.
    let mut other = forged.clone();
    other["version"]["at"] = json!(999);
    assert_eq!(
        save_checked(
            &owner(),
            &old,
            with_review(&old, 0, other),
            &both_now(),
            &turns
        )
        .err(),
        Some(review::OTHER_VERSION)
    );
    let same = facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", 3600, "claude-opus-4"),
    ]);
    assert_eq!(
        save_checked(
            &owner(),
            &old,
            with_review(&old, 0, forged.clone()),
            &same,
            &turns
        )
        .err(),
        Some(review::SAME_MODEL)
    );
    let unreported = facts(vec![("a", "t1", 600, "claude-opus-4")]);
    assert_eq!(
        save_checked(
            &owner(),
            &old,
            with_review(&old, 0, forged),
            &unreported,
            &turns
        )
        .err(),
        Some(review::MODEL_UNREPORTED)
    );
}

/// F65 (2): `reviewing` stored with models M passes nothing on: when the reviewer's line then runs the
/// author's model, the verdict is SAME_MODEL.
#[test]
fn a_verdict_after_reviewing_inherits_no_models() {
    let old = handed_out();
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let reviewing = save_checked(
        &owner(),
        &old,
        with_review(
            &old,
            0,
            json!({"reviewerId": "r", "status": "reviewing", "version": v1()}),
        ),
        &both_now(),
        &turns,
    )
    .unwrap()
    .value;
    assert_eq!(
        reviewing["items"][0]["review"]["models"]["reviewer"]["model"],
        "gpt-5"
    );
    let now_same = facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", 3600, "claude-opus-4"),
    ]);
    assert_eq!(
        save_checked(&owner(), &reviewing, approve(&reviewing), &now_same, &turns).err(),
        Some(review::SAME_MODEL)
    );
}

/// F65 (3): `reviewing` with the right version, models and packet approves nothing: `review_state` is not
/// valid and acceptance refuses it.
#[test]
fn reviewing_with_everything_right_approves_nothing() {
    let old = handed_out();
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let board = save_checked(
        &owner(),
        &old,
        with_review(
            &old,
            0,
            json!({"reviewerId": "r", "status": "reviewing", "version": v1()}),
        ),
        &both_now(),
        &turns,
    )
    .unwrap()
    .value;
    let review = &board["items"][0]["review"];
    assert_eq!(review["status"], "reviewing");
    assert_eq!(review["version"]["commit"], "c1");
    assert!(
        review.get("models").is_some() && review.get("packet").is_some(),
        "{review}"
    );
    assert_ne!(
        outcome_of(&board, &turns, &built(SHA_C1))["outcome"],
        "valid"
    );
    assert_eq!(
        save_checked(&owner(), &board, accept(&board, None), &both_now(), &turns).err(),
        Some(acceptance::REVIEW_REQUIRED)
    );
}

const REFUSALS: [&str; 10] = [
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

/// The review `r` keeps after the server refused its turn for the packet: `assigned` with `refusal`.
fn refused(reason: &str) -> Value {
    let mut old = handed_out();
    old["items"][0]["review"] = json!({"reviewerId": "r", "status": "assigned", "at": 3000});
    save(
        &owner(),
        &old,
        with_review(
            &old,
            0,
            json!({"reviewerId": "r", "status": "assigned", "refusal": reason}),
        ),
    )
    .unwrap()
    .value
}

/// R6: a reviewer's turn the server refused before the model (no packet for it) goes back to `assigned`
/// with the reason as `refusal`, apart from `code`, which keeps only the turn's own failures.
#[test]
fn a_turn_refused_for_its_packet_goes_back_to_assigned_with_the_reason() {
    for reason in REFUSALS {
        let review = &refused(reason)["items"][0]["review"];
        assert_eq!(review["refusal"], reason);
        assert_eq!(review["status"], "assigned");
        assert!(review.get("code").is_none(), "{review}");
        // A refusal is no code: `code` keeps only reviewer_offline, limit and paused.
        let as_code = json!({"reviewerId": "r", "status": "assigned", "code": reason});
        assert_eq!(
            save(&owner(), &stored(), with_review(&stored(), 0, as_code)).err(),
            Some(review::FORMAT),
            "{reason}"
        );
    }
}

#[test]
fn a_saved_permission_refusal_is_removed_without_changing_the_review() {
    for reason in ["no_consent", "consent_lapsed"] {
        let mut old = handed_out();
        let review = json!({"reviewerId":"r", "status":"assigned", "at":3000});
        old["items"][0]["review"] = review.clone();
        let next = with_review(
            &old,
            0,
            json!({"reviewerId":"r", "status":"assigned", "refusal":reason}),
        );
        assert_eq!(save(&owner(), &old, next).err(), Some(review::FORMAT));
        old["items"][0]["review"]["refusal"] = json!(reason);
        let saved = save(&owner(), &old, old.clone()).unwrap().value;
        assert_eq!(saved["items"][0]["review"], review);
    }
}

/// An older review with a code and no refusal is read and stored as it was.
#[test]
fn an_older_review_without_a_refusal_is_read_as_it_was() {
    for code in ["reviewer_offline", "limit", "paused"] {
        let mut old = handed_out();
        old["items"][0]["review"] =
            json!({"reviewerId": "r", "status": "assigned", "code": code, "at": 3000});
        let saved = save(&owner(), &old, old.clone()).unwrap().value;
        assert_eq!(saved["items"][0]["review"], old["items"][0]["review"]);
    }
}

/// One of the two only: a code and a refusal at once, an unknown refusal, or a refusal with anything but
/// `assigned` is a bad shape.
#[test]
fn a_refusal_is_one_of_its_reasons_alone_and_only_on_assigned() {
    let mut bad = vec![
        json!({"reviewerId": "r", "status": "assigned", "code": "limit", "refusal": "no_packet"}),
        json!({"reviewerId": "r", "status": "assigned", "refusal": "limit"}),
        json!({"reviewerId": "r", "status": "assigned", "refusal": "review_refused"}),
        json!({"reviewerId": "r", "status": "assigned", "refusal": ""}),
        json!({"reviewerId": "r", "status": "assigned", "refusal": 1}),
    ];
    for status in ["reviewing", "approved", "changes"] {
        bad.push(json!({"reviewerId": "r", "status": status, "version": v1(), "notes": "x", "refusal": "no_packet"}));
    }
    for review in bad {
        assert_eq!(
            save(
                &owner(),
                &stored(),
                with_review(&stored(), 0, review.clone())
            )
            .err(),
            Some(review::FORMAT),
            "{review}"
        );
    }
}

/// A refusal is about one turn of one reviewer on one result: a new result, another reviewer, the start
/// of a turn (`reviewing`) and a verdict leave none.
#[test]
fn a_refusal_is_dropped_by_a_new_result_another_reviewer_a_turn_and_a_verdict() {
    let old = refused("no_packet");
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    // A new result.
    let mut next = old.clone();
    next["items"][0]["output"]["text"] = json!("Patch v2");
    let review = &save(&owner(), &old, next).unwrap().value["items"][0]["review"];
    assert!(review.get("refusal").is_none(), "{review}");
    // Another reviewer, even when the client carries the refusal over.
    let other = with_review(
        &old,
        0,
        json!({"reviewerId": "r2", "status": "assigned", "refusal": "no_packet"}),
    );
    let review = &save(&owner(), &old, other).unwrap().value["items"][0]["review"];
    assert_eq!(review["reviewerId"], "r2");
    assert!(review.get("refusal").is_none(), "{review}");
    // A refusal carried to a review that was not there before is no refusal of its turn.
    let fresh = with_review(
        &stored(),
        0,
        json!({"reviewerId": "r", "status": "assigned", "refusal": "no_packet"}),
    );
    let review = &save(&owner(), &stored(), fresh).unwrap().value["items"][0]["review"];
    assert!(review.get("refusal").is_none(), "{review}");
    // The start of a turn.
    let reviewing = with_review(
        &old,
        0,
        json!({"reviewerId": "r", "status": "reviewing", "version": v1()}),
    );
    let review = &save_checked(&owner(), &old, reviewing, &both_now(), &turns)
        .unwrap()
        .value["items"][0]["review"];
    assert_eq!(review["status"], "reviewing");
    assert!(review.get("refusal").is_none(), "{review}");
    // A verdict.
    let review = &save_checked(&owner(), &old, approve(&old), &both_now(), &turns)
        .unwrap()
        .value["items"][0]["review"];
    assert_eq!(review["status"], "approved");
    assert!(review.get("refusal").is_none(), "{review}");
}

/// A client that carries the stored refusal into the next turn (`reviewing`) or a verdict is not refused:
/// the server drops it there and the honest verdict stands; a refusal that was not stored is FORMAT.
#[test]
fn a_carried_over_refusal_is_dropped_by_a_turn_and_a_verdict_and_a_new_one_is_refused() {
    let old = refused("no_packet");
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    let reviewing = with_review(
        &old,
        0,
        json!({"reviewerId": "r", "status": "reviewing", "version": v1(), "refusal": "no_packet"}),
    );
    let review = &save_checked(&owner(), &old, reviewing, &both_now(), &turns)
        .unwrap()
        .value["items"][0]["review"];
    assert_eq!(review["status"], "reviewing");
    assert!(review.get("refusal").is_none(), "{review}");
    let mut verdict = approve(&old);
    verdict["items"][0]["review"]["refusal"] = json!("no_packet");
    let board = save_checked(&owner(), &old, verdict, &both_now(), &turns)
        .unwrap()
        .value;
    assert!(board["items"][0]["review"].get("refusal").is_none());
    assert_eq!(
        outcome_of(&board, &turns, &built(SHA_C1)),
        json!({"outcome": "valid", "reviewerId": "r", "commit": "c1", "executorIds": ["a", "b"]})
    );
    // Not the stored one: refused.
    let forged = with_review(
        &old,
        0,
        json!({"reviewerId": "r", "status": "reviewing", "version": v1(), "refusal": "too_large"}),
    );
    assert_eq!(
        save_checked(&owner(), &old, forged, &both_now(), &turns).err(),
        Some(review::FORMAT)
    );
    // Nor beside a code, even carried over.
    let mut both = approve(&old);
    both["items"][0]["review"]["refusal"] = json!("no_packet");
    both["items"][0]["review"]["code"] = json!("limit");
    assert_eq!(
        save_checked(&owner(), &old, both, &both_now(), &turns).err(),
        Some(review::FORMAT)
    );
}

/// RF1: a turn refused, then the next attempt failed (`limit`): a client that carries the stored refusal
/// beside the code is not refused, the code stays and the refusal goes; a new refusal beside a code is
/// FORMAT.
#[test]
fn a_failed_turn_after_a_refused_one_keeps_its_code_and_drops_the_carried_refusal() {
    let old = refused("no_packet");
    let carried = with_review(
        &old,
        0,
        json!({"reviewerId": "r", "status": "assigned", "code": "limit", "refusal": "no_packet"}),
    );
    let review = &save(&owner(), &old, carried).unwrap().value["items"][0]["review"];
    assert_eq!(review["code"], "limit");
    assert!(review.get("refusal").is_none(), "{review}");
    let new = with_review(
        &old,
        0,
        json!({"reviewerId": "r", "status": "assigned", "code": "limit", "refusal": "too_large"}),
    );
    assert_eq!(save(&owner(), &old, new).err(), Some(review::FORMAT));
}

/// K0 (2): turn 1 carried the packet of an earlier commit and its model answered (3200); the author handed
/// in c1; turn 2 got the packet of c1 (3400) and failed before the model (429, or a CLI that fell). The
/// packet fact is turn 2's, the model fact turn 1's: no model saw c1, so no verdict stands on that turn,
/// whatever it says (`reviewing` either: it is checked as a verdict).
#[test]
fn k0_a_verdict_whose_model_answered_before_its_packet_is_unconfirmed() {
    let old = handed_out();
    let turn_one_model = facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", 3200, "gpt-5"),
    ]);
    let turn_two = packets(vec![("r", "t1", 3400, "c1", SHA_C1)]);
    let changes = with_review(
        &old,
        0,
        json!({"reviewerId": "r", "status": "changes", "version": v1(), "notes": "Fix the loop"}),
    );
    let reviewing = with_review(
        &old,
        0,
        json!({"reviewerId": "r", "status": "reviewing", "version": v1()}),
    );
    for verdict in [approve(&old), changes, reviewing] {
        assert_eq!(
            save_checked(&owner(), &old, verdict, &turn_one_model, &turn_two).err(),
            Some(review::MODEL_UNREPORTED)
        );
    }
    // The model answered after the packet (turn 2 went to the model): the verdict stands as before.
    let answered = facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", 3500, "gpt-5"),
    ]);
    let board = save_checked(&owner(), &old, approve(&old), &answered, &turn_two)
        .unwrap()
        .value;
    assert_eq!(board["items"][0]["review"]["packet"]["commit"], "c1");
    assert_eq!(
        review_state(&board, "t1", &answered, &turn_two, &built(SHA_C1)),
        json!({"outcome": "valid", "reviewerId": "r", "commit": "c1", "executorIds": ["a", "b"]})
    );
    // A later turn got that packet again and failed before the model (or the verdict was stored before
    // this check): its packet is later than the model's answer, and review_state does not take it either.
    let again = packets(vec![("r", "t1", 3600, "c1", SHA_C1)]);
    assert_eq!(
        review_state(&board, "t1", &answered, &again, &built(SHA_C1)),
        json!({"outcome": "model_unconfirmed"})
    );
    assert_eq!(
        review_state(&board, "t1", &turn_one_model, &turn_two, &built(SHA_C1)),
        json!({"outcome": "model_unconfirmed"})
    );
}

/// K0 (2), equal times. Both facts are ms of one server clock (providers' `now_ms`): in one turn the
/// packet's fact is written at its start, before the CLI and the model, and the model's after its reply,
/// so a turn the model answered has its model fact later than its packet. A model fact of the same ms is
/// not of a turn that answered after that packet (an earlier turn's, written as the next one started):
/// unconfirmed, at the verdict and in `review_state`.
#[test]
fn k0_a_model_fact_of_the_same_ms_as_the_packet_is_unconfirmed() {
    let old = handed_out();
    let same_ms = facts(vec![
        ("a", "t1", 600, "claude-opus-4"),
        ("r", "t1", 3500, "gpt-5"),
    ]);
    let turns = packets(vec![("r", "t1", 3500, "c1", SHA_C1)]);
    assert_eq!(
        save_checked(&owner(), &old, approve(&old), &same_ms, &turns).err(),
        Some(review::MODEL_UNREPORTED)
    );
    // One ms later it is the turn's own answer.
    let board = approved_with(&turns, None);
    assert_eq!(
        outcome_of(&board, &turns, &built(SHA_C1)),
        json!({"outcome": "valid", "reviewerId": "r", "commit": "c1", "executorIds": ["a", "b"]})
    );
    assert_eq!(
        review_state(&board, "t1", &same_ms, &turns, &built(SHA_C1)),
        json!({"outcome": "model_unconfirmed"})
    );
}

/// K0 (2): a turn without a packet asks nothing of the times; its verdict is stored without one and is
/// `no_packet_turn`, as before.
#[test]
fn k0_a_verdict_without_a_packet_is_not_held_to_the_packets_time() {
    let none = packets(vec![]);
    let board = approved_with(&none, None);
    assert_eq!(board["items"][0]["review"]["status"], "approved");
    assert!(board["items"][0]["review"].get("packet").is_none());
    assert_eq!(
        outcome_of(&board, &none, &built(SHA_C1)),
        json!({"outcome": "review_unverified", "reason": "no_packet_turn"})
    );
}

#[path = "integration_tests.rs"]
mod integration_tests;

#[path = "executors_tests.rs"]
mod executors_tests;
