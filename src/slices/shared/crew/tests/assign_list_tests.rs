//! `GET /crew/assign` (F69 step 3, the UI): the machines of the fleet the owner of the project may put an agent on. The crew record is not
//! written here and no lock of the documents is taken; the fleet is asked the way `/assign` asks it, so the tests give a fixed one.
use super::*;
use axum::{body::Body, http::Request};
use tower::ServiceExt;

fn listed(id: char, name: &str, owner: &str, revoked: bool) -> super::document::Listed {
    super::document::Listed {
        id: id.to_string().repeat(64),
        name: name.into(),
        owner: owner.into(),
        revoked,
    }
}
fn fleet() -> Vec<super::document::Listed> {
    vec![
        listed('a', "alice-machine", "alice", false),
        listed('b', "bob-machine", "bob", false),
        listed('c', "old-machine", "alice", true),
    ]
}
fn crew() -> Value {
    json!({"members": [
        {"id":"cap","name":"Captain","role":"Owner","kind":"human"},
        {"id":"alice","name":"Alice","role":"Engineer","kind":"human"},
        {"id":"bob","name":"Bob","role":"Engineer","kind":"human"}
    ], "machines": [], "subscriptions": []})
}
fn app(machines: Vec<super::document::Listed>) -> Router {
    let record = crew();
    let ports = Ports {
        read: Arc::new(move || Some(record.clone())),
        commit: Arc::new(|_, _| panic!("listing writes nothing")),
        publish: Arc::new(|_| {}),
        now: Arc::new(|| 1_700_000_000_000),
    };
    routes(ports).layer(Extension(FleetList(Arc::new(move |_| {
        Some(machines.clone())
    }))))
}
fn access(id: &str, owner: bool, external: bool) -> Access {
    Access {
        user: Some(Principal {
            id: id.into(),
            name: id.into(),
            email: "x@example.test".into(),
            owner,
        }),
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}
async fn get(app: &Router, who: Access) -> (StatusCode, Value) {
    let mut req = Request::get("/assign").body(Body::empty()).unwrap();
    req.extensions_mut().insert(who);
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_owner_of_the_project_is_offered_every_machine_the_ended_one_marked() {
    let (status, told) = get(&app(fleet()), access("cap", true, false)).await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(
        told,
        json!({"machines": [
            {"id": "a".repeat(64), "name": "alice-machine", "ownerId": "alice", "revoked": false},
            {"id": "b".repeat(64), "name": "bob-machine", "ownerId": "bob", "revoked": false},
            {"id": "c".repeat(64), "name": "old-machine", "ownerId": "alice", "revoked": true}
        ]})
    );
}

#[tokio::test]
async fn a_fleet_without_machines_is_an_empty_list() {
    let (status, told) = get(&app(vec![]), access("cap", true, false)).await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(told, json!({"machines": []}));
}

#[tokio::test]
async fn a_member_the_owner_of_a_machine_and_an_external_request_are_refused() {
    let app = app(fleet());
    for who in [
        access("bob", false, false),
        access("alice", false, false),
        access("cap", true, true),
        access("alice", false, true),
        access("eve", false, false),
    ] {
        let (status, told) = get(&app, who).await;
        assert_eq!(status, 403, "{told}");
        assert!(told.get("machines").is_none(), "nothing is told: {told}");
    }
    let signed_out = Access {
        user: None,
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    };
    assert_eq!(get(&app, signed_out).await.0, 403);
}

#[tokio::test]
async fn a_fleet_that_cannot_be_asked_is_503_fleet_unavailable_and_not_an_empty_list() {
    let record = crew();
    let ports = Ports {
        read: Arc::new(move || Some(record.clone())),
        commit: Arc::new(|_, _| panic!("listing writes nothing")),
        publish: Arc::new(|_| {}),
        now: Arc::new(|| 1_700_000_000_000),
    };
    let app = routes(ports).layer(Extension(FleetList(Arc::new(|_| None))));
    let (status, told) = get(&app, access("cap", true, false)).await;
    assert_eq!(status, 503, "{told}");
    assert_eq!(told, json!({"error": "fleet-unavailable"}));
    assert!(told.get("machines").is_none());
}

#[test]
fn the_answer_of_the_fleet_is_read_whole_or_not_at_all() {
    let row = |id: char| json!({"id": id.to_string().repeat(64), "name": "m", "owner": "alice", "revoked": false});
    assert_eq!(
        super::document::parse_listing(&json!([row('a'), row('b')])).map(|rows| rows.len()),
        Some(2)
    );
    assert_eq!(
        super::document::parse_listing(&json!([])),
        Some(vec![]),
        "no machines is an answer"
    );
    // A row without a field is a bad answer, not a machine less; nor is anything that is not a list.
    for bad in [
        json!([row('a'), {"id": "b", "name": "m", "owner": "alice"}]),
        json!([row('a'), {"id": "b", "name": "m", "revoked": false}]),
        json!([row('a'), {"id": 7, "name": "m", "owner": "alice", "revoked": false}]),
        json!({"machines": []}),
        json!(null),
    ] {
        assert_eq!(super::document::parse_listing(&bad), None, "{bad}");
    }
}
