//! F07 10b: the docker of the check's tests. It answers the calls of one check by a script, writes every call
//! in a log, keeps what the holder was given on its input, and has processes that go on (the server's start, the
//! holder, the check). No docker is run.
use crate::docker::{Docker, Piped};
use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub(super) const HOLD_ID: &str = "1111111111111111111111111111111111111111111111111111111111111111";
pub(super) const RUN_ID: &str = "2222222222222222222222222222222222222222222222222222222222222222";

/// What the holder does.
#[derive(Clone)]
pub(super) enum Holder {
    /// Says these bytes after its input ends, and goes on.
    Says(Vec<u8>),
    /// Says nothing, ever, until it is removed.
    Silent,
    /// Says these bytes once the clock of the test has counted this many seconds.
    SaysAt(u64, Vec<u8>),
}

/// What the check does.
#[derive(Clone)]
pub(super) enum Runs {
    /// Ends with this exit code.
    Exits(i32),
    /// Does not end until it is killed (then 137).
    Hangs,
}

#[derive(Clone)]
pub(super) struct Script {
    /// What the server's `start` prints, whole (header line and tar), and its exit code.
    pub(super) start: Vec<u8>,
    pub(super) start_code: i32,
    pub(super) holder: Holder,
    pub(super) holder_exits: Option<i32>,
    pub(super) check: Runs,
    /// A `run`-call (not a process) whose arguments start with this fails.
    pub(super) fails: Vec<String>,
    /// A process (`spawn`) whose arguments start with this cannot be started.
    pub(super) unspawnable: Vec<String>,
    pub(super) containers: String,
    pub(super) volumes: String,
    /// What `container inspect` says of the check: that docker could not start it.
    pub(super) start_failed: bool,
    /// The clock of the test, for a holder that is slow and for the time `finish` was asked at.
    pub(super) now: Option<Arc<Mutex<u64>>>,
}

pub(super) fn head_line(run: &str, timeout: u32) -> Vec<u8> {
    format!(
        "{{\"run\":\"{run}\",\"commit\":\"{}\",\"image\":\"sha256:{}\",\"argv\":[\"sh\",\"run-tests.sh\"],\"timeout\":{timeout}}}\n",
        "b2".repeat(20),
        "c3".repeat(32)
    )
    .into_bytes()
}

pub(super) const RUN: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
pub(super) const TAR: &[u8] = b"ustar-bytes-of-the-project\x00\x01\x02";

impl Script {
    pub(super) fn good() -> Script {
        let mut start = head_line(RUN, 30);
        start.extend_from_slice(TAR);
        Script {
            start,
            start_code: 0,
            holder: Holder::Says(b"unpacked\n".to_vec()),
            holder_exits: None,
            check: Runs::Exits(0),
            fails: Vec::new(),
            unspawnable: Vec::new(),
            containers: String::new(),
            volumes: String::new(),
            start_failed: false,
            now: None,
        }
    }
}

/// The stand-in docker and what it saw.
pub(super) struct Fake {
    pub(super) script: Script,
    pub(super) log: Mutex<Vec<String>>,
    pub(super) lists: Mutex<Vec<Vec<String>>>,
    /// What the holder was given on its input.
    pub(super) given: Arc<Mutex<Vec<u8>>>,
    /// The second of the clock when `finish` was asked.
    pub(super) finish_at: Mutex<Option<u64>>,
    killed: Arc<AtomicBool>,
    hold_gone: Arc<AtomicBool>,
}

impl Fake {
    pub(super) fn new(script: Script) -> Fake {
        Fake {
            script,
            log: Mutex::new(Vec::new()),
            lists: Mutex::new(Vec::new()),
            given: Arc::new(Mutex::new(Vec::new())),
            finish_at: Mutex::new(None),
            killed: Arc::new(AtomicBool::new(false)),
            hold_gone: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    /// The calls whose words start with `prefix`.
    pub(super) fn calls_of(&self, prefix: &str) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|c| c.starts_with(prefix))
            .collect()
    }

    /// Every list that was given to `create` or `volume create`, as words.
    pub(super) fn made(&self) -> Vec<Vec<String>> {
        self.lists.lock().unwrap().clone()
    }

    fn note(&self, kind: &str, args: &[&str]) {
        self.log
            .lock()
            .unwrap()
            .push(format!("{kind} {}", args.join(" ")));
    }
}

fn output(code: i32, out: &str) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: out.as_bytes().to_vec(),
        stderr: b"SECRET-FROM-DOCKER".to_vec(),
    }
}

