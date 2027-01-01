//! `app-server system-owner bind --principal <id> [--replace]`: the owner of the whole system is bound from this side
//! only, on the machine, after the operator has seen the name and typed the identifier. No web request reaches this.
use app_core::access::Principal;
use app_platform::system::System;
use std::io::{self, BufRead, Write};

/// The id of the owner of a project. It gives no authority over the system: the binding alone does.
const PROJECT_OWNER: &str = "captain";

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// `args` follow `system-owner`. `accounts` are the project's, as the slice that keeps them tells the platform.
pub fn run(
    args: &[String],
    accounts: &[Principal],
    system: Option<System>,
    now: u64,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> io::Result<()> {
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidInput, message.to_owned());
    if args.first().map(String::as_str) != Some("bind") {
        return Err(invalid(
            "Usage: app-server system-owner bind --principal <id> [--replace]",
        ));
    }
    let principal =
        flag(args, "--principal").ok_or_else(|| invalid("--principal <id> is missing"))?;
    let system = system.ok_or_else(|| {
        invalid("APP_SYSTEM_DIR is not set: the system has no storage of its own")
    })?;
    let Some(Principal { name, .. }) = accounts.iter().find(|a| a.id == principal) else {
        return Err(invalid(
            "The project has no such member: they must sign in first",
        ));
    };
    writeln!(out, "The owner of the system will be: {name} ({principal})")?;
    if principal == PROJECT_OWNER {
        writeln!(
            out,
            "Note: this principal is also the owner of the project; only this binding gives the right to approve."
        )?;
    }
    writeln!(out, "To confirm, type the principal id:")?;
    let mut typed = String::new();
    input.read_line(&mut typed)?;
    if typed.trim() != principal {
        return Err(invalid("The id does not match: nothing was bound"));
    }
    let owner = system.bind_owner(principal, now, args.iter().any(|a| a == "--replace"))?;
    writeln!(
        out,
        "The owner of the system is bound: {} since {}",
        owner.principal_id, owner.bound_at
    )
}

