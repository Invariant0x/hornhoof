//! F07 (the machines): an agent runs code and tests only on the machine assigned to it, so the project's checks of
//! a task start, are delivered and are sent only when every agent among the executors of the merge is bound to this
//! installation. Integrate runs no code of the task (it is git on the host), so it refuses nothing: it only keeps
//! who worked, as the review said, in the record. Every step asks the crew document as it is now, before the step
//! and outside the lock; whatever cannot be known (no crew, no snapshot of the executors, no agent among them) is a
//! refusal, `other_machine` with its reason, and then no run file, no archive and no docker come into being.
use super::super::check_run::{self, Env, REFUSED, run_path};
use super::super::machine;
use super::*;
use app_platform::work::Liveness;
use std::sync::atomic::Ordering;

const NOW: u64 = 1_700_000_000_500;

fn rule() -> CheckRule {
    CheckRule {
        image: format!("sha256:{}", "ab".repeat(32)),
        argv: vec!["sh".into(), "run-tests.sh".into()],
        timeout: 120,
    }
}

async fn post(rig: &Rig, uri: &str) -> (StatusCode, Value) {
    rig.call(Method::POST, uri, Some(access(true, false))).await
}

async fn get(rig: &Rig, uri: &str) -> Value {
    rig.call(Method::GET, uri, Some(access(true, false)))
        .await
        .1
}

fn store(rig: &Rig) -> SliceStore {
    Store::new(rig.world.dir.join("data"), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap()
}

fn edit(rig: &Rig, change: impl FnOnce(&mut Entry)) {
    let store = store(rig);
    let mut data = load(&store).ok().unwrap();
    change(data.copies.get_mut("t1").unwrap());
    save(&store, &mut data).ok().unwrap();
}

/// The executors the record holds, read from the store (the API does not show them).
fn recorded_executors(rig: &Rig) -> Option<Vec<String>> {
    load(&store(rig)).ok().unwrap().copies["t1"]
        .executors
        .clone()
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// `machine::verdict` over executors given as names.
fn verdict(crew: Option<&CrewSnapshot>, executors: Option<&[&str]>) -> Result<(), &'static str> {
    let held = executors.map(owned);
    machine::verdict(crew, held.as_deref())
}

/// A person, an agent of this installation and an agent of the paired machine `MACHINE_B`.
fn mixed() -> CrewSnapshot {
    crew_with(&[
        ("human-1", "human", ""),
        ("agent-local", "agent", ""),
        ("agent-b", "agent", MACHINE_B),
    ])
}

/// The task integrated through the routes; the review names `executors`, and `crew` is what the rig answers to
/// the question of the crew document from the very beginning. Integrate itself asks no crew.
async fn integrated(name: &str, executors: &[&str], crew: Option<CrewSnapshot>) -> Rig {
    let rig = Rig::new(name);
    *rig.crew.lock().unwrap() = crew;
    *rig.rules.lock().unwrap() = Some(rule());
    rig.real_confirm.store(true, Ordering::SeqCst);
    assert_eq!(post(&rig, "/t1/prepare").await.0, StatusCode::CREATED);
    commit(
        &rig.world.place.root().join("copies/t1"),
        "a.txt",
        "a\n",
        "Work",
    );
    let head = hand_in(&rig.world, &rig.world.target("t1"));
    assert_eq!(post(&rig, "/t1/check").await.0, StatusCode::OK);
    *rig.review.lock().unwrap() = json!({
        "outcome": "valid", "reviewerId": "r", "commit": head, "executorIds": executors
    });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(
        st,
        StatusCode::OK,
        "integrate refuses nothing for a machine: {body}"
    );
    assert_eq!(
        rig.crew_asked.load(Ordering::SeqCst),
        0,
        "integrate asked the crew"
    );
    rig
}

/// `check-project`, as the process runs it, over the rig's record with the rig's crew.
fn with_env<R>(rig: &Rig, f: impl FnOnce(&Env) -> R) -> R {
    let store = store(rig);
    let now = || NOW;
    let crew = || rig.crew.lock().unwrap().clone();
    let env = Env {
        store: &store,
        place: &rig.world.place,
        now: &now,
        limit: check_run::ARCHIVE_LIMIT,
        crew: &crew,
    };
    f(&env)
}

fn started(rig: &Rig) -> (i32, Vec<u8>, String) {
    with_env(rig, |env| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = check_run::start(env, "t1", &mut out, &mut err);
        (code, out, String::from_utf8(err).unwrap())
    })
}

