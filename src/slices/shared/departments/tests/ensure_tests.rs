//! F55: a department the first officer organises for a task. `POST /` with `reuse: true` creates it (201,
//! `created: true`) or, when a department of that name is there, answers it untouched (200, `created: false`):
//! nothing is changed or written, so the lead and group are the department's own. Without `reuse` an existing name is still refused (409).
use super::*;

/// The bytes of the stored file, wherever the store keeps it under the rig's folder.
fn file_bytes(rig: &Rig) -> Vec<u8> {
    fn find(dir: &std::path::Path) -> Option<std::path::PathBuf> {
        for entry in std::fs::read_dir(dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(found) = find(&path) {
                    return Some(found);
                }
            } else if path.file_name().is_some_and(|n| n == "departments.json") {
                return Some(path);
            }
        }
        None
    }
    std::fs::read(find(&rig.dir).expect("the store file")).unwrap()
}

fn brief(reuse: bool) -> Value {
    json!({ "name": "Магазин", "purpose": "Починить оплату", "leadId": "agent-1", "reuse": reuse })
}

#[tokio::test]
async fn a_new_department_with_reuse_is_created() {
    let rig = Rig::new("ensure-new");
    let (st, out) = create(&rig, 0, brief(true)).await;
    assert_eq!(st, StatusCode::CREATED, "{out}");
    assert_eq!(out["created"], true);
    let data = read(&rig);
    assert_eq!(data.departments.len(), 1);
    assert_eq!(data.departments[0].lead_id.as_deref(), Some("agent-1"));
}

#[tokio::test]
async fn a_new_department_with_reuse_needs_no_lead() {
    let rig = Rig::new("ensure-bare");
    let (st, out) = create(&rig, 0, json!({ "name": "Магазин", "reuse": true })).await;
    assert_eq!(st, StatusCode::CREATED, "{out}");
    assert_eq!(out["created"], true);
    let dept = &read(&rig).departments[0];
    assert!(dept.lead_id.is_none());
}

#[tokio::test]
async fn a_repeat_without_reuse_is_refused_as_before() {
    let rig = Rig::new("ensure-plain-duplicate");
    let (_, first) = create(&rig, 0, brief(false)).await;
    let rev = first["revision"].as_u64().unwrap();
    let (st, out) = create(&rig, rev, brief(false)).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(out["code"], "duplicate_name", "{out}");
    assert_eq!(read(&rig).departments.len(), 1);
}

#[tokio::test]
async fn a_repeat_with_reuse_answers_the_same_department_and_writes_nothing() {
    let rig = Rig::new("ensure-repeat");
    let (_, first) = create(&rig, 0, brief(true)).await;
    let rev = first["revision"].as_u64().unwrap();
    let (before, bytes) = (read(&rig), file_bytes(&rig));

    // The same request, spelled in another case and with spaces.
    let mut again = brief(true);
    again["name"] = json!("  МАГАЗИН ");
    let (st, out) = create(&rig, rev, again).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    assert_eq!(out["created"], false);
    assert_eq!(out["department"]["id"], first["department"]["id"]);
    assert_eq!(out["revision"], rev, "the revision stays");
    let after = read(&rig);
    assert_eq!(after, before);
    assert_eq!(after.departments.len(), 1);
    assert_eq!(file_bytes(&rig), bytes, "the file is not written");
}

#[tokio::test]
async fn a_repeat_with_another_lead_and_group_changes_nothing() {
    let rig = Rig::new("ensure-keeps");
    let (_, first) = create(
        &rig,
        0,
        json!({ "name": "Магазин", "leadId": "agent-1", "personIds": ["p-1"] }),
    )
    .await;
    let before = read(&rig);
    let (st, out) = create(
        &rig,
        first["revision"].as_u64().unwrap(),
        json!({
            "name": "магазин", "reuse": true, "purpose": "другое", "leadId": "agent-2",
            "personIds": ["p-9"],
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{out}");
    assert_eq!(read(&rig), before, "lead, group and purpose are kept");
    assert_eq!(out["department"]["leadId"], "agent-1");
}

#[tokio::test]
async fn only_the_owner_creates_or_reuses_a_department() {
    let rig = Rig::new("ensure-owner");
    let (_, first) = create(&rig, 0, brief(true)).await;
    let rev = first["revision"].as_u64().unwrap();
    let before = read(&rig);
    for who in [Some(member_access()), None] {
        for body in [brief(true), json!({ "name": "Другой", "reuse": true })] {
            let (st, _) = create_as(&rig, who.clone(), rev, body).await;
            assert_eq!(st, StatusCode::FORBIDDEN);
        }
    }
    assert_eq!(read(&rig), before);
}

#[tokio::test]
async fn after_a_revision_conflict_the_repeat_with_the_fresh_revision_reuses() {
    let rig = Rig::new("ensure-conflict");
    let (_, first) = create(&rig, 0, brief(true)).await;
    let rev = first["revision"].as_u64().unwrap();
    // Someone else changed the board meanwhile.
    let (_, second) = create(&rig, rev, json!({ "name": "Склад" })).await;
    let fresh = second["revision"].as_u64().unwrap();

    let (st, out) = create(&rig, rev, brief(true)).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(out["code"], "revision_conflict", "{out}");

    let (st, out) = create(&rig, fresh, brief(true)).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    assert_eq!(out["created"], false);
    assert_eq!(out["department"]["id"], first["department"]["id"]);
    assert_eq!(read(&rig).departments.len(), 2);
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
