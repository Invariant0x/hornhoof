use super::*;
use app_core::access::Principal;
use app_platform::storage::DEFAULT_QUOTA_BYTES;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use tower::ServiceExt;

const NOW: u64 = 1_700_000_000_000;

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
        let root = dir.clone();
        let store = move || Store::new(root.clone(), DEFAULT_QUOTA_BYTES).for_slice(SLICE_ID);
        Self {
            dir,
            app: routes(Arc::new(store)),
        }
    }

    async fn read_as(&self, access: Option<Access>) -> (StatusCode, Value) {
        let mut req = Request::get("/").body(Body::empty()).unwrap();
        if let Some(a) = access {
            req.extensions_mut().insert(a);
        }
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn member_access() -> Access {
    Access {
        user: Some(Principal {
            id: "member-1".into(),
            name: "Member".into(),
            email: "m@example.test".into(),
            owner: false,
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

fn store_of(rig: &Rig) -> SliceStore {
    Store::new(rig.dir.clone(), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap()
}

/// The departments after a plan with these drafts, over those that are there.
fn plan(data: &mut DepartmentsStore, drafts: Value, crew: &Value) {
    arrange(data, drafts.as_array().unwrap(), crew, NOW);
}

fn planned_new(drafts: Value) -> DepartmentsStore {
    let mut data = DepartmentsStore::default();
    plan(&mut data, drafts, &Value::Null);
    data
}

fn repository() -> Value {
    json!({ "id": "repo-1", "name": "shop", "url": "https://github.com/acme/shop.git", "branch": "develop",
            "folder": "shop", "createdAt": 1, "updatedAt": 1 })
}

/// A department as an earlier version stored it, with a repository added through the screen it then had.
#[test]
fn what_an_earlier_version_stored_survives_a_write() {
    let rig = Rig::new("earlier-fields");
    let store = store_of(&rig);
    store
        .write_json(
            STORE_PATH,
            &json!({ "revision": 3, "nextSeq": 2, "departments": [
                { "id": "dev", "name": "Разработка", "purpose": "", "createdAt": 1, "updatedAt": 1, "personIds": ["p1"],
                  "repositories": [repository()], "queue": [{ "id": "ord-1" }], "history": [{ "id": "ev-1" }] },
                { "id": "mkt", "name": "Маркетинг", "purpose": "", "createdAt": 1, "updatedAt": 1 }
            ] }),
        )
        .unwrap();
    let mut data = load_store(&store).ok().unwrap();
    plan(&mut data, json!([{ "name": "Склад" }]), &Value::Null);
    store.write_json(STORE_PATH, &data).unwrap();
    let data = load_store(&store).ok().unwrap();
    assert_eq!((data.revision, data.departments.len()), (4, 3));
    let dev = &data.departments[0];
    assert_eq!(dev.person_ids, ["p1"]);
    assert_eq!(dev.rest["queue"], json!([{ "id": "ord-1" }]));
    assert_eq!(dev.rest["history"], json!([{ "id": "ev-1" }]));
    assert_eq!(dev.rest["repositories"], json!([repository()]));
}

#[tokio::test]
async fn a_department_of_an_earlier_version_reads_with_its_people() {
    let rig = Rig::new("repos-legacy");
    store_of(&rig)
        .write_json(
            STORE_PATH,
            &json!({ "revision": 3, "nextSeq": 1, "departments": [{
                "id": "dept-1", "name": "Старый", "purpose": "", "createdAt": 1, "updatedAt": 1,
                "agentIds": ["a1"]
            }] }),
        )
        .unwrap();
    assert_eq!(rig.read_as(None).await.0, StatusCode::FORBIDDEN);
    let (st, state) = rig.read_as(Some(member_access())).await;
    assert_eq!(st, StatusCode::OK);
    // The list an earlier version stored is kept as written and no longer read.
    assert_eq!(state["departments"][0]["agentIds"], json!(["a1"]));
    assert_eq!(state["departments"][0]["personIds"], json!([]));
    assert_eq!(
        roster_answer(&load_store(&store_of(&rig)).ok().unwrap(), &Value::Null),
        json!([{ "id": "dept-1", "name": "Старый", "agentIds": [], "personIds": [] }])
    );
}

// ── The departments of a plan ─────────────────────────────────────────────────────────────────

#[test]
fn a_repeat_uses_the_department_of_that_name_as_it_is() {
    let crew = json!({ "members": [{ "id": "agent-1" }, { "id": "agent-2" }] });
    let mut data = DepartmentsStore::default();
    let first = json!([{ "name": "Магазин", "purpose": "Починить оплату", "leadId": "agent-1" }]);
    plan(&mut data, first, &crew);
    assert_eq!(data.departments[0].lead_id.as_deref(), Some("agent-1"));
    let before = data.clone();
    let again = json!([{ "name": "  МАГАЗИН ", "purpose": "другое", "leadId": "agent-2" }]);
    plan(&mut data, again, &crew);
    assert_eq!(data, before);
}

#[test]
fn a_draft_the_rules_refuse_is_left_out_and_holds_nothing() {
    let data = planned_new(json!([
        { "purpose": "no name" },
        { "name": " " },
        { "name": "Line1\nLine2" },
        { "name": "a".repeat(81) },
        { "name": "Ops", "purpose": "a".repeat(401) },
        { "name": "Ops", "leadId": "../x" },
        { "name": "Склад" }
    ]));
    let names: Vec<&str> = data.departments.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Склад"]);
    assert!(data.departments[0].lead_id.is_none());
    // Nor does the limit of departments.
    let many: Vec<Value> = (0..33)
        .map(|i| json!({ "name": format!("d{i}") }))
        .collect();
    assert_eq!(planned_new(json!(many)).departments.len(), 32);
}

#[test]
fn a_hired_head_takes_a_place_that_is_free() {
    let mut data = planned_new(json!([{ "name": "Учёт" }]));
    let crew = json!({ "members": [{ "id": "ann" }, { "id": "bob" }] });
    plan(
        &mut data,
        json!([{ "name": "Учет", "leadId": "ann" }]),
        &crew,
    );
    plan(
        &mut data,
        json!([{ "name": "Учет", "leadId": "bob" }]),
        &crew,
    );
    assert_eq!(data.departments.len(), 1);
    assert_eq!(data.departments[0].lead_id.as_deref(), Some("ann"));
}

#[test]
fn a_head_who_is_gone_leaves_the_place_free() {
    let crew = json!({
        "members": [{ "id": "here", "department": "учет" }, { "id": "moved", "department": "Магазин" }, { "id": "left", "excluded": { "at": 1, "by": "captain" } }],
        "hiring": [{ "person": { "id": "coming" } }, { "unfit": true, "person": { "id": "failed" } }],
    });
    let under = |lead: Option<&str>| -> Department {
        serde_json::from_value(json!({
            "id": "dept-1", "name": "Учёт", "purpose": "", "leadId": lead, "createdAt": 1, "updatedAt": 1,
        }))
        .unwrap()
    };
    for free in [
        None,
        Some("left"),
        Some("failed"),
        Some("dropped"),
        Some("moved"),
    ] {
        assert!(headless(&crew, &under(free)), "{free:?}");
    }
    for held in ["here", "coming"] {
        assert!(!headless(&crew, &under(Some(held))), "{held}");
    }
    // A crew that was not read takes the place from nobody.
    assert!(!headless(&Value::Null, &under(Some("here"))));
}

// ── Roster of a department (D1): agents and people of its group ───────────────────────────────

fn crew_with_lead_agent() -> Value {
    json!({ "members": [
        { "id": "lead-agent", "name": "Mira", "role": "Lead", "kind": "agent" },
        { "id": "lead-person", "name": "Ann", "role": "Lead", "kind": "human" }
    ] })
}

#[test]
fn the_roster_shows_only_who_is_in_a_department() {
    let mut data = planned_new(json!([
        { "name": "Разработка", "purpose": "секретное назначение", "leadId": "lead-agent" },
        { "name": "Маркетинг" }
    ]));
    data.departments[0].person_ids = vec!["p1".into()];
    let [dev, mkt] = [0, 1].map(|i| data.departments[i].id.clone());
    assert_ne!(dev, mkt);

    // The lead, when an agent, is always in the group; a person lead is only the lead.
    let roster = roster_answer(&data, &crew_with_lead_agent());
    assert_eq!(
        roster,
        json!([
            { "id": dev, "name": "Разработка", "leadId": "lead-agent", "agentIds": ["lead-agent"], "personIds": ["p1"] },
            { "id": mkt, "name": "Маркетинг", "agentIds": [], "personIds": [] }
        ])
    );
    for private in ["секретное", "repositories", "Mira"] {
        assert!(!roster.to_string().contains(private), "{private}");
    }
    assert_eq!(
        roster_answer(&data, &Value::Null)[0]["agentIds"],
        json!([]),
        "without crew the lead is not guessed an agent"
    );
}

/// Moving an agent on the crew screen writes its department into the crew record alone: the group follows it.
#[test]
fn the_roster_follows_the_department_an_agent_was_moved_to() {
    let data = planned_new(json!([{ "name": "Разработка", "leadId": "lead" }, { "name": "Учёт" }]));
    let crew = json!({ "members": [
        { "id": "lead", "kind": "agent", "department": "" },
        { "id": "stays", "kind": "agent", "department": "Разработка" },
        { "id": "old", "kind": "agent", "department": "Учет" },
        { "id": "new", "kind": "agent", "department": " разработка " },
        { "id": "ann", "kind": "human", "department": "Разработка" }
    ] });
    let roster = roster_answer(&data, &crew);
    assert_eq!(roster[0]["agentIds"], json!(["lead", "stays", "new"]));
    assert_eq!(roster[1]["agentIds"], json!(["old"]));
    // The head moved too: they are in the new department alone and head the former one no more.
    let mut moved = crew;
    moved["members"][0]["department"] = json!("Учёт");
    let roster = roster_answer(&data, &moved);
    assert_eq!(roster[0]["agentIds"], json!(["stays", "new"]));
    assert!(roster[0].get("leadId").is_none(), "{roster}");
    assert_eq!(roster[1]["agentIds"], json!(["lead", "old"]));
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
