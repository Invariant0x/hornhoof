//! F07 10b: one check, from the header to the receipt, on a docker that is a script (`check_fake.rs`).
use super::fake::{Fake, HOLD_ID, Holder, RUN, RUN_ID, Runs, Script, Steps, TAR, head_line};
use super::*;
use crate::check_box::{Kind, audit, audit_volume};

const INSTANCE: &str = "hornhoof-e2echeck1";
const HORNHOOF: &str = "sha256:d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4";
const PROJECT: &str = "sha256:c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3";
const COMMIT: &str = "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2";

fn go_with(script: Script, cap: u64, wait: u64) -> (Fake, crate::Result<Done>) {
    let clock = Steps::new();
    let mut script = script;
    script.now = Some(clock.0.clone());
    let fake = Fake::new(script);
    let with = Check {
        d: &fake,
        instance: INSTANCE,
        image_id: HORNHOOF,
        clock: &clock,
        hold_wait: Duration::from_secs(wait),
        archive_cap: cap,
    };
    let done = run(&with, "t1");
    (fake, done)
}

fn go(script: Script) -> (Fake, crate::Result<Done>) {
    go_with(script, 1 << 20, 120)
}

fn finish_line(result: &str) -> String {
    format!("run exec {INSTANCE} /app/app-server check-project finish t1 {RUN} {COMMIT} {result}")
}

/// The kind of each call: how it begins.
fn kinds(fake: &Fake) -> Vec<String> {
    fake.calls()
        .iter()
        .map(|c| c.split(' ').take(3).collect::<Vec<_>>().join(" "))
        .collect()
}

fn finishes(fake: &Fake) -> usize {
    fake.calls()
        .iter()
        .filter(|c| c.contains("check-project finish"))
        .count()
}

#[test]
fn a_check_goes_in_this_order_and_the_archive_reaches_the_holder_whole() {
    let (fake, done) = go(Script::good());
    let done = done.unwrap();
    assert_eq!(
        (done.result, done.handed, done.notes.len()),
        ("passed", true, 0)
    );
    assert_eq!(
        kinds(&fake),
        [
            format!("spawn exec {INSTANCE}"),
            "run volume create".into(),
            "run create --pull".into(),
            "spawn start -a".into(),
            "run create --pull".into(),
            "spawn start -a".into(),
            format!("run exec {INSTANCE}"),
            "run rm -f".into(),
            "run rm -f".into(),
            "run volume rm".into(),
        ]
    );
    let calls = fake.calls();
    assert_eq!(
        calls[0],
        format!("spawn exec {INSTANCE} /app/app-server check-project start t1")
    );
    assert_eq!(calls[3], format!("spawn start -a -i {HOLD_ID}"));
    assert_eq!(calls[5], format!("spawn start -a {RUN_ID}"));
    assert_eq!(
        calls[6],
        finish_line("passed"),
        "the result is handed in before anything is taken away"
    );
    assert_eq!(calls[7], format!("run rm -f -v {RUN_ID}"));
    assert_eq!(calls[8], format!("run rm -f -v {HOLD_ID}"));
    assert_eq!(calls[9], format!("run volume rm -f hornhoof-check-{RUN}"));
    assert_eq!(
        *fake.given.lock().unwrap(),
        TAR,
        "the archive, after the header, whole"
    );
}

#[test]
fn what_the_check_ends_with_is_what_is_handed_in() {
    for (code, result) in [
        (0, "passed"),
        (1, "failed"),
        (2, "failed"),
        (42, "failed"),
        (125, "error"),
        (126, "error"),
        (127, "error"),
        (137, "failed"),
        (255, "failed"),
    ] {
        let mut script = Script::good();
        script.check = Runs::Exits(code);
        let (fake, done) = go(script);
        let done = done.unwrap();
        assert_eq!((done.result, done.handed), (result, true), "exit {code}");
        assert_eq!(
            fake.calls_of("run exec").last().unwrap(),
            &finish_line(result),
            "exit {code}"
        );
        assert_eq!(finishes(&fake), 1);
    }
}

