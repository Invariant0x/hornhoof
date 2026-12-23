//! F07 10b: the lists of the check's docker commands are exactly these, and nothing else is let through.
use super::*;

const RUN: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
const INSTANCE: &str = "hornhoof-e2echeck1";
const IMAGE: &str = "sha256:c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3";
const HORNHOOF: &str = "sha256:d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4d4";
const DATA: &str = "/data:rw,nosuid,nodev,noexec,size=1m,mode=0700";
const PRIVATE: &str = "/var/lib/hornhoof-private:rw,nosuid,nodev,noexec,size=1m,mode=0700";
const SCRIPT: &str = "tar -x --no-same-owner --no-same-permissions -C /src -f - || exit 1; echo unpacked; exec sleep infinity";

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn head(argv: &[&str]) -> Head {
    Head {
        run: RUN.to_owned(),
        commit: "b2".repeat(20),
        image: IMAGE.to_owned(),
        argv: words(argv),
        timeout: 120,
    }
}

/// `audit` as the launcher calls it: the instance is its own, and the image is the one the role must have (the
/// verified image of hornhoof for the holder, the project's for the check), not anything the list says.
fn audited(args: &[String]) -> crate::Result<Kind> {
    let holder = args
        .iter()
        .any(|a| a.starts_with("app.hornhoof.check-hold="));
    audit(args, INSTANCE, if holder { HORNHOOF } else { IMAGE })
}

fn mount() -> String {
    format!("type=volume,src=hornhoof-check-{RUN},dst=/src")
}

fn hold() -> Vec<String> {
    hold_args(RUN, HORNHOOF, INSTANCE).unwrap()
}

fn run() -> Vec<String> {
    run_args(&head(&["sh", "run-tests.sh"]), INSTANCE).unwrap()
}

#[test]
fn the_volume_is_a_memory_one_of_a_size_and_an_owner() {
    let want = words(&[
        "volume",
        "create",
        "--driver",
        "local",
        "--opt",
        "type=tmpfs",
        "--opt",
        "device=tmpfs",
        "--opt",
        "o=size=512m,uid=65532,gid=65532,mode=0755",
        "--label",
        &format!("app.hornhoof.check={RUN}"),
        "--label",
        &format!("app.hornhoof.instance={INSTANCE}"),
        &format!("hornhoof-check-{RUN}"),
    ]);
    assert_eq!(volume_create_args(RUN, INSTANCE).unwrap(), want);
    assert_eq!(audit_volume(&want, INSTANCE), Ok(()));
}

#[test]
fn the_holder_is_exactly_this_list() {
    let want = words(&[
        "create",
        "--pull",
        "never",
        "-i",
        "--label",
        &format!("app.hornhoof.check-hold={RUN}"),
        "--label",
        &format!("app.hornhoof.instance={INSTANCE}"),
        "--network",
        "none",
        "--read-only",
        "--tmpfs",
        DATA,
        "--tmpfs",
        PRIVATE,
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--pids-limit",
        "64",
        "--memory",
        "256m",
        "--memory-swap",
        "256m",
        "--log-driver",
        "none",
        "--user",
        "65532:65532",
        "--mount",
        &mount(),
        "--entrypoint",
        "/bin/sh",
        HORNHOOF,
        "-c",
        SCRIPT,
    ]);
    assert_eq!(hold(), want);
    assert_eq!(audited(&want), Ok(Kind::Hold));
}

#[test]
fn the_check_is_exactly_this_list_and_the_command_is_not_through_a_shell() {
    let want = words(&[
        "create",
        "--pull",
        "never",
        "--label",
        &format!("app.hornhoof.check={RUN}"),
        "--label",
        &format!("app.hornhoof.instance={INSTANCE}"),
        "--network",
        "none",
        "--read-only",
        "--tmpfs",
        "/tmp:rw,nosuid,nodev,size=256m",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--pids-limit",
        "512",
        "--memory",
        "2g",
        "--memory-swap",
        "2g",
        "--cpus",
        "2",
        "--log-driver",
        "none",
        "--user",
        "65532:65532",
        "--mount",
        &mount(),
        "-w",
        "/src",
        "-e",
        "HOME=/tmp",
        "-e",
        "CI=1",
        "-e",
        "LANG=C.UTF-8",
        "--entrypoint=sh",
        IMAGE,
        "run-tests.sh",
    ]);
    assert_eq!(run(), want);
    assert_eq!(audited(&want), Ok(Kind::Run));
}