/// A run started and finished as passed.
fn passed_check(rig: &Rig) {
    let (code, out, err) = started(rig);
    assert_eq!((code, err.as_str()), (0, ""));
    let at = out.iter().position(|b| *b == b'\n').unwrap();
    let header: Value = serde_json::from_slice(&out[..at]).unwrap();
    let args = [
        "t1",
        header["run"].as_str().unwrap(),
        header["commit"].as_str().unwrap(),
        "passed",
    ];
    with_env(rig, |env| {
        let mut err = Vec::new();
        assert_eq!(check_run::finish(env, &args, &mut err), 0);
    });
}

fn no_run_was_made(rig: &Rig) {
    assert!(
        store(rig)
            .read_json::<Value>(&run_path("t1"))
            .unwrap()
            .is_none(),
        "a run file came into being"
    );
}

/// What a refusal of the machine says on every way in: the command, the two steps, and the GET.
async fn refused_for(rig: &Rig, reason: &str) {
    let before = rig.world.remote_main();
    let (code, out, err) = started(rig);
    assert_eq!(
        (code, err.as_str(), out.is_empty()),
        (REFUSED, "other_machine\n", true)
    );
    no_run_was_made(rig);
    for uri in ["/t1/deliver", "/t1/send"] {
        let (st, body) = post(rig, uri).await;
        assert_eq!(
            (st, body["code"].as_str(), body["reason"].as_str()),
            (StatusCode::CONFLICT, Some("other_machine"), Some(reason)),
            "{uri}: {body}"
        );
    }
    assert_eq!(rig.world.remote_main(), before, "something was pushed");
    let listed = get(rig, "/").await;
    assert!(listed["copies"][0]["sent"].is_null(), "{listed}");
    assert_eq!(
        listed["copies"][0]["checkRun"],
        format!("waits_machine:{reason}").as_str()
    );
    assert!(
        rig.told
            .lock()
            .unwrap()
            .iter()
            .all(|told| told.get("checks").is_none()),
        "a receipt was told to assignments"
    );
}

#[test]
fn the_verdict_is_closed_unless_the_crew_and_the_executors_are_known() {
    let crew = local_crew().unwrap();
    let local = Some(&["agent-local"][..]);
    assert_eq!(verdict(None, local), Err("no_crew"));
    assert_eq!(verdict(Some(&crew), None), Err("executors_unknown"));
    assert_eq!(verdict(Some(&crew), Some(&[])), Err("no_agent"));
    assert_eq!(verdict(Some(&crew), Some(&["human-1"])), Err("no_agent"));
    assert_eq!(verdict(Some(&crew), Some(&["ghost"])), Err("unbound"));
    assert_eq!(verdict(Some(&crew), local), Ok(()));
}

#[test]
fn an_executor_on_another_machine_refuses_whatever_stands_beside_it() {
    let crew = mixed();
    for who in [
        &["agent-b"][..],
        &["agent-local", "agent-b"],
        &["human-1", "agent-b"],
        &["human-1", "agent-local", "agent-b"],
    ] {
        assert_eq!(verdict(Some(&crew), Some(who)), Err("foreign"), "{who:?}");
    }
    for who in [
        &["agent-local"][..],
        &["human-1", "agent-local"],
        &["human-1", "agent-local", "human-1"],
    ] {
        assert_eq!(verdict(Some(&crew), Some(who)), Ok(()), "{who:?}");
    }
}

#[test]
fn the_liveness_of_a_machine_is_never_asked_for_this_installation_and_closed_by_default() {
    let crew = mixed();
    let never = |_: &str| -> Liveness { panic!("the liveness of a machine was asked") };
    let held = owned(&["human-1", "agent-local"]);
    assert_eq!(
        machine::verdict_with(Some(&crew), Some(held.as_slice()), never),
        Ok(())
    );
    // An agent of another machine is refused as foreign before any machine is asked about.
    let held = owned(&["agent-b"]);
    assert_eq!(
        machine::verdict_with(Some(&crew), Some(held.as_slice()), never),
        Err("foreign")
    );
}

#[tokio::test]
async fn the_integrate_of_a_remote_agents_task_goes_and_nothing_after_it_leaves_this_machine() {
    let rig = integrated("m-remote", &["agent-b"], Some(mixed())).await;
    assert_eq!(recorded_executors(&rig), Some(owned(&["agent-b"])));
    refused_for(&rig, "foreign").await;
    assert!(rig.crew_asked.load(Ordering::SeqCst) > 0);
    assert!(
        !rig.crew_under_lock.load(Ordering::SeqCst),
        "the crew was asked under STEP_LOCK"
    );
}