#[test]
fn a_check_docker_could_not_start_is_an_error_and_one_that_ran_and_failed_is_not() {
    // `docker start` ends with 1 for both: only the container's own record tells them apart.
    for (start_failed, result) in [(true, "error"), (false, "failed")] {
        let mut script = Script::good();
        script.check = Runs::Exits(1);
        script.start_failed = start_failed;
        let (fake, done) = go(script);
        assert_eq!(done.unwrap().result, result);
        let asked = fake.calls_of("run container inspect");
        assert_eq!(asked.len(), 1, "{:?}", fake.calls());
        assert!(asked[0].ends_with(RUN_ID), "by the ID: {}", asked[0]);
        assert!(!asked[0].contains("SECRET"));
    }
    // It is asked only of a check that ended with something that is not 0.
    let (fake, done) = go(Script::good());
    assert_eq!(done.unwrap().result, "passed");
    assert!(fake.calls_of("run container inspect").is_empty());
}

#[test]
fn a_check_that_goes_past_its_time_is_killed_by_its_id_and_removed() {
    let mut script = Script::good();
    script.check = Runs::Hangs;
    let (fake, done) = go(script);
    let done = done.unwrap();
    assert_eq!((done.result, done.handed), ("timeout", true));
    let calls = fake.calls();
    let at = |what: &str| {
        calls
            .iter()
            .position(|c| *c == what)
            .unwrap_or_else(|| panic!("{what}: {calls:?}"))
    };
    assert!(at(&format!("run kill {RUN_ID}")) > at(&format!("spawn start -a {RUN_ID}")));
    assert!(at(&format!("run rm -f -v {RUN_ID}")) > at(&format!("run kill {RUN_ID}")));
    assert!(at(&finish_line("timeout")) > at(&format!("run kill {RUN_ID}")));
    assert!(at(&finish_line("timeout")) < at(&format!("run rm -f -v {RUN_ID}")));
    assert_eq!(finishes(&fake), 1);
}

#[test]
fn a_holder_that_says_anything_but_unpacked_ends_the_check_with_an_error_and_no_project_runs() {
    for says in [
        &b"hello\n"[..],
        b"",
        b"unpacked",
        b"unpacked\nunpacked\n",
        b"Unpacked\n",
        b" unpacked\n",
        b"unpacked\r\n",
        b"error\nunpacked\n",
    ] {
        let mut script = Script::good();
        script.holder = Holder::Says(says.to_vec());
        let (fake, done) = go(script);
        let done = done.unwrap();
        // `unpacked\nunpacked\n` is a holder that said it, then more: the first line is the word.
        let ok = says.starts_with(b"unpacked\n");
        assert_eq!(done.result, if ok { "passed" } else { "error" }, "{says:?}");
        assert_eq!(
            fake.calls()
                .iter()
                .any(|c| c.starts_with(&format!("spawn start -a {RUN_ID}"))),
            ok,
            "{says:?}"
        );
        assert_eq!(finishes(&fake), 1, "{says:?}");
        assert!(
            fake.calls().contains(&format!("run rm -f -v {HOLD_ID}")),
            "{says:?}"
        );
        assert!(
            fake.calls()
                .contains(&format!("run volume rm -f hornhoof-check-{RUN}"))
        );
    }
}

#[test]
fn a_holder_that_never_answers_is_given_up_by_the_clock_and_removed() {
    let mut script = Script::good();
    script.holder = Holder::Silent;
    let (fake, done) = go_with(script, 1 << 20, 7);
    let done = done.unwrap();
    assert_eq!((done.result, done.handed), ("error", true));
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.starts_with(&format!("spawn start -a {RUN_ID}")))
    );
    assert!(fake.calls().contains(&format!("run rm -f -v {HOLD_ID}")));
    assert_eq!(finishes(&fake), 1);
}

