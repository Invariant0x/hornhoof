//! F72 under load: many mailboxes and letters through the slice's own routes, in process (no network, no real
//! agent, no model). Senders retry the same ids in parallel; a stand-in agent per mailbox claims, answers and
//! confirms, some agents stay busy, one global pause, a cancel and a profile change for part of the mailboxes, and
//! the server is dropped and started again on the same data folder twice, each time in the middle of batches that
//! were claimed and not confirmed. Then every input id is checked against what the mailboxes hold.
//!
//! Heavy, so skipped by default; the captain runs it on a Mac from the tree's root:
//! `APP_SLICE=shared/inbox HORNHOOF_TREE=$PWD cargo test --locked -p app-server -- --ignored --exact
//!  shared_in_inbox::api::load_tests::every_letter_is_confirmed_once_under_load_retries_and_restarts --nocapture`
//! Parameters (environment, safe defaults): `HORNHOOF_INBOX_LOAD_RECIPIENTS` (200), `HORNHOOF_INBOX_LOAD_LETTERS`
//! (50 per mailbox), `HORNHOOF_INBOX_LOAD_CONCURRENCY` (16 mailboxes at once), `HORNHOOF_INBOX_LOAD_SEED` (72).
//! The same parameters give the same run: every random choice comes from the seed and the mailbox's number, and
//! the work of one mailbox is sequential.

use super::tests::{TempDir, binding_a, owner_access};
use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{Method, header},
};
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};
use tower::ServiceExt;

/// Letters a mailbox is sent per round.
const CHUNK: usize = 5;
/// A claim lives this long on the test clock; one round moves the clock by `TICK`.
const TTL_MS: u64 = 60_000;
const TICK: u64 = 100;

fn param(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

/// splitmix64: a reproducible stream from the seed, no dependency.
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn draw(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.draw() % 100 < percent
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.draw() % u64::try_from(n.max(1)).unwrap_or(1)).unwrap_or(0)
    }
}

/// One input letter: its id, text and kind, chosen from the seed.
#[derive(Clone)]
struct Planned {
    request: String,
    text: String,
    colleague: bool,
    command: bool,
}

impl Planned {
    fn body(&self) -> Value {
        let mut body = json!({ "id": self.request, "text": self.text, "binding": binding_a() });
        if self.colleague {
            body["sender"] = json!({ "kind": "agent", "id": "crew-07", "name": "Colleague" });
        }
        if self.command {
            body["deliveryKind"] = json!("command");
        }
        body
    }
    fn sender(&self) -> &'static str {
        if self.colleague { "crew-07" } else { "captain" }
    }
    fn source(&self) -> &'static str {
        if self.colleague {
            "colleague"
        } else {
            "captain"
        }
    }
}

/// Every tenth letter is a command; a quarter of the rest come from a colleague; every fifth has the same text
/// in every mailbox (and again within one), so only the id and the addressee tell them apart.
fn plan(r: usize, letters: usize, rng: &mut Rng) -> Vec<Planned> {
    (0..letters)
        .map(|k| {
            let command = k % 10 == 9;
            Planned {
                request: format!("load-{r:04}-{k:04}"),
                text: if k % 5 == 0 {
                    "Как продвигается задача?".to_owned()
                } else {
                    format!("Письмо {k} адресату {r}: {}", rng.draw() % 10_000)
                },
                colleague: !command && rng.chance(25),
                command,
            }
        })
        .collect()
}

