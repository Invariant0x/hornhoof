use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{Request, header},
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use tower::ServiceExt;

fn principal(id: &str, owner: bool) -> Principal {
    Principal {
        id: id.into(),
        name: id.into(),
        email: format!("{id}@example.test"),
        owner,
    }
}

fn session(user: Option<Principal>, external: bool) -> Access {
    Access {
        user,
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

/// A scratch folder that goes away with its owner, also when the test fails: its path and the folder itself.
struct Scratch(PathBuf, Arc<super::super::TempDir>);

impl Scratch {
    fn new(what: &str) -> Self {
        let temp = super::super::resources()
            .temp(&format!("canon-approval-{what}"))
            .unwrap();
        Self(temp.path().to_path_buf(), Arc::new(temp))
    }
}

/// A system folder of its own, the owner bound, and the app over it with a clock the test moves.
struct Fixture {
    /// The time of this fixture alone: tests run in parallel, and none may move the clock of another.
    clock: Arc<AtomicU64>,
    scratch: Scratch,
    dir: PathBuf,
    app: Router,
}

fn fixture(owner: Option<&str>) -> Fixture {
    let scratch = Scratch::new("system");
    let dir = scratch.0.clone();
    let system = System::at(&dir);
    if let Some(owner) = owner {
        system.bind_owner(owner, 1, false).unwrap();
    }
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let seen = clock.clone();
    // The grants of production are `canon/` and `evidence/` of the system store: here, of this folder.
    let (canon, evidence) = (scratch.1.clone(), scratch.1.clone());
    let deps = Deps::new(
        Arc::new(move || Ok(Some(system.clone()))),
        Arc::new(move || seen.load(Ordering::SeqCst)),
        Arc::new(move || canon.sub_create("canon", 0o700)),
        Arc::new(move || evidence.sub("evidence")),
    );
    Fixture {
        clock,
        app: routes(deps),
        dir,
        scratch,
    }
}

impl Fixture {
    fn canon(&self) -> PathBuf {
        self.dir.join("canon")
    }
    /// `canon/` as the slice holds it.
    fn canon_dir(&self) -> super::super::Dir {
        self.scratch.1.sub_create("canon", 0o700).unwrap()
    }
    fn history(&self) -> Vec<Value> {
        fs::read_to_string(self.canon().join("history.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
    fn raw_history(&self) -> String {
        fs::read_to_string(self.canon().join("history.jsonl")).unwrap_or_default()
    }
    fn approvals(&self) -> Vec<String> {
        fs::read_dir(self.canon().join("approvals"))
            .map(|d| {
                d.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }
    fn active(&self) -> Option<Value> {
        fs::read(self.canon().join("active.json"))
            .ok()
            .map(|b| serde_json::from_slice(&b).unwrap())
    }
    /// A release as `standard/release.mjs` lays it out: the tree, its hash in the id, the manifest beside it.
    fn release(&self, version: &str, rules: &Value) -> (String, String) {
        let staging = self
            .canon()
            .join("releases")
            .join(format!(".staging-{version}"));
        fs::create_dir_all(staging.join("standard/canon")).unwrap();
        fs::write(staging.join("standard/VERSION"), version).unwrap();
        let text = serde_json::to_string_pretty(rules).unwrap();
        fs::write(staging.join("standard/canon/rules.json"), &text).unwrap();
        let hash = release::hash_tree(
            &self
                .canon_dir()
                .sub(format!("releases/.staging-{version}"))
                .unwrap(),
        )
        .unwrap();
        let id = format!("{version}-{}", &hash[..12]);
        fs::rename(&staging, self.canon().join(release::rel_of(&id))).unwrap();
        let manifest = json!({ "release_id": id, "version": version, "sha256": hash, "canon_rules_hash": release::sha256_hex(text.as_bytes()),
            "status": "qa-unapproved", "parent": null, "migration": format!("перейти на {version}"), "compat": ["web-server"] });
        fs::write(
            self.canon().join(release::rel_of(&id)).join("release.json"),
            manifest.to_string(),
        )
        .unwrap();
        (id, hash)
    }
    async fn call(
        &self,
        who: &Access,
        delegated: bool,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let req = match body {
            Some(body) => Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => Request::get(path).body(Body::empty()),
        }
        .unwrap();
        let mut app = self.app.clone().layer(Extension(who.clone()));
        if delegated {
            app = app.layer(Extension(Delegated));
        }
        let res = app.oneshot(req).await.unwrap();
        let (parts, body) = res.into_parts();
        let bytes = to_bytes(body, 1 << 20).await.unwrap();
        (
            parts.status,
            if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap()
            },
        )
    }
    async fn approve(
        &self,
        who: &Access,
        id: &str,
        hash: &str,
        active: Option<&str>,
    ) -> (StatusCode, Value) {
        self.call(who, false, "/approve", Some(json!({ "release_id": id, "sha256": hash, "expected_active": active, "confirm": id }))).await
    }
}

fn owner() -> Access {
    session(Some(principal("sys-owner", false)), false)
}
fn rules(extra: &[(&str, i64)]) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("version".into(), json!(1));
    for (k, v) in extra {
        map.insert((*k).into(), json!(v));
    }
    Value::Object(map)
}
fn code(v: &Value) -> &str {
    v["code"].as_str().unwrap_or("")
}

#[tokio::test]
async fn the_owner_approves_the_exact_edition_and_the_system_records_it() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let (status, body) = f.approve(&owner(), &id, &hash, None).await;
    assert_eq!(
        (status, body["already"].clone()),
        (StatusCode::CREATED, json!(false)),
        "{body}"
    );
    let record: Value = serde_json::from_slice(
        &fs::read(f.canon().join("approvals").join(format!("{id}.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(record["sha256"], json!(hash));
    assert_eq!(record["approved_by"], json!("sys-owner"));
    assert_eq!(record["previous_active"], Value::Null);
    assert_eq!(record["decision"], json!("approved"));
    assert_eq!(f.active().unwrap()["release_id"], json!(id));
    let history = f.history();
    assert_eq!(history.len(), 1);
    assert_eq!(
        (
            history[0]["kind"].clone(),
            history[0]["seq"].clone(),
            history[0]["prev"].clone()
        ),
        (json!("approve"), json!(1), Value::Null)
    );
}

#[tokio::test]
async fn only_the_owner_of_the_system_may_see_or_decide() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let someone = session(Some(principal("alice", false)), false);
    let captain = session(Some(principal("captain", true)), false);
    let admin = session(Some(principal("admin", false)), false);
    let anonymous = session(None, false);
    let outside = session(Some(principal("sys-owner", false)), true);
    let the_owner = owner();
    let cases: Vec<(&str, &Access, bool, &str)> = vec![
        ("another user", &someone, false, "not_system_owner"),
        (
            "the captain of a project",
            &captain,
            false,
            "not_system_owner",
        ),
        ("an administrator", &admin, false, "not_system_owner"),
        ("nobody signed in", &anonymous, false, "not_interactive"),
        (
            "the owner from the external listener",
            &outside,
            false,
            "not_interactive",
        ),
        (
            "a delegated request carrying the owner's session",
            &the_owner,
            true,
            "not_interactive",
        ),
        (
            "an agent: delegated without any user",
            &anonymous,
            true,
            "not_interactive",
        ),
    ];
    for (who, access, delegated, expected) in cases {
        for path in ["/", "/diff?release=x"] {
            let (status, body) = f.call(access, delegated, path, None).await;
            assert_eq!(
                (status, code(&body)),
                (StatusCode::FORBIDDEN, expected),
                "{who} GET {path}: {body}"
            );
            assert!(
                body.get("candidates").is_none() && !body.to_string().contains(&id),
                "{who} learned a candidate: {body}"
            );
        }
        let (status, body) = f.call(access, delegated, "/approve", Some(json!({ "release_id": id, "sha256": hash, "expected_active": null, "confirm": id }))).await;
        assert_eq!(
            (status, code(&body)),
            (StatusCode::FORBIDDEN, expected),
            "{who} approve: {body}"
        );
        let (status, body) = f
            .call(
                access,
                delegated,
                "/decline",
                Some(json!({ "release_id": id, "sha256": hash, "expected_active": null })),
            )
            .await;
        assert_eq!(
            (status, code(&body)),
            (StatusCode::FORBIDDEN, expected),
            "{who} decline: {body}"
        );
    }
    assert!(
        f.approvals().is_empty() && f.active().is_none(),
        "a refusal changed the system"
    );
}

#[tokio::test]
async fn the_header_of_the_bridge_proves_nothing() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let req = Request::post("/approve")
        .header("x-hornhoof", "bridge")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "release_id": id, "sha256": hash, "expected_active": null, "confirm": id })
                .to_string(),
        ))
        .unwrap();
    let res = f
        .app
        .clone()
        .layer(Extension(session(None, false)))
        .layer(Extension(Delegated))
        .oneshot(req)
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert!(f.approvals().is_empty());
}

#[tokio::test]
async fn without_a_bound_owner_nobody_decides() {
    let f = fixture(None);
    let (id, hash) = f.release("1.0", &rules(&[]));
    let (status, body) = f.approve(&owner(), &id, &hash, None).await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::FORBIDDEN, "not_system_owner")
    );
    // The captain of a project and an administrator get nothing from their roles.
    let captain = session(Some(principal("captain", true)), false);
    let admin = session(Some(principal("admin", false)), false);
    for who in [&captain, &admin] {
        let (status, body) = f.approve(who, &id, &hash, None).await;
        assert_eq!(
            (status, code(&body)),
            (StatusCode::FORBIDDEN, "not_system_owner")
        );
    }
    assert!(f.approvals().is_empty());
    // Bound from the machine, the same captain is the owner of the system: the binding gives the authority.
    System::at(&f.dir).bind_owner("captain", 2, false).unwrap();
    let (status, body) = f.approve(&captain, &id, &hash, None).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["approval"]["approved_by"], json!("captain"));
    // And the earlier owner has no authority left.
    let (id2, hash2) = f.release("2.0", &rules(&[("strict", 1)]));
    let (status, body) = f.approve(&owner(), &id2, &hash2, Some(&id)).await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::FORBIDDEN, "not_system_owner")
    );
}

