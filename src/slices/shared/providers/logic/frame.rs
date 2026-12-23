//! F70: the picture of a phone's screen in a Claude line of a task, for one turn. Claude Code takes it only as the
//! path, pasted by itself, of a file in a folder it was given (`--add-dir` of the lane's `work`), and it keeps a
//! copy: in its session's journal in the profile's home and in a cache under the line's TMPDIR. So the line serves
//! that one turn, and then the three go, the file last. The file is named by the session's id: while it stands it
//! says whose journal and cache are still to go, after the turn, before the line's CLI starts again and at the
//! start of the server.

use super::{Dir, Kind, grant_of};
use std::{
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// The folder of the picture in a lane's `work` folder.
const FOLDER: &str = "frame";

fn file(session: &str) -> PathBuf {
    Path::new(FOLDER).join(format!("{session}.png"))
}

/// Writes the picture of `session` and gives the path the line pastes.
pub(super) fn put(work: &Dir, session: &str, png: &[u8]) -> io::Result<PathBuf> {
    // The folder is made on the way (0700).
    work.write(file(session), png, 0o600)?;
    work.join(file(session))
}

/// The session a file of [`FOLDER`] is named by: `<uuid>.png` as a lane names its session, and nothing else.
fn session_of(name: &str) -> Option<&str> {
    let id = name.strip_suffix(".png")?;
    let shaped = id.len() == 36
        && id.bytes().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        });
    shaped.then_some(id)
}

/// What was not there is gone.
fn gone(done: io::Result<()>) -> io::Result<()> {
    match done {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// The folders in `rel` of `dir`; none when `rel` is not there.
fn folders(dir: &Dir, rel: &Path) -> io::Result<Vec<PathBuf>> {
    match dir.list(rel) {
        Ok(entries) => Ok(entries
            .into_iter()
            .filter(|entry| entry.kind == Kind::Dir)
            .map(|entry| rel.join(entry.name))
            .collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Removes what `session` left: its journal `projects/*/<session>.jsonl` in each of `homes`, the CLI's copies
/// `claude-<uid>/*/<session>` in `temp` (its TMPDIR), and last the picture's file. Whatever cannot be removed
/// keeps the file for the next try.
fn clean(work: &Dir, temp: &Dir, homes: &[(&Dir, &Path)], session: &str) -> io::Result<()> {
    let journal = format!("{session}.jsonl");
    for (home, rel) in homes {
        for project in folders(home, &rel.join("projects"))? {
            gone(home.remove_file(project.join(&journal)))?;
        }
    }
    for top in folders(temp, Path::new(""))? {
        if top.to_string_lossy().starts_with("claude-") {
            for project in folders(temp, &top)? {
                gone(temp.remove_dir_all(project.join(session)))?;
            }
        }
    }
    gone(work.remove_file(file(session)))
}

/// Clears every session whose picture stands in `work`; with `before`, only a file written earlier than that.
/// Another name in the folder is removed as a file and nothing else is touched.
pub(super) fn sweep(work: &Dir, temp: &Dir, homes: &[(&Dir, &Path)], before: Option<SystemTime>) {
    for entry in work.list(FOLDER).unwrap_or_default() {
        let at = Path::new(FOLDER).join(&entry.name);
        let later = before.is_some_and(|before| {
            !work
                .stat(&at)
                .is_ok_and(|file| file.modified.is_some_and(|written| written < before))
        });
        if later {
            continue;
        }
        // Nothing is said of a failure: the file that stays is the next try's.
        match entry.name.to_str().and_then(session_of) {
            Some(session) => {
                let _ = clean(work, temp, homes, session);
            }
            None => {
                let _ = work.remove_file(&at);
            }
        }
    }
}

/// The start of the server: the folder of every lane below `lanes`. A lane's folder does not name its profile, so
/// the journal is looked for in all of `homes` (the Claude profiles'); unless each of them can be reached,
/// nothing is cleared.
pub(super) fn sweep_all(lanes: &Dir, homes: &[PathBuf], before: SystemTime) {
    let Some(held) = homes
        .iter()
        .map(|home| grant_of(home))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let homes: Vec<(&Dir, &Path)> = held.iter().map(|(dir, rel)| (dir, rel.as_path())).collect();
    for entry in lanes.list("").unwrap_or_default() {
        if let Ok(work) = lanes.sub(Path::new(&entry.name).join("work")) {
            // The temporary folders are gone with the start's broom (`Runtime::sweep_left`).
            sweep(&work, &work, &homes, Some(before));
        }
    }
}
