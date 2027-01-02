//! An agent passes files itself: what it hands in stays in its talk, others get it only when it is passed on. Driven by its tools, with a stand-in for its computer.
use super::super::super::api::{made, media::Thread, store::records_of};
use super::super::{hand as handle_in, peers};
use super::tool;
use app_core::access::Principal;
use app_platform::{
    operations::OperationError,
    storage::{SliceStore, Store},
};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR a picture";

struct Rig {
    dir: std::path::PathBuf,
    store: SliceStore,
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn rig(name: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("hornhoof-files-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::new(dir.clone(), 1 << 20)
        .for_slice("shared/message-media")
        .unwrap();
    Rig { dir, store }
}

/// What `agent` is told by a tool of the files; its computer holds `there` at every path, and what is laid
/// there is kept in `laid`.
fn ask(
    rig: &Rig,
    agent: &str,
    op: &str,
    input: Value,
    there: &[u8],
    laid: &RefCell<Vec<u8>>,
) -> Value {
    let mut input = input;
    input["agent"] = agent.into();
    tool(
        &rig.store,
        op,
        &input,
        |_, name, bytes| {
            laid.replace(bytes.to_vec());
            Ok(format!("/work/{name}"))
        },
        |_, path| match there {
            [] => Err("no file"),
            _ => Ok((path.rsplit('/').next().unwrap().to_owned(), there.to_vec())),
        },
    )
    .unwrap()
}

fn hand_in(rig: &Rig, agent: &str, name: &str, bytes: &[u8]) -> Value {
    let path = json!({ "path": format!("/work/{name}") });
    ask(rig, agent, "hand_in_file", path, bytes, &RefCell::default())
}

fn put(rig: &Rig, agent: &str) -> String {
    let told = hand_in(rig, agent, "plan.png", PNG);
    let done: Value = serde_json::from_str(told["done"].as_str().unwrap()).unwrap();
    done["id"].as_str().unwrap().to_owned()
}

fn seen(rig: &Rig, agent: &str) -> Vec<(String, String)> {
    let told = ask(
        rig,
        agent,
        "list_files",
        json!({}),
        b"",
        &RefCell::default(),
    );
    let files: Value = serde_json::from_str(told["done"].as_str().unwrap()).unwrap();
    let word = |f: &Value, key: &str| f[key].as_str().unwrap().to_owned();
    let files = files.as_array().unwrap();
    files
        .iter()
        .map(|f| (word(f, "id"), word(f, "in")))
        .collect()
}

#[test]
fn the_work_is_the_teams_and_anothers_talk_is_not() {
    let rig = rig("passed");
    let own = put(&rig, "mira");
    assert_eq!(put(&rig, "mira"), own, "handed in again, it is the one");
    let kept = vec![(own.clone(), "direct:mira".to_owned())];
    assert_eq!(seen(&rig, "mira"), kept, "its maker sees it");
    assert!(seen(&rig, "lev").is_empty(), "another's talk is not");
    let input = json!({ "agent": "lev", "file": own, "thread": "direct:lev" });
    let refused = handle_in(&rig.store, &input).unwrap();
    assert_eq!(refused["outcome"], "refused", "not lev's to pass");

    let input = json!({ "agent": "mira", "file": own, "thread": "direct:lev" });
    let handed = handle_in(&rig.store, &input).unwrap();
    assert_eq!(handed["outcome"], "handed");
    let theirs = seen(&rig, "lev");
    let (passed, _) = theirs.iter().find(|(_, of)| of == "direct:lev").unwrap();
    let laid = RefCell::default();
    let got = ask(
        &rig,
        "lev",
        "take_file",
        json!({ "file": passed }),
        b"",
        &laid,
    );
    assert_eq!(got["done"], "/work/plan.png");
    assert_eq!(*laid.borrow(), PNG, "the same bytes");
}

#[test]
fn a_file_passed_again_is_the_one_already_there() {
    let rig = rig("again");
    let own = put(&rig, "mira");
    let pass = |file: &str| {
        let input = json!({ "agent": "mira", "file": file, "thread": "meeting:task/t1" });
        handle_in(&rig.store, &input).unwrap()
    };
    let first = pass(&own);
    assert_eq!(first["outcome"], "handed");
    assert_eq!(pass(&own), first);
    let task = Thread::parse("meeting:task/t1").unwrap();
    let copies = records_of(&rig.store, &task);
    assert!(
        made(&copies[0]),
        "what an agent made is its work on the task too"
    );
    // By its name it is found on the task itself.
    assert_eq!(pass(first["name"].as_str().unwrap()), first);
    let on = seen(&rig, "lev");
    assert_eq!(
        on,
        [(
            first["id"].as_str().unwrap().to_owned(),
            "meeting:task/t1".to_owned()
        )]
    );
}

/// Another's talk is not to be taken, and a path with nothing at it hands nothing in.
#[test]
fn what_is_not_the_agents_or_not_there_is_refused() {
    let rig = rig("refused");
    let own = put(&rig, "mira");
    let laid = RefCell::default();
    let no = ask(&rig, "lev", "take_file", json!({ "file": own }), b"", &laid);
    assert_eq!(no["refused"], "No such file among yours.");
    assert!(laid.borrow().is_empty());
    let no = hand_in(&rig, "lev", "none.png", b"");
    assert!(no["refused"].is_string(), "{no}");
    assert!(seen(&rig, "lev").is_empty());
}

/// What an agent made is kept: it is small beside the copies, and they are what gives way.
#[test]
fn a_result_is_taken_past_the_quota() {
    let rig = rig("full");
    let mut big = PNG.to_vec();
    big.resize(2 << 20, 0);
    let told = hand_in(&rig, "mira", "big.png", &big);
    assert!(told["done"].is_string(), "{told}");
}

#[test]
fn a_plan_takes_the_files_of_the_talk_that_stand_on_no_task() {
    use super::super::super::api::{Attachment, paths};
    use super::super::pin;

    let rig = rig("pinned");
    let talk = Thread::parse("direct:mira").unwrap();
    let task = |id: &str| Thread::parse(&format!("meeting:task/{id}")).unwrap();
    let on = |id: &str| {
        let at = format!("meeting:task/{id}");
        seen(&rig, "lev").iter().filter(|(_, of)| *of == at).count()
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
    put(&rig, "mira"); // The officer's own file in the talk is not the captain's.
    let theirs = put(&rig, "lev");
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
    let id = put(&rig, "mira");
    let input = json!({ "agent": "mira", "file": id, "thread": "group:dept-1" });
    let handed = handle_in(&rig.store, &input).unwrap();
    let copy = (
        handed["id"].as_str().unwrap().to_owned(),
        "group:dept-1".to_owned(),
    );
    assert_eq!(seen(&rig, "zed"), [copy], "a colleague takes it");
    assert_eq!(seen(&rig, "kai"), [], "an outsider does not");
}

#[test]
fn a_file_whose_bytes_come_with_a_letter_is_the_agents_and_the_same_one_again() {
    let rig = rig("kept");
    let data = json!({ "agent": "mira", "name": "report.pdf", "data": "JVBERg==" });
    let first = super::kept(&rig.store, &data).unwrap();
    assert_eq!(first["name"], "report.pdf");
    assert_eq!(super::kept(&rig.store, &data).unwrap(), first);
}

#[test]
fn a_file_passed_into_a_room_is_for_its_agents_only() {
    let rig = rig("room");
    let id = put(&rig, "mira");
    let input = json!({ "agent": "mira", "file": id, "thread": "group:room-a", "agents": ["mira", "zed"] });
    let handed = handle_in(&rig.store, &input).unwrap();
    let copy = (
        handed["id"].as_str().unwrap().to_owned(),
        "group:room-a".to_owned(),
    );
    assert_eq!(seen(&rig, "zed"), [copy], "a member takes it");
    assert_eq!(seen(&rig, "kai"), [], "one who is not in the room does not");
}

#[test]
fn a_file_dropped_on_the_terminal_is_handed_in_as_the_agents_own() {
    use super::super::super::api::{Attachment, store::write_new};

    let rig = rig("dropped");
    let talk = Thread::parse("direct:mira").unwrap();
    let (name, size) = ("plan.png".to_owned(), PNG.len() as u64);
    let draft = Attachment::draft(&talk, name, "image/png".into(), size, 1, None);
    write_new(&rig.store, &talk, &draft, PNG).unwrap();

    let told = hand_in(&rig, "mira", "plan.png", PNG);
    let done: Value = serde_json::from_str(told["done"].as_str().unwrap()).unwrap();
    assert_ne!(done["id"], draft.id);
    let own = (done["id"].as_str().unwrap().to_owned(), "direct:mira".to_owned());
    assert_eq!(seen(&rig, "mira"), [own], "the agent sees it and may send it");
}
