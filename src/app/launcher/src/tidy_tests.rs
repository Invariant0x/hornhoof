//! A made-up Docker with one installation in it, and another beside it when asked. The scheduler of a debug
//! build is a stand-in: nothing is registered.
use super::*;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Output};

const OWN: &str = r#""labels":{"app.hornhoof.kit":"hornhoof-trading"}"#;

struct Fake {
    /// What stands: `kind name`.
    stands: RefCell<BTreeSet<String>>,
    /// The node says nothing of the ship is left.
    gone: bool,
    /// Another installation's container is there.
    other: bool,
    /// The command whose next run fails.
    fails: RefCell<Option<&'static str>>,
    calls: RefCell<Vec<String>>,
}

impl Fake {
    fn new(gone: bool, other: bool) -> Self {
        let c = docker::instance();
        let stands = [
            format!("container {c}"),
            format!("network {c}-network"),
            format!("volume {c}-data"),
            format!("volume {c}-data-private"),
            "image sha256:ours".to_owned(),
        ];
        Self {
            stands: RefCell::new(stands.into()),
            gone,
            other,
            fails: RefCell::new(None),
            calls: RefCell::default(),
        }
    }
}

impl Docker for Fake {
    fn run(&self, args: &[&str]) -> std::io::Result<Output> {
        let line = args.join(" ");
        self.calls.borrow_mut().push(line.clone());
        let done = |code: i32, stdout: String, stderr: &str| {
            Ok(Output {
                status: ExitStatus::from_raw(code << 8),
                stdout: stdout.into_bytes(),
                stderr: stderr.as_bytes().to_vec(),
            })
        };
        if self
            .fails
            .borrow_mut()
            .take_if(|f| line.starts_with(*f))
            .is_some()
        {
            return done(1, String::new(), "cut off");
        }
        let mut stands = self.stands.borrow_mut();
        let mut drop = |what: String| {
            stands.remove(&what);
            done(0, String::new(), "")
        };
        match args {
            ["exec", ..] => done(i32::from(!self.gone), String::new(), ""),
            [kind, "inspect", "--format", "{{.Image}}", _] if *kind == "container" => {
                done(0, "sha256:ours\n".into(), "")
            }
            [kind, "inspect", "--format", _, name] => {
                if !stands.contains(&format!("{kind} {name}")) {
                    return done(1, String::new(), "no such object");
                }
                let slash = if *kind == "container" { "/" } else { "" };
                done(0, format!(r#"{{"name":"{slash}{name}",{OWN}}}"#), "")
            }
            ["inspect", ..] => done(0, "false\n".into(), ""),
            ["ps", "-a", "-q", ..] => {
                let id = if self.other { "abc\n" } else { "" };
                done(0, id.into(), "")
            }
            ["ps", ..] => done(0, String::new(), ""),
            ["rm", name] => drop(format!("container {name}")),
            ["network", "rm", name] => drop(format!("network {name}")),
            ["volume", "rm", name] => drop(format!("volume {name}")),
            ["image", "rm", name] => drop(format!("image {name}")),
            other => panic!("an unexpected docker call: {other:?}"),
        }
    }
}

fn off(_: &str) -> Result<(), String> {
    Ok(())
}

/// A data folder with a kit in it and the tidy folder of the join.
fn data(name: &str) -> PathBuf {
    let data = std::env::temp_dir().join(format!("hornhoof-tidy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(data.join("kits").join("a".repeat(64))).unwrap();
    std::fs::create_dir_all(folder(&data)).unwrap();
    data
}

#[test]
fn without_the_nodes_word_nothing_is_touched() {
    let (d, data) = (Fake::new(false, false), data("stays"));
    run(&d, &data, &|| panic!("nothing was removed"), &off).unwrap();
    assert_eq!(d.calls.borrow().len(), 1);
    assert_eq!(d.stands.borrow().len(), 5);
    assert!(folder(&data).exists() && data.join("kits").exists());
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn all_of_this_installation_goes_and_a_run_cut_off_goes_on() {
    let (d, data) = (Fake::new(true, false), data("goes"));
    *d.fails.borrow_mut() = Some("volume rm");
    assert!(run(&d, &data, &|| {}, &off).is_err());
    assert!(going(&data).exists());
    // launchd ends the run that takes its entry away: nothing is left for after that.
    let last = |_: &str| {
        assert!(!folder(&data).exists());
        Ok(())
    };
    run(&d, &data, &|| {}, &last).unwrap();
    assert!(d.stands.borrow().is_empty(), "{:?}", d.stands.borrow());
    assert!(!data.join("kits").exists() && !folder(&data).exists());
    let asked = d
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("exec"))
        .count();
    assert_eq!(asked, 1, "the container is gone: it is not asked again");
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn what_another_installation_uses_stays() {
    let (d, data) = (Fake::new(true, true), data("shared"));
    run(&d, &data, &|| {}, &off).unwrap();
    assert_eq!(*d.stands.borrow(), ["image sha256:ours".to_owned()].into());
    assert!(data.join("kits").join("a".repeat(64)).exists());
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn a_network_that_does_not_go_holds_no_volume_back() {
    let (d, data) = (Fake::new(true, false), data("network"));
    *d.fails.borrow_mut() = Some("network rm");
    run(&d, &data, &|| {}, &off).unwrap();
    assert!(d.stands.borrow().is_empty(), "{:?}", d.stands.borrow());
    let calls = d.calls.borrow().join("\n");
    assert!(calls.find("volume rm").unwrap() < calls.rfind("network rm").unwrap());
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
fn a_disconnected_computer_installed_by_hand_is_never_cleared() {
    let (d, data) = (Fake::new(true, false), data("by-hand"));
    assert!(disarm(&data));
    rearm(&d, &data);
    assert!(!folder(&data).exists(), "no entry: no run");
    assert_eq!(d.stands.borrow().len(), 5);
    std::fs::remove_dir_all(data).unwrap();
}
