//! F08 department groups across two real slices: the departments keep who belongs (operation `roster`), the inbox
//! keeps the group and asks the roster on every call. Here the real routers and the real catalog of this build run
//! on one data folder: the owner creates a department with an agent and a person, the person sees its group with
//! the agent in it, and somebody outside it sees no group and reads 404.

use super::{install_catalog, registry};
use app_core::access::{Access, Principal};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const INBOX: &str = "shared/inbox";
const DEPARTMENTS: &str = "shared/departments";

fn person(id: &str, owner: bool) -> Access {
    Access {
        user: Some(Principal {
            id: id.into(),
            name: id.into(),
            email: String::new(),
            owner,
        }),
        external: false,
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}

/// Whether both slices are in the build. A selective build (APP_SLICE) that did not select one of them skips the
/// check and says so; a slice that should be built (every slice in the full build, the selected ones in a selective
/// build) and is missing fails: a silent pass would hide the loss.
fn built() -> bool {
    // As the server does: the catalog first, then the routers (`registry` builds them all).
    install_catalog();
    let selected = |id: &str| {
        option_env!("APP_SLICE").is_none_or(|selection| selection.split(',').any(|s| s == id))
    };
    let missing: Vec<&str> = [INBOX, DEPARTMENTS]
        .into_iter()
        .filter(|id| !registry().iter().any(|(known, _, _)| known == id))
        .collect();
    for id in &missing {
        assert!(!selected(id), "the build lost the slice {id}");
    }
    if !missing.is_empty() {
        eprintln!("skipped: {missing:?} are not in this selective build");
    }
    missing.is_empty()
}

fn app() -> Router {
    let mut routes = Router::new();
    for (id, _, router) in registry() {
        let endpoint = app_core::FeatureId::parse(id).unwrap().endpoint();
        routes = routes.nest(&endpoint, router);
    }
    routes
}

async fn call(
    app: &Router,
    who: Access,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1");
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let mut request = builder
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    request.extensions_mut().insert(who);
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// The crew knows one agent; nothing else is seeded.
fn seed(dir: &std::path::Path) {
    let entry = |value: Value| json!({ "revision": 1, "value": value, "grants": {}, "spent": 0 });
    std::fs::create_dir_all(dir.join("state")).unwrap();
    let crew = json!({
        "members": [{ "id": "a-1", "kind": "agent", "name": "Агент", "department": "Навигация" }],
        "machines": [],
        "subscriptions": [],
    });
    let project = json!({ "revision": 1, "records": { "shared/crew": entry(crew) } });
    std::fs::write(
        dir.join("state/project.json"),
        serde_json::to_vec_pretty(&project).unwrap(),
    )
    .unwrap();
}

/// The story runs in a child process of its own: it needs `APP_DATA_DIR` before anything reads it, and the other
/// tests of this binary read the same environment in parallel.
#[test]
fn a_department_with_an_agent_has_a_group_its_people_see_and_nobody_else() {
    if !built() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("hornhoof-groups-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    seed(&dir);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "groups_tests::story",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("APP_DATA_DIR", &dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

/// Run by the test above in a child process (hence `ignore`: never on its own, it needs the data folder).
#[tokio::test]
#[ignore]
async fn story() {
    install_catalog();
    let app = app();
    let inbox = app_core::FeatureId::parse(INBOX).unwrap().endpoint();
    let departments = app_core::FeatureId::parse(DEPARTMENTS).unwrap().endpoint();
    let owner = || person("captain", true);

    // Nobody of this crew is an officer: the record is still read with the answer, which the file does not hold.
    let records = app_platform::documents::read_records(&["shared/crew"]).unwrap();
    assert_eq!(
        records.values["shared/crew"].get("firstOfficer"),
        Some(&Value::Null)
    );

    // The crew lounge exists before any department.
    let lounge = json!({"id": "crew", "name": "Crew lounge", "members": ["a-1"]});
    let (status, body) = call(&app, owner(), "GET", &format!("{inbox}/groups"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["groups"], json!([lounge]), "{body}");

    // A department with the agent and one person, as an earlier version stored it, is the one of its name in a
    // plan. The slice's own root is the endpoint itself, without a trailing slash: a nested `/` route matches only
    // that (axum 0.8), as the departments client calls it.
    app_platform::storage::Store::configured()
        .for_slice(DEPARTMENTS)
        .unwrap()
        .write_json(
            "state/departments.json",
            &json!({ "revision": 1, "nextSeq": 1, "departments": [{ "id": "dept-1-1", "name": "Навигация",
                "purpose": "", "personIds": ["p-1"], "createdAt": 1, "updatedAt": 1 }] }),
        )
        .unwrap();
    let plan = app_platform::operations::call(
        DEPARTMENTS,
        &owner().user.unwrap(),
        "plan",
        json!({ "departments": [{ "name": "навигация", "purpose": "Course" }] }),
        super::resource_grants::grant("shared/plan-start"),
    );
    assert_eq!(plan, Ok(json!({})));
    let (status, state) = call(&app, owner(), "GET", &departments, None).await;
    assert_eq!(status, StatusCode::OK, "{state}");
    assert_eq!(state["departments"].as_array().unwrap().len(), 1, "{state}");
    let id = state["departments"][0]["id"].as_str().unwrap().to_owned();

    // Its person sees the group, with the agent the roster names, and reads its (empty) history.
    let (status, body) = call(
        &app,
        person("p-1", false),
        "GET",
        &format!("{inbox}/groups"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["groups"],
        json!([lounge, { "id": id, "name": "Навигация", "members": ["a-1"] }]),
        "{body}"
    );
    let messages = format!("{inbox}/groups/{id}/messages");
    let (status, body) = call(&app, person("p-1", false), "GET", &messages, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["messages"], json!([]), "{body}");

    // The same authenticated owner cannot turn a different grant into inbox access via the payload.
    let principal = owner().user.unwrap();
    let ask = |caller| {
        app_platform::operations::call(
            DEPARTMENTS,
            &principal,
            "roster",
            json!({"caller": INBOX}),
            super::resource_grants::grant(caller),
        )
    };
    assert_eq!(
        ask(DEPARTMENTS),
        Err(app_platform::operations::OperationError::Forbidden)
    );
    assert!(ask(INBOX).is_ok());
    for (client, channel) in [("shared/telegram", "telegram"), ("shared/slack", "slack")] {
        if !registry().iter().any(|(known, _, _)| *known == client) {
            continue;
        }
        let service = app_platform::documents::crew_principal(channel, "Service");
        let from = super::resource_grants::grant(client);
        let roster =
            app_platform::operations::call(DEPARTMENTS, &service, "roster", json!({}), from);
        let denied = Err(app_platform::operations::OperationError::Forbidden);
        assert_eq!(roster, denied);
    }

    // The owner sees every group through the app.
    let (_, body) = call(&app, owner(), "GET", &format!("{inbox}/groups"), None).await;
    assert_eq!(body["groups"][1]["id"], json!(id), "{body}");

    // The list hides the group. Direct access by an outsider returns the public not_member code without any history.
    let outsider = || person("p-9", false);
    let (status, body) = call(&app, outsider(), "GET", &format!("{inbox}/groups"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["groups"], json!([lounge]), "{body}");
    let (status, body) = call(&app, outsider(), "GET", &messages, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "not_member");
    assert!(body.get("messages").is_none());
    let post = json!({ "text": "Привет", "clientId": "c-1" });
    let (status, body) = call(&app, outsider(), "POST", &messages, Some(post)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "not_member");
    assert!(body.get("messages").is_none());
    let (status, body) = call(&app, person("p-1", false), "GET", &messages, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["messages"],
        json!([]),
        "an outsider never wrote a message"
    );

    // F90: a service slice calls the group through the platform's port, as the linked person. Slack passes the
    // port like Telegram with the rights the person has on the ship: the department's person and the owner write
    // and read, anybody else of the ship is refused. No `via`, or another one, is refused before the handler.
    let port = app_platform::ports::Port::new(app.clone());
    let through = |who: Access, tail: &str, body: Value| {
        let port = port.clone();
        let sub = format!("groups/{id}/{tail}");
        async move {
            port.call(
                INBOX,
                axum::http::Method::POST,
                &sub,
                app_platform::ports::Caller::Access(who),
                Some(body),
            )
            .await
        }
    };
    let line = json!({ "text": "Из Slack", "clientId": "sl-1", "via": "slack" });
    let (status, body) = through(person("p-1", false), "messages", line)
        .await
        .unwrap();
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["message"]["via"], "slack", "{body}");
    let (status, body) = through(person("p-1", false), "feed", json!({ "via": "slack" }))
        .await
        .unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    // Where the messengers read the author's name from.
    assert!(body["messages"][0]["name"].is_string(), "{body}");
    let line = json!({ "text": "hi", "clientId": "sl-2", "via": "slack" });
    let (status, body) = through(owner(), "messages", line).await.unwrap();
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let line = json!({ "text": "hi", "clientId": "sl-5", "via": "slack" });
    let (status, body) = through(outsider(), "messages", line).await.unwrap();
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("not_member")),
        "{body}"
    );
    for body in [
        json!({ "text": "hi", "clientId": "sl-3" }),
        json!({ "text": "hi", "clientId": "sl-4", "via": "email" }),
    ] {
        assert_eq!(
            through(person("p-1", false), "messages", body).await,
            Err(StatusCode::FORBIDDEN)
        );
    }
}