impl Docker for Fake {
    fn run(&self, args: &[&str]) -> std::io::Result<Output> {
        self.note("run", args);
        let line = args.join(" ");
        if let (Some(now), true) = (&self.script.now, line.contains("check-project finish")) {
            *self.finish_at.lock().unwrap() = Some(*now.lock().unwrap());
        }
        if self
            .script
            .fails
            .iter()
            .any(|f| line.starts_with(f.as_str()))
        {
            return Ok(output(1, ""));
        }
        match args {
            ["volume", "create", ..] => {
                self.lists
                    .lock()
                    .unwrap()
                    .push(args.iter().map(|a| (*a).to_owned()).collect());
                Ok(output(0, &format!("{}\n", args[args.len() - 1])))
            }
            ["create", ..] => {
                self.lists
                    .lock()
                    .unwrap()
                    .push(args.iter().map(|a| (*a).to_owned()).collect());
                let hold = args
                    .iter()
                    .any(|a| a.starts_with("app.hornhoof.check-hold="));
                Ok(output(
                    0,
                    &format!("{}\n", if hold { HOLD_ID } else { RUN_ID }),
                ))
            }
            ["kill", id] => {
                if *id == RUN_ID {
                    self.killed.store(true, Ordering::SeqCst);
                }
                Ok(output(0, &format!("{id}\n")))
            }
            ["rm", "-f", "-v", id] => {
                if *id == HOLD_ID {
                    self.hold_gone.store(true, Ordering::SeqCst);
                }
                Ok(output(0, &format!("{id}\n")))
            }
            ["container", "inspect", "--format", _, _] => Ok(output(
                0,
                if self.script.start_failed {
                    "error\n"
                } else {
                    "ok\n"
                },
            )),
            ["ps", ..] => Ok(output(0, &self.script.containers)),
            ["volume", "ls", ..] => Ok(output(0, &self.script.volumes)),
            _ => Ok(output(0, "")),
        }
    }

    fn spawn(&self, args: &[&str]) -> std::io::Result<Box<dyn Piped>> {
        self.note("spawn", args);
        let line = args.join(" ");
        if self
            .script
            .unspawnable
            .iter()
            .any(|f| line.starts_with(f.as_str()))
        {
            return Err(std::io::Error::other("cannot start"));
        }
        let s = &self.script;
        Ok(match args {
            ["exec", _, _, "check-project", "start", ..] => Box::new(Proc {
                stdin: Some(Box::new(std::io::sink())),
                stdout: Some(Box::new(std::io::Cursor::new(s.start.clone()))),
                code: Code::Fixed(Some(s.start_code)),
            }),
            ["start", "-a", "-i", _] => Box::new(Proc {
                stdin: Some(Box::new(Given(self.given.clone()))),
                stdout: Some(match &s.holder {
                    Holder::Says(bytes) => Box::new(std::io::Cursor::new(bytes.clone())),
                    Holder::Silent => Box::new(Blocked(self.hold_gone.clone())),
                    Holder::SaysAt(second, bytes) => Box::new(Slow {
                        now: s
                            .now
                            .clone()
                            .expect("a slow holder needs the clock of the test"),
                        second: *second,
                        bytes: std::io::Cursor::new(bytes.clone()),
                    }),
                }),
                code: Code::Fixed(s.holder_exits),
            }),
            ["start", "-a", _] => Box::new(Proc {
                stdin: None,
                stdout: Some(Box::new(std::io::Cursor::new(b"PROJECT-OUTPUT".to_vec()))),
                code: match s.check {
                    Runs::Exits(code) => Code::Fixed(Some(code)),
                    Runs::Hangs => Code::Until(self.killed.clone()),
                },
            }),
            _ => return Err(std::io::Error::other("not a call of a check")),
        })
    }
}

enum Code {
    Fixed(Option<i32>),
    /// None until the flag is set, then 137.
    Until(Arc<AtomicBool>),
}

struct Proc {
    stdin: Option<Box<dyn Write + Send>>,
    stdout: Option<Box<dyn Read + Send>>,
    code: Code,
}

impl Piped for Proc {
    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        self.stdin.take()
    }
    fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
        self.stdout.take()
    }
    fn try_wait(&mut self) -> std::io::Result<Option<i32>> {
        Ok(match &self.code {
            Code::Fixed(code) => *code,
            Code::Until(flag) => flag.load(Ordering::SeqCst).then_some(137),
        })
    }
}

/// The input of the holder: what is written is kept for the test.
struct Given(Arc<Mutex<Vec<u8>>>);

impl Write for Given {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An output that says nothing and does not end, until the container it is of is removed.
struct Blocked(Arc<AtomicBool>);

impl Read for Blocked {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        while !self.0.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        Ok(0)
    }
}

/// The clock of a test: every pause is a second, and a thousandth of one for real, so a thread has its turn.
pub(super) struct Steps(pub(super) Arc<Mutex<u64>>);

impl Steps {
    pub(super) fn new() -> Steps {
        Steps(Arc::new(Mutex::new(0)))
    }
}

/// An output that says its bytes only when the clock of the test has counted `second` seconds.
struct Slow {
    now: Arc<Mutex<u64>>,
    second: u64,
    bytes: std::io::Cursor<Vec<u8>>,
}

impl Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while *self.now.lock().unwrap() < self.second {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.bytes.read(buf)
    }
}

impl super::Clock for Steps {
    fn elapsed(&self) -> std::time::Duration {
        std::time::Duration::from_secs(*self.0.lock().unwrap())
    }
    fn pause(&self) {
        std::thread::sleep(std::time::Duration::from_millis(1));
        *self.0.lock().unwrap() += 1;
    }
}
