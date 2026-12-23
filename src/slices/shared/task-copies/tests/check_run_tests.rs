//! F07 6: `app-server check-project start|finish` over a task integrated in a real mirror: what start prints
//! (one line of JSON, LF, the tar of the merge commit), when it refuses (a code word on stderr, nothing on
//! stdout), how a run expires, and what finish accepts (only the run in force, with the snapshot the run was
//! issued for). The command reads only this slice's files and calls no other slice.
use super::super::check_run::{self, DONE, Env, MARGIN_MS, REFUSED, WRONG_CALL, run_path};
use super::*;
use std::io::Write;

const WORDS: [&str; 15] = [
    "no_copy",
    "not_integrated",
    "no_check",
    "already_sent",
    "already_passed",
    "run_in_force",
    "too_large",
    "invalid_call",
    "run_unknown",
    "stale_run",
    "other_commit",
    "checks_differ",
    "snapshot_changed",
    "stale_round",
    "other_machine",
];

fn rule() -> CheckRule {
    CheckRule {
        image: format!("sha256:{}", "ab".repeat(32)),
        argv: vec!["sh".into(), "run-tests.sh".into()],
        timeout: 120,
    }
}

struct Scene {
    w: World,
    store: SliceStore,
    clock: Arc<AtomicU64>,
    merged: String,
    head: String,
}

impl Scene {
    fn new(name: &str) -> Self {
        let w = World::new(name);
        let t = w.target("t1");
        let (copy, _) = w.place.prepare(&t).unwrap();
        commit(&copy, "src/a.txt", "a\n", "Work");
        let head = hand_in(&w, &t);
        let check = w.place.check(&t).unwrap();
        let base_head = w.place.status(&t).unwrap().base_head;
        let merged = w.place.integrate(&t, Some(&check)).unwrap();
        let store = Store::new(w.dir.join("data"), DEFAULT_QUOTA_BYTES)
            .for_slice(SLICE_ID)
            .unwrap();
        let mut data = Copies::default();
        let mut entry = entry(&t);
        entry.integrated = Some(Mark {
            commit: merged.clone(),
            at: 1,
        });
        entry.merged = Some(Merged {
            base_head,
            head: head.clone(),
        });
        entry.rule = Some(rule());
        entry.executors = Some(vec!["agent-local".into()]);
        entry.round = 1;
        data.copies.insert("t1".into(), entry);
        save(&store, &mut data).ok().unwrap();
        Self {
            w,
            store,
            clock: Arc::new(AtomicU64::new(1_700_000_000_000)),
            merged,
            head,
        }
    }

    fn edit(&self, change: impl FnOnce(&mut Entry)) {
        let mut data = load(&self.store).ok().unwrap();
        change(data.copies.get_mut("t1").unwrap());
        save(&self.store, &mut data).ok().unwrap();
    }

