//! F69 door side, step 1: `app-server machines <door|gone|join|joined>`, the command of the owner of this installation that the host (the launcher, by
//! `docker exec`) runs in a process of its own beside the server. It reads and writes only this slice's private folder; it opens no port.
//!
//! - `door` tells the host where to publish the door of the machines: `{"door":{"addr":"<host address>","port":<port>}}` as the owner chose
//!   it (the book), or `{"door":null}` while the door is off. Nothing else of the choice (the network, the key) is told.
//! - `gone` is done (0) only on a computer the ship put out that has nothing of the ship left: the launcher
//!   clears the installation then.
//! - `joined` is done (0) only on a computer that is in a ship's fleet and has no captain of its own: the launcher
//!   gives such an installation its clearing back after an install by hand.
//! - `join` takes one JSON object on stdin, `{"origin","server","code","fingerprint"?}`, checks it as the join line's grammar, and keeps it in
//!   a file of the private folder (mode 0600) that the installation reads once, at its start, to join (step 2). The code is a secret: it is
//!   in that file and in nothing else, never in an answer, a line of stderr or the journal. The command then waits for what the running
//!   server made of its first try: it is done only when the installation has joined, and leaves with the server's reason otherwise.
//!
//! The codes: 0 done, 64 a usage error (the platform's), 65 refused (the input is not a join line, the join failed, or this installation is
//! in another fleet:
//! the same fleet is done at once), 73 the folder cannot be written. The first line of stderr says why in a fixed phrase.
use super::{client::spelled, directory::Directory};
use app_platform::facts::{OwnerCommand, ReadOwner};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

pub const COMMAND: OwnerCommand = OwnerCommand {
    name: "machines",
    subcommands: &["door", "gone", "join", "joined"],
    run,
};
/// What the command has done.
pub const DONE: i32 = 0;
/// A usage error: what the platform says for a subcommand that is not listed, and this for arguments that are not none.
pub const USAGE: i32 = 64;
/// Refused: not a join line, or another fleet's.
pub const REFUSED: i32 = 65;
/// The private folder cannot be read or written.
pub const STORAGE: i32 = 73;
/// The file of the private folder that holds the join the owner asked for, until the installation has used it.
pub const JOIN_FILE: &str = "join.json";
/// Why the last try to join did not come through, in the words of the journal; the command reads it.
pub const JOIN_WHY: &str = "join.why";
/// How long the command waits for the first try: the server looks for the line every few seconds, and a door may be slow.
const FIRST_TRY: Duration = Duration::from_secs(90);

/// `app-server machines <sub> <rest…>` over the private folder of this installation.
fn run(
    sub: &str,
    rest: &[String],
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    owner: ReadOwner,
) -> i32 {
    let opened = super::super::resources()
        .dir("identity")
        .ok()
        .and_then(|own| Directory::open(&own, super::transport::https()).ok());
    match opened {
        Some(dir) => match run_on(&dir, sub, rest, stdin, stdout, &mut std::io::stderr()) {
            DONE if sub == "join" => outcome(&dir, FIRST_TRY, &mut std::io::stderr()),
            // An installation that has got a captain since is nobody's to clear.
            DONE if matches!(sub, "gone" | "joined") && !matches!(owner(), Ok(None)) => REFUSED,
            code => code,
        },
        None => {
            let _ = writeln!(
                std::io::stderr(),
                "machines: the private folder is not available"
            );
            STORAGE
        }
    }
}

/// What the owner gives `join`: one object, nothing more. Not `Debug`: it holds the code.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub origin: String,
    pub server: String,
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
}
/// The most a join line takes on stdin: well over any line there is.
const MAX_STDIN: u64 = 4096;

