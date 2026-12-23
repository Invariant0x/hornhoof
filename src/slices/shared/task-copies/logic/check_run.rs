//! F07 step 6: `app-server check-project start|finish`, the slice's `owner_command`, run in a process of its own.
//! It reads and writes only this slice's own files: the record of the copies (read, never written) and the
//! file of the task's runs (`task-copies/check-runs/<task>.json`, the receipt). It calls no other slice. The shared
//! board is never written from here; the receipt is delivered by the server process (step 7).
//!
//! The exit codes are 0 (done), 2 (a wrong call), 3 (refused by a rule) and 5 (the storage failed). On any
//! other than 0 stdout is empty (start refuses before it writes a byte) and stderr holds one line: the code
//! word, never a text of Git or of a container tool. The cross-process lock of the steps (`step.lock`) is
//! held while the files are read and written, so the number of a run (`seq`) is one sequence and a run in
//! force is one.
use super::*;
use std::io::{Read, Write};

/// The most the archive of the merge commit may hold, in bytes.
pub(super) const ARCHIVE_LIMIT: u64 = 256 * 1024 * 1024;
/// How long a run stays in force after its timeout, in ms.
pub(super) const MARGIN_MS: u64 = 60_000;

pub(super) const DONE: i32 = 0;
pub(super) const WRONG_CALL: i32 = 2;
pub(super) const REFUSED: i32 = 3;
pub(super) const STORAGE: i32 = 5;

/// What the command works over: the slice's store, the copies, the clock and the archive limit.
pub(super) struct Env<'a> {
    pub(super) store: &'a SliceStore,
    pub(super) place: &'a Place,
    pub(super) now: &'a dyn Fn() -> u64,
    pub(super) limit: u64,
    /// The crew document as it is now (`machine::production_crew`); asked before the step, never under a lock.
    pub(super) crew: &'a dyn Fn() -> Option<CrewSnapshot>,
}

/// The path of the task's runs file in the slice's store.
pub(super) fn run_path(task: &str) -> String {
    format!("task-copies/check-runs/{task}.json")
}

/// The file of one task's runs: the last run issued (its number, what it was issued for) and, once
/// finished, its result. The numbers only grow, so the file is never emptied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RunFile {
    pub(super) task_id: String,
    pub(super) seq: u64,
    pub(super) run: String,
    pub(super) round: u64,
    pub(super) commit: String,
    pub(super) base_head: String,
    pub(super) head: String,
    pub(super) image: String,
    pub(super) argv: Vec<String>,
    pub(super) timeout: u32,
    pub(super) issued_at: u64,
    pub(super) expires_at: u64,
    #[serde(default)]
    pub(super) result: Option<String>,
    #[serde(default)]
    pub(super) finished_at: Option<u64>,
}

fn say(err: &mut dyn Write, code: i32, word: &str) -> i32 {
    let _ = writeln!(err, "{word}");
    code
}

fn refused(err: &mut dyn Write, word: &str) -> i32 {
    say(err, REFUSED, word)
}

fn wrong(err: &mut dyn Write) -> i32 {
    say(err, WRONG_CALL, "invalid_call")
}

fn storage(err: &mut dyn Write) -> i32 {
    say(err, STORAGE, "storage")
}

