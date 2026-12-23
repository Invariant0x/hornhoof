//! F55: a department the first officer organises for a task. `POST /` with `reuse: true` creates it (201,
//! `created: true`) or, when a department of that name is there, answers it untouched (200, `created: false`):
//! nothing is changed or written, so the lead, group, permissions, repositories (a taken-away one stays taken
//! away) and queue are the department's own. Without `reuse` an existing name is still refused (409).
use super::*;

const SHOP: &str = "https://github.com/acme/shop.git";

fn read(rig: &Rig) -> DepartmentsStore {
    let store = Store::new(rig.dir.clone(), DEFAULT_QUOTA_BYTES)
        .for_slice(SLICE_ID)
        .unwrap();
    load_store(&store).ok().unwrap()
}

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

fn brief(reuse: bool) -> Value {
    json!({ "name": "Магазин", "purpose": "Починить оплату", "leadId": "agent-1", "reuse": reuse })
}

fn kinds(dept: &model::Department) -> Vec<&str> {
    dept.history.iter().map(|e| e.kind.as_str()).collect()
}

#[tokio::test]
async fn a_new_department_with_reuse_is_created_with_one_created_event() {
    let rig = Rig::new("ensure-new");
    let (st, out) = create(&rig, 0, brief(true)).await;
    assert_eq!(st, StatusCode::CREATED, "{out}");
    assert_eq!(out["created"], true);
    let data = read(&rig);
    assert_eq!(data.departments.len(), 1);
    assert_eq!(kinds(&data.departments[0]), ["created"]);
    assert_eq!(data.departments[0].lead_id.as_deref(), Some("agent-1"));
}

#[tokio::test]
async fn a_new_department_with_reuse_needs_no_first_order_and_no_lead() {
    let rig = Rig::new("ensure-bare");
    let (st, out) = create(&rig, 0, json!({ "name": "Магазин", "reuse": true })).await;
    assert_eq!(st, StatusCode::CREATED, "{out}");
    assert_eq!(out["created"], true);
    let dept = &read(&rig).departments[0];
    assert!(dept.queue.is_empty() && dept.lead_id.is_none() && dept.repositories.is_empty());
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
    assert_eq!(
        kinds(&after.departments[0]),
        ["created"],
        "no second `created`"
    );
    assert_eq!(file_bytes(&rig), bytes, "the file is not written");
}

#[tokio::test]
async fn a_repeat_with_another_lead_permissions_and_group_changes_nothing() {
    let rig = Rig::new("ensure-keeps");
    let (_, first) = create(
        &rig,
        0,
        json!({
            "name": "Магазин", "leadId": "agent-1", "agentIds": ["agent-1"], "personIds": ["p-1"],
            "permissions": { "canExecute": true, "canAssign": false, "allowExternal": false, "scopes": ["git"] },
        }),
    )
    .await;
    let before = read(&rig);
    let (st, out) = create(
        &rig,
        first["revision"].as_u64().unwrap(),
        json!({
            "name": "магазин", "reuse": true, "purpose": "другое", "leadId": "agent-2",
            "agentIds": ["agent-9"], "personIds": [], "resourceMode": "dedicated",
            "permissions": { "canExecute": false, "canAssign": true, "allowExternal": true, "scopes": ["all"] },
            "firstOrder": { "title": "Не добавлять" },
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{out}");
    assert_eq!(
        read(&rig),
        before,
        "lead, group, permissions, mode, purpose and queue are kept"
    );
    assert_eq!(out["department"]["leadId"], "agent-1");
}

#[tokio::test]
async fn a_repository_the_owner_took_away_stays_taken_away_after_a_repeat() {
    let rig = Rig::new("ensure-revoked");
    let (dept, rev) = new_department(&rig, "Магазин", 0).await;
    let (st, added) = add_repo(&rig, &dept, rev, json!({ "url": SHOP })).await;
    assert_eq!(st, StatusCode::CREATED, "{added}");
    let repo = added["repository"]["id"].as_str().unwrap().to_owned();
    let (_, other) = add_repo(
        &rig,
        &dept,
        added["revision"].as_u64().unwrap(),
        json!({ "url": "https://github.com/acme/api" }),
    )
    .await;
    let (st, removed) = rig
        .call(
            Method::DELETE,
            &format!(
                "/{dept}/repositories/{repo}?expectedRevision={}",
                other["revision"]
            ),
            Some(owner_access()),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{removed}");
    let rev = removed["revision"].as_u64().unwrap();
    let before = read(&rig);
    assert_eq!(
        repository_answer(&before, &dept, &repo)["outcome"],
        "refused"
    );
    assert_eq!(
        repository_answer(&before, &dept, &repo)["reason"],
        "not_allowed"
    );

    let (st, out) = create(&rig, rev, json!({ "name": "Магазин", "reuse": true })).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    let after = read(&rig);
    assert_eq!(after, before);
    assert_eq!(after.departments[0].repositories.len(), 1);
    assert_eq!(
        repository_answer(&after, &dept, &repo)["outcome"],
        "refused"
    );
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
