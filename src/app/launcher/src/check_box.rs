//! F07 10b: the arguments of the docker commands that make a check of a project (the contract of task-copies,
//! `check-project.json`). Pure functions: they build the lists and check what goes into them; no docker is
//! called here. Three lists: the volume of the run, the holder (what unpacks the archive into the volume and
//! stays, so that the volume stays mounted) and the check itself (the project's image, its command).
//!
//! Neither container has a way out or a way in: no network, no folder of the host, no socket of docker, none of
//! the host's variables, no capability, no privilege, no port. They are made by `create` (docker says the ID)
//! and taken away by that ID, never by a name. The only mount is the run's own volume, a memory one of a size,
//! owned by the user of the box, so no process of root ever sees what the project's archive holds.
use crate::check_head::Head;

/// The labels: the run a check belongs to, and the run a holder belongs to.
pub const CHECK_LABEL: &str = "app.hornhoof.check";
pub const HOLD_LABEL: &str = "app.hornhoof.check-hold";
/// The label that names the instance that made a container or a volume.
pub const INSTANCE_LABEL: &str = "app.hornhoof.instance";

/// The instance as the launcher names it (`hornhoof-` and the name `select_instance` accepts).
pub(crate) fn plain_instance(instance: &str) -> crate::Result<()> {
    let name = instance.strip_prefix("hornhoof-").unwrap_or_default();
    let plain = !name.is_empty()
        && name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    if plain {
        Ok(())
    } else {
        Err("The instance is not named as the launcher names one.".to_owned())
    }
}

/// A task as it can stand in a label and a file name: a plain name, not a path, not an option.
pub(crate) fn plain_task(task: &str) -> crate::Result<()> {
    let plain = !task.is_empty()
        && task.len() <= 64
        && task.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && task
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !task.bytes().all(|b| b == b'.');
    if plain {
        Ok(())
    } else {
        Err("A task is named by letters, digits, - _ and . only.".to_owned())
    }
}

/// Which of the two containers a list of `create` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Hold,
    Run,
}

/// The folder of the check: the volume stands here and the command of the project starts here.
pub const SRC: &str = "/src";
const USER: &str = "65532:65532";
/// The same two folders the image declares as volumes (an unmounted one becomes an
/// anonymous volume with the image's files in it): each is a small memory of its own.
const DATA_TMPFS: &str = "/data:rw,nosuid,nodev,noexec,size=1m,mode=0700";
const PRIVATE_TMPFS: &str = "/var/lib/hornhoof-private:rw,nosuid,nodev,noexec,size=1m,mode=0700";
/// The memory of the check for `/tmp`: a program may be run from it (the tests of a project need it).
const TMP_TMPFS: &str = "/tmp:rw,nosuid,nodev,size=256m";
/// The size, the owner and the mode of the volume: memory, so nothing of the project is written to the host.
const VOLUME_OPTIONS: &str = "o=size=512m,uid=65532,gid=65532,mode=0755";
/// What the holder runs: unpack the archive it is given, say so, and stay (a volume of memory goes when the last
/// container that mounts it has stopped). Its own standard output is the only word it has for the launcher: a
/// project's archive cannot write to it.
pub const HOLD_SCRIPT: &str = "tar -x --no-same-owner --no-same-permissions -C /src -f - || exit 1; echo unpacked; exec sleep infinity";
/// The limits of a check, the same for every project: not the agent's to ask, not the header's to give.
const CHECK_MEMORY: &str = "2g";
const CHECK_CPUS: &str = "2";
const CHECK_PIDS: &str = "512";
const HOLD_MEMORY: &str = "256m";
const HOLD_PIDS: &str = "64";

pub fn volume_name(run: &str) -> String {
    format!("hornhoof-check-{run}")
}

fn plain_run(run: &str) -> crate::Result<()> {
    if run.len() == 32 && run.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err("A check run is named by 32 lowercase hex digits.".to_owned())
    }
}

fn plain_image(image: &str) -> crate::Result<()> {
    let hex = image.strip_prefix("sha256:").unwrap_or_default();
    if hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err("A check runs an image by its ID (sha256:, 64 hex digits).".to_owned())
    }
}