/// What happened in one mailbox, in its own order.
#[derive(Debug)]
enum Event {
    Created(String),
    Repeat,
    Claimed(Vec<String>, bool),
    Confirmed(Vec<String>),
    Abandoned(Vec<String>, &'static str),
    NotConfirmed(Vec<String>, &'static str),
    Interrupted(Vec<String>),
    Resumed(Vec<String>),
    Read(String, bool),
    Problem(String),
}

struct Held {
    claim: String,
    /// `(letter id, request id)` of the batch.
    letters: Vec<(String, String)>,
    release: u64,
    pauses: u64,
    /// The answer was parked in a pause: the server keeps it, and the next `complete` confirms it.
    parked: bool,
}

/// The stand-in agent of one mailbox and the senders writing to it.
struct Agent {
    r: usize,
    id: String,
    rng: Rng,
    plan: Vec<Planned>,
    next: usize,
    /// Letter id → request id, from the answers to `send`.
    ids: BTreeMap<String, String>,
    holding: Option<Held>,
    cancel_due: bool,
    profile_due: bool,
    idle: bool,
    log: Vec<Event>,
}

#[derive(Clone, Copy)]
struct Round {
    n: u64,
    sending: bool,
    paused: bool,
    /// Claims are taken and kept: the server goes down after this round, before they are confirmed.
    crash: bool,
    pauses: u64,
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    let payload = match body {
        Some(v) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&v).unwrap_or_default())
        }
        None => Body::empty(),
    };
    let Ok(mut req) = builder.body(payload) else {
        return (StatusCode::BAD_REQUEST, Value::Null);
    };
    req.extensions_mut().insert(owner_access());
    let Ok(res) = app.clone().oneshot(req).await;
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap_or_default();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn code(v: &Value) -> &str {
    v["code"].as_str().unwrap_or("")
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_owned))
        .collect()
}

impl Agent {
    fn uri(&self, action: &str) -> String {
        format!("/{}/{action}", self.id)
    }

