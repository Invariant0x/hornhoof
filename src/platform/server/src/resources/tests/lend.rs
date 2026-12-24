use super::*;
use std::{
    os::unix::fs::MetadataExt,
    process::{Command, Stdio},
};

// ---- `Dir::lend`: a sub-folder lent for one operation ---------------------------------------------------------

/// A world, the slice's own folder and a folder `copies/t1` lent from it.
fn lent_copy() -> (World, Dir, Lent) {
    let (world, own) = world_and_own();
    own.create_dir_all("copies/t1", 0o700).unwrap();
    let lent = own.lend("copies/t1").unwrap();
    (world, own, lent)
}

fn denied_kind<T: std::fmt::Debug>(result: io::Result<T>) {
    let error = result.expect_err("must be refused");
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
}

#[test]
fn available_bytes_are_read_from_the_open_folder_even_when_its_name_is_gone() {
    let (_world, own, lent) = lent_copy();
    let moved = own.path().join("copies/moved");
    std::fs::rename(lent.path(), &moved).unwrap();
    assert!(!lent.path().exists());
    let stats = rustix::fs::statvfs(&moved).unwrap();
    let unit = if stats.f_frsize == 0 {
        stats.f_bsize
    } else {
        stats.f_frsize
    };
    assert!(unit > 0);
    let available = lent.available_bytes().unwrap();
    assert_eq!(available % unit, 0);
    assert!(available <= stats.f_blocks.saturating_mul(unit));
}

#[test]
fn a_lent_folder_is_the_named_sub_folder_with_the_right_of_the_grant() {
    let (_world, own, lent) = lent_copy();
    assert_eq!(lent.path(), own.path().join("copies/t1"));
    assert!(lent.is_writable());
    lent.write("a.txt", b"x", 0o600).unwrap();
    assert_eq!(lent.read("a.txt").unwrap(), b"x");
    assert_eq!(own.read("copies/t1/a.txt").unwrap(), b"x");
    // A read-only grant lends a read-only folder.
    let world = World::new();
    std::fs::create_dir_all(world.data("viewed/x")).unwrap();
    let view = slice(&[]).dir("view").unwrap();
    let lent = view.lend("x").unwrap();
    assert!(!lent.is_writable());
    refused(lent.write("a.txt", b"x", 0o600));
}

#[test]
fn the_root_and_names_that_leave_the_folder_are_never_lent() {
    let (_world, outside, own) = outside_and_own();
    for rel in ["", ".", "./.", "./", ".."] {
        denied_kind(own.lend(rel));
    }
    let absolute = outside.to_str().unwrap().to_owned();
    for rel in [
        absolute.as_str(),
        "../outside",
        "a/../../outside",
        "copies/..",
        "/etc",
        "a/\0b",
    ] {
        denied_kind(own.lend(rel));
    }
    secret_is_intact(&outside);
}

#[test]
fn a_link_at_any_step_or_in_place_of_the_folder_is_not_lent() {
    let (_world, outside, own) = outside_and_own();
    own.create_dir_all("copies", 0o700).unwrap();
    symlink(&outside, own.path().join("copies/door")).unwrap();
    symlink(&outside, own.path().join("gate")).unwrap();
    for rel in ["copies/door", "copies/door/deeper", "gate", "gate/x"] {
        refused(own.lend(rel));
    }
    // What stands there is a file, not a folder.
    own.write("copies/file", b"x", 0o600).unwrap();
    refused(own.lend("copies/file"));
    refused(own.lend("copies/file/x"));
    secret_is_intact(&outside);
}

#[test]
fn a_folder_that_is_not_there_is_not_made_by_lending() {
    let (_world, own) = world_and_own();
    let error = own.lend("copies/none").expect_err("missing");
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!own.path().join("copies").exists());
}