#[test]
fn a_holder_that_ends_at_once_is_an_error_too() {
    let mut script = Script::good();
    script.holder = Holder::Says(Vec::new());
    script.holder_exits = Some(1);
    let (fake, done) = go(script);
    assert_eq!(done.unwrap().result, "error");
    assert_eq!(finishes(&fake), 1);
}

#[test]
fn a_header_that_is_not_a_run_issues_nothing_and_nothing_is_made_or_handed_in() {
    let cases: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"not json\n".to_vec(),
        b"{}\n".to_vec(),
        head_line(RUN, 0),
        head_line(RUN, 901),
        head_line("AAAA", 5),
        // no line feed within the limit of what is read
        vec![b'{'; 70 * 1024],
        // a header with no line feed at all
        head_line(RUN, 5)[..60].to_vec(),
    ];
    for start in cases {
        let mut script = Script::good();
        script.start = start.clone();
        let (fake, done) = go(script);
        assert!(done.is_err(), "{:?}", &start[..start.len().min(40)]);
        assert_eq!(
            kinds(&fake).len(),
            1,
            "only the start was asked: {:?}",
            fake.calls()
        );
        assert_eq!(finishes(&fake), 0);
    }
}

#[test]
fn a_refusal_of_the_server_is_a_sentence_of_ours_by_its_code() {
    let mut said = Vec::new();
    for code in [2, 3, 5, 64, 69, 1, 77] {
        let mut script = Script::good();
        script.start = Vec::new();
        script.start_code = code;
        let (fake, done) = go(script);
        let line = done.unwrap_err();
        assert!(!line.contains("SECRET"), "{line}");
        assert_eq!(kinds(&fake).len(), 1);
        assert_eq!(finishes(&fake), 0);
        said.push((code, line));
    }
    assert_ne!(said[0].1, said[1].1);
    assert_ne!(said[1].1, said[2].1);
}

#[test]
fn a_stream_that_broke_after_the_header_is_an_error_handed_in_once() {
    let mut script = Script::good();
    script.start_code = 5;
    let (fake, done) = go(script);
    let done = done.unwrap();
    assert_eq!((done.result, done.handed), ("error", true));
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.starts_with(&format!("spawn start -a {RUN_ID}")))
    );
    assert_eq!(finishes(&fake), 1);
}

#[test]
fn an_archive_over_the_limit_is_counted_by_the_launcher_and_ends_in_an_error() {
    let (fake, done) = go_with(Script::good(), TAR.len() as u64 - 1, 120);
    assert_eq!(done.unwrap().result, "error");
    assert!(
        fake.given.lock().unwrap().len() <= TAR.len(),
        "not more than was there"
    );
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.starts_with(&format!("spawn start -a {RUN_ID}")))
    );
    assert_eq!(finishes(&fake), 1);
    // Exactly the limit is let through.
    let (_, done) = go_with(Script::good(), TAR.len() as u64, 120);
    assert_eq!(done.unwrap().result, "passed");
}

#[test]
fn a_step_that_fails_ends_in_an_error_with_what_was_made_taken_away_by_its_id() {
    // (what fails, what was made before it and must go)
    for (fails, unspawnable, holder_made, check_made, volume_made) in [
        ("volume create", "", false, false, false),
        ("create --pull never -i", "", false, false, true),
        ("", "start -a -i", true, false, true),
        (
            "create --pull never --label app.hornhoof.check=",
            "",
            true,
            false,
            true,
        ),
        ("", "start -a 2", true, true, true),
    ] {
        let mut script = Script::good();
        if !fails.is_empty() {
            script.fails = vec![fails.to_owned()];
        }
        if !unspawnable.is_empty() {
            script.unspawnable = vec![unspawnable.to_owned()];
        }
        let (fake, done) = go(script);
        let done = done.unwrap();
        let calls = fake.calls();
        assert_eq!(
            (done.result, done.handed),
            ("error", true),
            "{fails}{unspawnable}: {calls:?}"
        );
        assert_eq!(finishes(&fake), 1, "{fails}{unspawnable}");
        let removed = |id: &str| calls.contains(&format!("run rm -f -v {id}"));
        assert_eq!(
            removed(HOLD_ID),
            holder_made,
            "{fails}{unspawnable}: {calls:?}"
        );
        assert_eq!(
            removed(RUN_ID),
            check_made,
            "{fails}{unspawnable}: {calls:?}"
        );
        assert_eq!(
            calls.contains(&format!("run volume rm -f hornhoof-check-{RUN}")),
            volume_made,
            "{fails}{unspawnable}: {calls:?}"
        );
    }
}