#[tokio::test]
async fn no_web_route_binds_an_owner_or_changes_the_sources() {
    let f = fixture(Some("sys-owner"));
    for path in [
        "/owner",
        "/bind",
        "/sources",
        "/canon-source",
        "/system-owner",
        "/active",
        "/history",
        "/approvals",
    ] {
        for body in [
            None,
            Some(json!({ "principal_id": "mallory", "project_ids": ["x"] })),
        ] {
            let (status, _) = f.call(&owner(), false, path, body).await;
            assert!(
                matches!(
                    status,
                    StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
                ),
                "{path}: {status}"
            );
        }
    }
    assert_eq!(
        System::at(&f.dir).owner().unwrap().unwrap().principal_id,
        "sys-owner"
    );
    assert!(!f.canon().join("sources.json").exists() && !f.canon().join("active.json").exists());
}

#[tokio::test]
async fn a_changed_edition_a_stale_one_and_a_wrong_entry_are_refused() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    // The hash the screen showed is not the hash of the edition: replaced.
    let (s, b) = f.approve(&owner(), &id, &"0".repeat(64), None).await;
    assert_eq!((s, code(&b)), (StatusCode::CONFLICT, "hash_mismatch"));
    // A file of the release changed after it was made.
    let touched = f
        .canon()
        .join(release::rel_of(&id))
        .join("standard/VERSION");
    fs::set_permissions(
        &touched,
        std::os::unix::fs::PermissionsExt::from_mode(0o644),
    )
    .unwrap();
    fs::write(&touched, "9.9").unwrap();
    let (s, b) = f.approve(&owner(), &id, &hash, None).await;
    assert_eq!((s, code(&b)), (StatusCode::CONFLICT, "release_tampered"));
    fs::write(&touched, "1.0").unwrap();
    // The entered identifier differs from the edition's.
    let (s, b) = f.call(&owner(), false, "/approve", Some(json!({ "release_id": id, "sha256": hash, "expected_active": null, "confirm": "1.0" }))).await;
    assert_eq!(
        (s, code(&b)),
        (StatusCode::UNPROCESSABLE_ENTITY, "confirm_mismatch")
    );
    // A release the system does not have, and an identifier that tries to leave the folder.
    for bad in ["9.9-aaaaaaaaaaaa", "../x-aaaaaaaaaaaa", ""] {
        let (s, b) = f.call(&owner(), false, "/approve", Some(json!({ "release_id": bad, "sha256": hash, "expected_active": null, "confirm": bad }))).await;
        assert_eq!(
            (s, code(&b)),
            (StatusCode::NOT_FOUND, "unknown_release"),
            "{bad}"
        );
    }
    assert!(f.approvals().is_empty() && f.active().is_none());
    // After the first edition is active, a confirmation prepared on the empty system is stale.
    assert_eq!(
        f.approve(&owner(), &id, &hash, None).await.0,
        StatusCode::CREATED
    );
    let (id2, hash2) = f.release("2.0", &rules(&[("strict", 1)]));
    let (s, b) = f.approve(&owner(), &id2, &hash2, None).await;
    assert_eq!((s, code(&b)), (StatusCode::CONFLICT, "stale_active"));
    assert_eq!(f.active().unwrap()["release_id"], json!(id));
    // With the active edition named, the second is approved and remembers what it replaced.
    let (s, b) = f.approve(&owner(), &id2, &hash2, Some(&id)).await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    assert_eq!(b["approval"]["previous_active"], json!(id));
    assert_eq!(f.active().unwrap()["release_id"], json!(id2));
}