fn own(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn mount(run: &str) -> String {
    format!("type=volume,src={},dst={SRC}", volume_name(run))
}

/// `docker volume create …` for the volume of a run: memory of the local driver, of a size and an owner, with
/// the labels of its run and its instance. These options, word for word, are the only ones a volume of the
/// launcher has (the work volume has none: an option could make a volume a folder of the host).
pub fn volume_create_args(run: &str, instance: &str) -> crate::Result<Vec<String>> {
    plain_run(run)?;
    plain_instance(instance)?;
    Ok(own(&[
        "volume",
        "create",
        "--driver",
        "local",
        "--opt",
        "type=tmpfs",
        "--opt",
        "device=tmpfs",
        "--opt",
        VOLUME_OPTIONS,
        "--label",
        &format!("{CHECK_LABEL}={run}"),
        "--label",
        &format!("{INSTANCE_LABEL}={instance}"),
        &volume_name(run),
    ]))
}

/// `docker create …` of the holder: the verified image of hornhoof, the user 65532 with nothing of root, input
/// kept open for the archive.
pub fn hold_args(run: &str, image_id: &str, instance: &str) -> crate::Result<Vec<String>> {
    plain_run(run)?;
    plain_instance(instance)?;
    plain_image(image_id)?;
    let mut args = own(&[
        "create",
        "--pull",
        "never",
        "-i",
        "--label",
        &format!("{HOLD_LABEL}={run}"),
        "--label",
        &format!("{INSTANCE_LABEL}={instance}"),
        "--network",
        "none",
        "--read-only",
        "--tmpfs",
        DATA_TMPFS,
        "--tmpfs",
        PRIVATE_TMPFS,
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--pids-limit",
        HOLD_PIDS,
        "--memory",
        HOLD_MEMORY,
        "--memory-swap",
        HOLD_MEMORY,
        "--log-driver",
        "none",
        "--user",
        USER,
        "--mount",
        &mount(run),
        "--entrypoint",
        "/bin/sh",
        image_id,
    ]);
    args.extend(own(&["-c", HOLD_SCRIPT]));
    Ok(args)
}

/// A word of the project's command: none is empty or has a control character (`check_head` has looked, this is
/// the second look, on the way to docker).
fn plain_word(word: &str) -> bool {
    !word.is_empty() && !word.chars().any(char::is_control)
}

/// `docker create …` of the check: the project's own image by its id, the command of the repository's rules.
/// The program is given as `--entrypoint=<program>` in one word (a program that starts with `-` cannot be taken
/// for a flag), the rest of the command stands after the image: no shell is between them.
pub fn run_args(head: &Head, instance: &str) -> crate::Result<Vec<String>> {
    plain_run(&head.run)?;
    plain_instance(instance)?;
    plain_image(&head.image)?;
    let Some((program, rest)) = head.argv.split_first() else {
        return Err("A check has a command.".to_owned());
    };
    if !head.argv.iter().all(|w| plain_word(w)) {
        return Err("A check's command has a word that is not plain.".to_owned());
    }
    let run = head.run.as_str();
    let mut args = own(&[
        "create",
        "--pull",
        "never",
        "--label",
        &format!("{CHECK_LABEL}={run}"),
        "--label",
        &format!("{INSTANCE_LABEL}={instance}"),
        "--network",
        "none",
        "--read-only",
        "--tmpfs",
        TMP_TMPFS,
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "--pids-limit",
        CHECK_PIDS,
        "--memory",
        CHECK_MEMORY,
        "--memory-swap",
        CHECK_MEMORY,
        "--cpus",
        CHECK_CPUS,
        "--log-driver",
        "none",
        "--user",
        USER,
        "--mount",
        &mount(run),
        "-w",
        SRC,
        "-e",
        "HOME=/tmp",
        "-e",
        "CI=1",
        "-e",
        "LANG=C.UTF-8",
        &format!("--entrypoint={program}"),
        &head.image,
    ]);
    args.extend(rest.iter().cloned());
    Ok(args)
}

/// The flags of a list as groups that may stand in any order: a flag with its value, or one that is alone. `None`
/// for a list that is no run of such groups (a value left over, a flag with none).
fn groups(flags: &[String]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < flags.len() {
        let flag = flags[at].as_str();
        if flag == "-i" || flag == "--read-only" || flag.starts_with("--entrypoint=") {
            out.push(flag.to_owned());
            at += 1;
        } else {
            let value = flags.get(at + 1)?;
            out.push(format!("{flag}\u{1}{value}"));
            at += 2;
        }
    }
    out.sort_unstable();
    Some(out)
}

/// The value of the one label `key` among the `--label` of a list.
fn label<'a>(flags: &'a [String], key: &str) -> Option<&'a str> {
    let mut found = None;
    for pair in flags.windows(2).filter(|w| w[0] == "--label") {
        if let Some(value) = pair[1].strip_prefix(key).and_then(|v| v.strip_prefix('=')) {
            if found.is_some() {
                return None;
            }
            found = Some(value);
        }
    }
    found
}