#[test]
fn a_cleanup_that_fails_leaves_a_note_and_not_the_result() {
    let mut script = Script::good();
    script.fails = vec!["rm -f -v".into(), "volume rm".into()];
    let (fake, done) = go(script);
    let done = done.unwrap();
    assert_eq!((done.result, done.handed), ("passed", true));
    assert!(done.notes.len() >= 2, "{:?}", done.notes);
    for note in &done.notes {
        assert!(!note.contains("SECRET"), "{note}");
    }
    assert_eq!(finishes(&fake), 1);
}

#[test]
fn a_finish_the_server_refuses_is_said_and_made_no_more_than_once() {
    let mut script = Script::good();
    script.fails = vec!["exec".into()];
    let (fake, done) = go(script);
    let done = done.unwrap();
    assert_eq!((done.result, done.handed), ("passed", false));
    assert!(!done.notes.is_empty());
    assert_eq!(finishes(&fake), 1);
}

#[test]
fn every_list_given_to_docker_is_one_the_audit_lets_through() {
    let (fake, done) = go(Script::good());
    done.unwrap();
    let lists = fake.made();
    assert_eq!(lists.len(), 3);
    let mut seen = Vec::new();
    for list in &lists {
        if list[0] == "volume" {
            audit_volume(list, INSTANCE).unwrap();
            seen.push("volume");
        } else {
            let image = if list.contains(&HORNHOOF.to_owned()) {
                HORNHOOF
            } else {
                PROJECT
            };
            seen.push(match audit(list, INSTANCE, image).unwrap() {
                Kind::Hold => "hold",
                Kind::Run => "run",
            });
        }
    }
    assert_eq!(seen, ["volume", "hold", "run"]);
    let hold = &lists[1];
    assert!(
        hold.contains(&HORNHOOF.to_owned()),
        "the holder runs the image of hornhoof"
    );
    assert!(
        lists[2].contains(&format!("sha256:{}", "c3".repeat(32))),
        "the check runs the project's"
    );
}

#[test]
fn nothing_is_taken_away_or_killed_by_a_name_and_no_call_has_what_opens_a_container() {
    for result in [0, 1] {
        let mut script = Script::good();
        script.check = Runs::Exits(result);
        let (fake, _) = go(script);
        let calls = fake.calls();
        assert!(calls.iter().any(|c| c.starts_with("run rm -f -v ")));
        for call in &calls {
            if call.starts_with("run rm -f -v ") || call.starts_with("run kill ") {
                let id = call.rsplit(' ').next().unwrap();
                assert_eq!(id.len(), 64, "{call}");
                assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{call}");
            }
            for never in [
                "--name",
                "--rm",
                "-v /",
                "docker.sock",
                "--privileged",
                " -p ",
                "--cidfile",
            ] {
                assert!(!call.contains(never), "{never} in {call}");
            }
        }
    }
}

#[test]
fn a_task_that_is_not_a_plain_name_asks_nothing_of_anyone() {
    for task in [
        "", "../x", "a/b", "/x", ".", "..", "a b", "x\ny", "-x", "--help",
    ] {
        let fake = Fake::new(Script::good());
        let clock = Steps::new();
        let with = Check {
            d: &fake,
            instance: INSTANCE,
            image_id: HORNHOOF,
            clock: &clock,
            hold_wait: Duration::from_secs(120),
            archive_cap: 1 << 20,
        };
        assert!(run(&with, task).is_err(), "{task:?}");
        assert!(fake.calls().is_empty(), "{task:?}");
    }
}