/// The same over a directory given.
pub fn run_on(
    dir: &Directory,
    sub: &str,
    rest: &[String],
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> i32 {
    if !rest.is_empty() {
        let _ = writeln!(stderr, "machines {sub}: no arguments are taken");
        return USAGE;
    }
    match sub {
        "door" => door(dir, stdout, stderr),
        "gone" => gone(dir),
        "joined" if matches!(dir.client(), Ok(Some(_))) => DONE,
        "joined" => REFUSED,
        "join" => join(dir, stdin, stdout, stderr),
        _ => {
            let _ = writeln!(stderr, "usage: app-server machines <door|gone|join|joined>");
            USAGE
        }
    }
}

/// `gone`: done only when the ship put this computer out, everything of its is gone, and no new line waits.
fn gone(dir: &Directory) -> i32 {
    let left = dir.read(|book| book.left && book.client.is_none());
    match left {
        Ok(true) if dir.own.read(JOIN_FILE).is_err() => DONE,
        _ => REFUSED,
    }
}

/// `door`: where the host publishes the door, from the owner's choice in the book.
fn door(dir: &Directory, stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    let Ok(chosen) = dir.read(|book| book.fleet.door.clone()) else {
        let _ = writeln!(stderr, "machines door: the book cannot be read");
        return STORAGE;
    };
    let line = if chosen.enabled {
        json!({"door": {"addr": chosen.bind, "port": chosen.port}})
    } else {
        json!({"door": null})
    };
    let _ = writeln!(stdout, "{line}");
    DONE
}

/// The first line of stderr says why in a fixed phrase: never the input, so never the code.
fn refused(stderr: &mut dyn Write, why: &str) -> i32 {
    let _ = writeln!(stderr, "machines join: {why}");
    REFUSED
}

/// `join`: the line on stdin is kept for the start of the installation, unless it is not a line or this installation is in another fleet.
fn join(
    dir: &Directory,
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> i32 {
    let mut bytes = Vec::new();
    if (&mut *stdin)
        .take(MAX_STDIN + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_STDIN
    {
        return refused(stderr, "the input is not a join line");
    }
    let Ok(offer) = serde_json::from_slice::<Offer>(&bytes) else {
        return refused(stderr, "the input is not a join line");
    };
    if !spelled(
        &offer.origin,
        &offer.server,
        &offer.code,
        offer.fingerprint.as_deref(),
    ) {
        return refused(stderr, "the input is not a join line");
    }
    let Ok(joined) = dir.client() else {
        let _ = writeln!(stderr, "machines join: the book cannot be read");
        return STORAGE;
    };
    // Another fleet: it leaves that one first, which is not this.
    if joined
        .as_ref()
        .is_some_and(|joined| joined.server != offer.server)
    {
        return refused(stderr, "this installation is in another fleet");
    }
    let Ok(kept) = serde_json::to_vec(&offer) else {
        let _ = writeln!(stderr, "machines join: the line cannot be kept");
        return STORAGE;
    };
    if dir.own.write(JOIN_FILE, &kept, 0o600).is_err() {
        let _ = writeln!(stderr, "machines join: the line cannot be kept");
        return STORAGE;
    }
    // The reason of an earlier try is not this line's. Removed after the line is kept: an earlier line still being tried sees the new one.
    let _ = dir.own.remove_file(JOIN_WHY);
    // The fleet it is in: the line is still kept, the ship may have put this computer out and not have been heard yet.
    let word = if joined.is_some() { "already" } else { "kept" };
    let _ = writeln!(stdout, "{}", json!({ "join": word }));
    DONE
}

/// What the server made of the kept line: done once the installation has joined, its reason if the first try failed.
pub fn outcome(dir: &Directory, wait: Duration, stderr: &mut dyn Write) -> i32 {
    let until = Instant::now() + wait;
    loop {
        // Joined, also by a later try: what an earlier one was told does not matter.
        if matches!(dir.kept_client(), Ok(Some(_))) {
            return DONE;
        }
        if let Ok(why) = dir.own.read(JOIN_WHY) {
            return refused(stderr, &String::from_utf8_lossy(&why));
        }
        if Instant::now() >= until {
            return refused(
                stderr,
                "the installation has not joined yet: see its journal",
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}