/// Looks at a list of `create` as the container it names and says whether it is exactly that: the list is made
/// again from what it names (its run, its instance, its image, and for a check its program and arguments) and
/// must have the same flags, in any order, each once, and the same command. Anything more, less or other is
/// refused: the lists are not looked through for what is wrong, they are looked at for being what they must be.
/// The instance and the image are not read from the list: they are what the launcher itself holds (its instance, and
/// for a holder the image it verified, for a check the image of the project the server named), and the list must
/// carry exactly those.
pub fn audit(args: &[String], instance: &str, image: &str) -> crate::Result<Kind> {
    let refused = || Err("The check's arguments are not allowed.".to_owned());
    let Some(at) = args.iter().position(|a| a.starts_with("sha256:")) else {
        return refused();
    };
    if args.first().map(String::as_str) != Some("create") || at < 2 {
        return refused();
    }
    let flags = &args[1..at];
    let (hold, run) = (label(flags, HOLD_LABEL), label(flags, CHECK_LABEL));
    let (kind, run) = match (hold, run) {
        (Some(run), None) => (Kind::Hold, run),
        (None, Some(run)) => (Kind::Run, run),
        _ => return refused(),
    };
    if label(flags, INSTANCE_LABEL) != Some(instance) || args[at] != image {
        return refused();
    }
    let made = match kind {
        Kind::Hold => hold_args(run, image, instance),
        Kind::Run => {
            let programs: Vec<&str> = flags
                .iter()
                .filter_map(|f| f.strip_prefix("--entrypoint="))
                .collect();
            let [program] = programs[..] else {
                return refused();
            };
            let mut argv = vec![program.to_owned()];
            argv.extend(args[at + 1..].iter().cloned());
            run_args(
                &Head {
                    run: run.to_owned(),
                    commit: String::new(),
                    image: image.to_owned(),
                    argv,
                    timeout: 1,
                },
                instance,
            )
        }
    };
    let Ok(made) = made else {
        return refused();
    };
    let made_at = made
        .iter()
        .position(|a| a.starts_with("sha256:"))
        .unwrap_or(0);
    if made[made_at..] != args[at..] || groups(&made[1..made_at]) != groups(flags) {
        return refused();
    }
    Ok(kind)
}

/// Whether a list of `volume create` is exactly the volume of a run, word for word, of the instance the launcher
/// holds (not the one the list says).
pub fn audit_volume(args: &[String], instance: &str) -> crate::Result<()> {
    let refused = || Err("The check volume's arguments are not allowed.".to_owned());
    let Some(name) = args.last() else {
        return refused();
    };
    let Some(run) = name.strip_prefix("hornhoof-check-") else {
        return refused();
    };
    match volume_create_args(run, instance) {
        Ok(made) if made == args && label(args, CHECK_LABEL) == Some(run) => Ok(()),
        _ => refused(),
    }
}

#[cfg(test)]
#[path = "check_box_tests.rs"]
mod tests;