#[test]
fn what_an_earlier_check_left_is_taken_away_by_id_and_by_name_and_nothing_else() {
    let mut script = Script::good();
    script.containers = format!(
        "{HOLD_ID}\n{RUN_ID}\nnot-an-id\n../x\n{}\n",
        "AB".repeat(32)
    );
    script.volumes =
        format!("hornhoof-check-{RUN}\nhornhoof-work-{RUN}\nhornhoof-check-../x\nsomething\n");
    let fake = Fake::new(script);
    let clock = Steps::new();
    let with = Check {
        d: &fake,
        instance: INSTANCE,
        image_id: HORNHOOF,
        clock: &clock,
        hold_wait: Duration::from_secs(1),
        archive_cap: 1,
    };
    let notes = sweep(&with);
    let calls = fake.calls();
    for id in [HOLD_ID, RUN_ID] {
        assert!(calls.contains(&format!("run rm -f -v {id}")), "{calls:?}");
    }
    assert!(calls.contains(&format!("run volume rm -f hornhoof-check-{RUN}")));
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.starts_with("run rm -f -v "))
            .count(),
        2,
        "each listed ID once, though both labels list it: {calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("not-an-id") || c.contains("../x") || c.contains("hornhoof-work")),
        "{calls:?}"
    );
    let listed: Vec<Vec<&str>> = calls
        .iter()
        .filter(|c| c.starts_with("run ps "))
        .map(|c| c.split(' ').collect())
        .collect();
    assert_eq!(listed.len(), 2, "{calls:?}");
    for words in &listed {
        assert!(
            words.contains(&format!("label=app.hornhoof.instance={INSTANCE}").as_str()),
            "only this instance's"
        );
    }
    assert!(
        listed
            .iter()
            .any(|w| w.contains(&"label=app.hornhoof.check"))
    );
    assert!(
        listed
            .iter()
            .any(|w| w.contains(&"label=app.hornhoof.check-hold"))
    );
    assert!(!notes.iter().any(|n| n.contains("SECRET")));
}

#[test]
fn the_launcher_and_the_server_agree_on_the_header_the_exit_codes_and_the_results() {
    let contract = include_str!("../../../slices/shared/task-copies/contract/check-project.json");
    for key in ["run", "commit", "image", "argv", "timeout"] {
        assert!(
            contract.contains(&format!("{key} (")),
            "the contract names {key}"
        );
    }
    for result in ["passed", "failed", "timeout", "error"] {
        assert!(contract.contains(result), "{result}");
    }
    for code in [
        "0 handled",
        "2 a wrong call",
        "3 refused by a rule",
        "5 the storage failed",
    ] {
        assert!(contract.contains(code), "{code}");
    }
    assert!(contract.contains("256 MiB") && contract.contains("1 to 900"));
    assert!(contract.contains("the tar is at most 256 MiB"));
    // The same words reach the server from the launcher.
    // The call that hands the result in is found among the calls (after it come the clearing ones): exactly one,
    // with the task, the run and the commit of the header and the result, and before the first removal.
    let (fake, _) = go(Script::good());
    let calls = fake.calls();
    let at_finish: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter(|(_, c)| c.contains("check-project finish"))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(at_finish.len(), 1, "{calls:?}");
    assert_eq!(calls[at_finish[0]], finish_line("passed"));
    let first_rm = calls
        .iter()
        .position(|c| c.starts_with("run rm -f") || c.starts_with("run volume rm"))
        .unwrap();
    assert!(at_finish[0] < first_rm, "{calls:?}");
}