#[test]
fn a_limited_folder_lends_only_what_it_was_granted() {
    let world = World::new();
    let root = world.data("limited");
    for made in ["run/sub", "other/sub"] {
        std::fs::create_dir_all(root.join(made)).unwrap();
    }
    let limited = Dir::open_root(&root, true, &["identity.pk8", "run"]).unwrap();
    denied_kind(limited.lend(""));
    denied_kind(limited.lend("."));
    denied_kind(limited.lend("other"));
    denied_kind(limited.lend("other/sub"));
    assert_eq!(
        limited.lend("run").unwrap().path(),
        limited.path().join("run")
    );
    assert_eq!(
        limited.lend("run/sub").unwrap().path(),
        limited.path().join("run/sub")
    );
    // What is lent is no longer limited by names: it is its own folder.
    std::fs::create_dir_all(root.join("run/sub/deep")).unwrap();
    assert!(limited.lend("run").unwrap().sub("sub/deep").is_ok());
}

#[test]
fn the_identity_is_the_device_and_inode_of_the_held_folder() {
    let (_world, own, lent) = lent_copy();
    let meta = std::fs::metadata(lent.path()).unwrap();
    let id = lent.identity();
    assert_eq!((id.dev, id.ino), (meta.dev(), meta.ino()));
    assert_ne!(id.ino, 0);
    assert_eq!(own.lend("copies/t1").unwrap().identity(), id);
    own.create_dir_all("copies/t2", 0o700).unwrap();
    assert_ne!(own.lend("copies/t2").unwrap().identity(), id);
    // The descriptor is held: the identity stays after the name is swapped for another folder.
    std::fs::rename(lent.path(), own.path().join("copies/moved")).unwrap();
    std::fs::create_dir(lent.path()).unwrap();
    assert_eq!(lent.identity(), id);
    assert_ne!(
        std::fs::metadata(lent.path()).unwrap().ino(),
        id.ino,
        "the new folder is another one"
    );
}

// ---- `Lent::enter`: the command that runs a program inside this very folder ------------------------------------

const SH: &str = "/bin/sh";

struct Ran {
    code: Option<i32>,
    stderr: String,
}

fn run(line: &[OsString]) -> Ran {
    run_with(line, |command| command)
}