#[test]
fn the_program_is_one_word_that_cannot_be_read_as_a_flag_and_the_arguments_follow_the_image() {
    let tricky = head(&["--rm", "-v", "/:/host", "a b"]);
    let list = run_args(&tricky, INSTANCE).unwrap();
    let at = list.iter().position(|a| a == IMAGE).unwrap();
    assert!(list.contains(&"--entrypoint=--rm".to_owned()));
    assert_eq!(&list[at + 1..], ["-v", "/:/host", "a b"]);
    assert_eq!(list.iter().filter(|a| *a == "-v").count(), 1);
    assert_eq!(audited(&list), Ok(Kind::Run));
    let alone = run_args(&head(&["./go"]), INSTANCE).unwrap();
    assert_eq!(alone.last().unwrap(), IMAGE);
    assert_eq!(audited(&alone), Ok(Kind::Run));
}

#[test]
fn a_name_that_is_not_plain_makes_no_list() {
    for run in [
        "",
        "A1A1A1A1A1A1A1A1A1A1A1A1A1A1A1A1",
        "a1",
        "../a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1",
        &format!("{RUN}x"),
    ] {
        assert!(volume_create_args(run, INSTANCE).is_err(), "{run}");
        assert!(hold_args(run, HORNHOOF, INSTANCE).is_err(), "{run}");
        let mut odd = head(&["sh"]);
        odd.run = run.to_owned();
        assert!(run_args(&odd, INSTANCE).is_err(), "{run}");
    }
    for instance in [
        "",
        "trading",
        "hornhoof-",
        "hornhoof-A",
        "hornhoof-a--b",
        "hornhoof-a,b=c",
    ] {
        assert!(volume_create_args(RUN, instance).is_err(), "{instance}");
        assert!(hold_args(RUN, HORNHOOF, instance).is_err(), "{instance}");
        assert!(run_args(&head(&["sh"]), instance).is_err(), "{instance}");
    }
    for image in [
        "alpine:3",
        "hornhoof-trading:0.3.3",
        "sha256:abc",
        &HORNHOOF.to_uppercase(),
    ] {
        assert!(hold_args(RUN, image, INSTANCE).is_err(), "{image}");
        let mut odd = head(&["sh"]);
        odd.image = image.to_owned();
        assert!(run_args(&odd, INSTANCE).is_err(), "{image}");
    }
}

