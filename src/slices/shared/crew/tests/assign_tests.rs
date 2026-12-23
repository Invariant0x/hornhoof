//! `POST /crew/assign` (F69 step 3): who may put an agent on a machine of the fleet or take it off, what the target must be, and that the
//! answer is the record as it is after the write. Rights are checked on the server, on the fresh value, before the write.
use super::*;
use app_platform::work::{MachineOfMember, machine_of_member};
use axum::{body::Body, http::Request};
use std::sync::Mutex;
use tower::ServiceExt;

fn id(c: char) -> String {
    c.to_string().repeat(64)
}
/// x and w are alice's (w is offline: the fleet tells only whether a machine was ended), y is bob's, z is alice's and ended.
fn fleet(_: &Principal, machine: &str) -> Option<super::document::Found> {
    let (owner, revoked) = match machine {
        m if m == id('a') || m == id('d') => ("alice", false),
        m if m == id('b') => ("bob", false),
        m if m == id('c') => ("alice", true),
        _ => return None,
    };
    Some(super::document::Found {
        owner: owner.into(),
        name: format!("{owner}-machine"),
        revoked,
    })
}
fn x() -> String {
    id('a')
}
fn y() -> String {
    id('b')
}
fn z() -> String {
    id('c')
}
fn w() -> String {
    id('d')
}
fn row(machine: &str) -> Value {
    let owner = fleet(&person("cap", true), machine)
        .map(|found| found.owner)
        .unwrap();
    json!({"id": machine, "name": format!("{owner}-machine"), "ownerId": owner})
}
/// The crew: cap (the owner of the project), alice and bob; the agents ada (on `local`), far (on a subscription of another computer) and gone
/// (excluded). ada is on `on` when given, with the rows of the machines when `rows`.
fn crew(on: Option<&str>, rows: bool) -> Value {
    super::super::ensure_catalog();
    let mut ada =
        json!({"id":"ada","name":"Ada","role":"Analyst","kind":"agent","subscriptionId":"sub"});
    if let Some(machine) = on {
        ada["machineId"] = json!(machine);
    }
    let far = "9".repeat(64);
    let mut machines = vec![
        json!({"id":"local","name":"Home","platform":"Linux","online":true}),
        json!({"id": far, "name":"Far","platform":"Linux","online":true,"ownerId":"cap"}),
    ];
    if rows {
        machines.extend([x(), y(), z(), w()].iter().map(|m| row(m)));
    }
    json!({
        "members": [
            {"id":"cap","name":"Captain","role":"Owner","kind":"human"},
            {"id":"alice","name":"Alice","role":"Engineer","kind":"human"},
            {"id":"bob","name":"Bob","role":"Engineer","kind":"human"},
            ada,
            {"id":"far","name":"Olga","role":"Analyst","kind":"agent","subscriptionId":"sub-far"},
            {"id":"gone","name":"Gone","role":"Analyst","kind":"agent","subscriptionId":"sub",
             "excluded":{"at":5,"by":"cap"}}
        ],
        "machines": machines,
        "subscriptions": [
            {"id":"sub","name":"Main","provider":"Claude","ownerId":"cap","machineId":"local","profileId":"p123","enabled":true},
            {"id":"sub-far","name":"Far","provider":"Claude","ownerId":"cap","machineId":far,"profileId":"p456","enabled":true}
        ]
    })
}
fn person(id: &str, owner: bool) -> Principal {
    Principal {
        id: id.into(),
        name: id.into(),
        email: "x@example.test".into(),
        owner,
    }
}
fn access(id: &str, owner: bool, external: bool) -> Access {
    Access {
        user: Some(person(id, owner)),
        external,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}
fn the_owner() -> Access {
    access("cap", true, false)
}
fn alice() -> Access {
    access("alice", false, false)
}
struct Harness {
    record: Arc<Mutex<Value>>,
    writes: Arc<Mutex<u32>>,
    /// A write of somebody else that lands right after ours, once (the race).
    after: Arc<Mutex<Option<Value>>>,
    app: Router,
}
fn harness(record: Value) -> Harness {
    let record = Arc::new(Mutex::new(record));
    let writes = Arc::new(Mutex::new(0));
    let after = Arc::new(Mutex::new(None::<Value>));
    let (read, commit, count, race) = (
        record.clone(),
        record.clone(),
        writes.clone(),
        after.clone(),
    );
    let ports = Ports {
        read: Arc::new(move || Some(read.lock().unwrap().clone())),
        commit: Arc::new(move |user, edit| {
            let mut value = commit.lock().unwrap();
            let Some(next) = edit(&value) else {
                return Ok(None);
            };
            let known = |machine: &str| fleet(user, machine);
            let change = super::document::save_with(user, &value, next, &known)
                .map_err(|e| (StatusCode::BAD_REQUEST, e.to_owned()))?;
            *value = change.value;
            *count.lock().unwrap() += 1;
            if let Some(other) = race.lock().unwrap().take() {
                *value = other;
            }
            Ok(Some(2))
        }),
        publish: Arc::new(|_| {}),
        now: Arc::new(|| 1_700_000_000_000),
    };
    Harness {
        record,
        writes,
        after,
        app: routes(ports).layer(Extension(FleetLookup(Arc::new(fleet)))),
    }
}
async fn put(h: &Harness, who: Access, member: &str, machine: Option<&str>) -> (StatusCode, Value) {
    send(
        h,
        who,
        json!({"memberId": member, "machineId": machine, "requestId": "r1"}),
    )
    .await
}
async fn send(h: &Harness, who: Access, body: Value) -> (StatusCode, Value) {
    let mut req = Request::post("/assign")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    req.extensions_mut().insert(who);
    let res = h.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
fn machine_of(h: &Harness, member: &str) -> MachineOfMember {
    let doc = h.record.lock().unwrap().clone();
    machine_of_member(
        &app_platform::documents::CrewSnapshot {
            members: doc["members"].as_array().unwrap().clone(),
            subscriptions: doc["subscriptions"].as_array().unwrap().clone(),
            locale: None,
        },
        member,
    )
}
fn on(h: &Harness) -> Option<String> {
    h.record.lock().unwrap()["members"][3]["machineId"]
        .as_str()
        .map(str::to_owned)
}
/// Refused: the answer, nothing written, the record as it was.
async fn refused(
    h: &Harness,
    who: Access,
    member: &str,
    machine: Option<&str>,
    status: u16,
    error: Option<&str>,
) {
    let before = h.record.lock().unwrap().clone();
    let (got, told) = put(h, who, member, machine).await;
    assert_eq!(got.as_u16(), status, "{told}");
    if let Some(error) = error {
        assert_eq!(told["error"], error, "{told}");
    }
    assert_eq!(*h.writes.lock().unwrap(), 0);
    assert_eq!(*h.record.lock().unwrap(), before, "nothing was touched");
}

#[tokio::test]
async fn the_owner_of_the_project_places_an_agent_from_local_and_moves_it_from_machine_to_machine()
{
    let h = harness(crew(None, false));
    let (status, told) = put(&h, the_owner(), "ada", Some(&x())).await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(
        told,
        json!({"memberId": "ada", "machineId": x(), "already": false})
    );
    assert_eq!(on(&h), Some(x()));
    assert_eq!(machine_of(&h, "ada"), MachineOfMember::Machine(x()));
    {
        let record = h.record.lock().unwrap();
        assert_eq!(
            record["machines"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["id"] == x())
                .cloned(),
            Some(json!({"id": x(), "name": "alice-machine", "ownerId": "alice"})),
            "the row is written at the first assignment, from the fleet"
        );
        assert_eq!(record["members"][3]["subscriptionId"], "sub");
    }
    // From one machine to another, to a machine of another person.
    let (status, told) = put(&h, the_owner(), "ada", Some(&y())).await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(told["machineId"], json!(y()));
    assert_eq!(machine_of(&h, "ada"), MachineOfMember::Machine(y()));
    // And back on `local`.
    let (status, told) = put(&h, the_owner(), "ada", None).await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(told["machineId"], Value::Null);
    assert_eq!(on(&h), None);
    assert_eq!(machine_of(&h, "ada"), MachineOfMember::Local);
    assert_eq!(*h.writes.lock().unwrap(), 3);
}

#[tokio::test]
async fn the_owner_of_a_machine_does_not_take_an_agent_off_their_own_machine_either() {
    // Changed by the decision of the owner of the project: only the owner of the project places and takes off (was: 200 back to local).
    let h = harness(crew(Some(&x()), true));
    refused(&h, alice(), "ada", None, 403, None).await;
    assert_eq!(on(&h), Some(x()));
}

#[tokio::test]
async fn the_owner_of_a_machine_does_not_place_an_agent_on_it() {
    let h = harness(crew(None, true));
    refused(&h, alice(), "ada", Some(&x()), 403, None).await;
}

#[tokio::test]
async fn the_owner_of_a_machine_does_not_move_an_agent_between_their_own_machines() {
    let h = harness(crew(Some(&x()), true));
    refused(&h, alice(), "ada", Some(&w()), 403, None).await;
}

#[tokio::test]
async fn the_owner_of_a_machine_does_not_take_an_agent_off_local() {
    let h = harness(crew(None, true));
    refused(&h, alice(), "ada", None, 403, None).await;
}

#[tokio::test]
async fn the_owner_of_a_machine_does_not_take_an_agent_off_the_machine_of_another() {
    let h = harness(crew(Some(&y()), true));
    refused(&h, alice(), "ada", None, 403, None).await;
}

#[tokio::test]
async fn the_owner_of_a_machine_does_not_move_an_agent_from_the_machine_of_another_to_their_own() {
    let h = harness(crew(Some(&y()), true));
    refused(&h, alice(), "ada", Some(&x()), 403, None).await;
}

#[tokio::test]
async fn an_external_request_is_refused_even_from_the_owner_and_from_the_owner_of_the_machine() {
    let h = harness(crew(Some(&x()), true));
    refused(&h, access("cap", true, true), "ada", Some(&y()), 403, None).await;
    refused(&h, access("alice", false, true), "ada", None, 403, None).await;
}

#[tokio::test]
async fn somebody_who_is_not_of_the_crew_and_nobody_signed_in_are_refused() {
    let h = harness(crew(Some(&x()), true));
    refused(&h, access("eve", false, false), "ada", None, 403, None).await;
    let signed_out = Access {
        user: None,
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    };
    refused(&h, signed_out, "ada", Some(&y()), 403, None).await;
}

#[tokio::test]
async fn a_machine_that_is_not_in_the_fleet_is_404_and_what_is_not_a_machine_id_is_400() {
    let h = harness(crew(None, false));
    refused(&h, the_owner(), "ada", Some(&id('f')), 404, None).await;
    for bad in ["installation", "local", "", "A".repeat(64).as_str()] {
        refused(&h, the_owner(), "ada", Some(bad), 400, None).await;
    }
}

#[tokio::test]
async fn a_machine_that_was_ended_is_409_revoked_and_one_that_is_offline_is_taken() {
    let h = harness(crew(None, false));
    refused(&h, the_owner(), "ada", Some(&z()), 409, Some("revoked")).await;
    // Offline: the fleet tells only that a machine was ended; the task will wait with the reason.
    let (status, told) = put(&h, the_owner(), "ada", Some(&w())).await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(on(&h), Some(w()));
}

#[tokio::test]
async fn a_person_is_400_not_an_agent_nobody_is_404_and_an_excluded_agent_is_409() {
    let h = harness(crew(None, false));
    refused(
        &h,
        the_owner(),
        "alice",
        Some(&x()),
        400,
        Some("not-an-agent"),
    )
    .await;
    refused(&h, the_owner(), "ghost", Some(&x()), 404, None).await;
    refused(&h, the_owner(), "gone", Some(&x()), 409, Some("excluded")).await;
}

#[tokio::test]
async fn an_agent_is_not_put_on_a_machine_her_subscription_does_not_belong_to() {
    let h = harness(crew(None, false));
    refused(&h, the_owner(), "far", Some(&x()), 409, Some("conflict")).await;
}

#[tokio::test]
async fn an_agent_on_a_revoked_machine_is_moved_at_once_to_another_and_the_subscription_does_not_change()
 {
    let h = harness(crew(Some(&z()), true));
    let subscription = h.record.lock().unwrap()["members"][3]["subscriptionId"].clone();
    let (status, told) = put(&h, the_owner(), "ada", Some(&y())).await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(machine_of(&h, "ada"), MachineOfMember::Machine(y()));
    assert_eq!(
        h.record.lock().unwrap()["members"][3]["subscriptionId"],
        subscription
    );
    // The owner of the revoked machine does not free it: only the owner of the project does (was: 200; changed by the owner's decision).
    let h = harness(crew(Some(&z()), true));
    refused(&h, alice(), "ada", None, 403, None).await;
    assert_eq!(on(&h), Some(z()));
}

#[tokio::test]
async fn a_repeat_changes_nothing_and_says_so() {
    let h = harness(crew(None, false));
    let (_, first) = put(&h, the_owner(), "ada", Some(&x())).await;
    assert_eq!(first["already"], false);
    let (status, again) = put(&h, the_owner(), "ada", Some(&x())).await;
    assert_eq!(status, 200);
    assert_eq!(
        again,
        json!({"memberId": "ada", "machineId": x(), "already": true})
    );
    assert_eq!(*h.writes.lock().unwrap(), 1, "no second write");
}

#[tokio::test]
async fn the_answer_is_checked_against_a_fresh_read_so_a_lost_race_is_not_told_as_done() {
    let h = harness(crew(None, false));
    // Somebody else's assignment of ada to y lands right after ours (to x) is written: the last one written is the record.
    let mut theirs = h.record.lock().unwrap().clone();
    theirs["members"][3]["machineId"] = json!(y());
    theirs["machines"].as_array_mut().unwrap().push(row(&y()));
    *h.after.lock().unwrap() = Some(theirs);
    let (status, told) = put(&h, the_owner(), "ada", Some(&x())).await;
    assert_eq!(status, 409, "{told}");
    assert_eq!(told["error"], "conflict");
    assert_eq!(on(&h), Some(y()), "the last written wins");
    // The same request again, with nobody in between, is done.
    let (status, told) = put(&h, the_owner(), "ada", Some(&x())).await;
    assert_eq!(status, 200, "{told}");
    assert_eq!(told["already"], false);
    assert_eq!(on(&h), Some(x()));
}

#[tokio::test]
async fn a_request_that_is_not_one_is_400_and_nothing_is_written() {
    let h = harness(crew(None, false));
    for body in [
        json!({"memberId": "ada", "machineId": x()}),
        json!({"memberId": "ada", "machineId": x(), "requestId": ""}),
        json!({"memberId": "", "machineId": x(), "requestId": "r1"}),
        json!({"memberId": "ada", "machineId": x(), "requestId": "r1", "extra": 1}),
        json!({"memberId": "ada", "machineId": 7, "requestId": "r1"}),
    ] {
        let (status, told) = send(&h, the_owner(), body.clone()).await;
        assert_eq!(status, 400, "{body}: {told}");
    }
    assert_eq!(*h.writes.lock().unwrap(), 0);
}

#[tokio::test]
async fn an_agent_without_a_subscription_is_409_for_a_machine_and_is_taken_off_the_machine_she_was_left_on_by_none()
 {
    let mut record = crew(None, false);
    record["members"][3]
        .as_object_mut()
        .unwrap()
        .remove("subscriptionId");
    let h = harness(record);
    refused(
        &h,
        the_owner(),
        "ada",
        Some(&x()),
        409,
        Some("no-subscription"),
    )
    .await;
    // No machine and nothing to take off: already, nothing written.
    let (status, told) = put(&h, the_owner(), "ada", None).await;
    assert_eq!(
        (status.as_u16(), &told["already"]),
        (200, &json!(true)),
        "{told}"
    );
    assert_eq!(*h.writes.lock().unwrap(), 0);
    // Left on a machine of the fleet with no subscription: the owner brings her back to the server (decision of Liza).
    let mut left = without_a_subscription();
    left["members"][3]["machineId"] = json!(x());
    let h = harness(left);
    assert_eq!(on(&h), Some(x()));
    let (status, told) = put(&h, the_owner(), "ada", None).await;
    assert_eq!(
        (status.as_u16(), &told["already"]),
        (200, &json!(false)),
        "{told}"
    );
    assert_eq!(on(&h), None);
    assert!(
        h.record.lock().unwrap()["members"][3]
            .get("machineId")
            .is_none()
    );
    assert!(
        h.record.lock().unwrap()["members"][3]
            .get("subscriptionId")
            .is_none()
    );
    assert_eq!(*h.writes.lock().unwrap(), 1);
    // Still a machine for her is refused, and the owner of her machine may do nothing: on a harness of its own (the write above is not this one's).
    let h = harness(without_a_subscription());
    refused(
        &h,
        the_owner(),
        "ada",
        Some(&y()),
        409,
        Some("no-subscription"),
    )
    .await;
}

fn without_a_subscription() -> Value {
    let mut record = crew(None, true);
    record["members"][3]
        .as_object_mut()
        .unwrap()
        .remove("subscriptionId");
    record
}

#[tokio::test]
async fn an_agent_without_a_subscription_is_not_put_on_a_machine_and_the_owner_of_her_machine_has_no_say()
 {
    let mut left = without_a_subscription();
    left["members"][3]["machineId"] = json!(x());
    let h = harness(left);
    refused(
        &h,
        the_owner(),
        "ada",
        Some(&y()),
        409,
        Some("no-subscription"),
    )
    .await;
    refused(&h, alice(), "ada", None, 403, None).await;
}