    fn start_with(&self, task: &str, limit: u64) -> (i32, Vec<u8>, String) {
        let now = || self.clock.load(Ordering::SeqCst);
        let env = Env {
            store: &self.store,
            place: &self.w.place,
            now: &now,
            limit,
            crew: &local_crew,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = check_run::start(&env, task, &mut out, &mut err);
        (code, out, String::from_utf8(err).unwrap())
    }

    fn start(&self) -> (i32, Vec<u8>, String) {
        self.start_with("t1", check_run::ARCHIVE_LIMIT)
    }

    /// start with the output given by the caller (a reader that is slow, or that breaks).
    fn start_into(&self, out: &mut dyn Write) -> (i32, String) {
        let now = || self.clock.load(Ordering::SeqCst);
        let env = Env {
            store: &self.store,
            place: &self.w.place,
            now: &now,
            limit: check_run::ARCHIVE_LIMIT,
            crew: &local_crew,
        };
        let mut err = Vec::new();
        let code = check_run::start(&env, "t1", out, &mut err);
        (code, String::from_utf8(err).unwrap())
    }

    fn finish(&self, args: &[&str]) -> (i32, String) {
        let now = || self.clock.load(Ordering::SeqCst);
        let env = Env {
            store: &self.store,
            place: &self.w.place,
            now: &now,
            limit: check_run::ARCHIVE_LIMIT,
            crew: &local_crew,
        };
        let mut err = Vec::new();
        let code = check_run::finish(&env, args, &mut err);
        (code, String::from_utf8(err).unwrap())
    }

    fn runs(&self) -> Value {
        self.store
            .read_json::<Value>(&run_path("t1"))
            .unwrap()
            .unwrap_or(Value::Null)
    }
}

/// The header of what start printed and the tar after it.
fn parts(out: &[u8]) -> (Value, &[u8]) {
    let at = out.iter().position(|b| *b == b'\n').expect("a header line");
    (serde_json::from_slice(&out[..at]).unwrap(), &out[at + 1..])
}

fn refused(got: (i32, Vec<u8>, String), word: &str) {
    assert_eq!(got.0, REFUSED, "{word}: {}", got.2);
    assert!(got.1.is_empty(), "{word}: nothing on stdout");
    assert_eq!(
        got.2,
        format!("{word}\n"),
        "{word}: one line, the code word"
    );
}

#[test]
fn start_prints_the_header_and_the_tar_of_the_merge_commit() {
    let s = Scene::new("run-start");
    let (code, out, err) = s.start();
    assert_eq!((code, err.as_str()), (DONE, ""), "{err}");
    let (header, tar) = parts(&out);
    let keys: Vec<&str> = header
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut keys = keys;
    keys.sort_unstable();
    assert_eq!(keys, ["argv", "commit", "image", "run", "timeout"]);
    let run = header["run"].as_str().unwrap();
    assert!(run.len() == 32 && run.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    assert_eq!(header["commit"], s.merged.as_str());
    assert_eq!(header["image"], rule().image.as_str());
    assert_eq!(header["argv"], json!(["sh", "run-tests.sh"]));
    assert_eq!(header["timeout"], 120);
    // The tar is what git makes of that commit, whole.
    let mirror = s.w.place.root().join("mirrors/dept-1/shop.git");
    let expected = Command::new("git")
        .arg("-C")
        .arg(&mirror)
        .args(["archive", "--format=tar", &s.merged])
        .output()
        .unwrap();
    assert!(expected.status.success());
    assert_eq!(tar, expected.stdout.as_slice());
    // The file of runs says what was issued: the number, the snapshot, the time.
    let runs = s.runs();
    assert_eq!(runs["seq"], 1);
    assert_eq!(runs["run"], run);
    assert_eq!(runs["round"], 1);
    assert_eq!(runs["commit"], s.merged.as_str());
    assert_eq!(runs["head"], s.head.as_str());
    assert!(runs["result"].is_null());
    assert_eq!(
        runs["expiresAt"],
        s.clock.load(Ordering::SeqCst) + 120_000 + MARGIN_MS
    );
}

#[test]
fn start_refuses_with_a_word_and_nothing_on_stdout() {
    let s = Scene::new("run-refused");
    refused(s.start_with("t9", check_run::ARCHIVE_LIMIT), "no_copy");
    refused(s.start_with("t1", 10), "too_large");
    assert!(s.runs().is_null(), "a refused start issues no run");
    s.edit(|e| e.rule = None);
    refused(s.start(), "no_check");
    s.edit(|e| e.rule = Some(rule()));
    s.edit(|e| {
        e.sent = Some(Mark {
            commit: "c".into(),
            at: 1,
        })
    });
    refused(s.start(), "already_sent");
    s.edit(|e| e.sent = None);
    s.edit(|e| e.integrated = None);
    refused(s.start(), "not_integrated");
    s.edit(|e| {
        e.integrated = Some(Mark {
            commit: "m".into(),
            at: 1,
        })
    });
    s.edit(|e| e.merged = None);
    refused(s.start(), "not_integrated");
    s.edit(|e| e.removed_at = Some(5));
    refused(s.start(), "no_copy");
}

#[test]
fn a_call_that_is_not_one_is_a_wrong_call() {
    let s = Scene::new("run-wrong");
    for task in ["", "../t1", &"t".repeat(101), "a b"] {
        let got = s.start_with(task, check_run::ARCHIVE_LIMIT);
        assert_eq!(got.0, WRONG_CALL, "{task:?}");
        assert!(got.1.is_empty());
        assert_eq!(got.2, "invalid_call\n");
    }
    let run = "a".repeat(32);
    let commit = "b".repeat(40);
    for args in [
        vec![],
        vec!["t1"],
        vec!["t1", run.as_str(), commit.as_str()],
        vec!["t1", "short", commit.as_str(), "passed"],
        vec!["t1", &"A".repeat(32), commit.as_str(), "passed"],
        vec!["t1", run.as_str(), "zz", "passed"],
        vec!["t1", run.as_str(), commit.as_str(), "ok"],
        vec!["t1", run.as_str(), commit.as_str(), "passed", "extra"],
        vec!["", run.as_str(), commit.as_str(), "passed"],
    ] {
        assert_eq!(
            s.finish(&args),
            (WRONG_CALL, "invalid_call\n".into()),
            "{args:?}"
        );
    }
}

#[test]
fn a_run_in_force_is_one_and_it_expires_after_its_timeout_and_the_margin() {
    let s = Scene::new("run-expiry");
    let first = parts(&s.start().1).0["run"].as_str().unwrap().to_owned();
    refused(s.start(), "run_in_force");
    let issued = s.clock.load(Ordering::SeqCst);
    s.clock
        .store(issued + 120_000 + MARGIN_MS - 1, Ordering::SeqCst);
    refused(s.start(), "run_in_force");
    s.clock
        .store(issued + 120_000 + MARGIN_MS, Ordering::SeqCst);
    let (code, out, err) = s.start();
    assert_eq!((code, err.as_str()), (DONE, ""), "{err}");
    let second = parts(&out).0["run"].as_str().unwrap().to_owned();
    assert_ne!(first, second);
    assert_eq!(s.runs()["seq"], 2);
    // The late finish of the run that expired is stale; the new one is accepted.
    let commit = s.merged.as_str();
    assert_eq!(
        s.finish(&["t1", &first, commit, "timeout"]),
        (REFUSED, "stale_run\n".into())
    );
    assert_eq!(s.finish(&["t1", &second, commit, "passed"]).0, DONE);
}

#[test]
fn finish_takes_the_run_in_force_once_and_with_one_result() {
    let s = Scene::new("run-finish");
    let run = parts(&s.start().1).0["run"].as_str().unwrap().to_owned();
    let commit = s.merged.clone();
    let other_run = "0".repeat(32);
    assert_eq!(
        s.finish(&["t1", &other_run, &commit, "passed"]),
        (REFUSED, "stale_run\n".into())
    );
    assert_eq!(
        s.finish(&["t1", &run, &"c".repeat(40), "passed"]),
        (REFUSED, "other_commit\n".into())
    );
    assert!(
        s.runs()["result"].is_null(),
        "a refused finish records nothing"
    );
    assert_eq!(
        s.finish(&["t9", &run, &commit, "passed"]),
        (REFUSED, "no_copy\n".into())
    );
    assert_eq!(
        s.finish(&["t1", &run, &commit, "failed"]),
        (DONE, String::new())
    );
    assert_eq!(s.runs()["result"], "failed");
    assert!(s.runs()["finishedAt"].is_u64());
    // The same again is handled; another result for the same run is not.
    assert_eq!(
        s.finish(&["t1", &run, &commit, "failed"]),
        (DONE, String::new())
    );
    assert_eq!(
        s.finish(&["t1", &run, &commit, "passed"]),
        (REFUSED, "checks_differ\n".into())
    );
    assert_eq!(s.runs()["result"], "failed");
    // A failed run leaves the task open to a new one (seq 2); a passed one does not.
    let again = parts(&s.start().1).0["run"].as_str().unwrap().to_owned();
    assert_eq!(s.runs()["seq"], 2);
    assert_eq!(s.finish(&["t1", &again, &commit, "passed"]).0, DONE);
    refused(s.start(), "already_passed");
    // The old run, finished late after the new one, is stale.
    assert_eq!(
        s.finish(&["t1", &run, &commit, "failed"]),
        (REFUSED, "stale_run\n".into())
    );
}

#[test]
fn a_rule_or_a_round_changed_between_start_and_finish_refuses_the_receipt() {
    type Change = Box<dyn Fn(&mut Entry)>;
    let cases: Vec<(&str, Change, &str)> = vec![
        (
            "timeout",
            Box::new(|e: &mut Entry| e.rule.as_mut().unwrap().timeout = 30)
                as Box<dyn Fn(&mut Entry)>,
            "snapshot_changed",
        ),
        (
            "image",
            Box::new(|e: &mut Entry| {
                e.rule.as_mut().unwrap().image = format!("sha256:{}", "cd".repeat(32))
            }),
            "snapshot_changed",
        ),
        (
            "argv",
            Box::new(|e: &mut Entry| e.rule.as_mut().unwrap().argv = vec!["make".into()]),
            "snapshot_changed",
        ),
        (
            "no rule",
            Box::new(|e: &mut Entry| e.rule = None),
            "snapshot_changed",
        ),
        (
            "base",
            Box::new(|e: &mut Entry| e.merged.as_mut().unwrap().base_head = "0".repeat(40)),
            "snapshot_changed",
        ),
        (
            "head",
            Box::new(|e: &mut Entry| e.merged.as_mut().unwrap().head = "1".repeat(40)),
            "snapshot_changed",
        ),
        (
            "round",
            Box::new(|e: &mut Entry| e.round = 2),
            "stale_round",
        ),
        (
            "commit",
            Box::new(|e: &mut Entry| e.integrated.as_mut().unwrap().commit = "2".repeat(40)),
            "snapshot_changed",
        ),
    ];
    for (name, change, word) in cases {
        let s = Scene::new(&format!("run-changed-{}", name.replace(' ', "-")));
        let run = parts(&s.start().1).0["run"].as_str().unwrap().to_owned();
        let commit = s.merged.clone();
        s.edit(|e| change(e));
        assert_eq!(
            s.finish(&["t1", &run, &commit, "passed"]),
            (REFUSED, format!("{word}\n")),
            "{name}"
        );
        assert!(s.runs()["result"].is_null(), "{name}: nothing recorded");
    }
}

#[test]
fn every_word_on_stderr_is_one_of_the_known_and_no_text_of_git_or_docker() {
    let s = Scene::new("run-words");
    for got in [
        s.start_with("t9", check_run::ARCHIVE_LIMIT),
        s.start_with("t1", 10),
        s.start_with("", 1),
    ] {
        let word = got.2.strip_suffix('\n').unwrap();
        assert!(WORDS.contains(&word), "{word}");
        assert!(!word.contains(' '));
    }
}

#[test]
fn the_command_is_declared_and_reads_only_the_slices_own_files() {
    let command = super::super::super::facts::FACTS
        .owner_command
        .expect("the slice declares check-project");
    assert_eq!(command.name, "check-project");
    assert_eq!(command.subcommands, ["start", "finish"]);
    let source = include_str!("../logic/check_run.rs");
    // Into the code of the command only: the documentation above may name what it does not do.
    let code = &source[source.find("pub(super) const ARCHIVE_LIMIT").unwrap()..];
    for foreign in [
        "operations::call",
        "shared/assignments",
        "shared/departments",
        "STEP_LOCK",
        "read_records",
        "STORE_PATH",
        "Copies::default",
    ] {
        assert!(!code.contains(foreign), "{foreign}");
    }
    // The record of the copies is read (`load`), never saved from here; only the runs file is written.
    assert!(!code.contains("save("));
    assert!(code.contains("write_json(&run_path("));
}

/// An output that, on its first write, asks whether the step lock can be had (from another thread, as another
/// step of the server would), and keeps what it was told.
struct Probe {
    place: Place,
    asked: bool,
    got: Option<bool>,
    bytes: u64,
}

impl Write for Probe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if !self.asked {
            self.asked = true;
            let place = self.place.clone();
            let (sent, answer) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = sent.send(place.step_lock().is_ok());
            });
            self.got = answer.recv_timeout(std::time::Duration::from_secs(3)).ok();
        }
        self.bytes += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An output that breaks after `limit` bytes.