/// Every way of changing a list that audit must not let through, by what each role is.
fn changes(list: &[String]) -> Vec<(String, Vec<String>)> {
    let at = list.iter().position(|a| a.starts_with("sha256:")).unwrap();
    let mut out = Vec::new();
    for extra in [
        &["-v", "/var/run/docker.sock:/var/run/docker.sock"][..],
        &["-v", "/:/host"],
        &["--volume", "/tmp:/t"],
        &["--volumes-from", "x"],
        &["-p", "80:80"],
        &["-P"],
        &["--publish", "1:1"],
        &["--privileged"],
        &["--env-file", "/etc/passwd"],
        &["--device", "/dev/kvm"],
        &["--pid", "host"],
        &["--ipc", "host"],
        &["--uts", "host"],
        &["--userns", "host"],
        &["--cap-add", "ALL"],
        &["--cap-add", "CHOWN"],
        &["--network", "host"],
        &["--user", "0:0"],
        &["--rm"],
        &["-d"],
        &["-t"],
        &["-e", "TOKEN=1"],
        &["-e", "HOME"],
        &["--env", "A=1"],
        &["--security-opt", "seccomp=unconfined"],
        &["--mount", "type=bind,src=/,dst=/h"],
        &["--mount", "type=bind,src=/var/run/docker.sock,dst=/s"],
        &["--tmpfs", "/x"],
        &["--add-host", "a:1.1.1.1"],
        &["--dns", "1.1.1.1"],
        &["--runtime", "x"],
        &["--init"],
        &[
            "--label",
            "app.hornhoof.work=a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1",
        ],
        &["--label", "app.hornhoof.task=t1"],
        &[
            "--label",
            "app.hornhoof.work-prep=a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1",
        ],
        &["--name", "x"],
        &["--cidfile", "/tmp/x"],
        &["--pull", "always"],
        &["-it"],
        &["--network=host"],
        &["--pids-limit=-1"],
        &["--memory", "0"],
    ] {
        let mut more = list.to_vec();
        for (n, word) in extra.iter().enumerate() {
            more.insert(at + n, (*word).to_owned());
        }
        out.push((format!("with {extra:?}"), more));
    }
    for n in 1..at {
        let mut cut = list.to_vec();
        let removed = cut.remove(n);
        out.push((format!("without {removed}"), cut.clone()));
        cut.insert(n, "x".to_owned());
        out.push((format!("{removed} as x"), cut));
    }
    out.push(("a run as the verb".into(), {
        let mut v = list.to_vec();
        v[0] = "run".into();
        v
    }));
    out.push(("a tag for the image".into(), {
        let mut v = list.to_vec();
        v[at] = "alpine:3".into();
        v
    }));
    out.push(("no image".into(), list[..at].to_vec()));
    out
}

#[test]
fn nothing_but_the_exact_list_of_each_role_is_let_through() {
    for (what, list) in [("hold", hold()), ("run", run())] {
        for (why, changed) in changes(&list) {
            assert!(audited(&changed).is_err(), "{what} {why}: {changed:?}");
        }
    }
}

#[test]
fn the_command_of_the_holder_is_the_one_script_and_no_other() {
    let mut list = hold();
    let last = list.len() - 1;
    list[last] = "tar -x -C /src -f -; exec sh".into();
    assert!(audited(&list).is_err());
    list.pop();
    assert!(audited(&list).is_err());
    let mut more = hold();
    more.push("x".into());
    assert!(audited(&more).is_err());
}

#[test]
fn a_list_of_one_role_with_the_label_of_the_other_or_of_both_is_refused() {
    let swapped: Vec<String> = hold()
        .iter()
        .map(|a| a.replace("check-hold=", "check="))
        .collect();
    assert!(audited(&swapped).is_err());
    let mut both = run();
    let at = both.iter().position(|a| a.starts_with("sha256:")).unwrap();
    both.insert(at, format!("app.hornhoof.check-hold={RUN}"));
    both.insert(at, "--label".into());
    assert!(audited(&both).is_err());
    let mut other_run = hold();
    for word in &mut other_run {
        if word.starts_with("type=volume") {
            *word = word.replace(RUN, "b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1");
        }
    }
    assert!(audited(&other_run).is_err(), "a volume of another run");
}

#[test]
fn only_this_volume_has_options() {
    let own = volume_create_args(RUN, INSTANCE).unwrap();
    for (n, word) in own.iter().enumerate() {
        let mut cut = own.clone();
        cut.remove(n);
        assert!(audit_volume(&cut, INSTANCE).is_err(), "without {word}");
        let mut bent = own.clone();
        bent[n] = format!("{word}x");
        assert!(audit_volume(&bent, INSTANCE).is_err(), "{word} bent");
    }
    for (driver, opt) in [
        ("local", "type=bind"),
        ("local", "device=/"),
        ("nfs", "type=tmpfs"),
        ("local", "o=bind,uid=0"),
    ] {
        let mut bad = own.clone();
        bad[3] = driver.into();
        bad[5] = opt.into();
        assert!(audit_volume(&bad, INSTANCE).is_err(), "{driver} {opt}");
    }
    let mut named_for_work = own.clone();
    named_for_work[11] = format!("app.hornhoof.work={RUN}");
    assert!(
        audit_volume(&named_for_work, INSTANCE).is_err(),
        "the label of a work volume"
    );
    let mut more = own.clone();
    more.insert(2, "--opt".into());
    more.insert(3, "device=/".into());
    assert!(audit_volume(&more, INSTANCE).is_err());
}