#[tokio::test]
async fn approving_twice_returns_the_same_record_and_writes_nothing() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let (_, first) = f.approve(&owner(), &id, &hash, None).await;
    let (history, active, raw) = (f.history(), f.active(), f.raw_history());
    f.clock.fetch_add(500, Ordering::SeqCst);
    // Repeated by a screen that still shows the empty system, and by one that already shows the edition active.
    for expected in [None, Some(id.as_str())] {
        let (s, again) = f.approve(&owner(), &id, &hash, expected).await;
        assert_eq!(
            (s, again["already"].clone()),
            (StatusCode::OK, json!(true)),
            "{again}"
        );
        assert_eq!(again["approval"], first["approval"]);
    }
    assert_eq!(
        (f.history(), f.active(), f.raw_history()),
        (history, active, raw)
    );
}

#[tokio::test]
async fn a_decline_leaves_the_active_edition_and_is_recorded_once() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let (id2, hash2) = f.release("2.0", &rules(&[("strict", 1)]));
    assert_eq!(
        f.approve(&owner(), &id, &hash, None).await.0,
        StatusCode::CREATED
    );
    let before = f.active();
    let body = json!({ "release_id": id2, "sha256": hash2, "expected_active": id });
    let (s, b) = f
        .call(&owner(), false, "/decline", Some(body.clone()))
        .await;
    assert_eq!(
        (s, b["already"].clone()),
        (StatusCode::OK, json!(false)),
        "{b}"
    );
    assert_eq!(f.active(), before);
    assert!(
        !f.canon()
            .join("approvals")
            .join(format!("{id2}.json"))
            .exists()
    );
    let lines = f.history().len();
    let (s, b) = f.call(&owner(), false, "/decline", Some(body)).await;
    assert_eq!((s, b["already"].clone()), (StatusCode::OK, json!(true)));
    assert_eq!(f.history().len(), lines, "a repeated decline wrote a line");
    // The same checks as approval, without the typed identifier.
    let (s, b) = f
        .call(
            &owner(),
            false,
            "/decline",
            Some(json!({ "release_id": id2, "sha256": "0".repeat(64), "expected_active": id })),
        )
        .await;
    assert_eq!((s, code(&b)), (StatusCode::CONFLICT, "hash_mismatch"));
    let (s, b) = f
        .call(
            &owner(),
            false,
            "/decline",
            Some(json!({ "release_id": id2, "sha256": hash2, "expected_active": null })),
        )
        .await;
    assert_eq!((s, code(&b)), (StatusCode::CONFLICT, "stale_active"));
    let (s, b) = f
        .call(
            &owner(),
            false,
            "/decline",
            Some(json!({ "release_id": id, "sha256": hash, "expected_active": id })),
        )
        .await;
    assert_eq!((s, code(&b)), (StatusCode::CONFLICT, "already_approved"));
    // A declined edition may still be approved later.
    assert_eq!(
        f.approve(&owner(), &id2, &hash2, Some(&id)).await.0,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn an_approval_outside_the_system_store_changes_nothing() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let scratch = Scratch::new("project");
    let project = scratch.0.clone();
    fs::create_dir_all(project.join("decisions")).unwrap();
    fs::write(
        project.join("decisions").join(format!("{id}.json")),
        json!({ "release_id": id, "sha256": hash, "decision": "approved" }).to_string(),
    )
    .unwrap();
    let (_, body) = f.call(&owner(), false, "/", None).await;
    assert_eq!(body["candidates"][0]["approved"], json!(false));
    assert!(body["active"].is_null());
}

