use super::model::{Catalog, Context, Effect, Member, State};
use super::service::{SLICE_ID, Service};
use super::ship::Calls;
use super::*;
use app_platform::storage::{SliceStore, Store};
use axum::{
    body::{Body, to_bytes},
    http::Request,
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

fn running(dir: &Dir) -> Shared {
    let shared = service(dir, fake_calls(json!({})).1);
    shared
        .lock()
        .unwrap()
        .poll(Some(context(3)), Instant::now(), 0, false, vec![]);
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
    assert_eq!(
        (&snap["paused"], &snap["alive"]),
        (&json!(false), &json!(true))
    );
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
    for (path, payload) in [
        ("/initiative", json!({"enabled": false})),
        (
            "/order",
            json!({"id": "m1", "steps": [{"pose": "sit-floor"}]}),
        ),
        ("/hold", json!({"id": "m1", "hold": true})),
    ] {
        let by = |auth| post_as(path, payload.clone(), auth);
        assert_eq!(send(&app, by(None)).await.0, StatusCode::UNAUTHORIZED);
        for external in [false, true] {
            let member = Some(access(false, external));
            assert_eq!(send(&app, by(member)).await.0, StatusCode::FORBIDDEN);
        }
        assert_eq!(
            send(&app, by(Some(access(true, false)))).await.0,
            StatusCode::OK
        );
    }
    let ghost = post_as(
        "/hold",
        json!({"id": "ghost", "hold": true}),
        Some(access(true, false)),
    );
    assert_eq!(send(&app, ghost).await.0, StatusCode::NOT_FOUND);
    let at = shared.lock().unwrap().state.clone();
    drop((app, shared));
    let again = service(&dir, fake_calls(json!({})).1);
    let s = again.lock().unwrap();
    assert!(!s.state.alive && s.state.person("m1").unwrap().hold);
    assert_eq!((s.state.people.len(), s.state.t), (3, at.t));
    assert_eq!(s.state.things, at.things);
}

#[test]
fn pause_stops_the_world_and_keeps_what_was_decided_for_later() {
    let dir = Dir::new();
    let shared = service(&dir, fake_calls(json!({})).1);
    let mut s = shared.lock().unwrap();
    let now = Instant::now();
    s.poll(Some(context(2)), now, 0, false, vec![]);
    let decided = vec![app_core::living::Decision {
        who: "m0".into(),
        act: r#"{"action":"aboard","steps":[{"pose":"sit-floor"}]}"#.into(),
    }];
    s.poll(Some(context(2)), now, 1, true, decided);
    assert_eq!(s.state.person("m0").unwrap().pose, "stand");
    assert_eq!(s.snapshot()["paused"], true);
    s.poll(
        Some(context(2)),
        now + Duration::from_secs(1),
        2,
        false,
        vec![],
    );
    assert_eq!(s.state.person("m0").unwrap().pose, "sit-floor");
}

#[test]
fn a_moment_is_one_letter_asked_only_while_somebody_looks() {
    let dir = Dir::new();
    let (asked, calls) = fake_calls(json!({"state": "waiting"}));
    let shared = service(&dir, calls);
    let now = Instant::now();
    let tick = |second: u64| {
        let effects = shared.lock().unwrap().poll(
            Some(context(1)),
            now + Duration::from_secs(second),
            0,
            false,
            vec![],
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
    assert_eq!(sent[0].2["agent"], "m0");
}

#[test]
fn a_pause_that_comes_between_the_letters_of_a_tick_holds_the_rest() {
    let dir = Dir::new();
    let (asked, calls) = fake_calls(json!({"state": "waiting"}));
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
    assert_eq!(sent.len(), 1, "{sent:?}");
}

#[test]
fn furniture_refused_by_decor_is_told_to_the_person() {
    let dir = Dir::new();
    let (asked, calls) = fake_calls(json!({"outcome": "refused", "message": "A wall."}));
    let shared = service(&dir, calls);
    let now = Instant::now();
    let decided = vec![app_core::living::Decision {
        who: "m0".into(),
        act: r#"{"steps":[{"move":"pilot table","x":5.2,"y":-3}]}"#.into(),
    }];
    let mut effects = vec![];
    for second in 0..60 {
        let decided = if second == 1 { decided.clone() } else { vec![] };
        let at = now + Duration::from_secs(second);
        let mut s = shared.lock().unwrap();
        s.observe(at, 0, false);
        effects.extend(s.poll(Some(context(1)), at, 0, false, decided));
    }
    effects.retain(|e| matches!(e, Effect::Move { .. }));
    service::dispatch(&shared, effects);
    assert_eq!(asked.lock().unwrap()[0].1, "crew_move");
    let s = shared.lock().unwrap();
    assert_eq!(s.state.person("m0").unwrap().told, "A wall.");
}

#[tokio::test]
async fn a_rearrangement_by_the_crew_can_be_put_back_once() {
    let _pause = app_platform::work::pause_test_guard().await;
    let dir = Dir::new();
    let (asked, calls) = fake_calls(json!({"outcome": "written"}));
    let shared = service(&dir, calls);
    let now = Instant::now();
    let decided = vec![app_core::living::Decision {
        who: "m0".into(),
        act: r#"{"steps":[{"move":"pilot table","x":5.2,"y":-3}]}"#.into(),
    }];
    let mut effects = vec![];
    for second in 0..60 {
        let decided = if second == 1 { decided.clone() } else { vec![] };
        let at = now + Duration::from_secs(second);
        let mut s = shared.lock().unwrap();
        s.observe(at, 0, false);
        effects.extend(s.poll(Some(context(1)), at, 0, false, decided));
    }
    effects.retain(|e| matches!(e, Effect::Move { .. }));
    service::dispatch(&shared, effects);
    let app = routes(Arc::clone(&shared));
    let snap = send(&app, get_as("/", Some(true))).await.1;
    let moved = snap["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "moved")
        .expect("a move among the events");
    let id = moved["params"]["id"].clone();
    assert!(moved.get("undo").is_none());
    let back = || post_as("/revert", json!({"id": id}), Some(access(true, false)));
    assert_eq!(send(&app, back()).await.0, StatusCode::OK);
    assert_eq!(asked.lock().unwrap().last().unwrap().1, "revert");
    assert_eq!(send(&app, back()).await.0, StatusCode::NOT_FOUND);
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
fn a_letter_that_cannot_be_looked_after_is_still_out_and_a_decision_does_not_take_it_back() {
    let dir = Dir::new();
    let calls: Calls = Arc::new(|_, _, op, _| match op {
        "send" => Ok(json!({"state": "waiting"})),
        _ => Err((StatusCode::SERVICE_UNAVAILABLE, "down".into())),
    });
    let shared = service(&dir, calls);
    let now = Instant::now();
    let tick = |second: u64, decided| {
        let at = now + Duration::from_secs(second);
        let effects = {
            let mut s = shared.lock().unwrap();
            s.observe(at, 0, false);
            s.poll(Some(context(1)), at, 0, false, decided)
        };
        service::dispatch(&shared, effects);
    };
    tick(0, vec![]);
    let letter = || {
        shared
            .lock()
            .unwrap()
            .state
            .person("m0")
            .unwrap()
            .letter
            .clone()
    };
    let sent = letter().expect("a moment for somebody who has just come aboard");
    let decided = app_core::living::Decision {
        who: "m0".into(),
        act: r#"{"steps":[{"pose":"sit-floor"}]}"#.into(),
    };
    tick(10, vec![decided]);
    tick(20, vec![]);
    assert_eq!(letter(), Some(sent));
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
    s.poll(Some(cx), Instant::now(), 0, false, vec![]);
    assert_eq!(s.state.newest, None);
    assert_eq!(s.state.known, [1, 10].into());
}