/// The line run by a command the test sets up first (its environment).
fn run_with(line: &[OsString], setup: impl FnOnce(&mut Command) -> &mut Command) -> Ran {
    let mut command = Command::new(&line[0]);
    command.args(&line[1..]).stdin(Stdio::null());
    let out = setup(&mut command).output().unwrap();
    Ran {
        code: out.status.code(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn enter_sh(lent: &Lent, script: &str) -> Vec<OsString> {
    lent.enter(Path::new(SH), &["-c", script]).unwrap()
}

/// The program ran, and its marker and its `pwd -P` are in the lent folder.
fn ran_in_the_folder(lent: &Lent, ran: &Ran) {
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(lent.stat("marker").is_ok());
    let said = String::from_utf8(lent.read("where").unwrap()).unwrap();
    assert_eq!(said.trim_end(), lent.path().to_str().unwrap());
}

/// `script` is run by an entry into a fresh lent folder, the command set up as the test wants.
fn runs_in_the_folder(script: &str, setup: impl FnOnce(&mut Command) -> &mut Command) {
    let (_world, _own, lent) = lent_copy();
    ran_in_the_folder(&lent, &run_with(&enter_sh(&lent, script), setup));
}

/// An entry that runs `script`, made for a lent folder that was then moved away; `stand_in(outside, place)`
/// puts something in its place (the world's `outside` folder is given for a link to it).
fn entry_to_a_swapped_folder(
    script: &str,
    stand_in: impl FnOnce(&Path, &Path),
) -> (World, Lent, Vec<OsString>, PathBuf) {
    let (world, own, lent) = lent_copy();
    let outside = world.outside();
    let line = enter_sh(&lent, script);
    std::fs::rename(lent.path(), own.path().join("copies/moved")).unwrap();
    stand_in(&outside, lent.path());
    (world, lent, line, outside)
}

fn link_in_place(outside: &Path, place: &Path) {
    symlink(outside, place).unwrap();
}

fn new_folder_in_place(_outside: &Path, place: &Path) {
    std::fs::create_dir(place).unwrap();
}

/// The entry ended with 124 and said why.
fn refused_entry(ran: &Ran) {
    assert_eq!(ran.code, Some(124), "{}", ran.stderr);
    assert!(ran.stderr.contains("unsafe_path"), "{}", ran.stderr);
}

fn refused_and_nothing_ran(ran: &Ran, outside: &Path) {
    refused_entry(ran);
    assert!(!outside.join("marker").exists(), "the program started");
}

#[test]
fn enter_runs_the_program_in_the_lent_folder() {
    runs_in_the_folder("pwd -P > where; touch marker", |command| command);
}

#[test]
fn enter_hands_over_the_id_the_path_the_program_and_its_arguments_as_they_are() {
    let (_world, _own, lent) = lent_copy();
    let id = lent.identity();
    let line = lent.enter(Path::new(SH), &["-c", "exit 0"]).unwrap();
    assert_eq!(&line[..2], [OsString::from(SH), OsString::from("-c")]);
    assert_eq!(line[3], OsString::from("hornhoof-enter"));
    assert_eq!(line[4], OsString::from(format!("{}:{}", id.dev, id.ino)));
    assert_eq!(line[5], lent.path().as_os_str());
    assert_eq!(
        &line[6..],
        [OsString::from(SH), "-c".into(), "exit 0".into()]
    );
}

#[test]
fn enter_with_no_arguments_runs_the_program_alone() {
    let (_world, _own, lent) = lent_copy();
    let line = lent.enter(Path::new(SH), &[] as &[&str]).unwrap();
    assert_eq!(run(&line).code, Some(0));
}

#[test]
fn enter_passes_arguments_with_shell_characters_literally() {
    let (_world, _own, lent) = lent_copy();
    let tricky = [
        "a b",
        ";touch injected",
        "$(touch pwned)",
        "\"q'",
        "`touch ticks`",
        "*",
    ];
    let mut args = vec!["-c", r#"printf '%s\n' "$@" > args.txt"#, "sh"];
    args.extend(tricky);
    let ran = run(&lent.enter(Path::new(SH), &args).unwrap());
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    let said = String::from_utf8(lent.read("args.txt").unwrap()).unwrap();
    assert_eq!(said.lines().collect::<Vec<_>>(), tricky);
    for made in ["injected", "pwned", "ticks"] {
        assert!(lent.stat(made).is_err(), "{made} was made");
    }
}

#[test]
fn enter_works_in_a_folder_whose_name_has_spaces_and_quotes() {
    let (_world, own) = world_and_own();
    own.create_dir_all("we ird'\"$x`y", 0o700).unwrap();
    let lent = own.lend("we ird'\"$x`y").unwrap();
    let ran = run(&enter_sh(&lent, "touch marker"));
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert!(lent.stat("marker").is_ok());
}

#[test]
fn enter_refuses_when_a_link_to_the_outside_stands_in_place_of_the_folder() {
    let (_world, _lent, line, outside) = entry_to_a_swapped_folder("touch marker", link_in_place);
    refused_and_nothing_ran(&run(&line), &outside);
}

#[test]
fn enter_refuses_when_another_folder_stands_in_place_of_the_folder() {
    let (_world, lent, line, _outside) =
        entry_to_a_swapped_folder("touch marker", new_folder_in_place);
    refused_entry(&run(&line));
    assert!(!lent.path().join("marker").exists(), "the program started");
}

#[test]
fn enter_refuses_a_path_that_goes_through_dot_dot() {
    let (_world, own, lent) = lent_copy();
    let mut line = enter_sh(&lent, "touch marker");
    line[5] = own.path().join("copies/t1/../t1").into_os_string();
    let ran = run(&line);
    assert_eq!(ran.code, Some(124), "{}", ran.stderr);
    assert!(!lent.path().join("marker").exists());
}

#[test]
fn enter_refuses_a_wrong_device_or_inode_even_when_the_other_half_fits() {
    let (_world, _own, lent) = lent_copy();
    let id = lent.identity();
    for wrong in [
        format!("{}:{}", id.dev.wrapping_add(1), id.ino),
        format!("{}:{}", id.dev, id.ino.wrapping_add(1)),
        format!("{}", id.ino),
        String::new(),
    ] {
        let mut line = enter_sh(&lent, "touch marker");
        line[4] = wrong.clone().into();
        let ran = run(&line);
        assert_eq!(ran.code, Some(124), "{wrong}: {}", ran.stderr);
        assert!(!lent.path().join("marker").exists(), "{wrong}: it started");
    }
}

#[test]
fn enter_wants_an_absolute_program_and_runs_nothing_otherwise() {
    let (_world, _own, lent) = lent_copy();
    for program in ["sh", "-prog", "./sh", "bin/sh", "", "-p"] {
        let error = lent
            .enter(Path::new(program), &["-c", "touch marker"])
            .expect_err(program);
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{program}");
    }
    assert!(lent.stat("marker").is_err());
}

#[test]
fn enter_does_not_look_the_program_up_on_the_path() {
    let (_world, _own, lent) = lent_copy();
    // `exec` of an absolute name that is not there fails by itself: 127 or 126, never 124 and never a lookup.
    let line = lent
        .enter(Path::new("/nonexistent/prog"), &[] as &[&str])
        .unwrap();
    let code = run(&line).code;
    assert!(matches!(code, Some(126 | 127)), "{code:?}");
}

#[test]
fn enter_works_without_any_environment() {
    // The lines start tmux with a cleared environment: no `PATH`, no `HOME`. The script needs only the shell's
    // own `cd`, `pwd` and `exec` and the absolute `stat`.
    runs_in_the_folder(": > marker; pwd -P > where", |command| command.env_clear());
}

#[test]
fn enter_takes_stat_from_its_fixed_places_not_from_the_path() {
    // Another folder stands in place of the lent one: the path is the same, so `pwd -P` agrees and only the
    // inode tells them apart. A `stat` that gives the right id wherever it is asked, in a folder the caller's
    // `PATH` names, would let the program start there; the script's own `stat` is run from fixed places.
    let (world, lent, line, _outside) =
        entry_to_a_swapped_folder(": > marker", new_folder_in_place);
    let id = lent.identity();
    let fake = world.root.join("fakebin");
    std::fs::create_dir_all(&fake).unwrap();
    let text = format!("#!/bin/sh\necho {}:{}\n", id.dev, id.ino);
    std::fs::write(fake.join("stat"), text).unwrap();
    std::fs::set_permissions(fake.join("stat"), std::fs::Permissions::from_mode(0o755)).unwrap();
    // The forged `stat` really answers with the right id when it is the one that is run.
    let said = Command::new(fake.join("stat")).output().unwrap().stdout;
    assert_eq!(
        String::from_utf8(said).unwrap().trim_end(),
        format!("{}:{}", id.dev, id.ino)
    );
    let ran = run_with(&line, |command| command.env("PATH", &fake));
    refused_entry(&ran);
    assert!(!lent.path().join("marker").exists(), "the program started");
}

#[test]
fn enter_refuses_when_the_folder_was_removed_after_it_was_lent() {
    let (_world, _own, lent) = lent_copy();
    let line = enter_sh(&lent, ": > marker");
    std::fs::remove_dir_all(lent.path()).unwrap();
    let ran = run(&line);
    refused_entry(&ran);
    assert!(
        !lent.path().exists(),
        "the program started and made the folder"
    );
}
