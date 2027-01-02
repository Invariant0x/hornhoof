use super::model::{Catalog, Context, Effect, Member, State};
use super::service::{SLICE_ID, Service};
use super::ship::Calls;
use super::*;
use app_platform::storage::{SliceStore, Store};
use axum::{
    body::{Body, to_bytes},
    http::{Request, header},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tower::ServiceExt;

static SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) struct Dir(pub std::path::PathBuf);
impl Dir {
    pub fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "hornhoof-routines-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
    pub fn store(&self) -> SliceStore {
        super::super::ensure_catalog();
        Store::new(self.0.clone(), 8 * 1024 * 1024)
            .for_slice(SLICE_ID)
            .unwrap()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Stands in for the other slices: it notes what it was asked and gives the answer set for it.
pub(super) type Asked = Arc<Mutex<Vec<(String, String, Value)>>>;
pub(super) fn fake_calls(answer: Value) -> (Asked, Calls) {
    let asked = Arc::new(Mutex::new(vec![]));
    let seen = Arc::clone(&asked);
    let calls: Calls = Arc::new(move |owner, _who, op, input| {
        seen.lock()
            .unwrap()
            .push((owner.to_owned(), op.to_owned(), input));
        Ok(answer.clone())
    });
    (asked, calls)
}

/// The first of them does this now.
fn act(s: &mut service::Service, decided: Value) -> Vec<Effect> {
    let decided = model::decision::read(&decided).expect("a decision");
    s.act("m0", decided).expect("aboard")
}

pub(super) fn context(n: usize) -> Context {
    let mut cx = Context::new(Arc::new(Catalog::parse(include_str!("places.json"))));
    for i in 0..n {
        cx.members.push(Member {
            id: format!("m{i}"),
            name: format!("Member {i}"),
        });
    }
    cx.settle()
}

pub(super) fn service(dir: &Dir, calls: Calls) -> Shared {
    Arc::new(Mutex::new(Service::open(
        dir.store(),
        Arc::new(Catalog::parse(include_str!("places.json"))),
        42,
        calls,
    )))
}

#[test]
fn aboard_the_mounted_world_the_idle_get_their_moments_while_somebody_looks() {
    let dir = Dir::new();
    let shared = service(&dir, fake_calls(json!({})).1);
    let mut s = shared.lock().unwrap();
    let mut cx = context(2);
    cx.mounted = true;
    s.take_in(&cx);
    // What the simulation had begun is left in an old save, and nothing will ever finish it.
    let window = model::decision::Act::Go("window".into());
    s.state.people[0].steps.push_back(window);
    s.take_in(&cx);
    let now = Instant::now();
    let look = |s: &mut service::Service, seconds: u64| {
        let at = now + Duration::from_secs(seconds);
        s.observe(at, 0, false);
        s.poll(Some(cx.clone()), at, 0, false)
    };
    let first = look(&mut s, 1);
    assert!(matches!(&first[0], Effect::Send { who, .. } if who == "m0"));
    assert_eq!(first.len(), 2);
    assert!(look(&mut s, 2).is_empty());
    let unseen = now + Duration::from_secs(31 * 60);
    assert!(s.poll(Some(cx.clone()), unseen, 0, false).is_empty(), "nobody looks");
    assert_eq!(look(&mut s, 32 * 60).len(), 2);
}

#[tokio::test]
async fn the_mounted_pages_look_is_bare_and_letters_go_while_it_lasts() {
    let dir = Dir::new();
    let shared = service(&dir, fake_calls(json!({})).1);
    let mut cx = context(1);
    cx.mounted = true;
    shared.lock().unwrap().take_in(&cx);
    let now = Instant::now();
    let poll = |at: Instant| shared.lock().unwrap().poll(Some(cx.clone()), at, 0, false);
    assert!(poll(now).is_empty(), "no page looks");
    let mut look = Request::get("/").body(Body::empty()).unwrap();
    look.extensions_mut().insert(access(true, false));
    let response = mounted(shared.clone()).oneshot(look).await.unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(poll(Instant::now()).len(), 1);
    // Hidden or closed, the page asks no more.
    let later = Instant::now() + Duration::from_secs(31 * 60);
    assert!(poll(later).is_empty());
}

#[test]
fn a_moment_is_not_put_to_somebody_in_a_turn() {
    let dir = Dir::new();
    let (asked, calls) = fake_calls(json!({"unread": false, "busy": true}));
    let shared = service(&dir, calls);
    let send = Effect::Send {
        who: "m0".into(),
        id: "aboard-m0".into(),
    };
    service::dispatch(&shared, vec![send]);
    let sent = asked.lock().unwrap();
    assert!(sent.iter().all(|(_, op, _)| op == "unread"), "{sent:?}");
}

fn running(dir: &Dir) -> Shared {
    let shared = service(dir, fake_calls(json!({})).1);
    shared
        .lock()
        .unwrap()
        .poll(Some(context(3)), Instant::now(), 0, false);
    shared
}

fn access(owner: bool, external: bool) -> Access {
    Access {
        user: Some(Principal {
            id: if owner { "owner" } else { "member" }.into(),
            name: "N".into(),
            email: "x@example.test".into(),
            owner,
        }),
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

pub(super) fn get_as(uri: &str, owner: Option<bool>) -> Request<Body> {
    let mut req = Request::get(uri)
        .header(header::HOST, "127.0.0.1:3000")
        .header("sec-fetch-site", "same-origin")
        .body(Body::empty())
        .unwrap();
    if let Some(owner) = owner {
        req.extensions_mut().insert(access(owner, false));
    }
    req
}
fn post_as(path: &str, payload: Value, auth: Option<Access>) -> Request<Body> {
    let mut req = Request::post(path)
        .header(header::HOST, "127.0.0.1:3000")
        .header("x-hornhoof", "bridge")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.to_string()))
        .unwrap();
    if let Some(a) = auth {
        req.extensions_mut().insert(a);
    }
    req
}
pub(super) async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
pub(super) fn app(shared: Shared) -> Router {
    routes(shared)
}

#[tokio::test]
async fn reading_needs_a_login_and_unchanged_revisions_answer_204() {
    let _pause = app_platform::work::pause_test_guard().await;
    let dir = Dir::new();
    let app = Router::new().nest("/api/directions/ship/routines", routes(running(&dir)));
    let at = "/api/directions/ship/routines";
    assert_eq!(
        send(&app, get_as(at, None)).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, snap) = send(&app, get_as(at, Some(false))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap["people"].as_array().unwrap().len(), 3);
    assert!(snap["things"].as_array().unwrap().len() >= 10);
    assert_eq!(snap["paused"], json!(false));
    for key in ["revision", "seconds", "places", "events"] {
        assert!(snap.get(key).is_some(), "snapshot lacks {key}");
    }
    let rev = snap["revision"].as_u64().unwrap();
    let since = format!("{at}?since={rev}");
    assert_eq!(
        send(&app, get_as(&since, Some(false))).await.0,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn only_the_owner_may_command_and_what_they_say_survives_a_restart() {
    let _pause = app_platform::work::pause_test_guard().await;
    let dir = Dir::new();
    let shared = running(&dir);
    let app = routes(Arc::clone(&shared));
    let payload = json!({"id": "m1", "steps": [{"pose": "sit-floor"}]});
    let by = |auth| post_as("/order", payload.clone(), auth);
    assert_eq!(send(&app, by(None)).await.0, StatusCode::UNAUTHORIZED);
    for external in [false, true] {
        let member = Some(access(false, external));
        assert_eq!(send(&app, by(member)).await.0, StatusCode::FORBIDDEN);
    }
    assert_eq!(
        send(&app, by(Some(access(true, false)))).await.0,
        StatusCode::OK
    );
    let at = shared.lock().unwrap().state.clone();
    drop((app, shared));
    let again = service(&dir, fake_calls(json!({})).1);
    let s = again.lock().unwrap();
    let ordered = &at.person("m1").unwrap().steps;
    assert!(!ordered.is_empty());
    assert_eq!(&s.state.person("m1").unwrap().steps, ordered);
    assert_eq!((s.state.people.len(), s.state.t), (3, at.t));
    assert_eq!(s.state.things, at.things);
}

#[test]
fn pause_stops_the_world_and_keeps_what_was_decided_for_later() {
    let dir = Dir::new();
    let shared = service(&dir, fake_calls(json!({})).1);
    let mut s = shared.lock().unwrap();
    let now = Instant::now();
    s.poll(Some(context(2)), now, 0, false);
    s.poll(Some(context(2)), now, 1, true);
    act(&mut s, json!({"steps": [{"pose": "sit-floor"}]}));
    assert_eq!(s.state.person("m0").unwrap().pose, "stand");
    assert_eq!(s.snapshot()["paused"], true);
    s.poll(Some(context(2)), now + Duration::from_secs(1), 2, false);
    assert_eq!(s.state.person("m0").unwrap().pose, "sit-floor");
}

#[test]
fn a_moment_is_one_letter_asked_only_while_somebody_looks() {
    let dir = Dir::new();
    let (asked, calls) = fake_calls(json!({"unread": false}));
    let shared = service(&dir, calls);
    let now = Instant::now();
    let tick = |second: u64| {
        let effects = shared.lock().unwrap().poll(
            Some(context(1)),
            now + Duration::from_secs(second),
            0,
            false,
        );
        service::dispatch(&shared, effects);
    };
    tick(0);
    assert!(asked.lock().unwrap().is_empty(), "nobody is looking");
    shared.lock().unwrap().observe(now, 0, false);
    tick(1);
    tick(2);
    let sent: Vec<_> = asked.lock().unwrap().clone();
    let letters = sent.iter().filter(|(_, op, _)| op == "send").count();
    assert_eq!(letters, 1);
    assert_eq!(sent[0].0, "shared/inbox");
    assert_eq!(sent[0].1, "unread");
    assert_eq!(sent[1].2["to"], "m0");
}

#[test]
fn a_pause_that_comes_between_the_letters_of_a_tick_holds_the_rest() {
    let dir = Dir::new();
    let (asked, calls) = fake_calls(json!({"unread": false}));
    let shared = service(&dir, calls);
    let send = |who: &str| Effect::Send {
        who: who.into(),
        id: format!("aboard-{who}"),
    };
    // The captain stops everything while the first one is being put.
    service::dispatch_unless(&shared, vec![send("m0"), send("m1")], || {
        !asked.lock().unwrap().is_empty()
    });
    let sent = asked.lock().unwrap();
    assert_eq!(sent.len(), 2, "the look and the letter of one: {sent:?}");
}

#[test]
fn furniture_refused_by_decor_is_told_to_the_person() {
    let dir = Dir::new();
    let (asked, calls) = fake_calls(json!({"outcome": "refused", "message": "A wall."}));
    let shared = service(&dir, calls);
    let now = Instant::now();
    let mut effects = vec![];
    for second in 0..60 {
        let at = now + Duration::from_secs(second);
        let mut s = shared.lock().unwrap();
        s.observe(at, 0, false);
        effects.extend(s.poll(Some(context(1)), at, 0, false));
        if second == 1 {
            let step = json!({"move": "pilot table", "x": 5.2, "y": -3});
            effects.extend(act(&mut s, json!({ "steps": [step] })));
        }
    }
    effects.retain(|e| matches!(e, Effect::Move { .. }));
    service::dispatch(&shared, effects);
    assert_eq!(asked.lock().unwrap()[0].1, "crew_move");
    let s = shared.lock().unwrap();
    assert_eq!(s.state.person("m0").unwrap().told, "A wall.");
}

/// A file written by the simulation of needs (`old-save.json`, made by its own code).
#[test]
fn a_file_of_the_old_shape_opens_with_everybody_and_everything() {
    let text = include_str!("old-save.json");
    let old: Value = serde_json::from_str(text).unwrap();
    let dir = Dir::new();
    std::fs::create_dir_all(dir.0.join("state")).unwrap();
    std::fs::write(dir.0.join("state/ship-routines.json"), text).unwrap();
    let shared = service(&dir, fake_calls(json!({})).1);
    let s = shared.lock().unwrap();
    let new: &State = &s.state;
    assert_eq!(new.seed, old["seed"].as_u64().unwrap());
    for was in old["people"].as_array().unwrap() {
        let p = new.person(was["id"].as_str().unwrap()).expect("kept");
        assert_eq!(json!(p.traits), was["traits"]);
        assert_eq!(p.room, was["room"].as_u64().unwrap() as u8);
        assert!(!p.biography.memory.is_empty() || was["biography"]["memory"] == json!([]));
        assert_eq!(p.biography.origin, was["biography"]["origin"]);
        assert_eq!(p.holding.as_deref(), was["holding"].as_str());
    }
    let items = old["items"].as_array().unwrap();
    assert_eq!(new.things.len(), items.len());
    for was in items {
        let thing = new.thing(was["id"].as_str().unwrap()).expect("kept");
        assert_eq!(thing.kind, was["kind"]);
        assert_eq!(thing.owner.as_deref(), was["owner"].as_str());
    }
    assert!(dir.0.join("ship-routines/old-life.json").exists());
    drop(s);
    let again = service(&dir, fake_calls(json!({})).1);
    assert_eq!(again.lock().unwrap().state.things.len(), items.len());
}

#[test]
fn a_broken_file_is_kept_aside_and_a_new_world_starts() {
    let dir = Dir::new();
    std::fs::create_dir_all(dir.0.join("state")).unwrap();
    std::fs::write(dir.0.join("state/ship-routines.json"), "{ not json").unwrap();
    let shared = service(&dir, fake_calls(json!({})).1);
    assert_eq!(shared.lock().unwrap().state.seed, 42);
    let kept = std::fs::read_dir(dir.0.join("state"))
        .unwrap()
        .filter_map(|e| e.ok())
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("ship-routines.broken-")
        })
        .expect("a note about the unreadable file");
    let note = std::fs::read_to_string(kept.path()).unwrap();
    assert!(note.contains("unreadable"));
}

#[path = "visibility_tests.rs"]
mod visibility_tests;

#[test]
fn a_moment_is_not_sent_while_the_one_before_is_unread() {
    let dir = Dir::new();
    let (asked, calls) = fake_calls(json!({"unread": true}));
    let shared = service(&dir, calls);
    let send = Effect::Send {
        who: "m0".into(),
        id: "aboard-m0".into(),
    };
    service::dispatch(&shared, vec![send]);
    let sent = asked.lock().unwrap();
    assert!(sent.iter().all(|(_, op, _)| op == "unread"), "{sent:?}");
}

#[test]
fn somebody_aboard_can_look_where_they_are_and_nobody_else_can() {
    let dir = Dir::new();
    let shared = running(&dir);
    let service = shared.lock().unwrap();
    let seen = service.scene("m0").expect("aboard");
    assert!(seen.starts_with("Ship time "), "{seen}");
    assert!(seen.contains("Who you are"), "{seen}");
    assert!(service.scene("nobody").is_none());
}

#[test]
fn every_offer_is_told_with_its_sides_however_full_the_room_is() {
    let joint = |beside: u8| json!({"joint": format!("{beside}.0"), "beside": beside});
    let offers: Vec<Value> = the_rest()
        .into_iter()
        .map(|id| json!({"compartment": id, "price": 3, "joints": [joint(1), joint(10)]}))
        .chain([json!({"compartment": 26, "price": 75, "joints": [joint(1), joint(1)]})])
        .collect();
    let answer = json!({"materials": 90, "building": null, "offers": offers});
    let mut cx = context(3);
    ship::surroundings(&fake_calls(answer).1, &mut cx, Default::default());
    let mut st = State::new(5);
    model::run(&mut st, &cx, 0.0);
    st.people[0].told = "x".repeat(800);
    let now = model::scene::scenes(&st, &cx)["m0"].now.clone();
    assert!(
        now.ends_with("beside Cockpit: Observation Deck 75; not yet: Living Quarters."),
        "{now}"
    );
    assert!(
        now.contains("beside Cockpit or Living Quarters: Navigation 3, Council 3, "),
        "{now}"
    );
    assert!(now.contains("Crew Quarters 3; "), "{now}");
}

#[test]
fn what_is_not_offered_is_told_as_not_yet_and_nothing_while_one_is_built() {
    let told = |building: Value| {
        let answer = json!({"materials": 0, "building": building, "offers": []});
        let mut cx = context(3);
        ship::surroundings(&fake_calls(answer).1, &mut cx, Default::default());
        cx.offers
    };
    let now = told(json!(null));
    assert!(
        now.starts_with("You have 0 materials; not yet: Navigation, "),
        "{now}"
    );
    assert!(!now.contains("Cockpit"), "{now}");
    assert_eq!(told(json!({"compartment": 2, "seconds": 5})), "");
}

/// Every compartment but the cabin, the living quarters and the last one.
fn the_rest() -> Vec<u8> {
    (2..=25).filter(|id| *id != 10).collect()
}

#[test]
fn an_order_beside_a_compartment_takes_its_free_door() {
    let yard = json!({"materials": 9, "building": null, "offers": [
        {"compartment": 11, "price": 6, "joints": [
            {"joint": "1.2", "beside": 1}, {"joint": "10.1", "beside": 10}]}]});
    let order = |room, beside| Effect::Build {
        who: "m0".into(),
        name: "Member 0".into(),
        room,
        beside,
    };
    let (asked, calls) = fake_calls(yard);
    let input = |effect: &Effect| {
        ship::call(&calls, effect).unwrap();
        asked.lock().unwrap().last().unwrap().2.clone()
    };
    assert_eq!(
        input(&order(11, Some(10))),
        json!({"compartment": 11, "joint": "10.1"})
    );
    assert_eq!(input(&order(11, None)), json!({"compartment": 11}));
    // Not on offer at all: the yard says why.
    assert_eq!(input(&order(12, Some(1))), json!({"compartment": 12}));
    let refused = ship::call(&calls, &order(11, Some(13))).unwrap();
    assert_eq!(refused["outcome"], "refused");
    assert_eq!(asked.lock().unwrap().last().unwrap().1, "offers");
}

#[test]
fn a_world_saved_before_the_news_opens_with_everybody_and_announces_nothing() {
    let dir = Dir::new();
    let shared = running(&dir);
    let (mut saved, things) = {
        let s = shared.lock().unwrap();
        (json!(s.state), s.state.things.len())
    };
    let fields = saved.as_object_mut().unwrap();
    fields.remove("known").unwrap();
    fields.remove("newest").unwrap();
    // An order still queued, written with the door it was to take.
    saved["people"][0]["steps"] = json!([{"Build": {"room": "Galley", "joint": "1.2"}}]);
    std::fs::write(dir.0.join("state/ship-routines.json"), saved.to_string()).unwrap();
    let again = service(&dir, fake_calls(json!({})).1);
    let mut s = again.lock().unwrap();
    assert_eq!((s.state.people.len(), s.state.things.len()), (3, things));
    let queued = &s.state.people[0].steps[0];
    assert!(matches!(
        queued,
        model::decision::Act::Build { beside: None, .. }
    ));
    let mut cx = context(3);
    cx.modules.insert(10);
    s.poll(Some(cx), Instant::now(), 0, false);
    assert_eq!(s.state.newest, None);
    assert_eq!(s.state.known, [1, 10].into());
}