    fn requests(&self, letter_ids: &[String]) -> Vec<String> {
        letter_ids
            .iter()
            .map(|id| {
                self.ids
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| format!("?{id}"))
            })
            .collect()
    }

    fn sent(&mut self, request: &str, (status, v): (StatusCode, Value)) {
        match (status, v["created"].as_bool()) {
            (StatusCode::CREATED, Some(true)) => {
                if let Some(id) = v["letter"]["id"].as_str() {
                    self.ids.insert(id.to_owned(), request.to_owned());
                }
                self.log.push(Event::Created(request.to_owned()));
            }
            (StatusCode::OK, Some(false)) => self.log.push(Event::Repeat),
            _ => self
                .log
                .push(Event::Problem(format!("{request}: send → {status} {v}"))),
        }
    }

    /// The letters of this round, each sent twice at once, and now and then an older one again at the same time.
    async fn send(&mut self, app: &Router) {
        let end = (self.next + CHUNK).min(self.plan.len());
        let uri = self.uri("send");
        while self.next < end {
            let letter = self.plan[self.next].clone();
            let older = (self.next > 0 && self.rng.chance(30))
                .then(|| self.plan[self.rng.below(self.next)].clone());
            let (first, second, third) = tokio::join!(
                call(app, Method::POST, &uri, Some(letter.body())),
                call(app, Method::POST, &uri, Some(letter.body())),
                async {
                    match &older {
                        Some(o) => Some(call(app, Method::POST, &uri, Some(o.body())).await),
                        None => None,
                    }
                }
            );
            self.sent(&letter.request, first);
            self.sent(&letter.request, second);
            if let (Some(o), Some(answer)) = (&older, third) {
                self.sent(&o.request, answer);
            }
            self.next += 1;
        }
    }

    async fn take(&mut self, app: &Router, round: Round) {
        for _ in 0..2 {
            let body = json!({ "binding": binding_a(), "holder": self.id, "ttlMs": TTL_MS });
            let (status, v) = call(app, Method::POST, &self.uri("claim"), Some(body)).await;
            match (status, code(&v)) {
                (StatusCode::OK, _) if v["claimed"] == json!(true) => {
                    let batch = &v["batch"];
                    let letters: Vec<(String, String)> = batch["letters"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|l| {
                            (
                                l["id"].as_str().unwrap_or("").to_owned(),
                                l["requestId"].as_str().unwrap_or("").to_owned(),
                            )
                        })
                        .collect();
                    let command = batch["letters"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|l| l["deliveryKind"] == json!("command"));
                    let requests = letters.iter().map(|(_, r)| r.clone()).collect();
                    self.log.push(Event::Claimed(requests, command));
                    let release = if round.crash {
                        u64::MAX
                    } else if self.rng.chance(20) {
                        round.n + 2
                    } else {
                        round.n
                    };
                    let held = Held {
                        claim: batch["claimId"].as_str().unwrap_or("").to_owned(),
                        letters,
                        release,
                        pauses: round.pauses,
                        parked: false,
                    };
                    if release > round.n {
                        self.holding = Some(held);
                    } else {
                        self.answer(app, held, round).await;
                    }
                    return;
                }
                (StatusCode::OK, _) => {
                    self.idle = true;
                    return;
                }
                (StatusCode::SERVICE_UNAVAILABLE, _) if round.paused => return,
                (StatusCode::CONFLICT, "blocked") => {
                    let (status, v) = call(
                        app,
                        Method::POST,
                        &self.uri("resume"),
                        Some(json!({ "approved": true })),
                    )
                    .await;
                    match (status, code(&v)) {
                        (StatusCode::OK, _) => {
                            let resumed = self.requests(&strings(&v["resumedIds"]));
                            self.log.push(Event::Resumed(resumed));
                        }
                        // A command is not run again without its instructions: it is taken off, not repeated.
                        (StatusCode::CONFLICT, "cannot_resume_specialized") => {
                            let (status, v) = call(
                                app,
                                Method::POST,
                                &self.uri("abandon"),
                                Some(json!({ "approved": true })),
                            )
                            .await;
                            let gone = self.requests(&strings(&v["abandonedIds"]));
                            if status == StatusCode::OK {
                                self.log
                                    .push(Event::Abandoned(gone, "command after restart"));
                            } else {
                                self.log
                                    .push(Event::Problem(format!("abandon → {status} {v}")));
                                return;
                            }
                        }
                        _ => {
                            self.log
                                .push(Event::Problem(format!("resume → {status} {v}")));
                            return;
                        }
                    }
                }
                _ => {
                    self.log
                        .push(Event::Problem(format!("claim → {status} {v}")));
                    return;
                }
            }
        }
    }

    async fn answer(&mut self, app: &Router, held: Held, round: Round) {
        let requests: Vec<String> = held.letters.iter().map(|(_, r)| r.clone()).collect();
        let calm = !round.paused && held.pauses == round.pauses;
        if calm && self.cancel_due {
            // The owner cancels the batch: it stops and is taken off without a repeat.
            self.cancel_due = false;
            let (s1, v1) = call(
                app,
                Method::POST,
                &self.uri("fail"),
                Some(json!({ "claimId": held.claim, "reason": "load: cancel", "ambiguous": true })),
            )
            .await;
            let (s2, v2) = call(
                app,
                Method::POST,
                &self.uri("abandon"),
                Some(json!({ "approved": true })),
            )
            .await;
            if s1 == StatusCode::OK && s2 == StatusCode::OK {
                let gone = self.requests(&strings(&v2["abandonedIds"]));
                self.log.push(Event::Abandoned(gone, "cancel"));
            } else {
                self.log
                    .push(Event::Problem(format!("cancel → {s1} {v1} / {s2} {v2}")));
            }
            return;
        }
        if calm && self.profile_due {
            // The profile changed while the agent worked: its answer is not confirmed, and the batch waits again.
            self.profile_due = false;
            let other =
                json!({ "subscriptionId": "sub-1", "profileId": "prof-2", "machineId": "local" });
            let (s1, v1) = call(
                app,
                Method::POST,
                &self.uri("complete"),
                Some(json!({ "claimId": held.claim, "responseText": "answer of another profile", "binding": other })),
            )
            .await;
            let (s2, v2) = call(
                app,
                Method::POST,
                &self.uri("fail"),
                Some(json!({ "claimId": held.claim, "reason": "load: profile changed", "ambiguous": false })),
            )
            .await;
            if (s1, code(&v1)) == (StatusCode::CONFLICT, "binding_mismatch") && s2 == StatusCode::OK
            {
                self.log.push(Event::NotConfirmed(requests, "profile"));
            } else {
                self.log
                    .push(Event::Problem(format!("profile → {s1} {v1} / {s2} {v2}")));
            }
            return;
        }
        let text = format!("Ответ на {}", requests.first().map_or("", String::as_str));
        let (status, v) = call(
            app,
            Method::POST,
            &self.uri("complete"),
            Some(json!({ "claimId": held.claim, "responseText": text, "binding": binding_a() })),
        )
        .await;
        match status {
            StatusCode::OK => {
                let done = self.requests(&strings(&v["letterIds"]));
                self.log.push(Event::Confirmed(done));
            }
            // The answer is kept and confirmed after the pause, not now.
            StatusCode::SERVICE_UNAVAILABLE if v["parked"] == json!(true) => {
                self.log.push(Event::NotConfirmed(requests, "pause"));
                self.holding = Some(Held {
                    release: round.n + 1,
                    parked: true,
                    ..held
                });
            }
            _ => self
                .log
                .push(Event::Problem(format!("complete → {status} {v}"))),
        }
    }

    /// A person reads one letter of the mailbox, whatever the agent has done with it.
    async fn read(&mut self, app: &Router) {
        if self.ids.is_empty() {
            return;
        }
        let pick = self.rng.below(self.ids.len());
        let Some((letter, request)) = self
            .ids
            .iter()
            .nth(pick)
            .map(|(l, r)| (l.clone(), r.clone()))
        else {
            return;
        };
        let (_, before) = call(
            app,
            Method::GET,
            &format!("/{}/letter/{letter}", self.id),
            None,
        )
        .await;
        let (status, v) = call(
            app,
            Method::POST,
            &self.uri("read"),
            Some(json!({ "ids": [letter] })),
        )
        .await;
        if status == StatusCode::OK {
            self.log
                .push(Event::Read(request, before["agentReceipt"] == json!(true)));
        } else {
            self.log
                .push(Event::Problem(format!("{request}: read → {status} {v}")));
        }
    }

    async fn step(&mut self, app: &Router, round: Round) {
        self.idle = false;
        if round.sending {
            self.send(app).await;
        }
        if let Some(held) = self.holding.take() {
            // A parked answer is already given: it is confirmed before the server goes down.
            if (round.crash && !held.parked) || round.n < held.release {
                self.holding = Some(held);
            } else {
                self.answer(app, held, round).await;
            }
        }
        if self.holding.is_none() {
            self.take(app, round).await;
        }
        if self.rng.chance(15) {
            self.read(app).await;
        }
    }
}

