//! What the first argument of `app-server` asks for. The host knows the commands it serves itself (older than
//! any slice) and the server; any other first argument is the name of an owner command of the installation
//! (`app-server <name> …`, the platform's `owner_command`) and is handed over whole: the platform answers 69
//! when no slice declares the name and 64 for a subcommand that is not listed, and the server never starts.
use std::ffi::OsStr;

/// The names the host serves itself: the platform's own confinement and module runner, and the commands of the
/// owner's installation. No slice may declare one of them.
pub(crate) const HOST_COMMANDS: &[&str] = &[
    app_platform::work::confine::ARG,
    app_platform::work::module_runner::WORKER_ARG,
    "owner-link",
    "system-owner",
    "canon-source",
];

/// What the first argument asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start<'a> {
    /// No argument: the server (the container's entry point runs it so).
    Server,
    /// A command of the host itself, served where it always was.
    Host,
    /// An owner command: this name, to the platform.
    Owner(&'a str),
    /// An argument that is not text: a mistake of the caller.
    NotText,
}

pub(crate) fn start_of(first: Option<&OsStr>) -> Start<'_> {
    let Some(first) = first else {
        return Start::Server;
    };
    match first.to_str() {
        None => Start::NotText,
        Some(name) if HOST_COMMANDS.contains(&name) => Start::Host,
        Some(name) => Start::Owner(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn start(first: &str) -> Start<'_> {
        start_of(Some(OsStr::new(first)))
    }

    #[test]
    fn no_argument_is_the_server() {
        assert_eq!(start_of(None), Start::Server);
    }

    #[test]
    fn the_commands_of_the_host_stay_with_the_host() {
        for host in HOST_COMMANDS {
            assert_eq!(start(host), Start::Host, "{host}");
        }
    }

    #[test]
    fn any_other_name_is_an_owner_command_and_never_the_server() {
        for name in ["work", "check-project", "nobody", "serve", "--port", ""] {
            assert_eq!(start(name), Start::Owner(name), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_text_is_a_mistake_of_the_caller() {
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(
            start_of(Some(OsStr::from_bytes(b"check-\xff"))),
            Start::NotText
        );
    }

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
    const DECLARED: [(&str, &str); 1] = [("check-project", "shared/task-copies")];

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
                    .unwrap_or_else(|| {
                        panic!("the build has {slice} but `{name}` is not declared")
                    });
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
        // The full build keeps the proof that names are registered: both declarations reach their slices.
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
}
