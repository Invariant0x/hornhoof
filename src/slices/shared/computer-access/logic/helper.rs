//! The helper of this computer. `app-server access serve` (`owner_cli.rs`) carries its lines here over a port
//! of this container only. On a joined computer they go on to the ship, and the ship's come back (`carry`).
use super::{HERE, Hub, hub, joined};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::{Instant, sleep, timeout},
};

/// Where `serve` finds the server: `<address> <key>`, readable by the server's own user only.
pub const ADDRESS: &str = "serve";
/// The connection that counts: a newer one, or a ship that started anew, ends the older.
static CURRENT: AtomicU64 = AtomicU64::new(0);
/// Whether a helper is connected.
static CONNECTED: AtomicBool = AtomicBool::new(false);

pub fn start() {
    tokio::spawn(async {
        let hub = hub();
        loop {
            sleep(Duration::from_secs(5)).await;
            hub.sweep();
        }
    });
    tokio::spawn(async {
        if let Err(e) = serve().await {
            eprintln!("computer access: the helper cannot connect: {e}");
        }
    });
}

async fn serve() -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let key = super::hub::id();
    let own = super::super::resources().dir("own")?;
    let said = format!("{} {key}", listener.local_addr()?);
    own.write(ADDRESS, said.as_bytes(), 0o600)?;
    loop {
        let (socket, _) = listener.accept().await?;
        tokio::spawn(one(hub(), socket, key.clone()));
    }
}

async fn one(hub: Arc<Hub>, socket: TcpStream, key: String) {
    let (read, mut write) = socket.into_split();
    let mut lines = BufReader::new(read).lines();
    let first = timeout(Duration::from_secs(10), lines.next_line()).await;
    if !matches!(first, Ok(Ok(Some(said))) if said == key) {
        return;
    }
    let me = CURRENT.fetch_add(1, Ordering::SeqCst) + 1;
    hub.lost(HERE);
    CONNECTED.store(true, Ordering::SeqCst);
    let current = move || CURRENT.load(Ordering::SeqCst) == me;
    let writer = hub.clone();
    let writing = tokio::spawn(async move {
        let mut alive = Instant::now();
        while current() {
            let mut next = writer.next(HERE);
            if next.is_none() && alive.elapsed() >= Duration::from_secs(10) {
                next = Some(json!({ "t": "alive" }));
                alive = Instant::now();
            }
            let Some(line) = next else {
                sleep(Duration::from_millis(50)).await;
                continue;
            };
            let line = format!("{line}\n");
            if write.write_all(line.as_bytes()).await.is_err() {
                return;
            }
        }
    });
    while current() && !writing.is_finished() {
        let Ok(Ok(Some(line))) = timeout(super::hub::SILENT, lines.next_line()).await else {
            break;
        };
        if let Ok(line) = serde_json::from_str::<Value>(&line) {
            from_helper(&hub, line);
        }
    }
    writing.abort();
    if current() {
        CONNECTED.store(false, Ordering::SeqCst);
        hub.lost(HERE);
    }
}

fn from_helper(hub: &Hub, line: Value) {
    if !joined() {
        hub.heard(HERE, &line);
        return;
    }
    match line["t"].as_str() {
        Some("hello") => hub.came(),
        // The person turned it off here: this computer is no longer wanted.
        Some("off") => hub.told_to_ask(None),
        _ => {}
    }
    hub.up(line);
}

/// `carry` of the operations, on the ship for a joined computer and on that computer for the ship.
pub fn carry(hub: &Hub, input: &Value) -> Value {
    if let Some(machine) = input["machine"].as_str() {
        let mut said = hub.carry(machine, input, |line| hub.heard(machine, line)).0;
        said["busy"] = hub.expects(machine).into();
        return said;
    }
    let (mut said, anew) = hub.carry(super::hub::SHIP, input, |line| {
        if line["t"] == "ask" {
            hub.told_to_ask(line["lang"].as_str());
            return;
        }
        if line["t"] == "off" {
            hub.told_to_ask(None);
        }
        if CONNECTED.load(Ordering::SeqCst) {
            hub.down(line.clone());
        } else if line["t"] == "run" {
            // Never kept for a helper that is not here.
            let error = "the helper of the computer is not connected";
            hub.up(json!({ "t": "done", "id": line["id"], "error": error }));
        }
    });
    said["busy"] = CONNECTED.load(Ordering::SeqCst).into();
    // The ship started anew: the helper ends what it runs when its connection ends.
    if anew {
        CURRENT.fetch_add(1, Ordering::SeqCst);
        CONNECTED.store(false, Ordering::SeqCst);
    }
    said
}
