//! F69 step 4C.4: what an agent made on a machine comes up to the server as a package (a Git bundle of the task's branch), in chunks, by
//! `Package{session, token, offset, data, done}`: the same gate as Fetch (the call given to this machine, its agent its own, its token). The first
//! chunk opens the session's slot in task-copies (`open_kept_slot`), the chunks are written in order, the last one (`done` = the head commit
//! of the branch in the bundle) is followed by `accept_kept` for the agent of the call. What task-copies does is behind
//! `Keeper`; the application's asks the operations as the slice's service account, the tests give their own. Nothing is made up: a keeper that
//! is not connected is 503 `copies-not-connected`.
use super::{
    super::Lent,
    Error, Result,
    copies::{CopiesError, of_operation, service_account},
    directory::Directory,
    protocol::{UP_CHUNK, digest},
};
use app_core::access::Principal;
use app_platform::documents::CrewSnapshot;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    io::Write,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread::JoinHandle,
};

const COPIES: &str = "shared/task-copies";
/// The most of a package: = task-copies MAX_BUNDLE (256 MiB), which it refuses past; the server refuses before anything is written.
pub const MAX_PACKAGE: u64 = 256 * 1024 * 1024;

/// What `accept_kept` did with the bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Taken,
    Unchanged,
}
/// The slot of a session, lent by task-copies for the bundle to be written in.
pub trait Slot: Send + Sync {
    fn write(&self, offset: u64, bytes: &[u8]) -> std::io::Result<()>;
    /// Everything has been written: the file is complete, and not before (a slot that is dropped without this leaves no file).
    fn finish(&self) -> std::io::Result<()> {
        Ok(())
    }
}
/// The steps of a package in task-copies, as the slice's service account (`who`); `slot` is the id of the session's slot (32 lowercase hex).
pub trait Keeper: Send + Sync {
    /// `open_kept_slot(task, slot)`: the folder to write `task-<task>.bundle` in, empty whatever a try before this one left.
    fn open(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
    ) -> std::result::Result<Arc<dyn Slot>, CopiesError>;
    /// `accept_kept(task, slot, agent, commit)`: the bundle of the slot goes into the task's branch at `commit`; whatever its end, the
    /// slot goes.
    fn accept(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
        agent: &str,
        commit: &str,
    ) -> std::result::Result<Outcome, CopiesError>;
    /// The same for what a disconnected computer left: a branch that does not take it gets it beside.
    fn accept_left(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
        agent: &str,
        commit: &str,
    ) -> std::result::Result<Outcome, CopiesError> {
        self.accept(who, task, slot, agent, commit)
    }
}
/// The keeper of a build that has nothing: for the tests, nothing is made up.
#[cfg(test)]
pub(super) struct Absent;
#[cfg(test)]
impl Keeper for Absent {
    fn open(
        &self,
        _: &Principal,
        _: &str,
        _: &str,
    ) -> std::result::Result<Arc<dyn Slot>, CopiesError> {
        Err(CopiesError::NotConnected)
    }
    fn accept(
        &self,
        _: &Principal,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
    ) -> std::result::Result<Outcome, CopiesError> {
        Err(CopiesError::NotConnected)
    }
}