#[tokio::test]
async fn every_line_is_a_link_of_the_chain_and_a_broken_chain_stops_decisions() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let (id2, hash2) = f.release("2.0", &rules(&[("strict", 1)]));
    let someone = session(Some(principal("alice", false)), false);
    f.call(&someone, false, "/", None).await;
    assert_eq!(
        f.approve(&owner(), &id, &hash, None).await.0,
        StatusCode::CREATED
    );
    let lines: Vec<String> = f.raw_history().lines().map(str::to_owned).collect();
    assert_eq!(lines.len(), 2);
    let second: Value = serde_json::from_str(&lines[1]).unwrap();
    assert_eq!(second["prev"], json!(chain::digest(&lines[0])));
    let (_, ok) = f.call(&owner(), false, "/", None).await;
    assert_eq!(ok["integrity"]["ok"], json!(true));
    let good = f.raw_history();
    let cases: Vec<(&str, String)> = vec![
        ("a line edited", good.replacen("alice", "mallory", 1)),
        (
            "a line inserted outside the chain",
            format!(
                "{}{}\n{}",
                lines[0].clone() + "\n",
                lines[0].replace("\"seq\":1", "\"seq\":2"),
                lines[1]
            ),
        ),
        ("a line removed from the middle", format!("{}\n", lines[1])),
        (
            "a line appended without prev",
            format!(
                "{good}{}\n",
                json!({ "seq": 3, "at": 1, "kind": "approve", "release_id": id2, "sha256": hash2, "principal_id": "x", "expected_active": null, "code": null, "count": null, "prev": null })
            ),
        ),
        ("a half line at the end", format!("{good}{{\"seq\":3")),
        (
            "the last line renumbered, its chain still holding",
            good.replacen("\"seq\":2", "\"seq\":7", 1),
        ),
        (
            "a whole line missing its newline",
            good.trim_end_matches('\n').to_owned(),
        ),
        ("a line that is not JSON", format!("{good}garbage\n")),
    ];
    for (what, text) in cases {
        fs::write(f.canon().join("history.jsonl"), &text).unwrap();
        let (_, body) = f.call(&owner(), false, "/", None).await;
        assert_eq!(body["integrity"]["ok"], json!(false), "{what}: {body}");
        let before = (f.approvals(), f.active(), f.raw_history());
        let (s, b) = f.approve(&owner(), &id2, &hash2, Some(&id)).await;
        assert_eq!(
            (s, code(&b)),
            (StatusCode::CONFLICT, "history_broken"),
            "{what}: {b}"
        );
        let (s, b) = f
            .call(
                &owner(),
                false,
                "/decline",
                Some(json!({ "release_id": id2, "sha256": hash2, "expected_active": id })),
            )
            .await;
        assert_eq!(
            (s, code(&b)),
            (StatusCode::CONFLICT, "history_broken"),
            "{what}: {b}"
        );
        assert_eq!(
            (f.approvals(), f.active(), f.raw_history()),
            before,
            "{what}: a decision was recorded on a broken chain"
        );
    }
}