/// What a check said besides its result: only the number the project ended with, said once, for a failed check.
#[test]
fn a_failed_check_says_the_exit_code_of_the_project_and_no_other_result_says_one() {
    for code in [1, 2, 13, 255] {
        let mut script = Script::good();
        script.check = Runs::Exits(code);
        let (fake, done) = go(script);
        let done = done.unwrap();
        assert_eq!((done.result, done.handed), ("failed", true), "{code}");
        assert_eq!(
            done.notes,
            [format!("The project's check ended with exit {code}.")],
            "{code}"
        );
        assert_eq!(finishes(&fake), 1);
    }
    // Nothing else says a number: not a pass, not a time that ran out, not a check that could not be run (the
    // codes of docker itself, 125 to 127, and a signal), and the project's own output is never in a note.
    let exited = |code| {
        let mut s = Script::good();
        s.check = Runs::Exits(code);
        s
    };
    let mut hangs = Script::good();
    hangs.check = Runs::Hangs;
    for (script, result) in [
        (Script::good(), "passed"),
        (hangs, "timeout"),
        (exited(125), "error"),
        (exited(127), "error"),
        (exited(-9), "error"),
    ] {
        let (_, done) = go(script);
        let done = done.unwrap();
        assert_eq!(done.result, result);
        assert!(done.notes.is_empty(), "{result}: {:?}", done.notes);
    }
    let mut failing = Script::good();
    failing.check = Runs::Exits(13);
    let (_, done) = go(failing);
    assert!(!done.unwrap().notes.concat().contains("PROJECT-OUTPUT"));
}

#[test]
fn the_result_is_handed_in_before_anything_is_taken_away_on_every_path() {
    let with = |change: &dyn Fn(&mut Script)| {
        let mut script = Script::good();
        change(&mut script);
        script
    };
    for (script, what) in [
        (Script::good(), "passed"),
        (with(&|s| s.check = Runs::Exits(1)), "failed"),
        (with(&|s| s.check = Runs::Hangs), "timeout"),
        (
            with(&|s| s.holder = Holder::Says(b"x\n".to_vec())),
            "a holder that says another word",
        ),
        (
            with(&|s| s.unspawnable = vec!["start -a -i".into()]),
            "a holder that cannot be started",
        ),
    ] {
        let (fake, done) = go(script);
        done.unwrap();
        let calls = fake.calls();
        let finish = calls
            .iter()
            .position(|c| c.contains("check-project finish"))
            .unwrap();
        let first_rm = calls
            .iter()
            .position(|c| c.starts_with("run rm -f") || c.starts_with("run volume rm"));
        assert!(finish < first_rm.unwrap(), "{what}: {calls:?}");
    }
}

#[test]
fn one_term_runs_from_the_header_and_a_slow_unpacking_is_taken_out_of_the_checks_time() {
    // The server's run lives for the check's time and a margin from its issue: the check, the unpacking and the
    // hand-in all fit in that, so the check is killed at the header's second plus the time, not later.
    let mut script = Script::good();
    script.holder = Holder::SaysAt(20, b"unpacked\n".to_vec());
    script.check = Runs::Hangs;
    let (fake, done) = go(script);
    assert_eq!(done.unwrap().result, "timeout");
    let at = fake.finish_at.lock().unwrap().unwrap();
    // The header says 30 s; the finish is asked at 30 and a few looks, the margin after it is the server's.
    assert!(
        (30..=33).contains(&at),
        "finish asked at {at} s, not later than the term and a few looks"
    );
}

#[test]
fn the_wait_for_the_holder_is_not_longer_than_what_is_left_of_the_term() {
    let mut script = Script::good();
    script.holder = Holder::Silent;
    let (fake, done) = go_with(script, 1 << 20, 120);
    assert_eq!(done.unwrap().result, "error");
    let at = fake.finish_at.lock().unwrap().unwrap();
    assert!(
        at <= 33,
        "finish asked at {at} s: the term is 30 s, the wait was 120 s"
    );
}

#[test]
fn a_term_used_up_by_the_unpacking_is_an_error_and_no_check_is_run() {
    let mut script = Script::good();
    script.holder = Holder::SaysAt(31, b"unpacked\n".to_vec());
    let (fake, done) = go(script);
    assert_eq!(done.unwrap().result, "error");
    assert!(
        !fake
            .calls()
            .iter()
            .any(|c| c.starts_with(&format!("spawn start -a {RUN_ID}")))
    );
    assert_eq!(finishes(&fake), 1);
}
