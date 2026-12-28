//! A turn the core's program runs: the mailbox against a stand-in for the program and for providers.

use super::core_turn::{self, Core};
use super::off_tab_tests::{TestFixture, run_tick, silent_runner};
use super::off_tab_worker;
use super::tests::binding_a;
use super::*;
use app_platform::aicore::Aicore;
use axum::{body::Bytes, http::Method as Asked, http::Uri};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct Program {
    turns: HashMap<String, Value>,
    log: Vec<(String, Value)>,
    /// The next answer to a new turn is lost on the way, and the turn with it.
    loses_one: bool,
    /// The next new turn is taken and only the answer is lost.
    loses_answer: bool,
    /// The program's own no to a new turn.
    refuses_turn: bool,
    /// Of the last change of any turn.
    n: u64,
}

struct Ship {
    fx: TestFixture,
    program: Arc<Mutex<Program>>,
    providers: Arc<Mutex<Vec<(String, Value)>>>,
    folder: std::path::PathBuf,
    /// Up to where the loop has heard.
    after: tokio::sync::Mutex<core_turn::Looks>,
    /// The program of the computer `m1`, what was asked of its providers, and whether it answers.
    computer: Arc<Mutex<Program>>,
    there: Arc<Mutex<Vec<Value>>>,
    away: Arc<std::sync::atomic::AtomicBool>,
    /// The ship no longer has the computer; and, while set, a request to it does not come back.
    removed: Arc<std::sync::atomic::AtomicBool>,
    stuck: Arc<std::sync::atomic::AtomicBool>,
    /// While set, the computer's providers is not heard from, though its program is.
    deaf: Arc<std::sync::atomic::AtomicBool>,
    /// What `declare` refuses with, while it does.
    refuses: Arc<Mutex<Option<Value>>>,
}

