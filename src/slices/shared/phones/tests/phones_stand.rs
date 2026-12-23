//! The stand-in adb of the phone tests: it lists what a test says, answers who a phone is, and notes what is run on it
//! (the commands of input, and what is fed to the launches of apps and addresses on stdin). A question can be held at a
//! gate, and the answer to a launch can be said. Every serial, model and name here is made up.
use super::phones_found::screen_png;
use super::phones_rig::identity_of;
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{Receiver, Sender},
};

/// What holds a question to a phone: its key, and where it says that a question has come.
type Gate = (Receiver<()>, Sender<()>);
/// An adb that lists what the test says and notes every call.
#[derive(Default)]
pub(super) struct Stand {
    pub(super) list: Arc<Mutex<String>>,
    calls: Arc<AtomicUsize>,
    /// The commands run on a phone to ask who it is (`getprop ...`), as they were given.
    asked: Arc<Mutex<Vec<String>>>,
    /// The commands of input (tap, swipe, key, text) run on a phone, as they were given.
    inputs: Arc<Mutex<Vec<String>>>,
    /// The launches of apps and addresses (`am start`, `cmd package resolve-activity`) as `(command, stdin)`.
    fed: Arc<Mutex<Vec<(String, String)>>>,
    /// What a launch answers: the first `(needle, text)` whose needle the command holds; nothing when none does.
    says: Arc<Mutex<Vec<(String, String)>>>,
    /// How many pictures of the screen were taken.
    pictures: Arc<AtomicUsize>,
    /// A shut gate holds the next question to a phone until its key is sent (the answer that does not come).
    gate: Arc<Mutex<Option<Gate>>>,
    /// The adb server does not answer the list of devices.
    down: Arc<AtomicBool>,
    /// What goes wrong around a command that changes a phone.
    mishap: Arc<Mishap>,
}
/// What goes wrong around a command of input or `am start`.
#[derive(Default)]
struct Mishap {
    /// The command reaches the phone and runs out of the time of adb.
    stalls: AtomicBool,
    /// Once the command has gone, the phone on every transport answers as another one.
    swaps: AtomicBool,
    swapped: AtomicBool,
    /// The command reaches the phone and adb says it failed.
    breaks: AtomicBool,
    /// What is done when so many more questions have come, before the last of them is answered.
    cue: Mutex<Option<Cue>>,
}
type Cue = (usize, Box<dyn FnOnce() + Send>);
impl Mishap {
    /// A question to a phone has come.
    fn question(&self) {
        let mut cue = self.cue.lock().unwrap();
        match cue.take() {
            Some((left, then)) if left > 1 => *cue = Some((left - 1, then)),
            Some((_, then)) => then(),
            None => {}
        }
    }
    /// Who the phone on this transport says it is.
    fn who(&self, transport: &str) -> Vec<u8> {
        identity_of(match self.swapped.load(Ordering::SeqCst) {
            true => "11",
            false => transport,
        })
    }
    /// The answer of a command, once it has been noted.
    fn after(&self, args: &[&str], said: Vec<u8>) -> Result<Vec<u8>> {
        let changes =
            |c: &&str| c.starts_with("input") || c.contains("input text") || c.contains("am start");
        if !args.last().is_some_and(changes) {
            return Ok(said);
        }
        if self.swaps.load(Ordering::SeqCst) {
            self.swapped.store(true, Ordering::SeqCst);
        }
        if self.breaks.load(Ordering::SeqCst) {
            return Err(Error::Unavailable);
        }
        match self.stalls.load(Ordering::SeqCst) {
            true => Err(Error::Timeout),
            false => Ok(said),
        }
    }
}
impl Stand {
    /// How many calls reached the phones themselves (not the list of devices).
    pub(super) fn reached(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
    /// From now on every command that changes a phone goes to it and is not answered in time.
    pub(super) fn stall(&self) {
        self.mishap.stalls.store(true, Ordering::SeqCst);
    }
    /// From now on every command that changes a phone goes to it and adb says it failed (a cable pulled under it).
    pub(super) fn break_commands(&self) {
        self.mishap.breaks.store(true, Ordering::SeqCst);
    }
    /// `then` is done when the `n`-th question to a phone from now comes, before it is answered.
    pub(super) fn at_question(&self, n: usize, then: impl FnOnce() + Send + 'static) {
        *self.mishap.cue.lock().unwrap() = Some((n, Box::new(then)));
    }
    /// From now on the next command that changes a phone is done, and then another phone answers.
    pub(super) fn swap_after_command(&self) {
        self.mishap.swaps.store(true, Ordering::SeqCst);
    }
    pub(super) fn server_down(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }
    pub(super) fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
    pub(super) fn inputs(&self) -> Vec<String> {
        self.inputs.lock().unwrap().clone()
    }
    pub(super) fn fed(&self) -> Vec<(String, String)> {
        self.fed.lock().unwrap().clone()
    }
    pub(super) fn pictures(&self) -> usize {
        self.pictures.load(Ordering::SeqCst)
    }
    /// A launch whose command holds `needle` answers `text` (from now on, instead of what it answered before).
    pub(super) fn say(&self, needle: &str, text: &str) {
        let mut says = self.says.lock().unwrap();
        says.retain(|(said, _)| said != needle);
        says.push((needle.into(), text.into()));
    }
    /// Shuts the gate: the next question to a phone says so on the second end and waits for the `()` of the first.
    pub(super) fn shut(&self) -> (Sender<()>, Receiver<()>) {
        let (key, lock) = std::sync::mpsc::channel();
        let (arrived, knock) = std::sync::mpsc::channel();
        *self.gate.lock().unwrap() = Some((lock, arrived));
        (key, knock)
    }
    pub(super) fn show(&self, list: &str) {
        *self.list.lock().unwrap() = list.to_owned();
    }
    pub(super) fn adb(&self) -> adb::Adb {
        let (list, calls, down) = (self.list.clone(), self.calls.clone(), self.down.clone());
        let (asked, inputs, gate) = (self.asked.clone(), self.inputs.clone(), self.gate.clone());
        let (fed, says, pictures) = (self.fed.clone(), self.says.clone(), self.pictures.clone());
        let mishap = self.mishap.clone();
        adb::Adb {
            mock: Some(Arc::new(move |args, stdin| {
                if down.load(Ordering::SeqCst) && args[4] == "devices" {
                    return Err(Error::Unavailable);
                }
                if args[4] == "-t" {
                    calls.fetch_add(1, Ordering::SeqCst);
                }
                let said = match &args[4..] {
                    ["devices", "-l"] => list.lock().unwrap().as_bytes().to_vec(),
                    ["-t", transport, "shell", "-T", command] if command.starts_with("getprop") => {
                        let shut = gate.lock().unwrap().take();
                        if let Some((lock, arrived)) = shut {
                            let _ = arrived.send(());
                            let _ = lock.recv();
                        }
                        asked.lock().unwrap().push((*command).to_owned());
                        mishap.question();
                        mishap.who(transport)
                    }
                    ["-t", _, "shell", "-T", command]
                        if command.starts_with("input") || command.contains("input text") =>
                    {
                        inputs.lock().unwrap().push((*command).to_owned());
                        Vec::new()
                    }
                    ["-t", _, "shell", "-T", command]
                        if command.contains("am start") || command.contains("resolve-activity") =>
                    {
                        let given = String::from_utf8_lossy(stdin).into_owned();
                        fed.lock().unwrap().push(((*command).to_owned(), given));
                        let says = says.lock().unwrap();
                        let said = says
                            .iter()
                            .find(|(needle, _)| command.contains(needle.as_str()));
                        said.map_or_else(Vec::new, |(_, text)| text.clone().into_bytes())
                    }
                    ["-t", _, "exec-out", "screencap", "-p"] => {
                        pictures.fetch_add(1, Ordering::SeqCst);
                        screen_png()
                    }
                    _ => Vec::new(),
                };
                mishap.after(args, said)
            })),
            ..adb::Adb::default()
        }
    }
}
