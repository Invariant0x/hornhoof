//! `app-server system-owner bind --principal <id> [--replace]`: the owner of the whole system is bound from this side
//! only, on the machine, after the operator has seen the name and typed the identifier. No web request reaches this.
use app_platform::system::System;
use serde_json::Value;
use std::io::{self, BufRead, Write};

/// The id of the owner of a project. It gives no authority over the system: the binding alone does.
const PROJECT_OWNER: &str = "captain";

fn name_of(membership: Option<&Value>, id: &str) -> Option<String> {
    membership?["accounts"]
        .as_array()?
        .iter()
        .find(|a| a["id"] == id)
        .map(|a| a["name"].as_str().unwrap_or("").to_owned())
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// `args` follow `system-owner`. `membership` is the project's account list (`state/membership.json`), read by the caller.
pub fn run(
    args: &[String],
    membership: Option<&Value>,
    system: Option<System>,
    now: u64,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> io::Result<()> {
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidInput, message.to_owned());
    if args.first().map(String::as_str) != Some("bind") {
        return Err(invalid(
            "Использование: app-server system-owner bind --principal <id> [--replace]",
        ));
    }
    let principal =
        flag(args, "--principal").ok_or_else(|| invalid("Не указан --principal <id>"))?;
    let system =
        system.ok_or_else(|| invalid("APP_SYSTEM_DIR не задан: у системы нет своего хранилища"))?;
    let Some(name) = name_of(membership, principal) else {
        return Err(invalid(
            "Такого участника нет в проекте: сначала он должен войти в систему",
        ));
    };
    writeln!(out, "Владелец системы будет: {name} ({principal})")?;
    if principal == PROJECT_OWNER {
        writeln!(
            out,
            "Внимание: этот принципал также владелец проекта; полномочия утверждения даёт только эта привязка."
        )?;
    }
    writeln!(out, "Для подтверждения введите идентификатор принципала:")?;
    let mut typed = String::new();
    input.read_line(&mut typed)?;
    if typed.trim() != principal {
        return Err(invalid("Идентификатор введён неверно: привязка отменена"));
    }
    let owner = system.bind_owner(principal, now, args.iter().any(|a| a == "--replace"))?;
    writeln!(
        out,
        "Владелец системы привязан: {} с {}",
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
    let usage = "Использование: app-server canon-source add|remove <project_id>";
    let add = match args.first().map(String::as_str) {
        Some("add") => true,
        Some("remove") => false,
        _ => return Err(invalid(usage)),
    };
    let project = args.get(1).ok_or_else(|| invalid(usage))?;
    let system =
        system.ok_or_else(|| invalid("APP_SYSTEM_DIR не задан: у системы нет своего хранилища"))?;
    writeln!(
        out,
        "{} источник канона: проект {project}",
        if add {
            "Разрешить"
        } else {
            "Лишить роли"
        }
    )?;
    writeln!(out, "Для подтверждения введите идентификатор проекта:")?;
    let mut typed = String::new();
    input.read_line(&mut typed)?;
    if typed.trim() != project {
        return Err(invalid("Идентификатор введён неверно: изменение отменено"));
    }
    let changed = system.change_source(project, add)?;
    writeln!(
        out,
        "{}",
        if changed {
            "Список источников обновлён."
        } else {
            "Список источников уже такой: ничего не записано."
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
    fn membership() -> Value {
        json!({ "accounts": [{ "id": "captain", "name": "Капитан" }, { "id": "ann", "name": "Анна" }, { "id": "bob", "name": "Борис" }] })
    }
    fn bind(system: &System, args: &[&str], typed: &str) -> io::Result<String> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let mut out = Vec::new();
        run(
            &args,
            Some(&membership()),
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
                Some(&membership()),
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
        assert!(shown.contains("также владелец проекта"), "{shown}");
        assert_eq!(folder.0.owner().unwrap().unwrap().principal_id, "captain");
        // Another principal shows no such warning.
        let other = dir("captain-other");
        assert!(
            !bind(&other.0, &["bind", "--principal", "ann"], "ann\n")
                .unwrap()
                .contains("также владелец проекта")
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
        assert!(shown.contains("ничего не записано"), "{shown}");
        source(system, &["add", "proj-b"], "proj-b\n").unwrap();
        source(system, &["remove", "proj-a"], "proj-a\n").unwrap();
        assert!(
            source(system, &["remove", "proj-a"], "proj-a\n")
                .unwrap()
                .contains("ничего не записано")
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
