//! The stand-in adb of the phone tests: it lists what a test says, answers who a phone is, and notes what is run on it
//! (the commands of an agent's shell and of a person's screen). Every serial, model and name here is made up.
use super::phones_found::screen_png;
use super::phones_rig::identity_of;
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

type Then = Box<dyn Fn() + Send>;

/// An adb that lists what the test says and notes every call.
#[derive(Default)]
pub(super) struct Stand {
    pub(super) list: Arc<Mutex<String>>,
    calls: Arc<AtomicUsize>,
    /// The commands run on a phone to ask who it is (`getprop ...`), as they were given.
    asked: Arc<Mutex<Vec<String>>>,
    /// The commands run on a phone that change it, as they were given.
    inputs: Arc<Mutex<Vec<String>>>,
    /// How many pictures of the screen were taken.
    pictures: Arc<AtomicUsize>,
    /// The adb server does not answer the list of devices.
    down: Arc<AtomicBool>,
    /// A command reaches the phone and runs out of the time of adb.
    stalls: Arc<AtomicBool>,
    /// What happens once a command that changes a phone has reached it, before it answers.
    meanwhile: Arc<Mutex<Option<Then>>>,
    network: Arc<Mutex<Network>>,
}
/// What the adb server hears on the network, and what a pairing by the right code brings.
#[derive(Default)]
struct Network {
    announced: String,
    /// The code a phone takes, and the list of devices once it has paired.
    takes: (String, String),
    /// An address where no phone answers a pairing, and what adb says of it; nothing: it never answers.
    deaf: (String, String),
    /// Addresses adb was asked to connect to.
    connected: Vec<String>,
    /// An address a connect to which brings this list of devices.
    appears: (String, String),
}
impl Network {
    /// What the stand-in ADB server answers on its socket.
    fn says(&mut self, word: &str, list: &Mutex<String>) -> Result<Vec<u8>> {
        let okay = |text: &str| Ok(format!("OKAY{:04x}{text}", text.len()).into_bytes());
        // An ADB server before version 30 knows none of these words.
        if self.announced == "old adb" {
            return Ok(b"FAIL0014unknown host service".to_vec());
        }
        if word == "host:mdns:services" {
            return okay(&self.announced);
        }
        if let Some(to) = word.strip_prefix("host:connect:") {
            if to == self.deaf.0 {
                return Err(Error::Timeout);
            }
            self.connected.push(to.to_owned());
            if to == self.appears.0 {
                list.lock().unwrap().clone_from(&self.appears.1);
            }
            return okay(&format!("connected to {to}"));
        }
        let asked = word.strip_prefix("host:pair:").ok_or(Error::Unavailable)?;
        let (code, to) = asked.split_once(':').ok_or(Error::Unavailable)?;
        if to == self.deaf.0 {
            return match self.deaf.1.as_str() {
                "" => Err(Error::Timeout),
                said => okay(said),
            };
        }
        if code != self.takes.0 {
            return Ok(b"OKAYFAIL0016Failed: Wrong password".to_vec());
        }
        list.lock().unwrap().clone_from(&self.takes.1);
        okay(&format!("Successfully paired to {to} [guid=adb-NET-abc]"))
    }
}
impl Stand {
    /// How many calls reached the phones themselves (not the list of devices).
    pub(super) fn reached(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
    /// From now on every command that changes a phone goes to it and is not answered in time.
    pub(super) fn stall(&self) {
        self.stalls.store(true, Ordering::SeqCst);
    }
    pub(super) fn meanwhile(&self, then: impl Fn() + Send + 'static) {
        *self.meanwhile.lock().unwrap() = Some(Box::new(then));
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
    pub(super) fn pictures(&self) -> usize {
        self.pictures.load(Ordering::SeqCst)
    }
    pub(super) fn show(&self, list: &str) {
        *self.list.lock().unwrap() = list.to_owned();
    }
    pub(super) fn announce(&self, services: &str) {
        self.network.lock().unwrap().announced = services.to_owned();
    }
    /// A phone that pairs by this code, and what adb lists after it.
    pub(super) fn takes(&self, code: &str, list: &str) {
        self.network.lock().unwrap().takes = (code.to_owned(), list.to_owned());
    }
    /// No phone answers a pairing at this address; `said` is what adb says of it, empty when it says nothing.
    pub(super) fn deaf(&self, address: &str, said: &str) {
        self.network.lock().unwrap().deaf = (address.to_owned(), said.to_owned());
    }
    /// What adb lists once it was asked to connect to this address.
    pub(super) fn appears(&self, address: &str, list: &str) {
        self.network.lock().unwrap().appears = (address.to_owned(), list.to_owned());
    }
    pub(super) fn connected(&self) -> Vec<String> {
        self.network.lock().unwrap().connected.clone()
    }
    pub(super) fn adb(&self) -> adb::Adb {
        let network = self.network.clone();
        let (list, calls, down) = (self.list.clone(), self.calls.clone(), self.down.clone());
        let (asked, inputs) = (self.asked.clone(), self.inputs.clone());
        let (pictures, stalls) = (self.pictures.clone(), self.stalls.clone());
        let meanwhile = self.meanwhile.clone();
        adb::Adb {
            // No phone of a real network listens there; a test with a phone on UDP names its port.
            asks: 0,
            mock: Some(Arc::new(move |args, stdin| {
                if down.load(Ordering::SeqCst) && args[4] == "devices" {
                    return Err(Error::Unavailable);
                }
                if args[4] == "-t" {
                    calls.fetch_add(1, Ordering::SeqCst);
                }
                let changed = |command: String| {
                    inputs.lock().unwrap().push(command);
                    if let Some(then) = meanwhile.lock().unwrap().as_ref() {
                        then();
                    }
                    match stalls.load(Ordering::SeqCst) {
                        true => Err(Error::Timeout),
                        false => Ok(Vec::new()),
                    }
                };
                match &args[4..] {
                    ["devices", "-l"] => Ok(list.lock().unwrap().as_bytes().to_vec()),
                    ["server", word] => network.lock().unwrap().says(word, &list),
                    ["-t", transport, "shell", "-T", command] if command.starts_with("getprop") => {
                        asked.lock().unwrap().push((*command).to_owned());
                        Ok(identity_of(transport))
                    }
                    // The shell of an agent reads its command from stdin.
                    ["-t", _, "shell", "-T", command] if *command == adb::SHELL => {
                        changed(String::from_utf8_lossy(stdin).into_owned())
                    }
                    ["-t", _, "shell", "-T", command]
                        if command.starts_with("input") || command.contains("input text") =>
                    {
                        changed((*command).to_owned())
                    }
                    ["-t", _, "exec-out", "screencap", "-p"] => {
                        pictures.fetch_add(1, Ordering::SeqCst);
                        Ok(screen_png())
                    }
                    _ => Ok(Vec::new()),
                }
            })),
            ..adb::Adb::default()
        }
    }
}
