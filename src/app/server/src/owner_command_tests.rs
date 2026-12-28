//! `app-server <name> …`: a command goes to the slice that declares its name, and the host keeps its own.
use std::io::Cursor;

/// The names the host serves itself.
const HOST_COMMANDS: [&str; 5] = [
    app_platform::work::module_runner::WORKER_ARG,
    app_platform::speech::WORKER_ARG,
    "owner-link",
    "system-owner",
    "canon-source",
];

fn run(name: &str, args: &[&str]) -> (i32, String) {
    crate::install_catalog();
    let mut out = Vec::new();
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let code =
        app_platform::owner_command::run(name, &args, &mut Cursor::new(Vec::new()), &mut out);
    (code, String::from_utf8_lossy(&out).into_owned())
}

#[test]
fn a_name_nobody_declares_is_refused_with_69_and_writes_nothing() {
    let (code, out) = run("no-such-command", &["start"]);
    assert_eq!(code, app_platform::owner_command::UNAVAILABLE);
    assert_eq!(out, "");
}

/// The owner commands the slices of this repository declare, with the slice that declares each.
const DECLARED: [(&str, &str); 1] = [("machines", "shared/machines")];

/// Whether the build has this slice: every slice in the full build, the selected ones in a selective build
/// (APP_SLICE).
fn selected(id: &str) -> bool {
    option_env!("APP_SLICE").is_none_or(|selection| selection.split(',').any(|s| s == id))
}

#[test]
fn a_name_a_slice_declares_reaches_the_slice() {
    crate::install_catalog();
    let mut reached = 0;
    for (name, slice) in DECLARED {
        let (code, out) = run(name, &["no-such-subcommand"]);
        if selected(slice) {
            // The slice is in this build, so it must have declared the name: a build that lost the
            // declaration answers 69 and fails here. The name reaches the slice, which answers its own
            // usage error (64) for a subcommand it does not list, never 69.
            let command = app_platform::catalog::get()
                .owner_command(name)
                .unwrap_or_else(|| panic!("the build has {slice} but `{name}` is not declared"));
            assert!(!command.subcommands.contains(&"no-such-subcommand"));
            assert_eq!(code, app_platform::owner_command::USAGE, "{name}");
            reached += 1;
        } else {
            // A selective build without the slice: nobody declares the name, and the platform really
            // refuses it with 69 and writes nothing. This is not skipped.
            assert!(
                app_platform::catalog::get().owner_command(name).is_none(),
                "`{name}` is declared although {slice} is not in this build"
            );
            assert_eq!(code, app_platform::owner_command::UNAVAILABLE, "{name}");
            assert_eq!(out, "", "{name}");
        }
    }
    // The full build keeps the proof that names are registered: every declaration reaches its slice.
    if option_env!("APP_SLICE").is_none() {
        assert_eq!(reached, DECLARED.len());
    }
}

#[test]
fn no_slice_of_this_build_declares_a_name_of_the_host() {
    crate::install_catalog();
    for host in HOST_COMMANDS {
        assert!(
            app_platform::catalog::get().owner_command(host).is_none(),
            "a slice declares the host's command `{host}`"
        );
    }
}

#[test]
fn main_hands_every_owner_command_over_in_one_place_before_the_server_is_claimed() {
    let main = include_str!("main.rs");
    assert_eq!(main.matches("owner_command::run(").count(), 1);
    assert!(!main.contains("OsStr::new(\"work\")"));
    let at = main.find("owner_command::run(").unwrap();
    assert!(at < main.find("claim_server()").unwrap());
}