struct Breaks {
    limit: u64,
    bytes: u64,
}

impl Write for Breaks {
    /// Takes no more than what is left up to the limit, and says how much it took; the write after it fails. So
    /// the break comes at the limit whatever size the reader's reads are (a whole tar in one read, as on macOS,
    /// or in pieces, as on Linux).
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.bytes >= self.limit {
            return Err(std::io::Error::other("the reader is gone"));
        }
        let room = usize::try_from(self.limit - self.bytes).unwrap_or(usize::MAX);
        let taken = buf.len().min(room);
        self.bytes += taken as u64;
        Ok(taken)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_tar_is_written_with_no_step_lock_held() {
    let s = Scene::new("run-no-lock-while-streaming");
    let mut out = Probe {
        place: s.w.place.clone(),
        asked: false,
        got: None,
        bytes: 0,
    };
    let (code, err) = s.start_into(&mut out);
    assert_eq!((code, err.as_str()), (DONE, ""));
    assert!(out.bytes > 10_000, "the tar went to the reader");
    assert_eq!(
        out.got,
        Some(true),
        "another step could take the lock while the reader was being written to"
    );
}

#[test]
fn a_run_whose_stream_broke_is_not_left_in_force() {
    // At the header, and in the middle of the tar: how long the header and the whole output are is measured on
    // a scene of its own, so that each limit is known to lie where its name says.
    let measured = Scene::new("run-broken-measure");
    let (code, whole, _) = measured.start();
    assert_eq!(code, DONE);
    let header = whole.iter().position(|b| *b == b'\n').unwrap() as u64 + 1;
    let total = whole.len() as u64;
    for (name, limit) in [("header", 10), ("tar", 5_000)] {
        match name {
            "header" => assert!(limit < header, "the limit is inside the header"),
            _ => assert!(
                header < limit && limit < total,
                "the limit is inside the tar: {header} < {limit} < {total}"
            ),
        }
        let s = Scene::new(&format!("run-broken-{name}"));
        let (code, err) = s.start_into(&mut Breaks { limit, bytes: 0 });
        assert_eq!(
            (code, err.as_str()),
            (check_run::STORAGE, "storage\n"),
            "{name}"
        );
        // The run was issued but did not reach the launcher: it is closed, not waited for.
        assert!(
            s.runs()["result"].is_null(),
            "{name}: no result is invented"
        );
        let first = s.runs()["run"].clone();
        let (code, out, err) = s.start();
        assert_eq!((code, err.as_str()), (DONE, ""), "{name}: {err}");
        assert_eq!(s.runs()["seq"], 2, "{name}");
        assert_ne!(
            first,
            parts(&out).0["run"],
            "{name}: a new run, not the old one"
        );
    }
}

#[test]
fn the_runs_file_is_a_path_the_slices_own_store_takes_and_gives_back() {
    // The platform lets a slice write under its own prefix (or the flat state file of its name): the file of
    // runs stands under the prefix, whose first part is the slice's, and its leaf is a .json.
    let path = run_path("t1");
    assert!(path.starts_with("task-copies/"), "{path}");
    assert!(path.ends_with("/t1.json"), "{path}");
    let w = World::new("run-path");
    let store = Store::new(w.dir.join("data"), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    store.write_json(&path, &json!({"run": "x"})).unwrap();
    assert_eq!(
        store.read_json::<Value>(&path).unwrap(),
        Some(json!({"run": "x"}))
    );
    // A task the record could hold under a name that is no safe segment has no file of runs: nothing is read,
    // and the path is never built from it.
    for task in ["", "../x", "a/b", ".hidden", "a.lock", "a b"] {
        assert_eq!(
            check_run::read_file(&store, task).ok(),
            Some(None),
            "{task:?}"
        );
    }
}

#[test]
fn a_task_name_that_is_no_safe_segment_is_refused_before_any_path_is_built() {
    let s = Scene::new("run-unsafe-name");
    let before = files_under(&s.w.dir.join("data"));
    for task in ["../x", "a/b", "/x", "", ".", "..", "../../etc/x", "x/../y"] {
        let got = s.start_with(task, check_run::ARCHIVE_LIMIT);
        assert_eq!(got.0, WRONG_CALL, "{task:?}");
        assert!(got.1.is_empty());
        let (run, commit) = ("a".repeat(32), "b".repeat(40));
        let args = [task, run.as_str(), commit.as_str(), "passed"];
        assert_eq!(
            s.finish(&args),
            (WRONG_CALL, "invalid_call\n".into()),
            "{task:?}"
        );
    }
    assert_eq!(
        files_under(&s.w.dir.join("data")),
        before,
        "nothing was written anywhere"
    );
}