#[tokio::test]
async fn a_new_line_of_the_history_comes_whole_or_not_at_all() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let (id2, hash2) = f.release("2.0", &rules(&[("strict", 1)]));
    f.approve(&owner(), &id, &hash, None).await;
    let before = f.raw_history();
    // What was there stays as it was until the new file takes its name.
    let mut held = fs::File::open(f.canon().join("history.jsonl")).unwrap();
    let (s, b) = f.approve(&owner(), &id2, &hash2, Some(&id)).await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let mut old = String::new();
    std::io::Read::read_to_string(&mut held, &mut old).unwrap();
    assert_eq!(old, before);
    assert!(f.raw_history().starts_with(&before) && f.history().len() == 2);
}

/// The history without its last line, as an editor that cuts a decision out would leave it.
fn cut_last_line(f: &Fixture) {
    let text = f.raw_history();
    let mut lines: Vec<&str> = text.lines().collect();
    lines.pop();
    let kept = if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    };
    fs::write(f.canon().join("history.jsonl"), kept).unwrap();
}

async fn assert_truncation_stops_decisions(f: &Fixture, what: &str, next: (&str, &str, &str)) {
    let (_, overview) = f.call(&owner(), false, "/", None).await;
    assert_eq!(
        overview["integrity"]["ok"],
        json!(false),
        "{what}: {overview}"
    );
    assert_eq!(
        overview["integrity"]["code"],
        json!("history_truncated"),
        "{what}: {overview}"
    );
    let before = (f.approvals(), f.active(), f.raw_history());
    let (id, hash, active) = next;
    let active = (!active.is_empty()).then_some(active);
    let (s, b) = f.approve(&owner(), id, hash, active).await;
    assert_eq!(
        (s, code(&b)),
        (StatusCode::CONFLICT, "history_truncated"),
        "{what}: {b}"
    );
    let (s, b) = f
        .call(
            &owner(),
            false,
            "/decline",
            Some(json!({ "release_id": id, "sha256": hash, "expected_active": active })),
        )
        .await;
    assert_eq!(
        (s, code(&b)),
        (StatusCode::CONFLICT, "history_truncated"),
        "{what}: {b}"
    );
    assert_eq!(
        (f.approvals(), f.active(), f.raw_history()),
        before,
        "{what}: a decision was recorded"
    );
}