/// task-copies as it is: the operations `open_kept_slot` and `accept_kept`, asked as the slice's service account. A slice or an operation
/// that is not there, or a caller it does not let in, is `NotConnected`; one of its refusals comes with its own word.
pub(super) struct TaskCopies;
/// What the writer thread of a slot is told.
enum Part {
    Data(Vec<u8>),
    End,
}
/// The slot as it is lent: the bundle is written by one thread that holds the folder, from what comes in chunks, and the file appears (renamed
/// into place, as `Dir::write_with` does) only when the last chunk has been written; the folder gives no way to append.
struct LentSlot {
    to: Mutex<Option<SyncSender<Part>>>,
    writer: Mutex<Option<JoinHandle<std::io::Result<()>>>>,
    sent: Mutex<u64>,
}
fn write_into(lent: Lent, name: String, from: Receiver<Part>) -> std::io::Result<()> {
    lent.write_with(name, 0o600, |file| {
        loop {
            match from.recv() {
                Ok(Part::Data(bytes)) => file.write_all(&bytes)?,
                Ok(Part::End) => return Ok(()),
                // The sender went away before the end: the call is over, and no file is left.
                Err(_) => return Err(std::io::ErrorKind::Interrupted.into()),
            }
        }
    })
}
fn broken<E>(_: E) -> std::io::Error {
    std::io::ErrorKind::BrokenPipe.into()
}
impl Slot for LentSlot {
    fn write(&self, offset: u64, bytes: &[u8]) -> std::io::Result<()> {
        let mut sent = self.sent.lock().map_err(broken)?;
        if *sent != offset {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let to = self.to.lock().map_err(broken)?;
        to.as_ref()
            .ok_or_else(|| broken(()))?
            .send(Part::Data(bytes.to_vec()))
            .map_err(broken)?;
        *sent += bytes.len() as u64;
        Ok(())
    }
    fn finish(&self) -> std::io::Result<()> {
        let to = self
            .to
            .lock()
            .map_err(broken)?
            .take()
            .ok_or_else(|| broken(()))?;
        let _ = to.send(Part::End);
        drop(to);
        let writer = self
            .writer
            .lock()
            .map_err(broken)?
            .take()
            .ok_or_else(|| broken(()))?;
        writer.join().map_err(broken)?
    }
}
/// `accept_kept` of task-copies.
fn taken(who: &Principal, input: Value) -> std::result::Result<Outcome, CopiesError> {
    let told = app_platform::operations::call(
        COPIES,
        who,
        "accept_kept",
        input,
        super::super::resources(),
    )
    .map_err(of_operation)?;
    match told["outcome"].as_str() {
        Some("taken" | "aside") => Ok(Outcome::Taken),
        Some("unchanged") => Ok(Outcome::Unchanged),
        _ => Err(CopiesError::NotConnected),
    }
}

impl Keeper for TaskCopies {
    fn open(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
    ) -> std::result::Result<Arc<dyn Slot>, CopiesError> {
        let lent = app_platform::operations::open(
            COPIES,
            who,
            "open_kept_slot",
            json!({"taskId": task, "sessionId": slot}),
            super::super::resources(),
        )
        .map_err(of_operation)?;
        let (to, from) = sync_channel(4);
        let name = format!("task-{task}.bundle");
        let writer = std::thread::Builder::new()
            .name("machines-package".into())
            .spawn(move || write_into(lent, name, from))
            .map_err(|_| CopiesError::NotConnected)?;
        Ok(Arc::new(LentSlot {
            to: Mutex::new(Some(to)),
            writer: Mutex::new(Some(writer)),
            sent: Mutex::new(0),
        }))
    }
    fn accept(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
        agent: &str,
        commit: &str,
    ) -> std::result::Result<Outcome, CopiesError> {
        taken(
            who,
            json!({"taskId": task, "sessionId": slot, "agentId": agent, "commit": commit}),
        )
    }
    fn accept_left(
        &self,
        who: &Principal,
        task: &str,
        slot: &str,
        agent: &str,
        commit: &str,
    ) -> std::result::Result<Outcome, CopiesError> {
        taken(
            who,
            json!({"taskId": task, "sessionId": slot, "agentId": agent, "commit": commit, "left": true}),
        )
    }
}

/// A package that is being received: of a call that lives, its slot open.
pub(super) struct Package {
    pub slot: Arc<dyn Slot>,
    pub written: u64,
    pub done: bool,
}

/// One chunk as the machine sent it.
pub(super) struct Incoming<'a> {
    pub session: &'a str,
    pub token: &'a str,
    pub offset: u64,
    pub data: &'a str,
    pub done: Option<&'a str>,
}
/// A turn of a task the ship has open on a computer, by its own record.
pub(super) struct OpenTurn {
    pub agent: String,
    /// The head of its work already taken.
    pub taken: Option<String>,
}
/// A piece of the files of an open turn: of its package, asked, or of its work, sent.
pub(super) enum TurnPiece<'a> {
    Package {
        have: &'a str,
    },
    Work {
        data: &'a str,
        done: Option<&'a str>,
    },
}
/// By computer and task. Kept in memory: a ship started again declares its open turns again.
pub(super) type OpenTurns = std::collections::BTreeMap<(String, String), OpenTurn>;