async fn run_round(app: &Router, agents: Vec<Agent>, round: Round, limit: usize) -> Vec<Agent> {
    let gate = Arc::new(tokio::sync::Semaphore::new(limit));
    let mut set = tokio::task::JoinSet::new();
    for mut agent in agents {
        let (app, gate) = (app.clone(), gate.clone());
        set.spawn(async move {
            let _permit = gate.acquire_owned().await;
            agent.step(&app, round).await;
            agent
        });
    }
    let mut out = Vec::new();
    while let Some(done) = set.join_next().await {
        match done {
            Ok(agent) => out.push(agent),
            Err(e) => panic!("a mailbox task failed: {e}"),
        }
    }
    out.sort_by_key(|a| a.r);
    out
}

/// The server as it starts: a new state (no locks, no memory) on the same data folder.
fn start(dir: &std::path::Path, clock: &Arc<AtomicU64>, pause: &Arc<AtomicU64>) -> Router {
    let (clock, pause) = (clock.clone(), pause.clone());
    router_with_state(
        InboxState::with_pause(
            Store::new(dir.to_path_buf(), 1 << 30),
            Arc::new(move || clock.load(Ordering::SeqCst)),
            Arc::new(move || pause.load(Ordering::SeqCst)),
        )
        .with_excluded(Arc::new(|_| false)),
    )
}

/// Every letter of a mailbox, through the pages of the route.
async fn all_letters(app: &Router, recipient: &str) -> (Vec<Value>, Value) {
    let mut letters = Vec::new();
    let mut before = String::new();
    let mut first = Value::Null;
    loop {
        let uri = format!("/{recipient}/page?limit=200&before={before}");
        let (_, page) = call(app, Method::GET, &uri, None).await;
        let batch = page["letters"].as_array().cloned().unwrap_or_default();
        if first.is_null() {
            first = page.clone();
        }
        let more = page["more"] == json!(true);
        before = batch
            .last()
            .and_then(|l| l["id"].as_str())
            .unwrap_or("")
            .to_owned();
        letters.extend(batch);
        if !more || before.is_empty() {
            return (letters, first);
        }
    }
}

