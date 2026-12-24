use super::*;
use crate::facts::{Facts, OwnerCommand, OwnerRun};
use std::{
    io,
    sync::atomic::{AtomicUsize, Ordering},
};

const SUBS: &[&str] = &["pending", "start"];

/// Answers with what it was given, and 7.
fn echo(
    sub: &str,
    rest: &[String],
    input: &mut dyn Read,
    out: &mut dyn Write,
    _: crate::facts::ReadOwner,
) -> i32 {
    let mut text = String::new();
    input.read_to_string(&mut text).unwrap();
    write!(out, "{sub}|{}|{text}", rest.join(",")).unwrap();
    7
}

static NEVER: AtomicUsize = AtomicUsize::new(0);

/// The command that must not be reached.
fn never(
    _: &str,
    _: &[String],
    _: &mut dyn Read,
    _: &mut dyn Write,
    _: crate::facts::ReadOwner,
) -> i32 {
    NEVER.fetch_add(1, Ordering::SeqCst);
    0
}

fn first(
    _: &str,
    _: &[String],
    _: &mut dyn Read,
    _: &mut dyn Write,
    _: crate::facts::ReadOwner,
) -> i32 {
    11
}

fn second(
    _: &str,
    _: &[String],
    _: &mut dyn Read,
    _: &mut dyn Write,
    _: crate::facts::ReadOwner,
) -> i32 {
    12
}

fn command(name: &'static str, run: OwnerRun) -> Facts {
    Facts {
        owner_command: Some(OwnerCommand {
            name,
            subcommands: SUBS,
            run,
        }),
        ..Facts::NONE
    }
}

fn catalog(facts: Vec<(&'static str, Facts)>) -> Catalog {
    Catalog::new(vec![], vec![], vec![]).with_facts(facts)
}

/// A stream that counts its flushes.
#[derive(Default)]
struct Seen {
    bytes: Vec<u8>,
    flushes: usize,
}

impl Write for Seen {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.flushes += 1;
        Ok(())
    }
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| (*a).to_owned()).collect()
}

#[test]
fn a_declared_command_gets_its_subcommand_the_rest_and_the_streams_and_its_code_is_the_answer() {
    let catalog = catalog(vec![
        ("shared/a", Facts::NONE),
        ("shared/b", command("work", echo)),
    ]);
    let mut out = Seen::default();
    let code = run_in(
        &catalog,
        "work",
        &args(&["pending", "x", "y"]),
        &mut &b"in"[..],
        &mut out,
    );
    assert_eq!(code, 7);
    assert_eq!(String::from_utf8(out.bytes).unwrap(), "pending|x,y|in");
}

#[test]
fn what_the_command_wrote_is_flushed_before_the_code_is_given() {
    let catalog = catalog(vec![("shared/b", command("work", echo))]);
    let mut out = Seen::default();
    run_in(&catalog, "work", &args(&["start"]), &mut &b""[..], &mut out);
    assert!(out.flushes >= 1);
}

#[test]
fn a_subcommand_that_is_missing_or_not_listed_is_64_and_the_command_is_not_asked() {
    let catalog = catalog(vec![("shared/b", command("work", never))]);
    for given in [
        &[][..],
        &["nope"][..],
        &["--help"][..],
        &[""][..],
        &["Pending"][..],
        &["pending;ls"][..],
    ] {
        let mut out = Seen::default();
        let code = run_in(&catalog, "work", &args(given), &mut &b""[..], &mut out);
        assert_eq!(code, USAGE, "{given:?}");
        assert!(
            out.bytes.is_empty(),
            "{given:?}: nothing on standard output"
        );
    }
    assert_eq!(NEVER.load(Ordering::SeqCst), 0);
}

#[test]
fn a_command_nobody_declares_is_69_whatever_the_subcommand() {
    let mut out = Seen::default();
    for catalog in [
        catalog(vec![]),
        catalog(vec![("shared/a", Facts::NONE)]),
        catalog(vec![("shared/b", command("other", never))]),
    ] {
        for given in [&["pending"][..], &["nope"][..], &[][..]] {
            let code = run_in(&catalog, "work", &args(given), &mut &b""[..], &mut out);
            assert_eq!(code, UNAVAILABLE, "{given:?}");
        }
    }
    assert_eq!(NEVER.load(Ordering::SeqCst), 0);
    // The catalog of the platform's own tests has no slices either.
    let code = run("work", &args(&["pending"]), &mut &b""[..], &mut out);
    assert_eq!(code, UNAVAILABLE);
    assert!(out.bytes.is_empty());
}

#[test]
#[should_panic(expected = "owner command `work` is declared twice")]
fn a_name_that_two_slices_declare_is_refused_when_the_catalog_is_made() {
    // Which of the two would answer is not a thing to leave to the order of the slices.
    let _ = catalog(vec![
        ("shared/a", command("other", never)),
        ("shared/b", command("work", first)),
        ("shared/c", command("work", second)),
    ]);
}

#[test]
fn different_names_are_each_answered_by_their_own_slice() {
    let catalog = catalog(vec![
        ("shared/a", command("other", first)),
        ("shared/b", command("work", second)),
    ]);
    let ask = |name: &str| {
        run_in(
            &catalog,
            name,
            &args(&["pending"]),
            &mut &b""[..],
            &mut Seen::default(),
        )
    };
    assert_eq!((ask("other"), ask("work")), (11, 12));
}