#[tokio::test]
async fn a_cut_off_tail_with_an_approve_or_a_decline_stops_the_decisions() {
    // The last line is an approve: the approval and the active edition point to it, and it is gone.
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let (id2, hash2) = f.release("2.0", &rules(&[("strict", 1)]));
    let (status, body) = f.approve(&owner(), &id, &hash, None).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let anchor = &body["approval"]["history_line"];
    assert_eq!(anchor["seq"], json!(1));
    assert_eq!(f.active().unwrap()["history_line"], *anchor);
    cut_last_line(&f);
    assert_truncation_stops_decisions(&f, "approve cut", (&id2, &hash2, &id)).await;
    // A new line written in its place is another line: the anchor holds no more.
    let (s, _) = f
        .approve(
            &session(Some(principal("alice", false)), false),
            &id,
            &hash,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_truncation_stops_decisions(&f, "approve replaced", (&id2, &hash2, &id)).await;

    // The last line is a decline: its record points to it, and it is gone.
    let g = fixture(Some("sys-owner"));
    let (id, hash) = g.release("1.0", &rules(&[]));
    let (id2, hash2) = g.release("2.0", &rules(&[("strict", 1)]));
    let (s, b) = g
        .call(
            &owner(),
            false,
            "/decline",
            Some(json!({ "release_id": id, "sha256": hash, "expected_active": null })),
        )
        .await;
    assert_eq!(
        (s, b["already"].clone()),
        (StatusCode::OK, json!(false)),
        "{b}"
    );
    let record: Value = serde_json::from_slice(
        &fs::read(g.canon().join("declines").join(format!("{id}.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(record["history_line"]["seq"], json!(1));
    cut_last_line(&g);
    assert_truncation_stops_decisions(&g, "decline cut", (&id2, &hash2, "")).await;
}

#[tokio::test]
async fn the_refusals_over_the_limit_survive_a_restart_and_are_written_when_the_server_starts() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let agent = session(Some(principal("alice", false)), false);
    for _ in 0..25 {
        f.approve(&agent, &id, &hash, None).await;
    }
    // The five counted refusals are on disk, not only in the memory of this process.
    let pending: Value =
        serde_json::from_slice(&fs::read(f.canon().join("pending.json")).unwrap()).unwrap();
    assert_eq!(pending, json!({ "alice": 5 }));
    let before = f.history().len();
    // The server starts again: the counts become their links, and the file is gone.
    flush_pending(&f.canon_dir(), f.clock.load(Ordering::SeqCst) + 10);
    let history = f.history();
    assert_eq!(history.len(), before + 1);
    let last = history.last().unwrap();
    assert_eq!(
        (
            last["code"].clone(),
            last["count"].clone(),
            last["principal_id"].clone()
        ),
        (json!("suppressed"), json!(5), json!("alice"))
    );
    assert!(!f.canon().join("pending.json").exists());
    let (_, body) = f.call(&owner(), false, "/", None).await;
    assert_eq!(body["integrity"]["ok"], json!(true), "{body}");
    // Nothing waiting: a start writes nothing.
    flush_pending(&f.canon_dir(), f.clock.load(Ordering::SeqCst) + 11);
    assert_eq!(f.history().len(), before + 1);
}

#[tokio::test]
async fn a_repeat_puts_into_force_an_approval_a_stop_left_out_of_it() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let (id2, hash2) = f.release("2.0", &rules(&[("strict", 1)]));
    f.approve(&owner(), &id, &hash, None).await;
    let active_file = f.canon().join("active.json");
    let before = fs::read(&active_file).unwrap();
    let (_, first) = f.approve(&owner(), &id2, &hash2, Some(&id)).await;
    let written = f.active();
    // The server stopped after the record and before the active edition.
    fs::write(&active_file, &before).unwrap();
    f.clock.fetch_add(500, Ordering::SeqCst);
    let (s, b) = f.approve(&owner(), &id2, &hash2, None).await;
    assert_eq!((s, code(&b)), (StatusCode::CONFLICT, "stale_active"));
    // The repeat writes no new line.
    let history = f.raw_history();
    let (s, again) = f.approve(&owner(), &id2, &hash2, Some(&id)).await;
    assert_eq!(
        (s, again["already"].clone()),
        (StatusCode::CREATED, json!(false)),
        "{again}"
    );
    assert_eq!(again["approval"], first["approval"]);
    assert_eq!((f.active(), f.raw_history()), (written, history));
    // An edition a later one replaced stays replaced.
    let (s, b) = f.approve(&owner(), &id, &hash, Some(&id2)).await;
    assert_eq!((s, b["already"].clone()), (StatusCode::OK, json!(true)));
    // So does a record a later decision to approve went past, even one a stop cut short.
    fs::write(&active_file, &before).unwrap();
    let later = Entry {
        kind: "approve",
        release_id: Some("3.0-aaaaaaaaaaaa".into()),
        ..Entry::default()
    };
    chain::append(&f.canon_dir(), 1, later).unwrap();
    let (s, b) = f.approve(&owner(), &id2, &hash2, Some(&id)).await;
    assert_eq!((s, b["already"].clone()), (StatusCode::OK, json!(true)));
    assert_eq!(fs::read(&active_file).unwrap(), before);
}

#[tokio::test]
async fn an_active_edition_that_cannot_be_read_is_shown_as_a_broken_history() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    f.approve(&owner(), &id, &hash, None).await;
    fs::write(f.canon().join("active.json"), "{").unwrap();
    let (s, body) = f.call(&owner(), false, "/", None).await;
    assert_eq!(
        (s, body["integrity"]["ok"].clone()),
        (StatusCode::OK, json!(false)),
        "{body}"
    );
}

#[tokio::test]
async fn an_approve_line_a_later_decline_overrode_is_not_taken_again() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    f.approve(&owner(), &id, &hash, None).await;
    // The server stopped after the line of the history, before the record.
    fs::remove_file(f.canon().join("approvals").join(format!("{id}.json"))).unwrap();
    fs::remove_file(f.canon().join("active.json")).unwrap();
    let body = json!({ "release_id": id, "sha256": hash, "expected_active": null });
    let (s, b) = f.call(&owner(), false, "/decline", Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let (s, b) = f.approve(&owner(), &id, &hash, None).await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let kinds: Vec<Value> = f.history().iter().map(|l| l["kind"].clone()).collect();
    assert_eq!(kinds, vec!["approve", "decline", "approve"]);
    assert_eq!(b["approval"]["history_line"]["seq"], json!(3));
}

/// Runs itself again under a file size limit, so that the history takes only the first few links.
#[test]
fn a_count_already_written_does_not_wait_for_the_next_start() {
    const CHILD: &str = "CANON_FLUSH_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let module = module_path!().split_once("::").unwrap().1;
        let out = std::process::Command::new("sh")
            .args(["-c", "trap '' XFSZ; ulimit -f 1; exec \"$0\" \"$@\""])
            .arg(std::env::current_exe().unwrap())
            .arg(format!(
                "{module}::a_count_already_written_does_not_wait_for_the_next_start"
            ))
            .arg("--exact")
            .env(CHILD, "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && text.contains("1 passed"), "{text}");
        return;
    }
    let f = fixture(Some("sys-owner"));
    let canon = f.canon_dir();
    let waiting = (1..=8).map(|n| (format!("p{n}"), n)).collect();
    pending::store(&canon, &waiting).unwrap();
    flush_pending(&canon, 1);
    let written: Vec<String> = f
        .raw_history()
        .split_inclusive('\n')
        .filter(|row| row.ends_with('\n'))
        .map(|row| {
            let line: chain::Line = serde_json::from_str(row).unwrap();
            line.principal_id.unwrap()
        })
        .collect();
    assert!((1..8).contains(&written.len()), "{written:?}");
    let left = pending::load(&canon);
    assert_eq!(left.len(), 8 - written.len(), "{left:?} after {written:?}");
    assert!(written.iter().all(|p| !left.contains_key(p)));
    // Nor is a number the history did not take forgotten at the next refusal.
    let who = left.keys().last().unwrap();
    let deps = Deps::new(
        Arc::new(|| Ok(None)),
        Arc::new(|| 1),
        Arc::new(|| unreachable!()),
        Arc::new(|| unreachable!()),
    );
    note(&deps, &canon, Some(who), None, "not_system_owner");
    assert_eq!(pending::load(&canon), left);
}

#[tokio::test]
async fn refusals_are_recorded_without_the_request_and_over_the_limit_they_are_counted() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[]));
    let agent = session(Some(principal("alice", false)), false);
    let other = session(Some(principal("bob", false)), false);
    for _ in 0..25 {
        f.approve(&agent, &id, &hash, None).await;
    }
    let mine: Vec<Value> = f
        .history()
        .into_iter()
        .filter(|l| l["principal_id"] == json!("alice"))
        .collect();
    let plain = mine
        .iter()
        .filter(|l| l["code"] == json!("not_system_owner"))
        .count();
    let suppressed: Vec<&Value> = mine
        .iter()
        .filter(|l| l["code"] == json!("suppressed"))
        .collect();
    assert_eq!(
        (plain, suppressed.len()),
        (REFUSALS_PER_HOUR, 1),
        "{mine:?}"
    );
    assert_eq!(suppressed[0]["count"], json!(0));
    assert!(
        mine.iter()
            .all(|l| l["sha256"].is_null() && l["expected_active"].is_null()),
        "a refusal kept the body of the request"
    );
    // Another principal has a limit of their own.
    f.approve(&other, &id, &hash, None).await;
    assert!(
        f.history()
            .iter()
            .any(|l| l["principal_id"] == json!("bob"))
    );
    // Past the window the counted refusals are written once, as a link with their number, before the new refusal.
    f.clock.fetch_add(WINDOW + 1, Ordering::SeqCst);
    f.approve(&agent, &id, &hash, None).await;
    let history = f.history();
    let flushed = history
        .iter()
        .find(|l| l["code"] == json!("suppressed") && l["count"] == json!(5))
        .expect("the count of the suppressed refusals is written");
    assert!(history.iter().position(|l| l == flushed).unwrap() < history.len() - 1);
    // The whole file is still one chain.
    let (_, body) = f.call(&owner(), false, "/", None).await;
    assert_eq!(body["integrity"]["ok"], json!(true), "{body}");
    assert!(f.approvals().is_empty());
}

