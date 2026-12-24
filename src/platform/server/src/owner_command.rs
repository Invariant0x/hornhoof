//! The commands of the installation that run in a process of their own, next to the server: the host
//! (`app-server <name> …`) only hands over the name, the arguments and the streams. The platform finds the slice
//! that declares the name, answers 69 when nobody does and 64 for a subcommand that is not listed, and gives
//! the rest to the slice. It knows no command by name and no rule of any of them.
use crate::catalog::Catalog;
use std::io::{Read, Write};

/// A subcommand that is missing or not one the command lists (EX_USAGE).
pub const USAGE: i32 = 64;
/// Nobody declares the command (EX_UNAVAILABLE).
pub const UNAVAILABLE: i32 = 69;

/// Runs `app-server <name> <args…>` with the catalog of this process; the code is the exit code.
pub fn run(name: &str, args: &[String], stdin: &mut dyn Read, stdout: &mut dyn Write) -> i32 {
    run_in(crate::catalog::get(), name, args, stdin, stdout)
}

/// The same over a catalog given (the platform's own tests have no slices).
pub fn run_in(
    catalog: &Catalog,
    name: &str,
    args: &[String],
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
) -> i32 {
    let Some(command) = catalog.owner_command(name) else {
        eprintln!("app-server {name}: not available in this installation");
        return UNAVAILABLE;
    };
    let Some(sub) = args
        .first()
        .map(String::as_str)
        .filter(|sub| command.subcommands.contains(sub))
    else {
        eprintln!(
            "usage: app-server {name} <{}>",
            command.subcommands.join("|")
        );
        return USAGE;
    };
    let code = (command.run)(sub, &args[1..], stdin, stdout, crate::system::bound_owner);
    // What was written reaches the reader before the code does.
    let _ = stdout.flush();
    code
}

#[cfg(test)]
mod tests;
