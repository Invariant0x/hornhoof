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
        super::super::ensure_catalog();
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

/// The departments after a plan with these drafts, over those that are there.
fn plan(data: &mut DepartmentsStore, drafts: Value, crew: &Value) {
    arrange(data, drafts.as_array().unwrap(), crew, NOW);
}

fn planned_new(drafts: Value) -> DepartmentsStore {
    let mut data = DepartmentsStore::default();
    plan(&mut data, drafts, &Value::Null);
    data
}

#[tokio::test]
async fn the_departments_are_read_by_a_signed_in_member_alone() {
    let rig = Rig::new("read");
    assert_eq!(rig.read_as(None).await.0, StatusCode::FORBIDDEN);
    let (status, state) = rig.read_as(Some(member_access())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state, json!({ "departments": [] }));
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
            "id": "dept-1", "name": "Учёт", "purpose": "", "leadId": lead,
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

// ── Roster of a department (D1): the agents of its group ───────────────────────────────

fn crew_with_lead_agent() -> Value {
    json!({ "members": [
        { "id": "lead-agent", "name": "Mira", "role": "Lead", "kind": "agent" },
        { "id": "lead-person", "name": "Ann", "role": "Lead", "kind": "human" }
    ] })
}

#[test]
fn the_roster_shows_only_who_is_in_a_department() {
    let data = planned_new(json!([
        { "name": "Разработка", "purpose": "секретное назначение", "leadId": "lead-agent" },
        { "name": "Маркетинг" }
    ]));
    let [dev, mkt] = [0, 1].map(|i| data.departments[i].id.clone());
    assert_ne!(dev, mkt);

    // The lead, when an agent, is always in the group; a person lead is only the lead.
    let roster = roster_answer(&data, &crew_with_lead_agent());
    assert_eq!(
        roster,
        json!([
            { "id": dev, "name": "Разработка", "leadId": "lead-agent", "agentIds": ["lead-agent"] },
            { "id": mkt, "name": "Маркетинг", "agentIds": [] }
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
fn an_excluded_agent_is_in_no_group_and_heads_none() {
    let data = planned_new(json!([{ "name": "Lab", "leadId": "lead" }]));
    let crew = json!({ "members": [
        { "id": "lead", "kind": "agent", "department": "Lab", "excluded": { "at": 1 } },
        { "id": "gone", "kind": "agent", "department": "Lab", "excluded": { "at": 1 } },
        { "id": "stays", "kind": "agent", "department": "Lab", "excluded": null }
    ] });
    let roster = roster_answer(&data, &crew);
    assert_eq!(roster[0]["agentIds"], json!(["stays"]));
    assert!(roster[0].get("leadId").is_none(), "{roster}");
}

#[test]
fn the_state_omits_a_moved_or_excluded_lead() {
    let data = planned_new(json!([
        { "name": "Разработка", "leadId": "moved" },
        { "name": "Lab", "leadId": "left" },
        { "name": "Учёт", "leadId": "stays" }
    ]));
    let crew = json!({ "members": [
        { "id": "moved", "kind": "agent", "department": "Учёт" },
        { "id": "left", "kind": "agent", "department": "Lab", "excluded": { "at": 1 } },
        { "id": "stays", "kind": "agent", "department": "учет" }
    ] });
    let state = state_answer(&data, &crew);
    let rows = state["departments"].as_array().unwrap();
    assert!(rows[0].get("leadId").is_none(), "{state}");
    assert!(rows[1].get("leadId").is_none(), "{state}");
    assert_eq!(rows[2]["leadId"], "stays");

    let unread = state_answer(&data, &Value::Null);
    let kept: Vec<Option<&str>> = unread["departments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["leadId"].as_str())
        .collect();
    assert_eq!(kept, [Some("moved"), Some("left"), Some("stays")]);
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

#[test]
fn a_department_is_renamed_and_keeps_its_id() {
    let mut data = DepartmentsStore::default();
    let draft =
        |name: &str| serde_json::from_value::<DepartmentDraft>(json!({ "name": name })).unwrap();
    let id = ensure_department(&mut data, draft("Build"), 1)
        .unwrap()
        .id
        .clone();
    ensure_department(&mut data, draft("Sales"), 2);
    assert_eq!(rename(&mut data, "build", " Works "), Ok(true));
    assert_eq!(
        (
            data.departments[0].id.as_str(),
            data.departments[0].name.as_str()
        ),
        (id.as_str(), "Works")
    );
    assert_eq!(rename(&mut data, "Nothing", "X"), Ok(false));
    // A repeat, when the crew's record was not written: the new name is taken by this very department.
    assert_eq!(rename(&mut data, "build", "Works"), Ok(false));
    for to in ["sales", " "] {
        assert!(rename(&mut data, "Works", to).is_err(), "{to:?}");
    }
}