/// The clock of a test is its own: other tests set up their fixtures at the same time (the tests of the process run in
/// parallel), and none of them may move the time of this one. The noise sets up fixtures without a pause while the
/// window of the refusals is passed again and again.
#[tokio::test]
async fn the_window_of_the_refusals_passes_while_other_tests_set_up_their_fixtures() {
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let noise: Vec<_> = (0..4)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    drop(fixture(Some("sys-owner")));
                }
            })
        })
        .collect();
    for round in 0..40 {
        let f = fixture(Some("sys-owner"));
        let (id, hash) = f.release("1.0", &rules(&[]));
        let agent = session(Some(principal("alice", false)), false);
        for _ in 0..(REFUSALS_PER_HOUR + 2) {
            f.approve(&agent, &id, &hash, None).await;
        }
        f.clock.fetch_add(WINDOW + 1, Ordering::SeqCst);
        f.approve(&agent, &id, &hash, None).await;
        let counted = f
            .history()
            .iter()
            .any(|l| l["code"] == json!("suppressed") && l["count"] == json!(2));
        if !counted {
            stop.store(true, Ordering::SeqCst);
            for thread in noise {
                let _ = thread.join();
            }
            panic!(
                "round {round}: the window did not pass, the count of the refusals was not written"
            );
        }
    }
    stop.store(true, Ordering::SeqCst);
    for thread in noise {
        thread.join().unwrap();
    }
}

