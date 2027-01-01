//! The program itself: started with the ship, started again when it ends, ended with the ship.

use super::{Link, News, Phase, Refused, calls::Calls, conn::Conn};
use crate::{storage::Store, work::stopping};
use serde_json::{Value, json};
use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, Command},
    sync::{mpsc, watch},
    time::{Instant, timeout},
};

/// What the program is handed of the server's environment.
const HANDED_ON: [&str; 7] = ["PATH", "LANG", "LC_ALL", "TZ", "TMPDIR", "USER", "LOGNAME"];
/// Longer than the core lets a message already on its way to a messenger take (45 s): one cut off there is lost.
/// Less than the ship's own patience of a stop, so that the program is not left behind by it.
const PATIENCE: Duration = Duration::from_secs(50);
/// The most a program has to answer `core.info` after it is started; then it is ended.
const COMING_UP: Duration = Duration::from_secs(180);
/// One that ran this long did not fail at once.
const SETTLED: Duration = Duration::from_secs(60);
const PAUSE_MOST: Duration = Duration::from_secs(30);

pub(super) struct Program {
    pub(super) path: PathBuf,
    pub(super) data: PathBuf,
    pub(super) calls: Arc<Calls>,
    pub(super) stop: watch::Receiver<bool>,
    pub(super) patience: Duration,
    pub(super) greeting: Duration,
}

impl Program {
    pub(super) fn of_the_ship() -> Option<Self> {
        let dist = std::env::var_os("APP_DIST").filter(|dist| !dist.is_empty())?;
        let path = PathBuf::from(dist).join("aicore").join("app-server");
        if !path.is_file() {
            return None;
        }
        let store = Store::configured();
        let data = private_folder(&store.data_dir().join("aicore"))
            .inspect_err(|error| eprintln!("aicore: no folder for its data: {error}"))
            .ok()?;
        Some(Self {
            path,
            data,
            calls: Arc::new(Calls::of_the_ship(store)),
            stop: stopping::watch(),
            patience: PATIENCE,
            greeting: COMING_UP,
        })
    }

    fn spawn(&self) -> io::Result<Child> {
        let mut command = Command::new(&self.path);
        let handed = HANDED_ON.iter();
        let handed = handed.filter_map(|name| std::env::var_os(name).map(|value| (name, value)));
        command.env_clear().envs(handed);
        command.arg("--data-dir").arg(&self.data);
        // The programs that carry to and from outside lie beside the core; without them it connects nothing.
        let beside = self.path.parent().map(|folder| folder.join("adapters"));
        if let Some(adapters) = beside.and_then(|folder| folder.canonicalize().ok()) {
            command.arg("--adapter-dir").arg(adapters);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // A Ctrl-C of the terminal goes to the ship alone, which then closes the program's stdin.
        command.process_group(0).kill_on_drop(true);
        command.spawn()
    }
}

/// The folder made if missing, by its canonical path: the core takes no other.
fn private_folder(folder: &Path) -> io::Result<PathBuf> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    folder.canonicalize()
}

/// How long to wait before the start that follows `quick` ends in a row, each soon after its start.
pub(super) fn pause_after(quick: u32) -> Duration {
    match quick {
        0 | 1 => Duration::ZERO,
        more => Duration::from_secs(1 << (more - 2).min(5)).min(PAUSE_MOST),
    }
}

pub(super) async fn keep(link: Arc<Link>, mut program: Program) {
    let mut quick = 0;
    while !*program.stop.borrow() {
        let began = Instant::now();
        if !run_once(&link, &mut program).await {
            return;
        }
        link.lost();
        quick = if began.elapsed() < SETTLED {
            quick + 1
        } else {
            0
        };
        let pause = pause_after(quick);
        if !pause.is_zero() {
            link.phase.send_replace(Phase::Away);
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                () = stopped(&mut program.stop) => break,
            }
        }
        link.phase.send_replace(Phase::Coming);
    }
    link.phase.send_replace(Phase::Away);
}

async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

