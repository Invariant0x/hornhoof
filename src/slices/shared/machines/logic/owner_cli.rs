//! F69 door side, step 1: `app-server machines <door|join>`, the command of the owner of this installation that the host (the launcher, by
//! `docker exec`) runs in a process of its own beside the server. It reads and writes only this slice's private folder; it opens no port.
//!
//! - `door` tells the host where to publish the door of the machines: `{"door":{"addr":"<host address>","port":<port>}}` as the owner chose
//!   it (the book), or `{"door":null}` while the door is off. Nothing else of the choice (the network, the key) is told.
//! - `join` takes one JSON object on stdin, `{"origin","server","code","fingerprint"?}`, checks it as the join line's grammar, and keeps it in
//!   a file of the private folder (mode 0600) that the installation reads once, at its start, to join (step 2). The code is a secret: it is
//!   in that file and in nothing else, never in an answer, a line of stderr or the journal.
//!
//! The codes: 0 done, 64 a usage error (the platform's), 65 refused (the input is not a join line, or this installation is in another fleet:
//! the same fleet is done, nothing more is written), 73 the folder cannot be written. The first line of stderr says why in a fixed phrase.
use super::{client::spelled, directory::Directory};
use app_platform::facts::{OwnerCommand, ReadOwner};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::{Read, Write};

pub const COMMAND: OwnerCommand = OwnerCommand {
    name: "machines",
    subcommands: &["door", "join"],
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

/// `app-server machines <sub> <rest…>` over the private folder of this installation.
fn run(
    sub: &str,
    rest: &[String],
    stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    _: ReadOwner,
) -> i32 {
    let opened = super::super::resources()
        .dir("identity")
        .ok()
        .and_then(|own| Directory::open(&own, super::transport::https()).ok());
    match opened {
        Some(dir) => run_on(&dir, sub, rest, stdin, stdout, &mut std::io::stderr()),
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
        "join" => join(dir, stdin, stdout, stderr),
        _ => {
            let _ = writeln!(stderr, "usage: app-server machines <door|join>");
            USAGE
        }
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
    if let Some(joined) = joined {
        // The fleet it is in: done, and nothing is kept for a second join. Another: it leaves that fleet first, which is not this.
        if joined.server == offer.server {
            let _ = writeln!(stdout, "{}", json!({"join": "already"}));
            return DONE;
        }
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
    let _ = writeln!(stdout, "{}", json!({"join": "kept"}));
    DONE
}