#[derive(Default)]
struct Tally {
    total: usize,
    confirmed: usize,
    cancelled: usize,
    commands_taken_off: usize,
    repeats: usize,
    interrupted: usize,
    resumed: usize,
    paused: usize,
    profile: usize,
    read_before_confirm: usize,
    confirmed_unread: usize,
    same_text: usize,
    commands: usize,
}

/// Checks one mailbox: what its agent saw against what was sent and what the server holds now.
fn check(
    agent: &Agent,
    letters: &[Value],
    page: &Value,
    tally: &mut Tally,
    problems: &mut Vec<String>,
) {
    let mut created: BTreeMap<&str, usize> = BTreeMap::new();
    let mut confirmed: BTreeMap<&str, usize> = BTreeMap::new();
    let mut abandoned: BTreeSet<&str> = BTreeSet::new();
    let mut read: BTreeSet<&str> = BTreeSet::new();
    let mut claim_order: Vec<&str> = Vec::new();
    let mut done_order: Vec<&str> = Vec::new();
    let mut done_so_far: BTreeSet<&str> = BTreeSet::new();
    let mut interrupted: BTreeSet<&str> = BTreeSet::new();
    let mut claims: BTreeMap<&str, usize> = BTreeMap::new();
    for event in &agent.log {
        match event {
            Event::Created(r) => *created.entry(r).or_default() += 1,
            Event::Repeat => tally.repeats += 1,
            Event::Claimed(batch, command) => {
                if *command && batch.len() != 1 {
                    problems.push(format!("{batch:?}: a command was taken with other letters"));
                }
                for r in batch {
                    if done_so_far.contains(r.as_str()) {
                        problems.push(format!("{r}: given again after it was confirmed"));
                    }
                    if !claim_order.contains(&r.as_str()) {
                        claim_order.push(r);
                    }
                    *claims.entry(r).or_default() += 1;
                }
            }
            Event::Confirmed(batch) => {
                for r in batch {
                    *confirmed.entry(r).or_default() += 1;
                    done_order.push(r);
                    done_so_far.insert(r);
                }
            }
            Event::Abandoned(batch, why) => {
                for r in batch {
                    abandoned.insert(r);
                }
                if *why == "cancel" {
                    tally.cancelled += batch.len();
                } else {
                    tally.commands_taken_off += batch.len();
                }
            }
            Event::NotConfirmed(batch, why) => match *why {
                "pause" => tally.paused += batch.len(),
                _ => tally.profile += batch.len(),
            },
            Event::Interrupted(batch) => {
                tally.interrupted += batch.len();
                interrupted.extend(batch.iter().map(String::as_str));
            }
            Event::Resumed(batch) => tally.resumed += batch.len(),
            Event::Read(r, confirmed_then) => {
                read.insert(r);
                if !confirmed_then {
                    tally.read_before_confirm += 1;
                }
            }
            Event::Problem(p) => problems.push(format!("{}: {p}", agent.id)),
        }
    }
    let held: BTreeMap<&str, &Value> = letters
        .iter()
        .filter_map(|l| l["requestId"].as_str().map(|r| (r, l)))
        .collect();
    if letters.len() != held.len() {
        problems.push(format!(
            "{}: {} letters, {} distinct ids",
            agent.id,
            letters.len(),
            held.len()
        ));
    }
    let mine: BTreeSet<&str> = agent.plan.iter().map(|p| p.request.as_str()).collect();
    for r in held.keys().filter(|r| !mine.contains(*r)) {
        problems.push(format!(
            "{r}: in the mailbox of {}, sent to another",
            agent.id
        ));
    }
    let mut expected_order: Vec<&str> = Vec::new();
    for p in &agent.plan {
        let r = p.request.as_str();
        tally.total += 1;
        tally.same_text += usize::from(p.text == "Как продвигается задача?");
        tally.commands += usize::from(p.command);
        if created.get(r).copied() != Some(1) {
            problems.push(format!(
                "{r}: created {} times",
                created.get(r).copied().unwrap_or(0)
            ));
        }
        let Some(letter) = held.get(r) else {
            problems.push(format!("{r}: lost, not in the mailbox of {}", agent.id));
            continue;
        };
        if letter["sender"]["id"] != json!(p.sender()) || letter["source"] != json!(p.source()) {
            problems.push(format!(
                "{r}: sender {} / source {}",
                letter["sender"]["id"], letter["source"]
            ));
        }
        let state = letter["deliveryState"].as_str().unwrap_or("");
        let times = confirmed.get(r).copied().unwrap_or(0);
        if abandoned.contains(r) {
            if state != "abandoned" || times != 0 {
                problems.push(format!(
                    "{r}: taken off, but {state} and confirmed {times} times"
                ));
            }
        } else {
            expected_order.push(r);
            if state != "completed" || times != 1 {
                problems.push(format!("{r}: {state}, confirmed {times} times"));
            }
            tally.confirmed += usize::from(times == 1);
            if interrupted.contains(r) && claims.get(r).copied().unwrap_or(0) < 2 {
                problems.push(format!("{r}: cut by a restart and never given again"));
            }
        }
        if letter["agentReceipt"] != json!(state == "completed") {
            problems.push(format!(
                "{r}: agent receipt {} with {state}",
                letter["agentReceipt"]
            ));
        }
        if letter["unread"] != json!(!read.contains(r)) {
            problems.push(format!(
                "{r}: unread {} though read={}",
                letter["unread"],
                read.contains(r)
            ));
        }
        if state == "completed" && !read.contains(r) {
            tally.confirmed_unread += 1;
        }
    }
    let planned: Vec<&str> = agent.plan.iter().map(|p| p.request.as_str()).collect();
    if claim_order != planned {
        problems.push(format!("{}: letters were given out of order", agent.id));
    }
    if done_order != expected_order {
        problems.push(format!("{}: letters were confirmed out of order", agent.id));
    }
    // History, by the rule of `public_direct_conversation` (api.rs 1214–1227) that read.rs (88–100) reads back: the
    // owner's letters of one batch stand in their mailbox order, then one answer for the whole batch, which carries
    // the id of the batch's first letter and stands after its last one. Only the oldest group may lack its first
    // letters (the history keeps its last turns, old answers are compacted). Each fault says which rule it breaks.
    let owners: BTreeSet<&str> = agent
        .plan
        .iter()
        .filter(|p| !p.colleague && !p.command && !abandoned.contains(p.request.as_str()))
        .map(|p| p.request.as_str())
        .collect();
    let position: BTreeMap<&str, usize> = agent
        .plan
        .iter()
        .enumerate()
        .map(|(i, p)| (p.request.as_str(), i))
        .collect();
    let batches: Vec<&Vec<String>> = agent
        .log
        .iter()
        .filter_map(|e| match e {
            Event::Confirmed(batch) => Some(batch),
            _ => None,
        })
        .collect();
    let batch_of: BTreeMap<&str, usize> = batches
        .iter()
        .enumerate()
        .flat_map(|(b, batch)| batch.iter().map(move |r| (r.as_str(), b)))
        .collect();
    let turns = page["conversation"].as_array().cloned().unwrap_or_default();
    if turns.is_empty() && !owners.is_empty() {
        problems.push(format!(
            "[history: empty] {}: no history after the restart",
            agent.id
        ));
    }
    let who = &agent.id;
    let mut asked: Vec<&str> = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut last_letter: Option<usize> = None;
    let mut last_batch: Option<usize> = None;
    let mut first_group = true;
    for turn in &turns {
        let id = turn["letterId"].as_str().unwrap_or("");
        let request = agent.ids.get(id).map_or("", String::as_str);
        if !owners.contains(request) {
            problems.push(format!(
                "[history: not the owner's confirmed letter] {who}: {id} ({request})"
            ));
            continue;
        }
        if turn["role"] == json!("user") {
            // (a) the letters themselves: mailbox order, each once.
            let at = position.get(request).copied();
            if !seen.insert(request) {
                problems.push(format!("[history: letter twice] {who}: {request}"));
            } else if at <= last_letter {
                problems.push(format!(
                    "[history: letter before an earlier one] {who}: {request}"
                ));
            }
            last_letter = last_letter.max(at);
            asked.push(request);
            continue;
        }
        // (b) the answer: it belongs to the batch of the letters just above it, and stands after all of them.
        let Some(&b) = batch_of.get(request) else {
            problems.push(format!(
                "[history: answer of no confirmed batch] {who}: {request}"
            ));
            asked.clear();
            continue;
        };
        let batch: Vec<&str> = batches[b].iter().map(String::as_str).collect();
        let reply = format!("Ответ на {}", batch.first().copied().unwrap_or(""));
        // The answer carries its group's first letter: the batch's head, or in the oldest group the first letter
        // whose answer is not compacted yet.
        let head = if first_group {
            asked.first().copied().unwrap_or(request)
        } else {
            batch.first().copied().unwrap_or("")
        };
        let carried = request == head || (first_group && batch.first().copied() == Some(request));
        if turn["text"] != json!(reply) || !carried {
            problems.push(format!(
                "[history: answer of another batch] {who}: answer on {request} reads {}, batch {batch:?}",
                turn["text"]
            ));
        }
        if let Some(stranger) = asked.iter().find(|r| batch_of.get(*r) != Some(&b)) {
            problems.push(format!(
                "[history: answer placed after another batch's letter] {who}: answer of {batch:?} after {stranger}"
            ));
        }
        let complete = if first_group {
            batch.ends_with(&asked) && !asked.is_empty()
        } else {
            batch == asked
        };
        if !complete {
            problems.push(format!(
                "[history: answer not right after its batch] {who}: batch {batch:?}, letters above it {asked:?}"
            ));
        }
        if Some(b) <= last_batch {
            problems.push(format!(
                "[history: answers out of order] {who}: batch {batch:?}"
            ));
        }
        last_batch = Some(b);
        first_group = false;
        asked.clear();
    }
    if !asked.is_empty() {
        problems.push(format!(
            "[history: letters without an answer] {who}: {asked:?}"
        ));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "heavy: inbox load, run on Mac"]
async fn every_letter_is_confirmed_once_under_load_retries_and_restarts() {
    let recipients = usize::try_from(param("HORNHOOF_INBOX_LOAD_RECIPIENTS", 200)).unwrap_or(200);
    let letters = usize::try_from(param("HORNHOOF_INBOX_LOAD_LETTERS", 50)).unwrap_or(50);
    let limit = usize::try_from(param("HORNHOOF_INBOX_LOAD_CONCURRENCY", 16)).unwrap_or(16);
    let seed = param("HORNHOOF_INBOX_LOAD_SEED", 72);
    let started = Instant::now();
    let tmp = TempDir::new("load");
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let pause = Arc::new(AtomicU64::new(0));
    let mut app = start(&tmp.0, &clock, &pause);

    let mut agents: Vec<Agent> = (0..recipients)
        .map(|r| {
            let mut rng = Rng(seed
                ^ u64::try_from(r)
                    .unwrap_or(0)
                    .wrapping_mul(0xA24B_AED4_963E_E407));
            let plan = plan(r, letters, &mut rng);
            Agent {
                r,
                id: format!("ag-{r:04}"),
                rng,
                plan,
                next: 0,
                ids: BTreeMap::new(),
                holding: None,
                cancel_due: r % 11 == 3,
                profile_due: r % 7 == 2,
                idle: false,
                log: Vec::new(),
            }
        })
        .collect();

    let sending_rounds = u64::try_from(letters.div_ceil(CHUNK)).unwrap_or(1).max(3);
    // Two restarts while letters still arrive, never in the pause or just after it (a parked answer is settled).
    let pause_round = sending_rounds / 2;
    let away = |r: u64| {
        if r == pause_round || r == pause_round + 1 {
            pause_round + 2
        } else {
            r
        }
    };
    let first_crash = away(sending_rounds / 3);
    let last_crash = away(((2 * sending_rounds) / 3 + 1).max(first_crash + 1));
    let crashes = [first_crash, last_crash];
    let (mut restarts, mut pauses, mut n) = (0usize, 0u64, 0u64);
    let max_rounds = sending_rounds + 4 * u64::try_from(letters).unwrap_or(0) + 40;
    loop {
        let paused = n == pause_round;
        if paused {
            pause.fetch_add(1, Ordering::SeqCst);
        }
        let round = Round {
            n,
            sending: n < sending_rounds,
            paused,
            crash: crashes.contains(&n),
            pauses,
        };
        agents = run_round(&app, agents, round, limit).await;
        if paused {
            pause.fetch_add(1, Ordering::SeqCst);
            pauses += 1;
        }
        clock.fetch_add(TICK, Ordering::SeqCst);
        if round.crash {
            // The server goes down with these batches claimed and not confirmed, and starts on the same folder.
            let cut: Vec<(usize, Held)> = agents
                .iter_mut()
                .filter_map(|a| a.holding.take().map(|h| (a.r, h)))
                .collect();
            app = start(&tmp.0, &clock, &pause);
            restarts += 1;
            clock.fetch_add(TTL_MS + 1, Ordering::SeqCst);
            // After the start an answer that never came is not counted as confirmed.
            for (r, held) in cut {
                let agent = &mut agents[r];
                for (letter, request) in &held.letters {
                    let uri = format!("/{}/letter/{letter}", agent.id);
                    let (_, v) = call(&app, Method::GET, &uri, None).await;
                    if v["deliveryState"] == json!("completed") || v["agentReceipt"] != json!(false)
                    {
                        agent.log.push(Event::Problem(format!(
                            "{request}: confirmed after a restart without an answer: {v}"
                        )));
                    }
                }
                let requests = held.letters.into_iter().map(|(_, r)| r).collect();
                agent.log.push(Event::Interrupted(requests));
            }
        }
        n += 1;
        let quiet = agents.iter().all(|a| a.idle && a.holding.is_none());
        if (n >= sending_rounds && n > last_crash && quiet) || n > max_rounds {
            break;
        }
    }

    // A fresh start reads what is on disk: the mailboxes and the history as a new session would.
    let app = start(&tmp.0, &clock, &pause);
    let mut tally = Tally::default();
    let mut problems = Vec::new();
    if n > max_rounds {
        problems.push(format!("the queues did not drain in {max_rounds} rounds"));
    }
    for agent in &agents {
        let (held, page) = all_letters(&app, &agent.id).await;
        check(agent, &held, &page, &mut tally, &mut problems);
    }
    let elapsed = started.elapsed();
    let summary = format!(
        "inbox load: seed {seed}, {recipients} mailboxes × {letters} letters, concurrency {limit}\n\
         total {}, confirmed once {}, cancelled {}, commands taken off after a restart {}\n\
         repeats turned away {}, restarts {restarts}, rounds {n}, letters cut by a restart {}, resumed {}\n\
         not confirmed: in the pause {}, after a profile change {}\n\
         read before confirmation {}, confirmed and still unread {}, same text {}, commands {}\n\
         problems {}, time {:.1} s\n",
        tally.total,
        tally.confirmed,
        tally.cancelled,
        tally.commands_taken_off,
        tally.repeats,
        tally.interrupted,
        tally.resumed,
        tally.paused,
        tally.profile,
        tally.read_before_confirm,
        tally.confirmed_unread,
        tally.same_text,
        tally.commands,
        problems.len(),
        elapsed.as_secs_f64(),
    );
    let file = std::env::temp_dir().join(format!("hornhoof-inbox-load-{seed}.txt"));
    let mut report = summary.clone();
    for p in &problems {
        report.push_str(p);
        report.push('\n');
    }
    let _ = std::fs::write(&file, &report);
    println!("{summary}summary: {}", file.display());
    // Faults by kind: the bracketed label each check puts first.
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &problems {
        let kind = p
            .strip_prefix('[')
            .and_then(|rest| rest.split_once(']'))
            .map_or("other", |(kind, _)| kind);
        *kinds.entry(kind).or_default() += 1;
    }
    for (kind, count) in &kinds {
        println!("problems of kind {kind}: {count}");
    }
    for p in problems.iter().take(200) {
        println!("problem: {p}");
    }
    assert!(
        problems.is_empty(),
        "{} problems, see {}",
        problems.len(),
        file.display()
    );
    assert_eq!(restarts, 2);
    assert_eq!(
        tally.total,
        tally.confirmed + tally.cancelled + tally.commands_taken_off,
        "every input id is confirmed once or taken off by rule"
    );
}