/// Starts the program and stays until it is gone. `false`: it speaks another protocol and is not started again.
async fn run_once(link: &Arc<Link>, program: &mut Program) -> bool {
    let mut child = match program.spawn() {
        Ok(child) => child,
        Err(error) => {
            eprintln!("aicore: the program did not start: {error}");
            return true;
        }
    };
    let (conn, lines) = Conn::new();
    let conn = Arc::new(conn);
    if let Some(stdin) = child.stdin.take() {
        tokio::spawn(write(stdin, lines));
    }
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(complaints(stderr));
    }
    let Some(stdout) = child.stdout.take() else {
        return true;
    };
    let mut reading = tokio::spawn(read(
        link.clone(),
        conn.clone(),
        program.calls.clone(),
        stdout,
    ));
    let other_protocol = tokio::select! {
        _ = child.wait() => {
            // What it said before it ended still counts.
            let _ = timeout(Duration::from_secs(1), &mut reading).await;
            false
        }
        () = stopped(&mut program.stop) => {
            conn.hang_up();
            let _ = timeout(program.patience, child.wait()).await;
            false
        }
        other = greet(link, &conn, program.greeting) => other,
    };
    // Only this child; nothing happens to one that has ended.
    let _ = child.kill().await;
    reading.abort();
    if other_protocol {
        link.phase.send_replace(Phase::Protocol);
    }
    conn.close();
    !other_protocol
}

/// Asks `core.info` and says whether work is paused. Returns only when the program is of no use: `true` for
/// another protocol, which `core.info` alone tells, `false` for silence or a refused pause word.
async fn greet(link: &Arc<Link>, conn: &Arc<Conn>, most: Duration) -> bool {
    let asked = async {
        let info = conn.request("core.info", json!({}), None).await?;
        let ours = info["protocol"] == 1;
        let told = ours
            && conn
                .request(link.pause_word(), json!({}), None)
                .await
                .is_ok();
        Ok((ours, told))
    };
    match timeout(most, asked).await {
        Ok(Ok((true, true))) => {
            link.up(conn);
            std::future::pending().await
        }
        Ok(
            Ok((false, _))
            | Err(Refused {
                retryable: false, ..
            }),
        ) => {
            eprintln!("aicore: the program speaks another protocol than 1");
            true
        }
        _ => {
            eprintln!("aicore: the program did not answer as it started");
            false
        }
    }
}

async fn write(mut stdin: ChildStdin, mut lines: mpsc::UnboundedReceiver<String>) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(line.as_bytes()).await.is_err() {
            return;
        }
    }
}

async fn complaints(stderr: impl AsyncRead + Unpin) {
    let mut lines = BufReader::new(stderr).split(b'\n');
    while let Ok(Some(line)) = lines.next_segment().await {
        eprintln!("aicore: {}", String::from_utf8_lossy(&line));
    }
}

async fn read(link: Arc<Link>, conn: Arc<Conn>, calls: Arc<Calls>, stdout: impl AsyncRead + Unpin) {
    let mut lines = BufReader::new(stdout).split(b'\n');
    while let Ok(Some(line)) = lines.next_segment().await {
        // A line that cannot be read is not shown: it may hold anything.
        match serde_json::from_slice::<Value>(&line) {
            Ok(frame) => take(&link, &conn, &calls, frame),
            Err(_) => eprintln!("aicore: a line that is not JSON"),
        }
    }
}

/// One line of the program: an event, a request of its own or the answer to one of ours.
fn take(link: &Link, conn: &Arc<Conn>, calls: &Arc<Calls>, mut frame: Value) {
    if let Some(name) = frame["event"].as_str().map(str::to_owned) {
        link.heard(&name, frame["body"].take());
        return;
    }
    if let Some(op) = frame["op"].as_str().map(str::to_owned) {
        calls.asked(conn, op, frame);
        return;
    }
    let Some(waiter) = frame["id"].as_str().and_then(|id| conn.waiter(id)) else {
        return;
    };
    let answer = answer(frame);
    if let (Some(agent), Ok(result)) = (&waiter.watched, &answer)
        && link.standings.watched(agent, result)
    {
        let _ = link.news.send(News::Standing(agent.clone()));
    }
    let _ = waiter.answer.send(answer);
}

fn answer(mut frame: Value) -> Result<Value, Refused> {
    let error = &frame["error"];
    if error.is_null() {
        return Ok(frame["result"].take());
    }
    Err(Refused::new(
        error["code"].as_str().unwrap_or("unknown"),
        error["message"].as_str().unwrap_or_default(),
        error["retryable"] == true,
    ))
}