/// The id of the slot of a session in task-copies: 32 lowercase hex, made from the session and not the session itself.
pub fn slot_id(session: &str) -> String {
    digest(format!("machine/1/slot/{session}").as_bytes())[..32].to_owned()
}
/// A head commit as Git writes it in full: 40 (or 64) lowercase hex.
fn is_commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Directory {
    /// One chunk of the package of the call `session`: `{offset}` of the next; the last (`done`) is accepted and answers
    /// `{done: true, outcome}`. The checks come first and nothing is written for a chunk that fails them; no lock is held while task-copies works.
    pub(super) async fn package(
        &self,
        from: &str,
        crew: &CrewSnapshot,
        chunk: Incoming<'_>,
    ) -> Result<Value> {
        let Incoming {
            session,
            token,
            offset,
            data,
            done,
        } = chunk;
        let ask = |dir: &Directory| {
            dir.read(|book| book.fleet.call_task(crew, from, session, token))
                .map_err(|_| Error::STORAGE)?
        };
        self.receive_chunk(&ask, session, offset, data, done, false)
            .await
    }

    /// A chunk of what a disconnected computer still had of `task`, once for each task it was given; no
    /// session, since it has no call. A second try begins again at offset 0.
    pub(super) async fn take_left(
        &self,
        from: &str,
        task: &str,
        offset: u64,
        data: &str,
        done: Option<&str>,
    ) -> Result<Value> {
        let ask = |dir: &Directory| {
            dir.read(|book| book.fleet.left(from, task))
                .map_err(|_| Error::STORAGE)?
                .map(|left| (left.agent, task.to_owned()))
        };
        let taken = self.read(|book| book.fleet.left(from, task))??.taken;
        if let Some(taken) = taken {
            // Its answer was lost: the same work is taken already, anything else is one time too many.
            return match done {
                None => Ok(json!({"offset": offset})),
                Some(commit) if commit == taken => {
                    Ok(json!({"done": true, "outcome": "unchanged"}))
                }
                Some(_) => Err(Error::PACKAGE_DONE),
            };
        }
        let key = format!("left/{from}/{task}");
        if offset == 0 {
            // What a try before this one left goes first.
            self.packages
                .lock()
                .map_err(|_| Error::STORAGE)?
                .remove(&key);
        }
        let told = self
            .receive_chunk(&ask, &key, offset, data, done, true)
            .await?;
        if let Some(commit) = done {
            self.update(|book| {
                book.fleet.took(from, task, commit);
                Ok(())
            })?;
        }
        Ok(told)
    }

    fn open_turn(&self, from: &str, task: &str) -> Result<(String, Option<String>)> {
        let turns = self.turns.lock().map_err(|_| Error::STORAGE)?;
        let turn = turns.get(&(from.to_owned(), task.to_owned()));
        turn.map(|turn| (turn.agent.clone(), turn.taken.clone()))
            .ok_or(Error::DENIED)
    }

    /// The files of the turn of `task` open on `from`, a piece at a time: its package goes to that computer,
    /// its work comes back. Work already taken is not taken again: the same head is answered as unchanged,
    /// anything else is one time too many.
    pub(super) async fn turn_piece(
        &self,
        from: &str,
        task: &str,
        offset: u64,
        piece: TurnPiece<'_>,
    ) -> Result<Value> {
        let (_, taken) = self.open_turn(from, task)?;
        let ask = |dir: &Directory| {
            let (agent, _) = dir.open_turn(from, task)?;
            Ok((agent, task.to_owned()))
        };
        let key = format!("open/{from}/{task}");
        let (data, done) = match piece {
            TurnPiece::Package { have } => {
                if offset == 0 {
                    self.release_export(&key);
                }
                return self.send_chunk(&ask, &key, offset, have).await;
            }
            TurnPiece::Work { data, done } => (data, done),
        };
        if let Some(taken) = taken {
            return match done {
                None => Ok(json!({"offset": offset})),
                Some(commit) if commit == taken => {
                    Ok(json!({"done": true, "outcome": "unchanged"}))
                }
                Some(_) => Err(Error::PACKAGE_DONE),
            };
        }
        if offset == 0 {
            // What a try before this one left goes first.
            self.packages
                .lock()
                .map_err(|_| Error::STORAGE)?
                .remove(&key);
        }
        let told = self
            .receive_chunk(&ask, &key, offset, data, done, false)
            .await?;
        if let Some(commit) = done
            && let Ok(mut turns) = self.turns.lock()
            && let Some(turn) = turns.get_mut(&(from.to_owned(), task.to_owned()))
        {
            turn.taken = Some(commit.to_owned());
        }
        Ok(told)
    }

    /// A chunk of the package `session`: of a live call, or of a farewell (`left`). `ask` says whose it is
    /// while it may come.
    async fn receive_chunk(
        &self,
        ask: &(dyn Fn(&Directory) -> Result<(String, String)> + Sync),
        session: &str,
        offset: u64,
        data: &str,
        done: Option<&str>,
        left: bool,
    ) -> Result<Value> {
        let (agent, task) = ask(self)?;
        let bytes = STANDARD.decode(data).map_err(|_| Error::INVALID)?;
        let end = offset
            .checked_add(bytes.len() as u64)
            .filter(|end| bytes.len() <= UP_CHUNK && *end <= MAX_PACKAGE)
            .ok_or(Error::INVALID)?;
        if done.is_some_and(|commit| !is_commit(commit)) {
            return Err(Error::INVALID);
        }
        let (keeper, who, slot_name) = (self.keeper(), service_account(), slot_id(session));
        let open = self
            .packages
            .lock()
            .map_err(|_| Error::STORAGE)?
            .get(session)
            .map(|package| package.slot.clone());
        let slot = match open {
            Some(slot) => slot,
            None => {
                if offset != 0 {
                    return Err(Error::OUT_OF_ORDER);
                }
                let opened = {
                    let (keeper, who, task, slot_name) =
                        (keeper.clone(), who.clone(), task.clone(), slot_name.clone());
                    tokio::task::spawn_blocking(move || keeper.open(&who, &task, &slot_name))
                        .await
                        .map_err(|_| Error::COPIES_NOT_CONNECTED)?
                        .map_err(Error::of_copies)?
                };
                // The call may have ended while the slot was opening: it is held only when it still lives, the check and the insert one step
                // under the lock that the end of a call takes after it has finished the call.
                let mut packages = self.packages.lock().map_err(|_| Error::STORAGE)?;
                ask(self)?;
                if packages.contains_key(session) {
                    return Err(Error::OUT_OF_ORDER);
                }
                packages.insert(
                    session.to_owned(),
                    Package {
                        slot: opened.clone(),
                        written: 0,
                        done: false,
                    },
                );
                opened
            }
        };
        // This chunk is the next one, once: its place is taken before it is written, so another chunk of the session cannot take it too.
        {
            let mut packages = self.packages.lock().map_err(|_| Error::STORAGE)?;
            let package = packages.get_mut(session).ok_or(Error::DENIED)?;
            if package.done {
                return Err(Error::PACKAGE_DONE);
            }
            if package.written != offset {
                return Err(Error::OUT_OF_ORDER);
            }
            package.written = end;
            package.done = done.is_some();
        }
        let written = {
            let (slot, last) = (slot.clone(), done.is_some());
            tokio::task::spawn_blocking(move || {
                slot.write(offset, &bytes)?;
                if last { slot.finish() } else { Ok(()) }
            })
            .await
        };
        if !matches!(written, Ok(Ok(()))) {
            // The package cannot go on: it is let go.
            let _ = self
                .packages
                .lock()
                .map_err(|_| Error::STORAGE)?
                .remove(session);
            return Err(Error::STORAGE);
        }
        let Some(commit) = done else {
            return Ok(json!({"offset": end}));
        };
        // The end: taken for the agent of the call. Whatever the end says, the package is over.
        let commit = commit.to_owned();
        let outcome = tokio::task::spawn_blocking(move || {
            if left {
                keeper.accept_left(&who, &task, &slot_name, &agent, &commit)
            } else {
                keeper.accept(&who, &task, &slot_name, &agent, &commit)
            }
        })
        .await
        .map_err(|_| Error::COPIES_NOT_CONNECTED)?
        .map_err(Error::of_copies)?;
        Ok(json!({"done": true, "outcome": match outcome {
            Outcome::Taken => "taken",
            Outcome::Unchanged => "unchanged",
        }}))
    }
    /// The call of this session is over: its export and its package are let go (a package that is not complete leaves no file).
    pub(super) fn release_session(&self, session: &str) {
        self.release_export(session);
        if let Ok(mut packages) = self.packages.lock() {
            packages.remove(session);
        }
    }
}
