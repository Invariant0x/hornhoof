//! An agent passes files itself: what it hands in from a task stays with the task, a colleague gets it only when it
//! is passed on. Driven as a joined computer's line, in pieces.
use super::super::{export, hand as handle_in, peers};
use super::of_machine;
use app_core::access::Principal;
use app_platform::{
    operations::OperationError,
    storage::{SliceStore, Store},
};
use serde_json::{Value, json};
use std::{
    rc::Rc,
    sync::{Mutex, MutexGuard, PoisonError},
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR a picture";

/// The pieces of a file on its way are kept once for the whole program, by agent and name: one test at a time.
static ALONE: Mutex<()> = Mutex::new(());

struct Rig {
    dir: std::path::PathBuf,
    store: SliceStore,
    _alone: MutexGuard<'static, ()>,
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn rig(name: &str) -> Rig {
    let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = std::env::temp_dir().join(format!("hornhoof-files-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::new(dir.clone(), 1 << 20)
        .for_slice("shared/message-media")
        .unwrap();
    Rig {
        dir,
        store,
        _alone: alone,
    }
}

fn ask(rig: &Rig, agent: &str, task: Option<&str>, file: Value) -> Value {
    of_machine(
        &rig.store,
        json!({ "agent": agent, "task": task, "file": file }),
    )
    .unwrap()
}

fn put(rig: &Rig, agent: &str, task: Option<&str>) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let (first, rest) = PNG.split_at(10);
    for (from, piece, done) in [(0, first, false), (10, rest, true)] {
        let file = json!({ "do": "put", "name": "plan.png", "from": from, "data": STANDARD.encode(piece), "done": done });
        let told = ask(rig, agent, task, file);
        assert_eq!(told["status"], 200, "{told}");
        if done {
            return told["body"]["id"].as_str().unwrap().to_owned();
        }
    }
    unreachable!()
}

fn seen(rig: &Rig, agent: &str, task: Option<&str>) -> Vec<(String, String)> {
    let told = ask(rig, agent, task, json!({ "do": "list" }));
    let files = told["body"]["files"].as_array().unwrap();
    let word = |f: &Value, key: &str| f[key].as_str().unwrap().to_owned();
    files
        .iter()
        .map(|f| (word(f, "id"), word(f, "in")))
        .collect()
}

#[test]
fn the_work_is_the_teams_and_anothers_talk_is_not() {
    let rig = rig("passed");
    let id = put(&rig, "mira", Some("t1"));
    assert_eq!(
        put(&rig, "mira", Some("t1")),
        id,
        "handed in again, it is the one"
    );
    let kept = vec![(id.clone(), "meeting:task/t1".to_owned())];
    assert_eq!(seen(&rig, "mira", None), kept, "its maker sees it");
    assert_eq!(seen(&rig, "lev", None), kept, "a task's file is the team's");

    let own = put(&rig, "mira", None);
    assert_eq!(seen(&rig, "lev", None), kept, "another's talk is not");
    let input = json!({ "agent": "lev", "file": own, "thread": "direct:lev" });
    let refused = handle_in(&rig.store, &input).unwrap();
    assert_eq!(refused["outcome"], "refused", "not lev's to pass");

    let input = json!({ "agent": "mira", "file": own, "thread": "direct:lev" });
    let handed = handle_in(&rig.store, &input).unwrap();
    assert_eq!(handed["outcome"], "handed");
    let theirs = seen(&rig, "lev", None);
    let (passed, _) = theirs.iter().find(|(_, of)| of == "direct:lev").unwrap();
    let got = ask(&rig, "lev", None, json!({ "do": "get", "id": passed }));
    assert_eq!(got["status"], 200, "the same bytes");
    assert_eq!(got["body"]["size"], PNG.len() as u64);
    assert_eq!(
        got["body"]["id"],
        passed.as_str(),
        "the next pieces are asked by it"
    );
}

#[test]
fn a_file_passed_again_is_the_one_already_there() {
    let rig = rig("again");
    let own = put(&rig, "mira", None);
    let pass = |file: &str| {
        let input = json!({ "agent": "mira", "file": file, "thread": "meeting:task/t1" });
        handle_in(&rig.store, &input).unwrap()
    };
    let first = pass(&own);
    assert_eq!(first["outcome"], "handed");
    assert_eq!(pass(&own), first);
    // By its name it is found on the task itself.
    assert_eq!(pass(first["name"].as_str().unwrap()), first);
    let on = seen(&rig, "lev", None);
    assert_eq!(
        on,
        [(
            first["id"].as_str().unwrap().to_owned(),
            "meeting:task/t1".to_owned()
        )]
    );
}

#[test]
fn a_piece_out_of_order_keeps_nothing() {
    let rig = rig("pieces");
    let file = json!({ "do": "put", "name": "plan.png", "from": 5, "data": "AAAA", "done": true });
    assert_eq!(ask(&rig, "mira", None, file)["status"], 409);
    assert!(seen(&rig, "mira", None).is_empty());
}

#[test]
fn two_tasks_send_files_of_one_name_apart() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let rig = rig("apart");
    let send = |task: &str, from: usize, piece: &[u8], done: bool| {
        let file = json!({ "do": "put", "name": "plan.png", "from": from, "data": STANDARD.encode(piece), "done": done });
        ask(&rig, "mira", Some(task), file)["status"].clone()
    };
    let (first, rest) = PNG.split_at(10);
    assert_eq!(send("t1", 0, first, false), 200);
    assert_eq!(send("t2", 0, first, false), 200);
    assert_eq!(send("t1", 10, rest, true), 200);
    assert_eq!(send("t2", 10, rest, true), 200);
}

/// What an agent made is kept: it is small beside the copies, and they are what gives way.
#[test]
fn a_result_is_taken_past_the_quota() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let rig = rig("full");
    let mut big = PNG.to_vec();
    big.resize(2 << 20, 0);
    let file = json!({ "do": "put", "name": "big.png", "from": 0, "data": STANDARD.encode(big), "done": true });
    let told = ask(&rig, "mira", Some("t1"), file);
    assert_eq!(told["status"], 200, "{told}");
}

#[test]
fn a_plan_takes_the_files_of_the_talk_that_stand_on_no_task() {
    use super::super::super::api::{Attachment, media::Thread, paths};
    use super::super::pin;

    let rig = rig("pinned");
    let talk = Thread::parse("direct:mira").unwrap();
    let task = |id: &str| Thread::parse(&format!("meeting:task/{id}")).unwrap();
    let on = |id: &str| {
        let at = format!("meeting:task/{id}");
        seen(&rig, "lev", None)
            .iter()
            .filter(|(_, of)| *of == at)
            .count()
    };
    let send = |name: &str, by: Option<&str>| {
        let mut file = Attachment::draft(&talk, name.into(), "text/plain".into(), 3, 1, None);
        file.attached_to = Some("letter".into());
        file.by = by.map(Into::into);
        let at = paths(&talk, &file.id).1;
        rig.store.write_json(&at, &file).unwrap();
    };
    send("first.txt", None);
    send("members.txt", Some("lena"));
    put(&rig, "mira", None); // The officer's own file in the talk is not the captain's.
    let theirs = put(&rig, "lev", None);
    let input = json!({ "agent": "lev", "file": theirs, "thread": "direct:mira" });
    assert_eq!(handle_in(&rig.store, &input).unwrap()["outcome"], "handed"); // Nor is a colleague's.
    let first = [task("a1"), task("a2")];
    pin(&rig.store, &talk, &first, 1).unwrap();
    pin(&rig.store, &talk, &first, 2).unwrap();
    assert_eq!(
        (on("a1"), on("a2")),
        (1, 1),
        "one each, a repeat adds nothing"
    );
    pin(&rig.store, &talk, &[task("b1")], 3).unwrap();
    assert_eq!(on("b1"), 0, "the earlier plan has it");
}

#[test]
fn a_file_passed_into_a_department_is_for_those_in_it() {
    let rig = rig("department");
    // departments answers who is in each group.
    peers::set(Rc::new(|_: &Principal, _: &str, _: &str, _: Value| {
        Ok::<_, OperationError>(json!([{ "id": "dept-1", "agentIds": ["mira", "zed"] }]))
    }));
    let id = put(&rig, "mira", None);
    let input = json!({ "agent": "mira", "file": id, "thread": "group:dept-1" });
    let handed = handle_in(&rig.store, &input).unwrap();
    let copy = (
        handed["id"].as_str().unwrap().to_owned(),
        "group:dept-1".to_owned(),
    );
    // A letter of the group names it, and the turn asks for its bytes.
    let taken = |agent: &str| {
        let who = app_platform::documents::crew_principal(agent, agent);
        let input = json!({ "thread": format!("direct:{agent}"), "id": copy.0 });
        export(&rig.store, &who, &input).unwrap()
    };
    assert_eq!(taken("zed")["name"], "plan.png", "{}", taken("zed"));
    assert_eq!(taken("kai")["reason"], "not_yours");
    assert_eq!(seen(&rig, "zed", None), [copy], "a colleague takes it");
    assert_eq!(seen(&rig, "kai", None), [], "an outsider does not");
}