/// `app-server canon-source add|remove <project_id>`: which projects the system allows to act as a source of the canon.
/// Written from this side only, after the operator has typed the identifier; the list is read by the system check.
pub fn run_source(
    args: &[String],
    system: Option<System>,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> io::Result<()> {
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidInput, message.to_owned());
    let usage = "Usage: app-server canon-source add|remove <project_id>";
    let add = match args.first().map(String::as_str) {
        Some("add") => true,
        Some("remove") => false,
        _ => return Err(invalid(usage)),
    };
    let project = args.get(1).ok_or_else(|| invalid(usage))?;
    let system = system.ok_or_else(|| {
        invalid("APP_SYSTEM_DIR is not set: the system has no storage of its own")
    })?;
    writeln!(
        out,
        "{} canon source: project {project}",
        if add { "Allow as a" } else { "Remove as a" }
    )?;
    writeln!(out, "To confirm, type the project id:")?;
    let mut typed = String::new();
    input.read_line(&mut typed)?;
    if typed.trim() != project {
        return Err(invalid("The id does not match: nothing was changed"));
    }
    let changed = system.change_source(project, add)?;
    writeln!(
        out,
        "{}",
        if changed {
            "The list of sources is updated."
        } else {
            "The list of sources is already so: nothing was written."
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// The system folder of a test, removed with it also when the test fails.
    struct Folder(System);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.dir());
        }
    }
    fn dir(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("system-owner-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Folder(System::at(path))
    }
    fn accounts() -> Vec<Principal> {
        [("captain", "Капитан"), ("ann", "Анна"), ("bob", "Борис")]
            .map(|(id, name)| Principal {
                id: id.into(),
                name: name.into(),
                email: String::new(),
                owner: id == "captain",
            })
            .to_vec()
    }
    fn bind(system: &System, args: &[&str], typed: &str) -> io::Result<String> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let mut out = Vec::new();
        run(
            &args,
            &accounts(),
            Some(system.clone()),
            77,
            &mut typed.as_bytes(),
            &mut out,
        )?;
        Ok(String::from_utf8(out).unwrap())
    }

    #[test]
    fn the_operator_sees_the_name_and_types_the_identifier() {
        let folder = dir("ok");
        let system = &folder.0;
        let shown = bind(system, &["bind", "--principal", "ann"], "ann\n").unwrap();
        assert!(shown.contains("Анна (ann)"), "{shown}");
        let owner = system.owner().unwrap().unwrap();
        assert_eq!((owner.principal_id.as_str(), owner.bound_at), ("ann", 77));
        // Only these two fields are kept: no name, no e-mail.
        let raw: Value =
            serde_json::from_slice(&std::fs::read(system.dir().join("owner.json")).unwrap())
                .unwrap();
        assert_eq!(raw.as_object().unwrap().len(), 2);
        bind(system, &["bind", "--principal", "ann"], "ann\n").unwrap();
    }

    #[test]
    fn a_wrong_entry_the_captain_and_a_stranger_bind_nobody() {
        let folder = dir("no");
        let system = &folder.0;
        for (args, typed) in [
            (vec!["bind", "--principal", "ann"], "an\n"),
            (vec!["bind", "--principal", "ann"], ""),
            (vec!["bind", "--principal", "ghost"], "ghost\n"),
            (vec!["bind"], "\n"),
            (vec!["unbind", "--principal", "ann"], "ann\n"),
        ] {
            assert!(bind(system, &args, typed).is_err(), "{args:?}");
        }
        assert!(system.owner().unwrap().is_none());
        let mut out = Vec::new();
        let args: Vec<String> = ["bind", "--principal", "ann"].map(String::from).to_vec();
        assert!(
            run(
                &args,
                &accounts(),
                None,
                1,
                &mut "ann\n".as_bytes(),
                &mut out
            )
            .is_err()
        );
    }

    #[test]
    fn the_captain_may_be_bound_with_a_warning_and_the_binding_is_what_counts() {
        let folder = dir("captain");
        let shown = bind(&folder.0, &["bind", "--principal", "captain"], "captain\n").unwrap();
        assert!(shown.contains("also the owner of the project"), "{shown}");
        assert_eq!(folder.0.owner().unwrap().unwrap().principal_id, "captain");
        // Another principal shows no such warning.
        let other = dir("captain-other");
        assert!(
            !bind(&other.0, &["bind", "--principal", "ann"], "ann\n")
                .unwrap()
                .contains("also the owner of the project")
        );
    }

    #[test]
    fn another_owner_needs_replace() {
        let folder = dir("replace");
        let system = &folder.0;
        bind(system, &["bind", "--principal", "ann"], "ann\n").unwrap();
        assert!(bind(system, &["bind", "--principal", "bob"], "bob\n").is_err());
        assert_eq!(system.owner().unwrap().unwrap().principal_id, "ann");
        bind(
            system,
            &["bind", "--principal", "bob", "--replace"],
            "bob\n",
        )
        .unwrap();
        assert_eq!(system.owner().unwrap().unwrap().principal_id, "bob");
    }

    fn source(system: &System, args: &[&str], typed: &str) -> io::Result<String> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let mut out = Vec::new();
        run_source(&args, Some(system.clone()), &mut typed.as_bytes(), &mut out)?;
        Ok(String::from_utf8(out).unwrap())
    }

    #[test]
    fn a_source_is_added_and_removed_after_the_identifier_is_typed_and_a_repeat_changes_nothing() {
        let folder = dir("source");
        let system = &folder.0;
        source(system, &["add", "proj-a"], "proj-a\n").unwrap();
        assert_eq!(system.sources().unwrap(), vec!["proj-a"]);
        let shown = source(system, &["add", "proj-a"], "proj-a\n").unwrap();
        assert!(shown.contains("nothing was written"), "{shown}");
        source(system, &["add", "proj-b"], "proj-b\n").unwrap();
        source(system, &["remove", "proj-a"], "proj-a\n").unwrap();
        assert!(
            source(system, &["remove", "proj-a"], "proj-a\n")
                .unwrap()
                .contains("nothing was written")
        );
        assert_eq!(system.sources().unwrap(), vec!["proj-b"]);
    }

    #[test]
    fn a_wrong_entry_or_a_bad_command_changes_no_source() {
        let folder = dir("source-no");
        let system = &folder.0;
        for (args, typed) in [
            (vec!["add", "proj-a"], "proj-"),
            (vec!["add", "proj-a"], ""),
            (vec!["add"], "\n"),
            (vec!["list", "proj-a"], "proj-a\n"),
            (vec!["add", "../x"], "../x\n"),
            (vec![], "\n"),
        ] {
            assert!(source(system, &args, typed).is_err(), "{args:?}");
        }
        assert_eq!(system.sources().unwrap(), Vec::<String>::new());
        assert!(!system.dir().join("canon/sources.json").exists());
        let mut out = Vec::new();
        let args: Vec<String> = ["add", "proj-a"].map(String::from).to_vec();
        assert!(run_source(&args, None, &mut "proj-a\n".as_bytes(), &mut out).is_err());
    }
}