#[tokio::test]
async fn the_screen_lists_candidates_and_the_diff_comes_from_the_two_releases() {
    let f = fixture(Some("sys-owner"));
    let (id, hash) = f.release("1.0", &rules(&[("keep", 1), ("drop", 1), ("tune", 1)]));
    let (id2, hash2) = f.release("2.0", &rules(&[("keep", 1), ("tune", 2), ("fresh", 1)]));
    let (_, overview) = f.call(&owner(), false, "/", None).await;
    let listed: Vec<&str> = overview["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["release_id"].as_str().unwrap())
        .collect();
    assert_eq!(listed, vec![id.as_str(), id2.as_str()]);
    assert!(overview["active"].is_null());
    let (_, first) = f
        .call(&owner(), false, &format!("/diff?release={id}"), None)
        .await;
    assert_eq!(first["sha256"], json!(hash));
    assert_eq!(first["rules"]["removed"], json!([]));
    assert_eq!(
        first["rules"]["added"].as_array().unwrap().len(),
        4,
        "{first}"
    );
    f.approve(&owner(), &id, &hash, None).await;
    fs::create_dir_all(f.dir.join("evidence/proj-a")).unwrap();
    fs::write(
        f.dir.join("evidence/proj-a/tree-merge.json"),
        json!({ "release_id": id }).to_string(),
    )
    .unwrap();
    fs::create_dir_all(f.dir.join("evidence/proj-b")).unwrap();
    fs::write(
        f.dir.join("evidence/proj-b/tree-merge.json"),
        json!({ "release_id": "0.1-aaaaaaaaaaaa" }).to_string(),
    )
    .unwrap();
    let (s, diff) = f
        .call(&owner(), false, &format!("/diff?release={id2}"), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{diff}");
    assert_eq!(diff["sha256"], json!(hash2));
    assert_eq!(diff["active"], json!(id));
    assert_eq!(
        diff["rules"]["added"],
        json!([{ "rule": "fresh", "value": 1 }])
    );
    assert_eq!(
        diff["rules"]["removed"],
        json!([{ "rule": "drop", "value": 1 }])
    );
    assert_eq!(
        diff["rules"]["changed"],
        json!([{ "rule": "tune", "before": 1, "after": 2 }])
    );
    assert_eq!(diff["projects"], json!(["proj-a"]));
    assert_eq!(diff["becomes_errors"]["rules"], json!(2));
    assert_eq!(diff["migration"], json!("перейти на 2.0"));
    let (s, b) = f
        .call(&owner(), false, "/diff?release=2.0-bbbbbbbbbbbb", None)
        .await;
    assert_eq!((s, code(&b)), (StatusCode::NOT_FOUND, "unknown_release"));
}

#[test]
fn the_hash_of_a_tree_is_the_one_the_launcher_of_the_check_computes() {
    // Computed by hashTree of standard/canon/launcher.mjs over the same two files; a change of either algorithm breaks this.
    let scratch = Scratch::new("hash");
    let dir = scratch.0.clone();
    fs::create_dir_all(dir.join("a")).unwrap();
    fs::create_dir_all(dir.join("node_modules")).unwrap();
    fs::write(dir.join("a/b"), "one").unwrap();
    fs::write(dir.join("a-b"), "two").unwrap();
    fs::write(dir.join("release.json"), "{}").unwrap();
    fs::write(dir.join("node_modules/x"), "skipped").unwrap();
    assert_eq!(
        release::hash_tree(&scratch.1).unwrap(),
        "ea84f5f5c1b70d745efaa7383c3bb1c54843bf2bc1b2b458baf4321fcdfb7494"
    );
}

#[test]
fn a_link_inside_a_release_is_an_error_and_ids_cannot_leave_the_folder() {
    let scratch = Scratch::new("link");
    let dir = scratch.0.clone();
    std::os::unix::fs::symlink("/etc/passwd", dir.join("x")).unwrap();
    assert!(release::hash_tree(&scratch.1).is_err());
    for bad in [
        "",
        "1.0",
        "1.0-abc",
        "../1.0-aaaaaaaaaaaa",
        "1.0/x-aaaaaaaaaaaa",
        "1.0-AAAAAAAAAAAA",
        "-aaaaaaaaaaaa",
    ] {
        assert!(!release::valid_id(bad), "{bad}");
    }
    assert!(release::valid_id("1.0-0123456789ab") && release::valid_id("0.1.2-aaaaaaaaaaaa"));
}

#[tokio::test]
async fn a_folder_of_records_that_is_a_link_breaks_the_history_and_nothing_is_written_through_it() {
    // `approvals/` or `declines/` replaced by a link to a folder outside `canon/`: its records cannot be checked
    // against the chain, so the history is broken, no decision is taken, and nothing lands at the link's target.
    for folder in ["approvals", "declines"] {
        let f = fixture(Some("sys-owner"));
        let (id, hash) = f.release("1.0", &rules(&[]));
        let outside = Scratch::new("outside");
        std::os::unix::fs::symlink(&outside.0, f.canon().join(folder)).unwrap();
        let (_, body) = f.call(&owner(), false, "/", None).await;
        assert_eq!(body["integrity"]["ok"], json!(false), "{folder}: {body}");
        let history = f.raw_history();
        let (s, b) = f.approve(&owner(), &id, &hash, None).await;
        assert_eq!(
            (s, code(&b)),
            (StatusCode::CONFLICT, "history_broken"),
            "{folder}: {b}"
        );
        let (s, b) = f
            .call(
                &owner(),
                false,
                "/decline",
                Some(json!({ "release_id": id, "sha256": hash, "expected_active": null })),
            )
            .await;
        assert_eq!(
            (s, code(&b)),
            (StatusCode::CONFLICT, "history_broken"),
            "{folder}: {b}"
        );
        assert_eq!(
            fs::read_dir(&outside.0).unwrap().count(),
            0,
            "{folder}: a record was written through the link"
        );
        assert_eq!((f.raw_history(), f.active()), (history, None), "{folder}");
    }
}
