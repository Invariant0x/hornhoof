use super::{
    calls::{Calls, Tool},
    program::{Program, pause_after},
    standing::Standings,
    *,
};
use crate::storage::Store;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};
use tokio::time::timeout;

/// A new folder for one test, with a link to the stand-in program that it may start.
pub(crate) struct Stand {
    pub(crate) folder: PathBuf,
    pub(super) link: Arc<Link>,
    stop: watch::Sender<bool>,
    ups: mpsc::UnboundedReceiver<()>,
    patience: Duration,
    greeting: Duration,
}

pub(super) fn folder() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("hornhoof-aicore-{}-{next}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A tool that only says who called what.
fn told() -> Tool {
    Arc::new(|agent, name, _| Box::pin(async move { Ok(format!("{agent} did {name}")) }))
}

pub(super) async fn soon<T>(wait: impl Future<Output = T>) -> T {
    let soon = timeout(Duration::from_secs(20), wait).await;
    soon.expect("nothing came")
}

impl Stand {
    pub(crate) fn new() -> Self {
        let link = Arc::<Link>::default();
        let (up, ups) = mpsc::unbounded_channel();
        link.on_up(Arc::new(move || {
            let _ = up.send(());
        }));
        Self {
            folder: folder(),
            link,
            stop: watch::Sender::new(false),
            ups,
            patience: Duration::from_secs(20),
            greeting: Duration::from_secs(20),
        }
    }

    pub(super) fn store(&self) -> Store {
        Store::new(self.folder.join("data"), 1 << 20)
    }

    pub(crate) fn run(&self) {
        self.run_with(told());
    }

    pub(super) fn run_with(&self, tool: Tool) {
        let store = self.store();
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/aicore/stand_in.sh");
        self.link.run(Program {
            path: path.into(),
            data: self.folder.clone(),
            calls: Arc::new(Calls::new(store, tool)),
            stop: self.stop.subscribe(),
            patience: self.patience,
            greeting: self.greeting,
        });
    }

    pub(crate) async fn came_up(&mut self) {
        soon(self.ups.recv()).await;
    }

    pub(crate) async fn ask(&self, op: &str, body: Value) -> Result<Value, Refused> {
        soon(self.link.request(op, body, None)).await
    }

    /// The bodies of the events of one name.
    pub(super) fn events(&self, name: &'static str) -> mpsc::UnboundedReceiver<Value> {
        let (sender, events) = mpsc::unbounded_channel();
        let told = move |body: &Value| {
            let _ = sender.send(body.clone());
        };
        self.link.on_event(name, Arc::new(told));
        events
    }

    fn lines(&self, file: &str) -> usize {
        fs::read_to_string(self.folder.join(file)).map_or(0, |text| text.lines().count())
    }

    /// As the stop of the ship: returns when the link has let go.
    pub(super) async fn stop(&self) {
        self.stop.send_replace(true);
        soon(self.stop.closed()).await;
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[tokio::test]
async fn a_request_waits_for_the_program_and_gets_the_answer_of_its_id() {
    let stand = Stand::new();
    stand.run();
    // Asked before the program is up.
    let held = stand.ask("hold", json!({}));
    let released = async {
        let echoed = stand.ask("echo", json!({"n": 1})).await.unwrap();
        assert_eq!(echoed["body"], json!({"n": 1}));
        assert_eq!(
            (echoed["v"].clone(), echoed["op"].clone()),
            (json!(1), json!("echo"))
        );
        stand.ask("release", json!({})).await
    };
    let (first, second) = tokio::join!(held, released);
    assert_eq!(first, Ok(json!("first")));
    assert_eq!(second, Ok(json!("second")));
    let refused = stand.ask("refuse", json!({})).await;
    assert_eq!(refused, Err(Refused::new("busy", "later", true)));
}

#[tokio::test]
async fn without_a_program_nothing_waits() {
    let link = Link::default();
    let refused = link.request("core.info", json!({}), None).await;
    assert_eq!(refused.unwrap_err().code, "absent");
}

#[tokio::test]
async fn another_protocol_is_said_and_that_program_is_not_started_again() {
    let stand = Stand::new();
    fs::write(stand.folder.join("protocol"), "2\n").unwrap();
    stand.run();
    for _ in 0..2 {
        let refused = stand.ask("echo", json!({})).await.unwrap_err();
        assert_eq!(
            (refused.code.as_str(), refused.retryable),
            ("protocol", false)
        );
    }
    stand.stop().await;
    assert_eq!(stand.lines("starts"), 1);
}

#[tokio::test]
async fn a_refused_pause_word_is_no_other_protocol() {
    let mut stand = Stand::new();
    fs::write(stand.folder.join("refuses-pause"), "").unwrap();
    stand.run();
    let refused = stand.ask("echo", json!({})).await;
    assert_eq!(refused.unwrap_err().code, "away");
    fs::remove_file(stand.folder.join("refuses-pause")).unwrap();
    stand.came_up().await;
    stand.stop().await;
}

#[tokio::test]
async fn a_program_that_ends_fails_all_that_waits_and_is_started_again() {
    let mut stand = Stand::new();
    stand.run();
    stand.came_up().await;
    let (held, died) = tokio::join!(stand.ask("hold", json!({})), stand.ask("die", json!({})));
    for refused in [held.unwrap_err(), died.unwrap_err()] {
        assert_eq!((refused.code.as_str(), refused.retryable), ("away", true));
    }
    stand.came_up().await;
    assert!(stand.ask("echo", json!({})).await.is_ok());
    assert_eq!(stand.lines("starts"), 2);
}

#[tokio::test]
async fn a_program_that_does_not_answer_as_it_starts_is_ended() {
    let mut stand = Stand::new();
    stand.greeting = Duration::from_millis(200);
    fs::write(stand.folder.join("silent"), "").unwrap();
    stand.run();
    // It ends twice at once and then there is a pause.
    let refused = stand.ask("echo", json!({})).await;
    assert_eq!(refused.unwrap_err().code, "away");
    assert!(stand.lines("starts") >= 1);
    fs::remove_file(stand.folder.join("silent")).unwrap();
    stand.came_up().await;
    stand.stop().await;
}

#[test]
fn the_pause_grows_while_it_keeps_ending_and_stops_at_half_a_minute() {
    let pauses: Vec<u64> = (0..9).map(|quick| pause_after(quick).as_secs()).collect();
    assert_eq!(pauses, [0, 0, 1, 2, 4, 8, 16, 30, 30]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn events_come_in_order_and_a_slow_listener_does_not_stop_the_reading() {
    let stand = Stand::new();
    let (open, gate) = std::sync::mpsc::channel::<()>();
    let (gate, events) = (Mutex::new(gate), Mutex::new(Vec::new()));
    let (done, mut all) = mpsc::unbounded_channel();
    stand.link.on_event(
        "delivery.written",
        Arc::new(move |body| {
            if body["n"] == 1 {
                // A worker held without a word may be the one the reading waits for.
                let _ = tokio::task::block_in_place(|| lock(&gate).recv());
            }
            let mut events = lock(&events);
            events.push(body["n"].clone());
            if events.len() == 3 {
                let _ = done.send(events.clone());
            }
        }),
    );
    let line = |n| format!(r#"{{"v":1,"event":"delivery.written","body":{{"n":{n}}}}}"#);
    let frames = [line(1), line(2), line(3)].join("\n") + "\n";
    fs::write(stand.folder.join("frames"), frames).unwrap();
    stand.run();
    assert!(stand.ask("emit", json!({"file": "frames"})).await.is_ok());
    assert!(stand.ask("echo", json!({})).await.is_ok());
    open.send(()).unwrap();
    assert_eq!(soon(all.recv()).await.unwrap(), [1, 2, 3].map(Value::from));
}

#[tokio::test]
async fn every_agent_is_watched_after_each_start_and_what_stood_goes_with_the_program() {
    let mut stand = Stand::new();
    fs::write(stand.folder.join("agents"), "[\"mira\"]\n").unwrap();
    let (moved, mut moves) = mpsc::unbounded_channel();
    lock(&stand.link.moved).push(Arc::new(move |agent: &str| {
        let _ = moved.send(agent.to_owned());
    }));
    stand.run();
    let state = |stand: &Stand| stand.link.standings.get("mira").map(|s| s.state);
    for _ in 0..2 {
        stand.came_up().await;
        assert_eq!(soon(moves.recv()).await.unwrap(), "mira");
        assert_eq!(state(&stand), Some("ready".into()));
        let _ = stand.ask("die", json!({})).await;
        assert_eq!(soon(moves.recv()).await.unwrap(), "mira");
    }
}

#[tokio::test]
async fn the_pause_of_the_company_is_told_at_each_start_and_at_each_change() {
    static PAUSED: AtomicBool = AtomicBool::new(true);
    let mut stand = Stand::new();
    Arc::get_mut(&mut stand.link).unwrap().paused = || PAUSED.load(Ordering::Relaxed);
    let told = |stand: &Stand| fs::read_to_string(stand.folder.join("pauses")).unwrap();
    stand.run();
    stand.came_up().await;
    assert_eq!(told(&stand), "core.pause\n");
    PAUSED.store(false, Ordering::Relaxed);
    soon(stand.link.pass_pause_on()).await;
    assert_eq!(told(&stand), "core.pause\ncore.resume\n");
    let _ = stand.ask("die", json!({})).await;
    stand.came_up().await;
    assert_eq!(told(&stand), "core.pause\ncore.resume\ncore.resume\n");
}

#[tokio::test]
async fn an_event_of_the_present_watch_moves_the_standing() {
    let mut stand = Stand::new();
    stand.run();
    stand.came_up().await;
    let follow = stand
        .link
        .request("terminal.watch", watched("ivy"), Some("ivy".into()));
    soon(follow).await.unwrap();
    let update = |watch: &str, state: &str| json!({"v":1,"event":"terminal.update","body":{"watch_id":watch,"agent_id":"ivy","state":state}});
    let frames = format!(
        "{}\n{}\n",
        update("watch-ivy", "blocked"),
        update("an-older-one", "ready")
    );
    fs::write(stand.folder.join("frames"), frames).unwrap();
    let mut updates = stand.events("terminal.update");
    stand.ask("emit", json!({"file": "frames"})).await.unwrap();
    soon(updates.recv()).await;
    soon(updates.recv()).await;
    assert_eq!(stand.link.standings.get("ivy").unwrap().state, "blocked");
}

#[tokio::test]
async fn a_listener_that_registers_another_or_panics_stops_nobody_and_each_is_told_once() {
    let mut stand = Stand::new();
    let count = Arc::new(AtomicU64::new(0));
    let (link, inner) = (Arc::downgrade(&stand.link), count.clone());
    let once = std::sync::Once::new();
    stand.link.on_up(Arc::new(move || {
        once.call_once(|| {
            let (link, inner) = (link.upgrade().unwrap(), inner.clone());
            link.on_up(Arc::new(move || {
                inner.fetch_add(1, Ordering::SeqCst);
            }));
        });
        panic!("a listener of a test");
    }));
    let mut events = stand.events("ping");
    stand
        .link
        .on_event("pong", Arc::new(|_| panic!("a listener of a test")));
    let frames =
        "{\"v\":1,\"event\":\"pong\",\"body\":{}}\n{\"v\":1,\"event\":\"ping\",\"body\":{}}\n";
    fs::write(stand.folder.join("frames"), frames).unwrap();
    // Registered after the two above: told at each start all the same.
    let (late, mut lates) = mpsc::unbounded_channel();
    stand.link.on_up(Arc::new(move || {
        let _ = late.send(());
    }));
    stand.run();
    stand.came_up().await;
    soon(lates.recv()).await;
    assert_eq!(count.load(Ordering::SeqCst), 1);
    stand.ask("emit", json!({"file": "frames"})).await.unwrap();
    soon(events.recv()).await;
}

#[test]
fn since_is_of_the_state_and_the_reason_alone() {
    let standings = Standings::default();
    let frame = |state: &str, session: &str| json!({"watch_id":"w","agent_id":"ivy","state":state,"reason":null,"session_id":session});
    assert!(standings.watched("ivy", &frame("ready", "p1")));
    let first = standings.get("ivy").unwrap().since;
    std::thread::sleep(Duration::from_millis(5));
    assert!(standings.updated(&frame("ready", "p1")).is_none());
    assert!(standings.updated(&frame("ready", "p2")).is_some());
    assert_eq!(standings.get("ivy").unwrap().since, first);
    assert!(standings.updated(&frame("blocked", "p2")).is_some());
    assert!(standings.get("ivy").unwrap().since > first);
}

#[tokio::test]
async fn the_program_gets_its_folder_and_only_the_named_variables() {
    let mut stand = Stand::new();
    stand.run();
    stand.came_up().await;
    let env = fs::read_to_string(stand.folder.join("env")).unwrap();
    assert!(env.lines().any(|line| line.starts_with("PATH=")));
    // Cargo gives the tests a variable of its own.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    assert!(!env.contains("CARGO") && !env.contains("HOME="), "{env}");
}

#[tokio::test]
async fn a_stop_closes_stdin_and_waits_for_the_end() {
    let mut stand = Stand::new();
    stand.run();
    stand.came_up().await;
    stand.stop().await;
    assert_eq!(stand.lines("ended"), 1);
    assert_eq!(stand.lines("starts"), 1);
    let refused = stand.ask("echo", json!({})).await;
    assert_eq!(refused.unwrap_err().code, "away");
}

#[tokio::test]
async fn a_program_that_does_not_end_is_killed_when_the_patience_is_over() {
    let mut stand = Stand::new();
    stand.patience = Duration::from_millis(100);
    stand.run();
    stand.came_up().await;
    stand.ask("deaf", json!({})).await.unwrap();
    stand.stop().await;
    assert_eq!(stand.lines("ended"), 0);
}

/// The road of one agent whose core is at another computer.
fn far(_: Option<&str>, op: &str, body: &Value) -> Option<Said> {
    let answer = json!({ "op": op, "watch_id": "w1", "state": "ready" });
    (body["agent_id"] == "far").then(|| Box::pin(async move { Ok(answer) }) as Said)
}

#[tokio::test]
async fn an_agent_of_another_computer_is_asked_and_followed_as_one_here() {
    let link = Link::default();
    let _ = link.road.set(far);
    let asked = link.request("terminal.input", json!({ "agent_id": "far" }), None);
    assert_eq!(asked.await.unwrap()["op"], "terminal.input");
    // Any other goes to the core here, and there is none.
    let here = link.request("terminal.input", json!({ "agent_id": "mira" }), None);
    assert_eq!(here.await.unwrap_err().code, "absent");
    // How it stands is kept by the same watch and moved by what its computer tells.
    let watch = link.request("terminal.watch", watched("far"), Some("far".into()));
    watch.await.unwrap();
    assert_eq!(link.standings.get("far").unwrap().state, "ready");
    let news = json!({ "agent_id": "far", "watch_id": "w1", "state": "busy" });
    link.heard("terminal.update", news);
    assert_eq!(link.standings.get("far").unwrap().state, "busy");
}