#[tokio::test]
async fn a_person_beside_a_local_agent_does_not_stop_the_checks_or_the_send() {
    let rig = integrated("m-human", &["human-1", "agent-local"], local_crew()).await;
    assert_eq!(get(&rig, "/").await["copies"][0]["checkRun"], "none");
    passed_check(&rig);
    assert_eq!(post(&rig, "/t1/deliver").await.0, StatusCode::OK);
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert!(!get(&rig, "/").await["copies"][0]["sent"].is_null());
}

#[tokio::test]
async fn only_people_among_the_executors_is_no_agent() {
    for (name, who) in [("m-people", &["human-1"][..]), ("m-nobody", &[])] {
        let rig = integrated(name, who, local_crew()).await;
        refused_for(&rig, "no_agent").await;
    }
}

#[tokio::test]
async fn no_crew_document_is_a_refusal_and_integrate_did_not_need_it() {
    let rig = integrated("m-no-crew", &["agent-local"], None).await;
    refused_for(&rig, "no_crew").await;
}

#[tokio::test]
async fn a_record_with_no_snapshot_of_its_executors_is_unknown_not_no_agent() {
    let rig = integrated("m-unknown", &["agent-local"], local_crew()).await;
    let store = store(&rig);
    let mut data = load(&store).ok().unwrap();
    data.copies.get_mut("t1").unwrap().executors = None;
    save(&store, &mut data).ok().unwrap();
    refused_for(&rig, "executors_unknown").await;
}

#[tokio::test]
async fn an_agent_moved_to_another_machine_after_integrate_stops_deliver_and_send_until_it_is_back()
{
    let rig = integrated("m-moved", &["agent-local"], local_crew()).await;
    passed_check(&rig);
    assert_eq!(post(&rig, "/t1/deliver").await.0, StatusCode::OK);
    *rig.crew.lock().unwrap() = Some(crew_with(&[("agent-local", "agent", MACHINE_B)]));
    let before = rig.world.remote_main();
    for uri in ["/t1/deliver", "/t1/send"] {
        let (st, body) = post(&rig, uri).await;
        assert_eq!(
            (st, body["code"].as_str(), body["reason"].as_str()),
            (StatusCode::CONFLICT, Some("other_machine"), Some("foreign")),
            "{uri}: {body}"
        );
    }
    assert_eq!(rig.world.remote_main(), before);
    assert_eq!(
        get(&rig, "/").await["copies"][0]["checkRun"],
        "waits_machine:foreign"
    );
    *rig.crew.lock().unwrap() = local_crew();
    let (st, body) = post(&rig, "/t1/send").await;
    assert_eq!(st, StatusCode::OK, "a refusal changed nothing: {body}");
}

#[tokio::test]
async fn a_second_round_takes_the_executors_of_its_own_review() {
    let rig = integrated("m-round-2", &["agent-local"], local_crew()).await;
    let head = rig.review.lock().unwrap()["commit"].clone();
    super::reintegration_tests::their_push(&rig.world);
    assert_eq!(post(&rig, "/t1/prepare").await.0, StatusCode::OK);
    *rig.review.lock().unwrap() = json!({
        "outcome": "valid", "reviewerId": "r", "commit": head,
        "executorIds": ["agent-local", "human-1"]
    });
    let (st, body) = post(&rig, "/t1/integrate").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(get(&rig, "/").await["copies"][0]["round"], 2);
    assert_eq!(
        recorded_executors(&rig),
        Some(owned(&["agent-local", "human-1"]))
    );
}

#[tokio::test]
async fn the_executors_are_the_records_and_no_answer_of_the_api_shows_them() {
    let rig = integrated("m-hidden", &["agent-local"], local_crew()).await;
    assert_eq!(recorded_executors(&rig), Some(owned(&["agent-local"])));
    let listed = get(&rig, "/").await;
    assert!(listed["copies"][0].get("executors").is_none(), "{listed}");
    let one = get(&rig, "/t1").await;
    assert!(one["copy"].get("executors").is_none(), "{one}");
}

#[tokio::test]
async fn the_machine_is_the_first_thing_start_asks_once_the_task_is_integrated() {
    let rig = integrated("m-first", &["agent-b"], Some(mixed())).await;
    // No rule of the checks and a merge already sent would each be a refusal of their own: the machine goes first.
    edit(&rig, |e| e.rule = None);
    assert_eq!(started(&rig).2, "other_machine\n");
    edit(&rig, |e| {
        e.sent = Some(Mark {
            commit: "c".repeat(40),
            at: 1,
        })
    });
    assert_eq!(started(&rig).2, "other_machine\n");
    // A task that is not integrated is still not integrated, whoever worked on it.
    edit(&rig, |e| e.integrated = None);
    assert_eq!(started(&rig).2, "not_integrated\n");
}