fn lower_hex(text: &str, lengths: &[usize]) -> bool {
    lengths.contains(&text.len()) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The runs file as stored, `Err` when it cannot be read or is spoiled.
fn read_runs(env: &Env, task: &str) -> Result<Option<RunFile>, ()> {
    read_file(env.store, task)
}

/// The same for a reader that has only the store (the server's delivery and its GET).
pub(super) fn read_file(store: &SliceStore, task: &str) -> Result<Option<RunFile>, ()> {
    // A name that is no safe segment never had a run, and no path is built from it.
    if !copies::safe_name(task) {
        return Ok(None);
    }
    store.read_json::<RunFile>(&run_path(task)).map_err(|_| ())
}

/// Whether the record still holds what the run was issued for: the round, the merge commit, the base and the
/// head it has parents of, and the image, argv and timeout of the rules integrate took.
pub(super) fn snapshot_holds(entry: &Entry, file: &RunFile) -> bool {
    entry.round == file.round
        && entry.integrated.as_ref().map(|m| &m.commit) == Some(&file.commit)
        && entry.merged.as_ref().map(|m| (&m.base_head, &m.head))
            == Some((&file.base_head, &file.head))
        && entry.rule.as_ref().map(|r| (&r.image, &r.argv, r.timeout))
            == Some((&file.image, &file.argv, file.timeout))
}

/// What a start issued: the header line to print and where the tar comes from.
struct Issued {
    header: Value,
    run: String,
    target: Target,
    commit: String,
}

/// A refusal or a failure as the command ends with it: the exit code and the word on stderr.
type Ended = (i32, &'static str);

/// Under the step lock: the checks, the size of the archive and the run written to the file. The lock is let
/// go before this returns: nothing is written to the reader while any step of the server waits for it.
fn issue(env: &Env, task: &str, crew: Option<&CrewSnapshot>) -> Result<Issued, Ended> {
    let _held = env.place.step_lock().map_err(|_| (STORAGE, "storage"))?;
    let data = load(env.store).map_err(|_| (STORAGE, "storage"))?;
    let entry = data
        .copies
        .get(task)
        .filter(|e| e.removed_at.is_none())
        .ok_or((REFUSED, "no_copy"))?;
    let (Some(integrated), Some(merged)) = (&entry.integrated, &entry.merged) else {
        return Err((REFUSED, "not_integrated"));
    };
    // F07 (the machines): the first thing asked of an integrated task. The code of its agents runs only on this
    // installation, and nothing is issued, archived or started for a merge of agents that are not here (or of
    // whom nothing is known).
    machine::verdict(crew, entry.executors.as_deref()).map_err(|_| (REFUSED, "other_machine"))?;
    if entry.sent.is_some() {
        return Err((REFUSED, "already_sent"));
    }
    let rule = entry.rule.as_ref().ok_or((REFUSED, "no_check"))?;
    let previous = read_runs(env, task).map_err(|()| (STORAGE, "storage"))?;
    let now = (env.now)();
    if let Some(last) = &previous
        && last.round == entry.round
        && last.commit == integrated.commit
    {
        if last.result.as_deref() == Some("passed") {
            return Err((REFUSED, "already_passed"));
        }
        if last.result.is_none() && now < last.expires_at {
            return Err((REFUSED, "run_in_force"));
        }
    }
    match env
        .place
        .archive_len(&entry.target, &integrated.commit, env.limit)
    {
        Ok(_) => {}
        Err(refusal) if refusal.code == "too_large" => return Err((REFUSED, "too_large")),
        Err(_) => return Err((STORAGE, "storage")),
    }
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    let run: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let issued = RunFile {
        task_id: task.to_owned(),
        seq: previous.as_ref().map_or(0, |last| last.seq) + 1,
        run: run.clone(),
        round: entry.round,
        commit: integrated.commit.clone(),
        base_head: merged.base_head.clone(),
        head: merged.head.clone(),
        image: rule.image.clone(),
        argv: rule.argv.clone(),
        timeout: rule.timeout,
        issued_at: now,
        expires_at: now + u64::from(rule.timeout) * 1000 + MARGIN_MS,
        result: None,
        finished_at: None,
    };
    env.store
        .write_json(&run_path(task), &issued)
        .map_err(|_| (STORAGE, "storage"))?;
    Ok(Issued {
        header: json!({
            "run": run,
            "commit": integrated.commit,
            "image": rule.image,
            "argv": rule.argv,
            "timeout": rule.timeout,
        }),
        run,
        target: entry.target.clone(),
        commit: integrated.commit.clone(),
    })
}

/// The run `run` of a task closed because it did not reach the launcher: it is not waited for until its
/// time is up. Only the last run, and only while it has no result.
fn close_unseen(env: &Env, task: &str, run: &str) {
    let Ok(_held) = env.place.step_lock() else {
        return;
    };
    if let Ok(Some(mut file)) = read_runs(env, task)
        && file.run == run
        && file.result.is_none()
    {
        file.expires_at = (env.now)();
        let _ = env.store.write_json(&run_path(task), &file);
    }
}

/// `check-project start <task>`: one line of JSON, LF, the tar of the merge commit; or a code word on `err`.
pub(super) fn start(env: &Env, task: &str, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if !copies::safe_name(task) {
        return wrong(err);
    }
    // The crew document is had before the lock, as every call to another slice is.
    let crew = (env.crew)();
    let issued = match issue(env, task, crew.as_ref()) {
        Ok(issued) => issued,
        Err((code, word)) => return say(err, code, word),
    };
    // The merge commit does not change, and reading its objects needs no lock: a slow reader holds no step.
    if writeln!(out, "{}", issued.header).is_err()
        || env
            .place
            .archive_to(&issued.target, &issued.commit, out)
            .is_err()
    {
        close_unseen(env, task, &issued.run);
        return storage(err);
    }
    DONE
}

/// `check-project finish <task> <run> <commit> <result>`: the receipt of the run in force, for the snapshot it
/// was issued for; recorded once, handled again when repeated, refused when anything is not as it was.
pub(super) fn finish(env: &Env, args: &[&str], err: &mut dyn Write) -> i32 {
    let [task, run, commit, result] = args else {
        return wrong(err);
    };
    if !copies::safe_name(task)
        || !lower_hex(run, &[32])
        || !lower_hex(commit, &[40, 64])
        || !["passed", "failed", "timeout", "error"].contains(result)
    {
        return wrong(err);
    }
    let Ok(_held) = env.place.step_lock() else {
        return storage(err);
    };
    let Ok(data) = load(env.store) else {
        return storage(err);
    };
    let Some(entry) = data.copies.get(*task).filter(|e| e.removed_at.is_none()) else {
        return refused(err, "no_copy");
    };
    let Ok(file) = read_runs(env, task) else {
        return storage(err);
    };
    let Some(mut file) = file else {
        return refused(err, "run_unknown");
    };
    if file.run != *run {
        return refused(err, "stale_run");
    }
    if file.commit != *commit {
        return refused(err, "other_commit");
    }
    if entry.round != file.round {
        return refused(err, "stale_round");
    }
    let unchanged = snapshot_holds(entry, &file);
    if !unchanged {
        return refused(err, "snapshot_changed");
    }
    match file.result.as_deref() {
        Some(done) if done == *result => return DONE,
        Some(_) => return refused(err, "checks_differ"),
        None => {}
    }
    file.result = Some((*result).to_owned());
    file.finished_at = Some((env.now)());
    if env.store.write_json(&run_path(task), &file).is_err() {
        return storage(err);
    }
    DONE
}

/// The entry of the platform: `check-project <sub> <args…>` over this installation, as its bound owner.
pub(super) fn run(
    sub: &str,
    rest: &[String],
    _stdin: &mut dyn Read,
    stdout: &mut dyn Write,
    owner: app_platform::facts::ReadOwner,
) -> i32 {
    let mut err = std::io::stderr();
    if !matches!(owner(), Ok(Some(who)) if who.owner) {
        return refused(&mut err, "no_owner");
    }
    let Ok(place) = production_place() else {
        return storage(&mut err);
    };
    let Ok(store) = Store::configured().for_slice(SLICE_ID) else {
        return storage(&mut err);
    };
    let env = Env {
        store: &store,
        place: &place,
        now: &now_ms,
        limit: ARCHIVE_LIMIT,
        crew: &machine::production_crew,
    };
    match (sub, rest) {
        ("start", [task]) => start(&env, task, stdout, &mut err),
        ("finish", args) => {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            finish(&env, &args, &mut err)
        }
        _ => wrong(&mut err),
    }
}
