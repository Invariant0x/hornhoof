use super::*;
use app_core::access::Principal;
use app_platform::storage::DEFAULT_QUOTA_BYTES;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, header};
use std::sync::atomic::{AtomicU64, Ordering};
use tower::ServiceExt;

struct Rig {
    dir: std::path::PathBuf,
    app: Router,
}

impl Rig {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("hh-f55-{name}-{}-{}", std::process::id(), now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(AtomicU64::new(1_700_000_000_000));
        let root = dir.clone();
        let deps = Deps {
            store: Arc::new(move || {
                Store::new(root.clone(), DEFAULT_QUOTA_BYTES).for_slice(SLICE_ID)
            }),
            clock: Arc::new(move || clock.fetch_add(1_000, Ordering::SeqCst)),
        };
        Self {
            dir,
            app: routes(deps),
        }
    }

    async fn call(
        &self,
        method: Method,
        uri: &str,
        access: Option<Access>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        let payload = if let Some(b) = body {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(b.to_string())
        } else {
            Body::empty()
        };
        let mut req = req.body(payload).unwrap();
        if let Some(a) = access {
            req.extensions_mut().insert(a);
        }
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, parsed)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn make_access(id: &str, name: &str, email: &str, owner: bool) -> Access {
    Access {
        user: Some(Principal {
            id: id.into(),
            name: name.into(),
            email: email.into(),
            owner,
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn owner_access() -> Access {
    make_access("captain", "Captain", "cap@example.test", true)
}

fn member_access() -> Access {
    make_access("member-1", "Member", "m@example.test", false)
}

fn store_of(rig: &Rig) -> SliceStore {
    Store::new(rig.dir.clone(), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap()
}

fn read(rig: &Rig) -> DepartmentsStore {
    load_store(&store_of(rig)).ok().unwrap()
}

async fn create_as(
    rig: &Rig,
    who: Option<Access>,
    rev: u64,
    department: Value,
) -> (StatusCode, Value) {
    rig.call(
        Method::POST,
        "/",
        who,
        Some(json!({ "expectedRevision": rev, "department": department })),
    )
    .await
}

async fn create(rig: &Rig, rev: u64, department: Value) -> (StatusCode, Value) {
    create_as(rig, Some(owner_access()), rev, department).await
}

async fn new_department(rig: &Rig, name: &str, rev: u64) -> (String, u64) {
    let (st, created) = create(rig, rev, json!({ "name": name })).await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    (
        created["department"]["id"].as_str().unwrap().to_owned(),
        created["revision"].as_u64().unwrap(),
    )
}

/// A department as an earlier version stored it, with a repository added through the screen it then had.
fn stored_with_repository(rig: &Rig, repository: Value) {
    store_of(rig)
        .write_json(
            STORE_PATH,
            &json!({ "revision": 3, "nextSeq": 2, "departments": [
                { "id": "dev", "name": "Разработка", "purpose": "", "createdAt": 1, "updatedAt": 1,
                  "repositories": [repository], "queue": [{ "id": "ord-1" }], "history": [{ "id": "ev-1" }] },
                { "id": "mkt", "name": "Маркетинг", "purpose": "", "createdAt": 1, "updatedAt": 1 }
            ] }),
        )
        .unwrap();
}

fn repository() -> Value {
    json!({ "id": "repo-1", "name": "shop", "url": "https://github.com/acme/shop.git", "branch": "develop",
            "folder": "shop", "createdAt": 1, "updatedAt": 1 })
}

#[tokio::test]
async fn only_the_owner_creates_at_the_revision_he_read_and_a_name_is_one_line() {
    let rig = Rig::new("guards");
    let (st, _) = create_as(&rig, Some(member_access()), 0, json!({ "name": "Ops" })).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let (st, _) = create(&rig, 0, json!({ "name": "Line1\nLine2" })).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, out) = create(&rig, 7, json!({ "name": "Ops" })).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(out["code"], "revision_conflict");
}

#[tokio::test]
async fn what_an_earlier_version_stored_survives_a_write() {
    let rig = Rig::new("earlier-fields");
    stored_with_repository(&rig, repository());
    let (st, out) = create(&rig, 3, json!({ "name": "Склад" })).await;
    assert_eq!(st, StatusCode::CREATED, "{out}");
    let dev = &read(&rig).departments[0];
    assert_eq!(dev.rest["queue"], json!([{ "id": "ord-1" }]));
    assert_eq!(dev.rest["history"], json!([{ "id": "ev-1" }]));
    assert_eq!(dev.repositories.len(), 1);
}

#[tokio::test]
async fn a_department_written_before_repositories_reads_with_none() {
    let rig = Rig::new("repos-legacy");
    store_of(&rig)
        .write_json(
            STORE_PATH,
            &json!({ "revision": 3, "nextSeq": 1, "departments": [{
                "id": "dept-1", "name": "Старый", "purpose": "", "createdAt": 1, "updatedAt": 1
            }] }),
        )
        .unwrap();
    let (st, state) = rig
        .call(Method::GET, "/", Some(member_access()), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(state["departments"][0]["repositories"], json!([]));
    assert_eq!(state["departments"][0]["agentIds"], json!([]));
    assert_eq!(state["departments"][0]["personIds"], json!([]));
    assert_eq!(
        read_roster(&rig, &Value::Null),
        json!([{ "id": "dept-1", "name": "Старый", "agentIds": [], "personIds": [] }])
    );
}

// ── Roster of a department (D1): agents and people of its group ───────────────────────────────

fn crew_with_lead_agent() -> Value {
    json!({ "members": [
        { "id": "lead-agent", "name": "Mira", "role": "Lead", "kind": "agent" },
        { "id": "lead-person", "name": "Ann", "role": "Lead", "kind": "human" }
    ] })
}

fn read_roster(rig: &Rig, crew: &Value) -> Value {
    roster_answer(&read(rig), crew)
}

#[tokio::test]
async fn a_department_keeps_its_agents_and_people_and_the_roster_shows_only_them() {
    let rig = Rig::new("roster");
    let (st, created) = create(
        &rig,
        0,
        json!({ "name": "Разработка", "purpose": "секретное назначение", "leadId": "lead-agent",
                "agentIds": ["a1", " a2 ", "a1"], "personIds": ["p1"] }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    let dept = &created["department"];
    assert_eq!(
        dept["agentIds"],
        json!(["a1", "a2"]),
        "trimmed, without repeats"
    );
    assert_eq!(dept["personIds"], json!(["p1"]));
    let dev = dept["id"].as_str().unwrap().to_owned();
    let rev = created["revision"].as_u64().unwrap();
    let (_, second) = create(&rig, rev, json!({ "name": "Маркетинг" })).await;
    let mkt = second["department"]["id"].as_str().unwrap().to_owned();

    // The lead, when an agent, is always in the group; a person lead is only the lead.
    let roster = read_roster(&rig, &crew_with_lead_agent());
    assert_eq!(
        roster,
        json!([
            { "id": dev, "name": "Разработка", "leadId": "lead-agent", "agentIds": ["a1", "a2", "lead-agent"], "personIds": ["p1"] },
            { "id": mkt, "name": "Маркетинг", "agentIds": [], "personIds": [] }
        ])
    );
    for private in ["секретное", "repositories", "Mira"] {
        assert!(!roster.to_string().contains(private), "{private}");
    }
    assert_eq!(
        read_roster(&rig, &Value::Null)[0]["agentIds"],
        json!(["a1", "a2"]),
        "without crew the lead is not guessed an agent"
    );
}

/// Moving an agent on the crew screen writes its department into the crew record alone: the group follows it.
#[tokio::test]
async fn the_roster_follows_the_department_an_agent_was_moved_to() {
    let rig = Rig::new("roster-moved");
    let draft = json!({ "name": "Разработка", "leadId": "lead", "agentIds": ["old", "stays"] });
    let (_, created) = create(&rig, 0, draft).await;
    let rev = created["revision"].as_u64().unwrap();
    create(&rig, rev, json!({ "name": "Учёт" })).await;
    let crew = json!({ "members": [
        { "id": "lead", "kind": "agent", "department": "" },
        { "id": "stays", "kind": "agent" },
        { "id": "old", "kind": "agent", "department": "Учет" },
        { "id": "new", "kind": "agent", "department": " разработка " },
        { "id": "ann", "kind": "human", "department": "Разработка" }
    ] });
    let roster = read_roster(&rig, &crew);
    assert_eq!(roster[0]["agentIds"], json!(["stays", "lead", "new"]));
    assert_eq!(roster[1]["agentIds"], json!(["old"]));
}

#[tokio::test]
async fn a_roster_has_at_most_150_valid_ids() {
    let rig = Rig::new("roster-limits");
    let many: Vec<String> = (0..151).map(|i| format!("a{i}")).collect();
    for (mut draft, why) in [
        (json!({ "agentIds": many }), "151 agents"),
        (json!({ "personIds": many }), "151 people"),
        (json!({ "agentIds": ["a b"] }), "space"),
        (json!({ "personIds": ["../x"] }), "path"),
        (json!({ "agentIds": [""] }), "empty"),
    ] {
        draft["name"] = json!("Много");
        let (st, _) = create(&rig, 0, draft).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{why}");
    }
    // 150 repeated ids are 150 ids.
    let repeated: Vec<String> = (0..300).map(|i| format!("a{}", i % 150)).collect();
    let (st, ok) = create(&rig, 0, json!({ "name": "Много", "agentIds": repeated })).await;
    assert_eq!(st, StatusCode::CREATED, "{ok}");
    assert_eq!(ok["department"]["agentIds"].as_array().unwrap().len(), 150);
}

#[test]
fn the_roster_is_refused_to_a_principal_without_an_id() {
    let nobody = Principal {
        id: " ".into(),
        name: String::new(),
        email: String::new(),
        owner: true,
    };
    let answer = super::super::operations::handle(&nobody, "roster", json!({}));
    assert!(matches!(
        answer,
        Err(app_platform::operations::OperationError::Forbidden)
    ));
}

#[tokio::test]
async fn conversations_are_the_groups_in_roster_order_with_only_id_and_name() {
    let rig = Rig::new("conversations");
    let (st, created) = rig
        .call(
            Method::POST,
            "/",
            Some(owner_access()),
            Some(json!({ "expectedRevision": 0, "department": {
                "name": "Разработка", "purpose": "секретное назначение", "leadId": "lead-agent",
                "agentIds": ["a1"], "personIds": ["p1"]
            } })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    let dev = created["department"]["id"].as_str().unwrap().to_owned();
    let (mkt, _) = new_department(&rig, "Маркетинг", created["revision"].as_u64().unwrap()).await;
    let answer = conversations_answer(&read(&rig));
    assert_eq!(
        answer,
        json!([
            [format!("group:{dev}"), "Разработка"],
            [format!("group:{mkt}"), "Маркетинг"]
        ])
    );
    let roster: Vec<String> = read_roster(&rig, &crew_with_lead_agent())
        .as_array()
        .unwrap()
        .iter()
        .map(|d| format!("group:{}", d["id"].as_str().unwrap()))
        .collect();
    let ids: Vec<&str> = answer
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c[0].as_str())
        .collect();
    assert_eq!(ids, roster, "the order of roster");
    let text = answer.to_string();
    for private in [
        "a1",
        "p1",
        "lead-agent",
        "секретное",
        "agentIds",
        "personIds",
        "leadId",
    ] {
        assert!(!text.contains(private), "{private}");
    }
}

#[test]
fn conversations_are_refused_to_a_principal_without_an_id() {
    let nobody = Principal {
        id: " ".into(),
        name: String::new(),
        email: String::new(),
        owner: true,
    };
    let answer = super::super::operations::handle(&nobody, "conversations", json!({}));
    assert!(matches!(
        answer,
        Err(app_platform::operations::OperationError::Forbidden)
    ));
}

#[path = "ensure_tests.rs"]
mod ensure_tests;