#[test]
fn no_list_has_what_opens_a_container() {
    for list in [hold(), run()] {
        let flags = &list[..list.iter().position(|a| a.starts_with("sha256:")).unwrap()];
        for never in [
            "-v",
            "--volume",
            "-p",
            "-P",
            "--publish",
            "--privileged",
            "--env-file",
            "--volumes-from",
            "--cap-add",
            "--device",
            "--pid",
            "--rm",
            "-d",
            "-t",
            "--init",
            "--name",
            "--cidfile",
        ] {
            assert!(!flags.iter().any(|a| a == never), "{never}");
        }
        assert!(
            !flags
                .iter()
                .any(|a| a.contains("docker.sock") || a.contains("type=bind"))
        );
        // The one mount is the volume of the run, named, on /src.
        assert_eq!(flags.iter().filter(|a| *a == "--mount").count(), 1);
        assert!(flags.contains(&mount()));
        // No variable of the host: each -e has its value in it.
        for pair in flags.windows(2).filter(|w| w[0] == "-e") {
            assert!(pair[1].contains('='), "{}", pair[1]);
        }
    }
}

#[test]
fn a_list_made_whole_for_another_instance_or_image_is_refused_for_this_one() {
    // Each of these is the right list of its role for other values, whole and self-consistent: only what the
    // launcher itself holds can tell it from the list of this launcher.
    let other = "hornhoof-e2echeck1x";
    assert_eq!(
        audit_volume(&volume_create_args(RUN, other).unwrap(), INSTANCE),
        Err("The check volume's arguments are not allowed.".to_owned())
    );
    for bent in [other, "hornhoof-trading", "hornhoof-e2echeck2"] {
        let held = hold_args(RUN, HORNHOOF, bent).unwrap();
        assert!(
            audit(&held, INSTANCE, HORNHOOF).is_err(),
            "holder of {bent}"
        );
        let ran = run_args(&head(&["sh", "run-tests.sh"]), bent).unwrap();
        assert!(audit(&ran, INSTANCE, IMAGE).is_err(), "check of {bent}");
        assert!(
            audit_volume(&volume_create_args(RUN, bent).unwrap(), INSTANCE).is_err(),
            "volume of {bent}"
        );
    }
    // The holder with another image, even another sha256 one, is not the holder of hornhoof's verified image.
    let stranger = format!("sha256:{}", "e5".repeat(32));
    let held = hold_args(RUN, &stranger, INSTANCE).unwrap();
    assert!(
        audit(&held, INSTANCE, HORNHOOF).is_err(),
        "a holder of another image"
    );
    assert_eq!(
        audit(&held, INSTANCE, &stranger),
        Ok(Kind::Hold),
        "only what is expected is let through"
    );
    // The check with another image than the head named, and the check with the image of hornhoof.
    let ran = run_args(&head(&["sh", "run-tests.sh"]), INSTANCE).unwrap();
    assert!(
        audit(&ran, INSTANCE, &stranger).is_err(),
        "a check of another image"
    );
    assert!(audit(&ran, INSTANCE, HORNHOOF).is_err());
    let mut of_hornhoof = head(&["sh", "run-tests.sh"]);
    of_hornhoof.image = HORNHOOF.to_owned();
    let list = run_args(&of_hornhoof, INSTANCE).unwrap();
    assert!(
        audit(&list, INSTANCE, IMAGE).is_err(),
        "the project's image is not hornhoof's"
    );
    // And the expected values themselves must be right for the right lists.
    assert_eq!(audit(&hold(), INSTANCE, HORNHOOF), Ok(Kind::Hold));
    assert_eq!(audit(&run(), INSTANCE, IMAGE), Ok(Kind::Run));
}
