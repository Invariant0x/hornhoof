use super::*;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use std::sync::atomic::{AtomicU64, Ordering};
use tower::ServiceExt;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Dir(std::path::PathBuf);
impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "hornhoof-routines-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
    fn store(&self) -> SliceStore {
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

/// The decor owner stood in for by an in-memory record: it applies the two operations the way decor does
/// (decor's own tests cover the rules), so these tests check what routines asks for and how it handles the answers.
fn fake_decor(initial: Value) -> (Arc<Mutex<Value>>, Decor) {
    let record = Arc::new(Mutex::new(initial));
    let seen = Arc::clone(&record);
    let decor: Decor = Arc::new(move |_who, op, input| {
        let mut value = seen.lock().unwrap();
        let items = value["items"].as_array_mut().unwrap();
        let at = items.iter().position(|e| e["code"] == input["code"]);
        match (op, at) {
            ("crew_move", Some(k)) => items[k] = input["to"].clone(),
            ("crew_move", None) => items.push(input["to"].clone()),
            ("revert", Some(k))
                if items[k]["x"] == input["to"]["x"]
                    && items[k]["y"] == input["to"]["y"]
                    && items[k]["turn"] == input["to"]["turn"] =>
            {
                if input["from"].is_null() {
                    items.remove(k);
                } else {
                    items[k] = input["from"].clone();
                }
            }
            ("revert", None) if input["from"].is_null() => {
                return Ok(json!({"outcome": "unchanged"}));
            }
            ("revert", _) => return Ok(json!({"outcome": "mismatch"})),
            _ => return Ok(json!({"outcome": "unchanged"})),
        }
        Ok(json!({"outcome": "written", "revision": 2}))
    });
    (record, decor)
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
fn anonymous() -> Access {
    Access {
        user: None,
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn get(uri: &str, auth: Option<Access>) -> Request<Body> {
    let mut req = Request::get(uri)
        .header(header::HOST, "127.0.0.1:3000")
        .header("sec-fetch-site", "same-origin")
        .body(Body::empty())
        .unwrap();
    if let Some(a) = auth {
        req.extensions_mut().insert(a);
    }
    req
}
fn post(path: &str, payload: Value, auth: Option<Access>) -> Request<Body> {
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
async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn context(cat: &Arc<Catalog>, n: usize) -> Context {
    let mut cx = Context::new(cat.clone());
    for i in 0..n {
        cx.members.push(Member {
            id: format!("m{i}"),
            name: format!("Member {i}"),
            kind: "human".into(),
        });
    }
    cx
}
fn service(dir: &Dir, commit: Decor) -> Shared {
    Arc::new(Mutex::new(Service::open(
        dir.store(),
        Arc::new(Catalog::load()),
        42,
        commit,
    )))
}
fn running(dir: &Dir, seconds: u64) -> Shared {
    let (_, commit) = fake_decor(json!({"rooms": [], "items": []}));
    let shared = service(dir, commit);
    {
        let mut s = shared.lock().unwrap();
        let cat = s.catalog();
        let t0 = Instant::now();
        s.tick(0.0, false, context(&cat, 3), t0);
        for k in 1..=seconds {
            s.tick(1.0, false, context(&cat, 3), t0 + Duration::from_secs(k));
        }
    }
    shared
}

#[tokio::test]
async fn reading_needs_a_login_and_unchanged_revisions_answer_204() {
    let _pause = app_platform::work::pause_test_guard().await;
    let dir = Dir::new();
    let app = routes(running(&dir, 30));
    assert_eq!(send(&app, get("/", None)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        send(&app, get("/", Some(anonymous()))).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, snap) = send(&app, get("/", Some(access(false, false)))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap["people"].as_array().unwrap().len(), 3);
    assert!(snap["items"].as_array().unwrap().len() >= 10);
    assert_eq!(snap["paused"], false);
    assert_eq!(snap["initiative"], true);
    for key in [
        "revision",
        "seconds",
        "surfaces",
        "goods",
        "events",
        "initiatives",
    ] {
        assert!(snap.get(key).is_some(), "snapshot lacks {key}");
    }
    let rev = snap["revision"].as_u64().unwrap();
    let (status, _) = send(
        &app,
        get(&format!("/?since={rev}"), Some(access(false, false))),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(
        &app,
        get(&format!("/?since={}", rev - 1), Some(access(false, false))),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn only_the_local_owner_may_command_the_crew() {
    let dir = Dir::new();
    let app = routes(running(&dir, 5));
    for (path, payload) in [
        ("/initiative", json!({"enabled": false})),
        ("/hold", json!({"id": "m0", "hold": true})),
        ("/revert", json!({"id": "x"})),
    ] {
        assert_eq!(
            send(&app, post(path, payload.clone(), None)).await.0,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
        assert_eq!(
            send(
                &app,
                post(path, payload.clone(), Some(access(false, false)))
            )
            .await
            .0,
            StatusCode::FORBIDDEN,
            "{path} member"
        );
        assert_eq!(
            send(&app, post(path, payload, Some(access(true, true))))
                .await
                .0,
            StatusCode::FORBIDDEN,
            "{path} external owner"
        );
    }
    // A missing bridge header is refused even for the owner.
    let mut bare = post(
        "/initiative",
        json!({"enabled": false}),
        Some(access(true, false)),
    );
    bare.headers_mut().remove("x-hornhoof");
    assert_eq!(send(&app, bare).await.0, StatusCode::FORBIDDEN);
    let (status, body) = send(
        &app,
        post(
            "/initiative",
            json!({"enabled": "yes"}),
            Some(access(true, false)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["error"].is_string());
}

#[tokio::test]
async fn initiative_and_hold_change_the_snapshot_and_survive_a_restart() {
    let dir = Dir::new();
    let shared = running(&dir, 20);
    let app = routes(Arc::clone(&shared));
    let owner = || Some(access(true, false));
    let before = shared.lock().unwrap().state.revision;
    let (status, snap) = send(
        &app,
        post("/initiative", json!({"enabled": false}), owner()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap["initiative"], false);
    assert!(snap["revision"].as_u64().unwrap() > before);
    let (status, snap) = send(
        &app,
        post("/hold", json!({"id": "m1", "hold": true}), owner()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(snap["revision"].as_u64().unwrap() > before + 1);
    assert_eq!(
        send(
            &app,
            post("/hold", json!({"id": "ghost", "hold": true}), owner())
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let at = shared.lock().unwrap().state.t;
    drop(app);
    drop(shared);
    // Restart: the same file resumes from the same moment, with the same switches.
    let (_, commit) = fake_decor(json!({"items": []}));
    let again = service(&dir, commit);
    let s = again.lock().unwrap();
    assert_eq!(s.state.t, at);
    assert!(!s.state.initiative);
    assert!(s.state.people.iter().any(|p| p.id == "m1" && p.hold));
    assert_eq!(s.state.people.len(), 3);
    model::check(&s.state, &Catalog::load()).unwrap();
}

#[test]
fn pause_stops_the_simulation_and_is_reported() {
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"items": []}));
    let mut s = Service::open(dir.store(), Arc::new(Catalog::load()), 1, commit);
    let cat = s.catalog();
    let now = Instant::now();
    s.tick(0.0, false, context(&cat, 3), now);
    s.tick(10.0, false, context(&cat, 3), now);
    let t = s.state.t;
    assert_eq!(t, 10.0);
    let items = serde_json::to_value(&s.state.items).unwrap();
    let before = s.state.revision;
    for k in 1..=50 {
        s.tick(10.0, true, context(&cat, 3), now + Duration::from_secs(k));
    }
    assert_eq!(s.state.t, t, "paused time must not pass");
    assert_eq!(serde_json::to_value(&s.state.items).unwrap(), items);
    assert!(s.paused && s.snapshot()["paused"] == true);
    assert_eq!(
        s.state.revision,
        before + 1,
        "only the pause itself is a change"
    );
    // Resuming does not replay the pause: the next step is just its own dt.
    s.tick(1.0, false, context(&cat, 3), now + Duration::from_secs(60));
    assert_eq!(s.state.t, t + 1.0);
    assert_eq!(s.snapshot()["paused"], false);
}

fn crew_group(by: Option<&str>) -> Value {
    let mut v = json!({"code": 2, "room": 1, "x": 5.2, "y": -3.0, "turn": 0});
    if let Some(by) = by {
        v["by"] = by.into();
    }
    v
}
fn initiative_for(state: &mut Life) -> String {
    let to = Placement {
        code: 2,
        room: 1,
        x: 5.2,
        y: -3.0,
        turn: 0,
        hidden: None,
        by: Some("m0".into()),
    };
    state.pending.push(model::Pending {
        id: "init-9".into(),
        by: "m0".into(),
        code: 2,
        reason: "route".into(),
        from: None,
        to,
        gain: 12.0,
    });
    model::apply_furniture_result(state, "init-9", Ok(()));
    "init-9".into()
}

#[tokio::test]
async fn revert_writes_the_decor_record_as_the_owner_and_stops_the_crew_for_good() {
    let dir = Dir::new();
    let (decor, commit) = fake_decor(
        json!({"rooms": [1], "items": [crew_group(Some("m0")), {"code": 7, "room": 2, "x": 1.0, "y": 1.0, "turn": 0}]}),
    );
    let shared = service(&dir, commit);
    let id = initiative_for(&mut shared.lock().unwrap().state);
    let app = routes(Arc::clone(&shared));
    assert_eq!(
        send(
            &app,
            post("/revert", json!({"id": id}), Some(access(false, false)))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &app,
            post(
                "/revert",
                json!({"id": "unknown"}),
                Some(access(true, false))
            )
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (status, snap) = send(
        &app,
        post("/revert", json!({"id": id}), Some(access(true, false))),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{snap}");
    assert_eq!(snap["initiatives"][0]["state"], "reverted");
    // The group is back at home (no record) and the captain's other group is untouched.
    let items = decor.lock().unwrap()["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 1);
    assert_eq!(items[0]["code"], 7);
    assert!(shared.lock().unwrap().state.reverted.contains(&2));
    // Reverting twice is a conflict, not a second write.
    assert_eq!(
        send(
            &app,
            post("/revert", json!({"id": id}), Some(access(true, false)))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn revert_refuses_when_the_captain_moved_the_group_meanwhile() {
    let dir = Dir::new();
    let moved = json!({"code": 2, "room": 1, "x": 6.0, "y": -2.0, "turn": 1});
    let (decor, commit) = fake_decor(json!({"rooms": [1], "items": [moved.clone()]}));
    let shared = service(&dir, commit);
    let id = initiative_for(&mut shared.lock().unwrap().state);
    let app = routes(shared);
    let (status, _) = send(
        &app,
        post("/revert", json!({"id": id}), Some(access(true, false))),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        decor.lock().unwrap()["items"][0],
        moved,
        "the captain's pose is kept"
    );
}

#[test]
fn context_reads_crew_working_executors_and_layout_from_records() {
    let cat = Arc::new(Catalog::load());
    let records = |key: &str| -> Option<Value> {
        match key {
            "shared/crew" => Some(
                json!({"members": [{"id": "a", "name": "Ada", "kind": "human"}, {"id": "b", "name": "Bot", "kind": "agent"}, {"broken": true}]}),
            ),
            "shared/assignments" => Some(json!({"items": [
                {"status": "active", "ownerIds": ["b"]}, {"status": "done", "ownerIds": ["a"]}, {"status": "pending", "ownerIds": ["a"]}]})),
            DECOR => Some(json!({"items": [crew_group(None), {"nonsense": 1}]})),
            _ => None,
        }
    };
    let cx = context_from(&records, BTreeSet::from([1, 10]), cat);
    assert_eq!(cx.members.len(), 1);
    assert_eq!(cx.members[0].id, "b");
    assert_eq!(cx.working, BTreeSet::from(["b".to_owned()]));
    assert_eq!(cx.layout.len(), 1);
    assert!(cx.layout[0].by.is_none());
    assert!(cx.modules.contains(&10));
}

#[test]
fn no_characters_or_reserved_places_for_humans_or_excluded_agents() {
    let records = |key: &str| {
        (key == "shared/crew").then(|| {
            json!({
                "members": [
                    {"id":"captain","kind":"human","name":"Owner"},
                    {"id":"guest","kind":"human","name":"Guest"},
                    {"id":"other","name":"Legacy entry"},
                    {"id":"left","kind":"agent","name":"Former","excluded":{"at":1}},
                    {"id":"bot","kind":"agent","name":"Bot"}
                ]
            })
        })
    };
    let cat = Arc::new(Catalog::load());
    let cx = context_from(&records, BTreeSet::new(), cat.clone());
    assert_eq!(cx.members.len(), 1);
    assert_eq!(cx.members[0].id, "bot");
    assert!(cx.lost.contains("left"));
    let humans =
        |_: &str| Some(json!({"members": [{"id":"captain","kind":"human","name":"Owner"}]}));
    assert!(
        context_from(&humans, BTreeSet::new(), cat)
            .members
            .is_empty()
    );
}

#[test]
fn an_unusable_state_file_is_preserved_before_a_new_life_starts() {
    let cat = Arc::new(Catalog::load());
    // Valid JSON that is not a valid state: the very content is kept.
    let dir = Dir::new();
    dir.store()
        .write_json(PATH, &json!({"seed": "nonsense"}))
        .unwrap();
    let (_, commit) = fake_decor(json!({"items": []}));
    let s = Service::open(dir.store(), cat.clone(), 5, commit);
    assert_eq!(s.state.seed, 5, "a new life starts");
    let kept = std::fs::read_dir(dir.0.join("state"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("ship-routines.broken-"))
        .collect::<Vec<_>>();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let copy: Value = dir
        .store()
        .read_json(&format!("state/{}", kept[0]))
        .unwrap()
        .unwrap();
    assert_eq!(copy, json!({"seed": "nonsense"}));
    // A state that parses but breaks an invariant is kept too.
    let dir = Dir::new();
    let mut bad = Life::new(9);
    bad.goods.tea = -4;
    dir.store()
        .write_json(PATH, &model::to_persisted(&bad))
        .unwrap();
    let (_, commit) = fake_decor(json!({"items": []}));
    let s = Service::open(dir.store(), cat.clone(), 5, commit);
    assert_eq!(s.state.seed, 5);
    assert!(
        std::fs::read_dir(dir.0.join("state"))
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e
                .file_name()
                .to_string_lossy()
                .starts_with("ship-routines.broken-"))
    );
    // Syntactically broken text cannot be copied through the store: it is described instead.
    let dir = Dir::new();
    std::fs::create_dir_all(dir.0.join("state")).unwrap();
    std::fs::write(dir.0.join("state/ship-routines.json"), "{ not json").unwrap();
    let (_, commit) = fake_decor(json!({"items": []}));
    let s = Service::open(dir.store(), cat, 5, commit);
    assert_eq!(s.state.seed, 5);
    let note = std::fs::read_dir(dir.0.join("state"))
        .unwrap()
        .filter_map(|e| e.ok())
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("ship-routines.broken-")
        })
        .expect("a note about the unreadable file");
    assert!(
        std::fs::read_to_string(note.path())
            .unwrap()
            .contains("unreadable")
    );
}

#[tokio::test]
async fn nested_under_the_world_prefix_the_snapshot_lives_at_the_path_without_a_slash() {
    let _pause = app_platform::work::pause_test_guard().await;
    let dir = Dir::new();
    let app = Router::new().nest("/api/directions/ship/routines", routes(running(&dir, 5)));
    let (status, snap) = send(
        &app,
        get("/api/directions/ship/routines", Some(access(false, false))),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap["people"].as_array().unwrap().len(), 3);
    let rev = snap["revision"].as_u64().unwrap();
    let (status, _) = send(
        &app,
        get(
            &format!("/api/directions/ship/routines?since={rev}"),
            Some(access(false, false)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(
        &app,
        post(
            "/api/directions/ship/routines/initiative",
            json!({"enabled": false}),
            Some(access(true, false)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

fn broken_files(dir: &Dir) -> usize {
    std::fs::read_dir(dir.0.join("state"))
        .map(|d| {
            d.filter_map(|e| e.ok())
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("ship-routines.broken-")
                })
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn opening_after_a_catalog_change_keeps_people_and_time() {
    let cat = Arc::new(Catalog::load());
    let dir = Dir::new();
    let (t, names) = {
        let (_, commit) = fake_decor(json!({"items": []}));
        let mut s = Service::open(dir.store(), cat.clone(), 11, commit);
        let t0 = Instant::now();
        let mut cx = context(&cat, 3);
        cx.modules = BTreeSet::from([1, 10]);
        s.tick(0.0, false, cx.clone(), t0);
        s.tick(2000.0, false, cx, t0 + Duration::from_secs(5));
        // An item on a slot the new catalog no longer has.
        let k = s
            .state
            .items
            .iter()
            .position(|i| matches!(i.at, model::Place::Surface { .. }))
            .unwrap();
        s.state.items[k].at = model::Place::Surface {
            surface: "01-shelf".into(),
            slot: 50,
        };
        s.state.revision += 1;
        s.save();
        (
            s.state.t,
            s.state
                .people
                .iter()
                .map(|p| p.id.clone())
                .collect::<Vec<_>>(),
        )
    };
    let (_, commit) = fake_decor(json!({"items": []}));
    let s = Service::open(dir.store(), cat.clone(), 99, commit);
    assert_eq!(s.state.seed, 11, "the same life, not a new one");
    assert_eq!(s.state.t, t);
    assert_eq!(
        s.state
            .people
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>(),
        names
    );
    model::check(&s.state, &cat).unwrap();
    assert!(s.state.events.iter().any(|e| e.key == "life.migrated"));
    assert_eq!(broken_files(&dir), 0);
    // Persisted: the next start needs no migration.
    let (_, commit) = fake_decor(json!({"items": []}));
    let again = Service::open(dir.store(), cat, 99, commit);
    assert_eq!(again.state.seed, 11);
}

/// The evacuation order is process-wide: tests that raise or read it take turns.
static ALARM: Mutex<()> = Mutex::new(());
fn alarm_turn() -> std::sync::MutexGuard<'static, ()> {
    let guard = ALARM.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = app_core::alarm::current() {
        app_core::alarm::clear(a.id);
    }
    guard
}
fn with_rooms(cat: &Arc<Catalog>, n: usize, rooms: &[u8]) -> Context {
    let mut cx = context(cat, n);
    cx.modules = rooms.iter().copied().collect();
    cx
}
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

#[test]
fn muster_is_the_owners_order_validated_visible_and_lifted_by_the_all_clear() {
    let _turn = alarm_turn();
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"rooms": [], "items": []}));
    let shared = service(&dir, commit);
    let cat = shared.lock().unwrap().catalog();
    let t0 = Instant::now();
    {
        let mut s = shared.lock().unwrap();
        s.tick(0.0, false, with_rooms(&cat, 3, &[1, 10]), t0);
        s.tick(
            5.0,
            false,
            with_rooms(&cat, 3, &[1, 10]),
            t0 + Duration::from_secs(5),
        );
    }
    let app = routes(shared.clone());
    block_on(async {
        let _pause = app_platform::work::pause_test_guard().await;
        for path in ["/muster", "/muster/clear"] {
            let payload = json!({"rooms": [10]});
            assert_eq!(
                send(&app, post(path, payload.clone(), None)).await.0,
                StatusCode::UNAUTHORIZED,
                "{path}"
            );
            assert_eq!(
                send(
                    &app,
                    post(path, payload.clone(), Some(access(false, false)))
                )
                .await
                .0,
                StatusCode::FORBIDDEN,
                "{path} member"
            );
            assert_eq!(
                send(&app, post(path, payload, Some(access(true, true))))
                    .await
                    .0,
                StatusCode::FORBIDDEN,
                "{path} external owner"
            );
        }
        let owner = || Some(access(true, false));
        for bad in [
            json!({"rooms": []}),
            json!({"rooms": [99]}),
            json!({"rooms": [10], "safe": 10}),
            json!({"rooms": [10], "safe": 77}),
            json!({"rooms": [10], "extra": 1}),
            json!({"safe": 1}),
        ] {
            assert_eq!(
                send(&app, post("/muster", bad.clone(), owner())).await.0,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{bad}"
            );
        }
        assert!(
            app_core::alarm::current().is_none(),
            "nothing was raised by refused orders"
        );
        assert_eq!(
            send(&app, post("/muster/clear", json!({}), owner()))
                .await
                .0,
            StatusCode::CONFLICT,
            "nothing to clear"
        );
        // Paused game: no muster.
        shared.lock().unwrap().paused = true;
        assert_eq!(
            send(&app, post("/muster", json!({"rooms": [10]}), owner()))
                .await
                .0,
            StatusCode::CONFLICT
        );
        shared.lock().unwrap().paused = false;
        // The order itself.
        let (status, _) = send(
            &app,
            post("/muster", json!({"rooms": [10], "safe": 1}), owner()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let live = app_core::alarm::current().expect("raised");
        assert_eq!(
            (
                live.rooms.iter().copied().collect::<Vec<_>>(),
                live.safe,
                live.reason.as_str(),
                live.by.as_str()
            ),
            (vec![10], Some(1), "muster", "N")
        );
        // The simulation picks it up on its next tick and the snapshot shows it.
        {
            let mut s = shared.lock().unwrap();
            let mut cx = with_rooms(&cat, 3, &[1, 10]);
            cx.alarm = current_alarm();
            s.tick(1.0, false, cx, t0 + Duration::from_secs(6));
        }
        let (_, snap) = send(&app, get("/", Some(access(false, false)))).await;
        assert_eq!(snap["alarm"]["rooms"], json!([10]));
        assert_eq!(snap["alarm"]["safe"], 1);
        assert_eq!(snap["alarm"]["reason"], "muster");
        assert!(
            snap["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["key"] == "evacuation.start")
        );
        // All clear.
        let (status, _) = send(&app, post("/muster/clear", json!({}), owner())).await;
        assert_eq!(status, StatusCode::OK);
        assert!(app_core::alarm::current().is_none());
        {
            let mut s = shared.lock().unwrap();
            s.tick(
                1.0,
                false,
                with_rooms(&cat, 3, &[1, 10]),
                t0 + Duration::from_secs(7),
            );
        }
        let (_, snap) = send(&app, get("/", Some(access(false, false)))).await;
        assert!(snap.get("alarm").is_none());
        assert!(
            snap["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["key"] == "evacuation.over")
        );
    });
}

#[test]
fn an_evacuation_in_force_is_saved_and_raised_again_after_a_restart() {
    let _turn = alarm_turn();
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"rooms": [], "items": []}));
    let cat = Arc::new(Catalog::load());
    let t0 = Instant::now();
    {
        let mut s = Service::open(dir.store(), cat.clone(), 5, commit.clone());
        s.tick(0.0, false, with_rooms(&cat, 3, &[1, 10]), t0);
        app_core::alarm::raise(
            BTreeSet::from([10]),
            Some(1),
            "breach",
            "directions/ship/evacuation",
        )
        .unwrap();
        let mut cx = with_rooms(&cat, 3, &[1, 10]);
        cx.alarm = current_alarm();
        s.tick(2.0, false, cx, t0 + Duration::from_secs(2));
        s.save();
    }
    // The process restarts: the in-memory order is gone, the saved life remembers it.
    if let Some(a) = app_core::alarm::current() {
        app_core::alarm::clear(a.id);
    }
    let s = Service::open(dir.store(), cat.clone(), 99, commit.clone());
    let back = app_core::alarm::current().expect("the evacuation is raised again at start");
    assert_eq!(
        (
            back.rooms.iter().copied().collect::<Vec<_>>(),
            back.safe,
            back.reason.as_str(),
            back.by.as_str()
        ),
        (vec![10], Some(1), "breach", "directions/ship/evacuation")
    );
    assert_eq!(s.state.alarm.as_ref().map(|a| a.id), Some(back.id));
    // Somebody else's order already in force is left alone.
    let other = app_core::alarm::raise(BTreeSet::from([1]), None, "other", "x").unwrap();
    let again = Service::open(dir.store(), cat, 99, commit);
    assert_eq!(app_core::alarm::current().map(|a| a.id), Some(other));
    drop(again);
    app_core::alarm::clear(other);
}

#[test]
fn characters_are_republished_only_when_people_or_relations_change() {
    let _turn = super::super::instructions::TURN
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"rooms": [], "items": []}));
    let cat = Arc::new(Catalog::load());
    let mut s = Service::open(dir.store(), cat.clone(), 8, commit);
    assert!(
        s.characters_changed().is_none(),
        "nobody aboard yet, nothing to publish"
    );
    let t0 = Instant::now();
    s.tick(0.0, false, with_rooms(&cat, 3, &[1, 10]), t0);
    let first = s.characters_changed().expect("people appeared");
    assert_eq!(first.len(), 3);
    for c in &first {
        assert!(
            c.lines[0].starts_with("Patience ")
                && c.lines[1].starts_with("Терпение ")
                && c.lines[2].starts_with("Paciência ")
        );
        assert!(
            c.lines
                .iter()
                .all(|l| l.chars().count() <= app_core::character::MAX_LINE)
        );
    }
    assert!(s.characters_changed().is_none(), "nothing changed since");
    s.state.relations.insert(model::pair_key("m0", "m1"), 70.0);
    s.state.friends.insert(model::pair_key("m0", "m1"));
    let next = s
        .characters_changed()
        .expect("a friendship changes the line");
    let m0 = next.iter().find(|c| c.id == "m0").unwrap();
    assert!(m0.lines[0].contains("close to Member 1"), "{}", m0.lines[0]);
    assert!(s.characters_changed().is_none());
    // Wiring check: what is published is readable through the shared registry.
    app_core::character::publish(next.clone());
    assert!(
        app_core::character::of("m0").is_some_and(|c| c.line("ru").contains("дружит с Member 1"))
    );
    app_core::character::publish(Vec::new());
}

#[test]
fn the_agent_block_is_readable_by_the_owner_and_the_member_only() {
    let _turn = super::super::instructions::TURN
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"rooms": [], "items": []}));
    let cat = Arc::new(Catalog::load());
    let shared = service(&dir, commit);
    {
        let mut s = shared.lock().unwrap();
        let mut cx = context(&cat, 3);
        cx.members[1].kind = "agent".into();
        s.tick(0.0, false, cx, Instant::now());
    }
    app_core::character::publish(vec![app_core::character::Character {
        id: "m1".into(),
        lines: [
            "Patience 3/5; tea".into(),
            "Терпение 3/5; чай".into(),
            "Paciência 3/5; chá".into(),
        ],
    }]);
    let app = routes(shared);
    block_on(async {
        assert_eq!(
            send(&app, get("/character/m1", None)).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(&app, get("/character/m1", Some(access(false, false))))
                .await
                .0,
            StatusCode::FORBIDDEN,
            "another member"
        );
        let (status, body) = send(
            &app,
            get("/character/m1?lang=ru", Some(access(true, false))),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let text = body["text"].as_str().unwrap();
        assert!(
            text.starts_with("Характер на борту") && text.ends_with("Терпение 3/5; чай"),
            "{text}"
        );
        assert_eq!(
            text,
            super::super::instructions::compile(&json!({"id": "m1", "kind": "agent"}), "ru")
                .unwrap(),
            "the same text the work dispatch gets"
        );
        let (_, human) = send(&app, get("/character/m0", Some(access(true, false)))).await;
        assert_eq!(human["text"], "", "humans get no block");
    });
    app_core::character::publish(Vec::new());
}

#[test]
fn a_quiet_night_still_saves_the_time_so_a_restart_loses_at_most_five_seconds() {
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"rooms": [], "items": []}));
    let cat = Arc::new(Catalog::load());
    let mut s = Service::open(dir.store(), cat.clone(), 21, commit.clone());
    let t0 = Instant::now();
    s.tick(0.0, false, context(&cat, 3), t0);
    // Deep night: everybody asleep, no events, the revision stands still.
    let mut clock = 0.0;
    let mut k = 0;
    while clock < 10_800.0 {
        k += 1;
        clock += 10.0;
        s.tick(
            10.0,
            false,
            context(&cat, 3),
            t0 + Duration::from_secs(k * 10),
        );
    }
    let asleep = s
        .state
        .people
        .iter()
        .filter(|p| p.activity == "sleep")
        .count();
    assert!(asleep >= 2, "the crew sleeps at this hour");
    // Find a stretch with no revision change.
    let (rev, t_start) = (s.state.revision, s.state.t);
    for _ in 0..3 {
        k += 1;
        s.tick(
            1.0,
            false,
            context(&cat, 3),
            t0 + Duration::from_secs(k * 10),
        );
    }
    let quiet = s.state.revision == rev;
    let t_before = s.state.t;
    for _ in 0..12 {
        k += 1;
        s.tick(
            1.0,
            false,
            context(&cat, 3),
            t0 + Duration::from_secs(1000 + k * 10),
        );
    }
    assert!(s.state.t - t_before >= 12.0 && s.state.t > t_start);
    let _ = quiet;
    let file: Value = dir.store().read_json(PATH).unwrap().unwrap();
    let saved_t = model::from_persisted(file).unwrap().t;
    assert!(
        s.state.t - saved_t <= 5.0 + 1.0,
        "the file lags {} s behind",
        s.state.t - saved_t
    );
    // A restart continues from there.
    let again = Service::open(dir.store(), cat, 99, commit);
    assert!(
        s.state.t - again.state.t <= 6.0,
        "restart lost {} s",
        s.state.t - again.state.t
    );
    assert_eq!(again.state.seed, 21);
}

#[test]
fn a_saved_life_moves_blanket_homes_once_however_often_it_is_opened() {
    let cat = Arc::new(Catalog::load());
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"items": []}));
    let t0 = Instant::now();
    {
        let mut s = Service::open(dir.store(), cat.clone(), 11, commit.clone());
        s.tick(0.0, false, with_rooms(&cat, 3, &[1, 10]), t0);
        s.tick(
            500.0,
            false,
            with_rooms(&cat, 3, &[1, 10]),
            t0 + Duration::from_secs(5),
        );
        assert_eq!(
            s.state.items.iter().filter(|i| i.kind == "blanket").count(),
            4
        );
        s.save();
    }
    let mut total = vec![];
    for round in 0..3u64 {
        let mut s = Service::open(dir.store(), cat.clone(), 99, commit.clone());
        assert_eq!(s.state.seed, 11);
        s.tick(
            0.0,
            false,
            with_rooms(&cat, 3, &[1, 10, 12]),
            t0 + Duration::from_secs(10 + round),
        );
        s.tick(
            1.0,
            false,
            with_rooms(&cat, 3, &[1, 10, 12]),
            t0 + Duration::from_secs(20 + round),
        );
        s.save();
        total.push((
            s.state.items.len(),
            s.state
                .events
                .iter()
                .filter(|e| e.key == "life.migrated")
                .count(),
        ));
    }
    assert!(
        total.windows(2).all(|w| w[0] == w[1]),
        "opening again changes nothing: {total:?}"
    );
    let s = Service::open(dir.store(), cat, 99, commit);
    let homes: Vec<String> = s
        .state
        .items
        .iter()
        .filter(|i| i.kind == "blanket")
        .map(|i| i.home.clone())
        .collect();
    assert_eq!(homes, ["10-bunk-0", "10-bunk-4", "10-bunk-2", "10-bunk-5"]);
    assert_eq!(broken_files(&dir), 0);
}

#[test]
fn the_qa_installation_state_opens_clean_and_opening_again_changes_nothing() {
    let cat = Arc::new(Catalog::load());
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"items": []}));
    let t0 = Instant::now();
    let rooms = [1u8, 10, 11, 12];
    {
        let mut s = Service::open(dir.store(), cat.clone(), 5, commit.clone());
        s.tick(0.0, false, with_rooms(&cat, 3, &rooms), t0);
        s.tick(
            3000.0,
            false,
            with_rooms(&cat, 3, &rooms),
            t0 + Duration::from_secs(5),
        );
        let proto = s
            .state
            .items
            .iter()
            .find(|i| i.id == "blanket-10-0")
            .unwrap()
            .clone();
        s.state.items.retain(|i| i.kind != "blanket");
        for (id, home, surface, slot) in [
            ("blanket-10-0", "10-bunk-0", "10-bunk-0", 0),
            ("blanket-10-1", "10-bunk-1", "05-desk-t2", 0),
            ("blanket-10-2", "10-bunk-2", "10-bunk-2", 0),
            ("blanket-10-3", "10-bunk-3", "05-desk-t2", 1),
            ("blanket-10-4", "10-bunk-4", "10-bunk-4", 0),
            ("blanket-10-5", "10-bunk-5", "10-bunk-5", 0),
        ] {
            s.state.items.push(model::Item {
                id: id.into(),
                home: home.into(),
                at: model::Place::Surface {
                    surface: surface.into(),
                    slot,
                },
                ..proto.clone()
            });
        }
        for p in &mut s.state.people {
            p.seat = None;
        }
        s.state.revision += 1;
        s.save();
    }
    let modules: std::collections::BTreeSet<u8> = rooms.iter().copied().collect();
    let mut seen = vec![];
    for round in 0..3u64 {
        let s = Service::open(dir.store(), cat.clone(), 99, commit.clone());
        model::check_in(&s.state, &cat, &modules).unwrap_or_else(|e| panic!("round {round}: {e}"));
        let mut b: Vec<(String, String, String)> = s
            .state
            .items
            .iter()
            .filter(|i| i.kind == "blanket")
            .map(|i| {
                (
                    i.id.clone(),
                    i.home.clone(),
                    match &i.at {
                        model::Place::Surface { surface, .. } => surface.clone(),
                        _ => String::new(),
                    },
                )
            })
            .collect();
        b.sort();
        assert_eq!(
            b.iter().map(|x| x.2.as_str()).collect::<Vec<_>>(),
            ["10-bunk-0", "10-bunk-4", "10-bunk-2", "10-bunk-5"]
        );
        seen.push((
            b,
            s.state.items.len(),
            s.state
                .events
                .iter()
                .filter(|e| e.key == "life.migrated")
                .count(),
        ));
        let mut s = s;
        s.save();
    }
    assert!(
        seen.windows(2).all(|w| w[0] == w[1]),
        "opening again changes nothing: {seen:?}"
    );
    assert_eq!(seen[0].2, 1);
    assert_eq!(broken_files(&dir), 0);
}

#[test]
fn muster_with_nowhere_to_go_is_refused_and_a_200_always_carries_the_alarm() {
    let _turn = alarm_turn();
    let dir = Dir::new();
    let (_, commit) = fake_decor(json!({"rooms": [], "items": []}));
    let shared = service(&dir, commit);
    let cat = shared.lock().unwrap().catalog();
    let t0 = Instant::now();
    {
        let mut s = shared.lock().unwrap();
        s.tick(0.0, false, with_rooms(&cat, 3, &[1]), t0);
        s.tick(
            5.0,
            false,
            with_rooms(&cat, 3, &[1]),
            t0 + Duration::from_secs(5),
        );
    }
    let app = routes(shared.clone());
    let owner = || Some(access(true, false));
    block_on(async {
        let _pause = app_platform::work::pause_test_guard().await;
        // Only the pilot cabin: nobody can leave it.
        let (status, body) = send(&app, post("/muster", json!({"rooms": [1]}), owner())).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        let text = body.to_string();
        assert!(
            text.contains("Собраться некуда") && !text.contains(" / "),
            "one Russian phrase, the panel translates: {text}"
        );
        assert!(app_core::alarm::current().is_none(), "no alarm was raised");
        // The same with a named safe room that is not there.
        assert_eq!(
            send(
                &app,
                post("/muster", json!({"rooms": [1], "safe": 10}), owner())
            )
            .await
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert!(app_core::alarm::current().is_none());
        // Two rooms: the order is accepted and the answer carries the alarm.
        {
            let mut s = shared.lock().unwrap();
            s.tick(
                1.0,
                false,
                with_rooms(&cat, 3, &[1, 10]),
                t0 + Duration::from_secs(6),
            );
        }
        let (status, snap) = send(&app, post("/muster", json!({"rooms": [1]}), owner())).await;
        assert_eq!(status, StatusCode::OK);
        let live = app_core::alarm::current().expect("raised");
        assert_eq!(snap["alarm"]["id"], live.id);
        assert_eq!(snap["alarm"]["rooms"], json!([1]));
        // Everything evacuated: nowhere to go either.
        let (status, _) = send(&app, post("/muster", json!({"rooms": [1, 10]}), owner())).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            app_core::alarm::current().map(|a| a.id),
            Some(live.id),
            "the live alarm was not replaced"
        );
        let (status, _) = send(&app, post("/muster/clear", json!({}), owner())).await;
        assert_eq!(status, StatusCode::OK);
    });
}

#[path = "visibility_tests.rs"]
mod visibility_tests;