impl Drop for Ship {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Program {
    fn asked_for_news(&self) -> usize {
        let asked = self.log.iter();
        asked.filter(|(r, _)| r == "GET /v1/events").count()
    }
}

/// A change of a turn takes the next `n`, as in the program.
fn keep(program: &mut Program, id: &str, mut turn: Value) -> Value {
    program.n += 1;
    turn["n"] = json!(program.n);
    program.turns.insert(id.to_owned(), turn.clone());
    turn
}

fn set(program: &mut Program, id: &str, state: &str) -> (StatusCode, Value) {
    let turn = keep(program, id, json!({ "state": state }));
    (StatusCode::OK, turn)
}

fn answered(
    program: &Mutex<Program>,
    method: &Asked,
    uri: &Uri,
    sent: Value,
) -> (StatusCode, Value) {
    let mut program = program.lock().unwrap();
    let path: Vec<&str> = uri.path().split('/').skip(2).collect();
    program.log.push((format!("{method} {}", uri.path()), sent));
    match (method.as_str(), path.as_slice()) {
        ("PUT", ["turns", _]) if std::mem::take(&mut program.loses_one) => {
            (StatusCode::INTERNAL_SERVER_ERROR, Value::Null)
        }
        ("PUT", ["turns", id]) if std::mem::take(&mut program.loses_answer) => {
            set(&mut program, id, "asked");
            (StatusCode::INTERNAL_SERVER_ERROR, Value::Null)
        }
        ("PUT", ["turns", _]) if program.refuses_turn => (
            StatusCode::CONFLICT,
            json!({ "refused": "unsupported", "why": "no" }),
        ),
        ("PUT", ["turns", id]) => set(&mut program, id, "asked"),
        ("POST", ["turns", id, "again"]) => set(&mut program, id, "asked"),
        ("POST", ["turns", id, "stop"]) => set(&mut program, id, "stopped"),
        ("GET", ["turns", id]) => match program.turns.get(*id) {
            Some(turn) => (StatusCode::OK, turn.clone()),
            None => (StatusCode::NOT_FOUND, Value::Null),
        },
        _ => (StatusCode::OK, json!({})),
    }
}

fn after_of(uri: &Uri) -> u64 {
    let after = uri.query().and_then(|q| q.split(['=', '&']).nth(1));
    after.and_then(|n| n.parse().ok()).unwrap_or_default()
}

/// As the program: a request that may wait is held until something is new.
async fn held(program: &Mutex<Program>, uri: &Uri) {
    let at_once = uri.query().is_some_and(|q| q.ends_with("wait=0"));
    while !at_once && program.lock().unwrap().n <= after_of(uri) {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

/// The same for the computer's program, asked from a thread of its own; not for so long as to hold up a test.
fn held_here(program: &Mutex<Program>, uri: &Uri) {
    let at_once = uri.query().is_some_and(|q| q.ends_with("wait=0"));
    for _ in 0..40 {
        if at_once || program.lock().unwrap().n > after_of(uri) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn events(program: &Mutex<Program>, uri: &Uri) -> Value {
    let mut program = program.lock().unwrap();
    program.log.push(("GET /v1/events".to_owned(), Value::Null));
    let after = after_of(uri);
    let changed = |(_, turn): &(&String, &Value)| turn["n"].as_u64() > Some(after);
    let turns = program.turns.iter().filter(changed);
    let turns: Vec<Value> = turns
        .map(|(id, turn)| json!({ "n": turn["n"], "turn": id, "state": turn["state"] }))
        .collect();
    json!({ "n": program.n, "turns": turns })
}

impl Ship {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        // Short enough for a socket's path.
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let folder = std::env::temp_dir().join(format!("ib{n}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = Arc::new(Mutex::new(Program::default()));
        let kept = program.clone();
        let socket = tokio::net::UnixListener::bind(folder.join("socket")).unwrap();
        let app = Router::new().fallback(move |method: Asked, uri: Uri, sent: Bytes| {
            let kept = kept.clone();
            async move {
                let sent = serde_json::from_slice(&sent).unwrap_or_default();
                let (status, said) = match uri.path() {
                    "/v1/events" => {
                        held(&kept, &uri).await;
                        (StatusCode::OK, events(&kept, &uri))
                    }
                    _ => answered(&kept, &method, &uri, sent),
                };
                (status, said.to_string())
            }
        });
        tokio::spawn(async move { axum::serve(socket, app).await });

        let computer = Arc::new(Mutex::new(Program::default()));
        let there = Arc::new(Mutex::new(Vec::new()));
        let away = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (other, asked_there, gone) = (computer.clone(), there.clone(), away.clone());
        let deaf = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let lost = deaf.clone();
        let removed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stuck = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (out, held) = (removed.clone(), stuck.clone());
        let mut fx = TestFixture::new(tag);
        let subscription = json!({ "id": "sub-1", "profileId": "prof-1", "provider": "Claude" });
        fx.set_crew(Vec::new(), vec![subscription]);
        let providers = Arc::new(Mutex::new(Vec::new()));
        let asked = providers.clone();
        let refuses: Arc<Mutex<Option<Value>>> = Arc::default();
        let refused = refuses.clone();
        fx.state.core = Core {
            kinds: &["Claude"],
            program: Aicore::new("/nonexistent".into(), folder.clone())
                .ok()
                .map(Arc::new),
            machines: Arc::new(move |_, _, input| {
                if input["known"] == true {
                    return Some(json!({ "known": !out.load(Ordering::SeqCst) }));
                }
                while held.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                if gone.load(Ordering::SeqCst) || out.load(Ordering::SeqCst) {
                    return Some(Value::Null);
                }
                let request = &input["request"];
                if request.is_null() {
                    if input.get("turn_ended").is_some() && lost.load(Ordering::SeqCst) {
                        return Some(Value::Null);
                    }
                    asked_there.lock().unwrap().push(input.clone());
                    return Some(match input.get("declare") {
                        Some(_) => {
                            let message = input["declare"]["message"].clone();
                            json!({ "declared": { "console": "claude_code" }, "message": message })
                        }
                        None => json!({ "text": input["turn_ended"]["text"] }),
                    });
                }
                let method = request["method"].as_str()?.parse().ok()?;
                let uri: Uri = format!("/v1/{}", request["path"].as_str()?).parse().ok()?;
                let sent = request["body"].clone();
                let (status, said) = match uri.path() {
                    "/v1/events" => {
                        held_here(&other, &uri);
                        (StatusCode::OK, events(&other, &uri))
                    }
                    _ => answered(&other, &method, &uri, sent),
                };
                Some(json!({ "status": status.as_u16(), "body": said }))
            }),
            providers: Arc::new(move |name, _, input| {
                asked.lock().unwrap().push((name.to_owned(), input.clone()));
                Some(match name {
                    "declare" => refused.lock().unwrap().clone().map_or_else(
                        || json!({ "declared": { "console": "claude_code" }, "opening": "o", "message": input["message"] }),
                        |refused| json!({ "refused": refused }),
                    ),
                    _ if input["text"] == "Lost" => json!({ "text": "Lost", "refused": "unsafe_path" }),
                    _ => json!({ "text": input["text"], "said": input["said"] }),
                })
            }),
        };
        Self {
            fx,
            program,
            providers,
            folder,
            after: Default::default(),
            computer,
            there,
            away,
            deaf,
            removed,
            stuck,
            refuses,
        }
    }

    /// Up to where each program has been heard.
    async fn heard(&self) -> Vec<Option<u64>> {
        let looks = self.after.lock().await;
        let mut heard = Vec::new();
        for slot in looks.values() {
            heard.push(*slot.lock().await);
        }
        heard
    }

    /// One look of the loop.
    async fn look(&self) {
        let mut looks = self.after.lock().await;
        for begun in core_turn::round(&self.fx.state, &mut looks).await.1 {
            begun.await.unwrap();
        }
    }

    fn restart(&mut self) {
        self.fx.advance(1);
        self.fx.restart();
        self.after = Default::default();
    }

    async fn tick(&self) {
        run_tick(&self.fx, silent_runner(binding_a())).await;
    }

    /// What was sent to the program under `request`, in order.
    fn sent(&self, request: &str) -> Vec<(String, Value)> {
        let program = self.program.lock().unwrap();
        let of = program.log.iter().filter(|(r, _)| r.starts_with(request));
        of.cloned().collect()
    }

    /// The turns handed over: id and body.
    fn handed(&self) -> Vec<(String, Value)> {
        let puts = self.sent("PUT /v1/turns/");
        let id = |request: &str| request.rsplit('/').next().unwrap().to_owned();
        puts.into_iter().map(|(r, body)| (id(&r), body)).collect()
    }

    /// The program says `turn` of the last turn handed over, and the loop looks.
    async fn says(&self, turn: Value) {
        let id = self.handed().pop().unwrap().0;
        keep(&mut self.program.lock().unwrap(), &id, turn);
        self.look().await;
    }

    /// A letter handed over: its id in the box.
    async fn out(&self, text: &str) -> String {
        let letter = self.fx.send_plain("mira", "r1", text, binding_a()).await;
        self.tick().await;
        letter
    }

    async fn stands(&self, letter: &str) -> (Value, Value) {
        let letter = self.fx.letter("mira", letter).await;
        (letter["deliveryState"].clone(), letter["errorCode"].clone())
    }

    fn told(&self) -> Vec<String> {
        let providers = self.providers.lock().unwrap();
        providers.iter().map(|(name, _)| name.clone()).collect()
    }
}

#[tokio::test]
async fn a_letter_goes_to_the_program_and_its_answer_confirms_it() {
    let ship = Ship::new("core-answer");
    let letter = ship.fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    ship.tick().await;
    let (_, turn) = ship.handed().remove(0);
    assert_eq!(turn["agent"], "mira");
    assert_eq!(turn["talk"], "talk");
    assert_eq!(turn["opening"], "o");
    assert!(turn["message"].as_str().unwrap().contains("Hello"));
    assert_eq!(ship.sent("PUT /v1/agents/mira").len(), 1);
    // The seat is held: nothing else is handed over while the turn is out.
    ship.fx.send_plain("mira", "r2", "More", binding_a()).await;
    ship.tick().await;
    assert_eq!(ship.handed().len(), 1);
    ship.says(json!({ "state": "answered", "text": "Done" }))
        .await;
    assert_eq!(ship.stands(&letter).await.0, "completed");
    assert_eq!(ship.told(), ["declare", "turn_ended"]);
    ship.look().await;
    assert_eq!(ship.told().len(), 2);
    ship.tick().await;
    assert_eq!(ship.handed().len(), 2);
}

#[tokio::test]
async fn a_turn_whose_work_did_not_reach_the_ship_is_not_an_answered_letter() {
    let ship = Ship::new("core-lost-work");
    let letter = ship.fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    ship.tick().await;
    ship.says(json!({ "state": "answered", "text": "Lost" }))
        .await;
    let gone = (json!("abandoned"), json!("unsafe_path"));
    assert_eq!(ship.stands(&letter).await, gone);
}

#[tokio::test]
async fn a_limit_waits_and_a_cut_turn_goes_again_under_the_same_id() {
    let ship = Ship::new("core-again");
    let letter = ship.fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    ship.tick().await;
    ship.says(json!({ "state": "failed", "why": "limit", "tries": 5 }))
        .await;
    let waits = (json!("pending"), json!("limit"));
    assert_eq!(ship.stands(&letter).await, waits);
    ship.look().await;
    assert!(ship.sent("POST").is_empty());
    ship.fx.advance(RETRY_MS);
    ship.look().await;
    let again = ship.sent("POST");
    assert_eq!((again.len(), &again[0].1), (1, &json!({})));

    ship.says(json!({ "state": "cut", "tries": 2 })).await;
    ship.look().await;
    assert_eq!(ship.sent("POST")[1].1, json!({ "note": CUT_NOTE }));
    assert_eq!(ship.stands(&letter).await.0, "claimed");
    ship.says(json!({ "state": "cut", "tries": 3 })).await;
    assert_eq!(ship.stands(&letter).await.0, "abandoned");
    assert_eq!(ship.handed().len(), 1);
}

#[tokio::test]
async fn what_the_provider_said_of_a_failed_turn_stands_at_the_letter() {
    // Giving a letter up reads the catalog.
    super::super::ensure_catalog();
    let ship = Ship::new("core-said");
    let letter = ship.fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    ship.tick().await;
    let words = "Your current subscription does not have access to Kimi Code right now.";
    let failed =
        |tries| json!({ "state": "failed", "why": "model", "said": words, "tries": tries });
    ship.says(failed(1)).await;
    assert_eq!(ship.fx.letter("mira", &letter).await["errorSaid"], words);
    // Given up after its tries, the letter keeps them. It goes again when its time has come.
    ship.fx.advance(60_000);
    ship.look().await;
    ship.says(failed(3)).await;
    let kept = ship.fx.letter("mira", &letter).await;
    assert_eq!(kept["deliveryState"], "abandoned");
    assert_eq!(kept["errorSaid"], words);
}

#[tokio::test]
async fn an_unknown_end_is_closed_and_never_asked_again() {
    let ship = Ship::new("core-unknown");
    let letter = ship.fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    ship.tick().await;
    ship.says(json!({ "state": "unknown" })).await;
    let closed = (json!("abandoned"), json!("outcome_unknown"));
    assert_eq!(ship.stands(&letter).await, closed);
    ship.tick().await;
    assert_eq!(ship.handed().len(), 1);
}

#[tokio::test]
async fn a_stopped_turn_goes_as_a_new_one_that_says_it_was_cut_off() {
    let ship = Ship::new("core-stopped");
    let letter = ship.fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    ship.tick().await;
    ship.says(json!({ "state": "stopped" })).await;
    assert_eq!(ship.stands(&letter).await.0, "pending");
    ship.tick().await;
    let handed = ship.handed();
    assert_ne!(handed[0].0, handed[1].0);
    assert!(handed[1].1["message"].as_str().unwrap().contains(CUT_NOTE));
}

#[tokio::test]
async fn an_open_turn_outlives_the_server_and_one_never_taken_is_handed_again() {
    let mut ship = Ship::new("core-restart");
    let letter = ship.fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    ship.tick().await;
    ship.restart();
    ship.tick().await;
    ship.look().await;
    assert_eq!(ship.handed().len(), 1);
    // The turn that goes on is declared again.
    assert_eq!(ship.told(), ["declare", "declare"]);
    assert_eq!(ship.stands(&letter).await.0, "claimed");

    ship.says(json!({ "state": "answered", "text": "Done" }))
        .await;
    ship.program.lock().unwrap().loses_one = true;
    ship.fx.send_plain("mira", "r2", "More", binding_a()).await;
    ship.tick().await;
    let lost = ship.handed()[1].0.clone();
    ship.program.lock().unwrap().turns.remove(&lost);
    ship.look().await;
    ship.tick().await;
    let handed = ship.handed();
    assert_eq!(handed.len(), 3);
    assert_ne!(handed[2].0, lost);
    assert!(!handed[2].1["message"].as_str().unwrap().contains(CUT_NOTE));
}

#[tokio::test]
async fn what_the_program_tells_again_after_a_restart_gives_one_answer_and_one_account() {
    let mut ship = Ship::new("core-replay");
    let letter = ship.out("Hello").await;
    let first = ship.handed()[0].0.clone();
    let done = json!({ "state": "answered", "text": "Done" });
    keep(&mut ship.program.lock().unwrap(), &first, done);
    let listen = |state: InboxState| {
        tokio::spawn(core_turn::run(state, std::time::Duration::from_millis(10)))
    };
    let listening = listen(ship.fx.state.clone());
    while ship.stands(&letter).await.0 != "completed" {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    listening.abort();
    ship.fx.restart();
    ship.fx.send_plain("mira", "r2", "More", binding_a()).await;
    ship.tick().await;
    let listening = listen(ship.fx.state.clone());
    while ship.sent("GET /v1/events").len() < 6 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    listening.abort();
    let ended = ship.told().into_iter().filter(|name| name == "turn_ended");
    assert_eq!(ended.count(), 1);
    // Only what changed is read again: the new turn once, not at every look.
    let second = format!("GET /v1/turns/{}", ship.handed()[1].0);
    assert_eq!(ship.sent(&second).len(), 1);
    assert_eq!(
        ship.fx.letter("mira", &letter).await["responseText"],
        "Done"
    );
}

/// The ticks here are a minute apart: what happens in seconds was told, not found by a tick.
const RARELY: std::time::Duration = std::time::Duration::from_secs(60);

async fn until(what: &str, mut done: impl AsyncFnMut() -> bool) {
    let wait = async {
        while !done().await {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    let waited = tokio::time::timeout(std::time::Duration::from_secs(10), wait).await;
    assert!(waited.is_ok(), "{what}");
}

#[tokio::test]
async fn an_answer_is_written_before_the_next_tick() {
    let ship = Ship::new("core-news");
    let letter = ship.out("Hello").await;
    let listening = tokio::spawn(core_turn::run(ship.fx.state.clone(), RARELY));
    // The first look has asked and the next request waits for news.
    until("not listening", async || {
        ship.sent("GET /v1/events").len() >= 2
    })
    .await;
    let turn = ship.handed()[0].0.clone();
    let done = json!({ "state": "answered", "text": "Done" });
    keep(&mut ship.program.lock().unwrap(), &turn, done);
    until("the answer waits for a tick", async || {
        ship.stands(&letter).await.0 == "completed"
    })
    .await;
    listening.abort();
}

#[tokio::test]
async fn a_letter_is_taken_before_the_next_tick() {
    let ship = Ship::new("core-arrived");
    let state = ship.fx.state.clone();
    let runner = silent_runner(binding_a());
    let delivering = tokio::spawn(off_tab_worker::run(state, runner, RARELY));
    // Its first tick is over, with nothing to take.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    ship.fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    until("the letter waits for a tick", async || {
        !ship.handed().is_empty()
    })
    .await;
    delivering.abort();
}

#[tokio::test]
async fn the_next_letter_is_taken_when_the_turn_before_it_ends() {
    let ship = Ship::new("core-queue");
    let state = ship.fx.state.clone();
    ship.out("First").await;
    ship.fx
        .send_plain("mira", "r2", "Second", binding_a())
        .await;
    let runner = silent_runner(binding_a());
    let delivering = tokio::spawn(off_tab_worker::run(state.clone(), runner, RARELY));
    let listening = tokio::spawn(core_turn::run(state, RARELY));
    // Both first ticks are over, with the agent busy.
    until("not listening", async || {
        ship.sent("GET /v1/events").len() >= 2
    })
    .await;
    assert_eq!(ship.handed().len(), 1);
    let turn = ship.handed()[0].0.clone();
    let done = json!({ "state": "answered", "text": "Done" });
    keep(&mut ship.program.lock().unwrap(), &turn, done);
    until("the next letter waits for a tick", async || {
        ship.handed().len() == 2
    })
    .await;
    delivering.abort();
    listening.abort();
}

#[tokio::test]
async fn a_pause_over_a_turn_whose_taking_was_not_heard_stops_it_and_pays_for_it_once() {
    let ship = Ship::new("core-unheard");
    ship.program.lock().unwrap().loses_answer = true;
    let letter = ship.out("Hello").await;
    ship.fx.exclude(true);
    ship.look().await;
    assert_eq!(ship.sent("POST").len(), 1);
    assert!(ship.sent("POST")[0].0.ends_with("/stop"));
    assert_eq!(ship.handed().len(), 1);
    ship.fx.exclude(false);
    assert_eq!(ship.stands(&letter).await.0, "claimed");
}

#[tokio::test]
async fn a_letter_waits_for_a_sign_in_however_many_times_it_was_asked() {
    let ship = Ship::new("core-signin");
    let letter = ship.out("Hello").await;
    ship.says(json!({ "state": "failed", "why": "sign_in", "tries": 7 }))
        .await;
    let waits = (json!("pending"), json!("owner_action_login"));
    assert_eq!(ship.stands(&letter).await, waits);
    let page = ship.fx.page("mira", "").await;
    assert_eq!(page["waitingReasonCode"], "owner_action_login");
    // Its time has come and the letter goes on.
    ship.fx.advance(300_000);
    ship.look().await;
    assert_eq!(ship.stands(&letter).await.0, "claimed");
    let page = ship.fx.page("mira", "").await;
    assert!(page.get("waitingReasonCode").is_none());
}

#[tokio::test]
async fn words_that_cannot_be_shown_end_the_letter_and_send_nothing_again() {
    for (tag, words) in [("core-empty", ""), ("core-long", "x")] {
        let ship = Ship::new(tag);
        let letter = ship.out("Hello").await;
        let words = words.repeat(app_platform::TEXT_BYTES + 1);
        ship.says(json!({ "state": "answered", "text": words }))
            .await;
        assert_eq!(ship.stands(&letter).await.0, "abandoned", "{tag}");
        ship.tick().await;
        assert_eq!(ship.handed().len(), 1, "{tag}");
    }
}

#[tokio::test]
async fn a_turn_the_program_lost_while_the_server_was_down_does_not_hold_its_place_for_ever() {
    let mut ship = Ship::new("core-lost");
    let letter = ship.out("Hello").await;
    ship.restart();
    ship.program.lock().unwrap().turns.clear();
    ship.look().await;
    let closed = (json!("abandoned"), json!("outcome_unknown"));
    assert_eq!(ship.stands(&letter).await, closed);
}

/// The crew with "mira" on `sub-2`, a subscription of `kind`.
fn moved(ship: &mut Ship, kind: &str) {
    let member = json!({ "id": "mira", "subscriptionId": "sub-2" });
    let subscription = |id: &str, profile: &str, kind: &str| json!({ "id": id, "profileId": profile, "provider": kind });
    let subscriptions = vec![
        subscription("sub-1", "prof-1", "Claude"),
        subscription("sub-2", "prof-2", kind),
    ];
    ship.fx.set_crew(vec![member], subscriptions);
}

#[tokio::test]
async fn a_moved_agent_does_not_wait_out_the_limit_of_the_subscription_it_left() {
    let mut ship = Ship::new("core-moved");
    ship.out("Hello").await;
    let until = (ship.fx.state.now() + 10 * RETRY_MS) / 1000;
    ship.says(json!({ "state": "failed", "why": "limit", "until": until, "tries": 1 }))
        .await;
    assert!(ship.sent("POST").is_empty());
    moved(&mut ship, "Claude");
    ship.look().await;
    ship.look().await;
    assert!(ship.sent("POST")[0].0.ends_with("/again"));
}

#[tokio::test]
async fn a_turn_of_an_agent_moved_to_a_kind_the_program_does_not_run_is_stopped() {
    let mut ship = Ship::new("core-left");
    let letter = ship.out("Hello").await;
    ship.look().await;
    moved(&mut ship, "Abacus");
    ship.look().await;
    assert!(ship.sent("POST")[0].0.ends_with("/stop"));
    ship.look().await;
    assert_ne!(ship.stands(&letter).await.0, "claimed");
}

#[tokio::test]
async fn each_end_of_a_turn_is_told_with_its_n() {
    let ship = Ship::new("core-n");
    ship.out("Hello").await;
    ship.says(json!({ "state": "cut", "tries": 1 })).await;
    ship.look().await;
    ship.says(json!({ "state": "cut", "tries": 2 })).await;
    let asked = ship.providers.lock().unwrap();
    let ends: Vec<u64> = asked
        .iter()
        .filter(|(name, _)| name == "turn_ended")
        .filter_map(|(_, input)| input["n"].as_u64())
        .collect();
    assert_eq!(ends.len(), 2);
    assert_ne!(ends[0], ends[1]);
}

#[tokio::test]
async fn an_answer_told_after_the_end_was_unknown_still_reaches_the_captain() {
    let ship = Ship::new("core-late");
    let letter = ship.out("Hello").await;
    ship.says(json!({ "state": "unknown" })).await;
    assert_eq!(ship.stands(&letter).await.0, "abandoned");
    ship.says(json!({ "state": "answered", "text": "Late" }))
        .await;
    let now = ship.fx.letter("mira", &letter).await;
    assert_eq!(now["deliveryState"], "completed");
    assert_eq!(now["responseText"], "Late");
    assert_eq!(ship.handed().len(), 1);
}

#[tokio::test]
async fn an_unknown_turn_the_program_has_deleted_is_no_longer_asked_about() {
    let ship = Ship::new("core-forgotten");
    ship.out("Hello").await;
    ship.says(json!({ "state": "unknown" })).await;
    ship.program.lock().unwrap().turns.clear();
    // Not told of, so not asked about until the next start.
    let asked = ship.sent("GET /v1/turns/").len();
    ship.look().await;
    assert_eq!(ship.sent("GET /v1/turns/").len(), asked);
    ship.after.lock().await.clear();
    ship.look().await;
    let asked = ship.sent("GET /v1/turns/").len();
    ship.after.lock().await.clear();
    ship.look().await;
    assert_eq!(ship.sent("GET /v1/turns/").len(), asked);
}

/// The state given in the `n` and `state` of each `turn_ended`.
fn ends(ship: &Ship) -> Vec<(Value, Value)> {
    let asked = ship.providers.lock().unwrap();
    let ends = asked.iter().filter(|(name, _)| name == "turn_ended");
    ends.map(|(_, input)| (input["n"].clone(), input["state"].clone()))
        .collect()
}

#[tokio::test]
async fn a_refused_declare_keeps_the_letter_as_a_chat_would() {
    for (tag, status, body) in [
        ("core-limit", 429, json!({})),
        ("core-busy", 409, json!({ "code": "busy" })),
    ] {
        let ship = Ship::new(tag);
        *ship.refuses.lock().unwrap() = Some(json!({ "status": status, "body": body }));
        let letter = ship.out("Hello").await;
        assert_eq!(ship.stands(&letter).await.0, "pending", "{tag}");
        assert!(ship.handed().is_empty(), "{tag}");
    }
}

#[tokio::test]
async fn a_turn_the_program_did_not_take_is_let_go() {
    let let_go = vec![(Value::Null, json!("stopped"))];
    let ship = Ship::new("core-no");
    ship.program.lock().unwrap().refuses_turn = true;
    ship.out("Hello").await;
    assert_eq!(ends(&ship), let_go);

    let ship = Ship::new("core-gone");
    ship.program.lock().unwrap().loses_one = true;
    ship.out("Hello").await;
    // The answer was lost: it may have been taken, so nothing is let go yet.
    assert!(ends(&ship).is_empty());
    ship.look().await;
    assert_eq!(ends(&ship), let_go);
}

#[tokio::test]
async fn a_turn_on_a_joined_computer_is_asked_of_its_program_in_the_same_words() {
    let mut ship = Ship::new("core-computer");
    let subscription = json!({
        "id": "sub-1", "profileId": "prof-1", "provider": "Claude", "machineId": "m1",
    });
    ship.fx.set_crew(Vec::new(), vec![subscription]);
    let mut binding = binding_a();
    binding["machineId"] = json!("m1");
    let letter = ship
        .fx
        .send_plain("mira", "r1", "Hello", binding.clone())
        .await;
    run_tick(&ship.fx, silent_runner(binding)).await;
    assert!(ship.handed().is_empty() && ship.told().is_empty());
    let handed = ship.computer.lock().unwrap().turns.keys().next().cloned();
    let handed = handed.expect("the computer's program has the turn");
    // A computer that does not answer has not lost it.
    ship.away.store(true, Ordering::SeqCst);
    ship.look().await;
    assert_eq!(ship.stands(&letter).await.0, "claimed");
    ship.away.store(false, Ordering::SeqCst);
    // An end its providers did not hear is told again, whatever the end.
    ship.deaf.store(true, Ordering::SeqCst);
    let cut = json!({ "state": "cut", "tries": 1 });
    keep(&mut ship.computer.lock().unwrap(), &handed, cut);
    ship.look().await;
    assert_eq!(ship.stands(&letter).await.0, "claimed");
    ship.deaf.store(false, Ordering::SeqCst);
    let done = json!({ "state": "answered", "text": "Done" });
    keep(&mut ship.computer.lock().unwrap(), &handed, done);
    ship.look().await;
    assert_eq!(ship.stands(&letter).await.0, "completed");
    let there = ship.there.lock().unwrap();
    assert!(there.iter().all(|asked| asked["machine"] == "m1"));
    assert!(there.iter().any(|asked| asked.get("turn_ended").is_some()));
}

/// A letter out on the computer `m1`, and the turn its program has.
async fn out_there(ship: &mut Ship) -> (String, String) {
    let subscription = json!({
        "id": "sub-1", "profileId": "prof-1", "provider": "Claude", "machineId": "m1",
    });
    ship.fx.set_crew(Vec::new(), vec![subscription]);
    let mut binding = binding_a();
    binding["machineId"] = json!("m1");
    let letter = ship
        .fx
        .send_plain("mira", "r1", "Hello", binding.clone())
        .await;
    run_tick(&ship.fx, silent_runner(binding)).await;
    let turn = ship.computer.lock().unwrap().turns.keys().next().cloned();
    (letter, turn.expect("the computer's program has the turn"))
}

#[tokio::test]
async fn an_answer_on_a_computer_is_written_before_the_next_tick() {
    let mut ship = Ship::new("core-computer-news");
    let (letter, turn) = out_there(&mut ship).await;
    let listening = tokio::spawn(core_turn::run(ship.fx.state.clone(), RARELY));
    // The first look has asked and the next request waits for news.
    until("not listening", async || {
        ship.computer.lock().unwrap().asked_for_news() >= 2
    })
    .await;
    let done = json!({ "state": "answered", "text": "Done" });
    keep(&mut ship.computer.lock().unwrap(), &turn, done);
    until("the answer waits for a tick", async || {
        ship.stands(&letter).await.0 == "completed"
    })
    .await;
    listening.abort();
}

#[tokio::test]
async fn a_computer_with_no_open_turn_is_asked_for_nothing() {
    let mut ship = Ship::new("core-computer-quiet");
    let (letter, turn) = out_there(&mut ship).await;
    let often = std::time::Duration::from_millis(50);
    let listening = tokio::spawn(core_turn::run(ship.fx.state.clone(), often));
    let done = json!({ "state": "answered", "text": "Done" });
    keep(&mut ship.computer.lock().unwrap(), &turn, done);
    until("not answered", async || {
        ship.stands(&letter).await.0 == "completed"
    })
    .await;
    // What was on its way ends.
    let settle = std::time::Duration::from_millis(600);
    tokio::time::sleep(settle).await;
    let asked = ship.computer.lock().unwrap().asked_for_news();
    tokio::time::sleep(settle).await;
    assert_eq!(ship.computer.lock().unwrap().asked_for_news(), asked);
    listening.abort();
}

#[tokio::test]
async fn what_could_not_be_written_is_heard_again() {
    use std::os::unix::fs::PermissionsExt;
    let ship = Ship::new("core-unwritten");
    let letter = ship.fx.send_plain("mira", "r1", "Hello", binding_a()).await;
    ship.tick().await;
    ship.look().await;
    let heard = ship.heard().await;
    let claim = ship.handed()[0].0.clone();
    let done = json!({ "state": "answered", "text": "Done" });
    keep(&mut ship.program.lock().unwrap(), &claim, done);
    let boxes = ship.fx.boxes();
    let mode = |mode| std::fs::set_permissions(&boxes, std::fs::Permissions::from_mode(mode));
    mode(0o500).unwrap();
    ship.look().await;
    assert_eq!(ship.heard().await, heard);
    mode(0o700).unwrap();
    ship.look().await;
    assert_eq!(ship.stands(&letter).await.0, "completed");
}

#[tokio::test]
async fn a_computer_that_keeps_one_waiting_holds_no_look_and_one_taken_away_ends_its_turns() {
    let mut ship = Ship::new("core-computer-gone");
    let subscription = json!({
        "id": "sub-1", "profileId": "prof-1", "provider": "Claude", "machineId": "m1",
    });
    ship.fx.set_crew(Vec::new(), vec![subscription]);
    let mut binding = binding_a();
    binding["machineId"] = json!("m1");
    let letter = ship
        .fx
        .send_plain("mira", "r1", "Hello", binding.clone())
        .await;
    run_tick(&ship.fx, silent_runner(binding)).await;
    ship.stuck.store(true, Ordering::SeqCst);
    let mut looks = core_turn::Looks::new();
    let waiting = core_turn::round(&ship.fx.state, &mut looks).await.1;
    assert_eq!(waiting.len(), 1);
    // The next look neither waits for it nor begins another beside it.
    assert!(
        core_turn::round(&ship.fx.state, &mut looks)
            .await
            .1
            .is_empty()
    );
    ship.stuck.store(false, Ordering::SeqCst);
    for look in waiting {
        look.await.unwrap();
    }
    assert_eq!(ship.stands(&letter).await.0, "claimed");
    ship.removed.store(true, Ordering::SeqCst);
    ship.look().await;
    let (state, code) = ship.stands(&letter).await;
    assert_eq!(
        (state, code),
        (json!("abandoned"), json!("outcome_unknown"))
    );
}
