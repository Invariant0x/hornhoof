//! Who may decide on the canon, through the real doors: the application as `main` builds it (the generated routes,
//! the session guard of each listener, the real login of the membership slice) on one project folder and one system
//! folder. Nothing here builds an `Access` by hand. One process, one story: the steps share the folders.
//!
//! The paths that reach an API without a browser session of a person: a request of the crew or an agent (the bridge
//! header, a delegated internal request, the access the work dispatch gives its own internal requests), a machine
//! (the signed inbound route and its header) and a person through the external listener. None of them decides.

use super::{Gate, Publication, Sessions, app, install_catalog, secured};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use serde_json::{Value, json};
use std::path::PathBuf;
use tower::ServiceExt;

const LOCAL: &str = "127.0.0.1:3000";
const PUBLIC: &str = "app.example.test";
const SLICE: &str = "/api/shared/canon-approval";

/// A folder that goes away with its owner.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn has(id: &str) -> bool {
    super::registry().iter().any(|(known, _, _)| *known == id)
}

/// The scenario runs in a child process of its own: it needs `APP_DATA_DIR` and `APP_SYSTEM_DIR` before anything reads
/// them, and the other tests of this binary read the same environment in parallel.
#[test]
fn only_the_bound_owner_of_the_system_decides_through_the_real_doors() {
    match option_env!("APP_SLICE") {
        None => {
            assert!(
                has("shared/membership"),
                "the full build lost shared/membership"
            );
            assert!(
                has("shared/canon-approval"),
                "the full build lost shared/canon-approval"
            );
        }
        Some(selection) => {
            let mut expected = selection
                .split(',')
                .filter(|id| !id.is_empty())
                .collect::<Vec<_>>();
            expected.sort();
            expected.dedup();
            for id in expected {
                assert!(has(id), "APP_SLICE requested missing slice {id}");
            }
        }
    }
    let base =
        Scratch(std::env::temp_dir().join(format!("canon-approval-doors-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&base.0);
    let (data, system) = (base.0.join("project"), base.0.join("system"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&system).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "approval_tests::scenario",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("APP_DATA_DIR", &data)
        .env("APP_SYSTEM_DIR", &system)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

struct Reply {
    status: StatusCode,
    body: Value,
    cookie: Option<String>,
}

async fn send(
    app: &Router,
    remote: bool,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<Value>,
    extra: &[(&str, &str)],
) -> Reply {
    let (host, origin) = if remote {
        (PUBLIC, format!("https://{PUBLIC}"))
    } else {
        (LOCAL, format!("http://{LOCAL}"))
    };
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, host);
    if method != "GET" {
        builder = builder
            .header(header::ORIGIN, origin)
            .header("x-hornhoof", "bridge")
            .header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    for (name, value) in extra {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 4 << 20).await.unwrap();
    Reply {
        status: parts.status,
        cookie: set_cookie(&parts.headers),
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

fn set_cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::SET_COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .next()
        .map(str::to_owned)
}

fn code(reply: &Reply) -> &str {
    reply.body["code"].as_str().unwrap_or("")
}

fn approve_body(release: &str) -> Value {
    json!({ "release_id": release, "sha256": "0".repeat(64), "expected_active": null, "confirm": release })
}

async fn assert_negative_doors(
    router: &Router,
    local: &Router,
    public: &Router,
    delegated_id: &str,
) {
    // The crew or an agent: the paths an agent takes into the API give no session of a person.
    for (what, method, cookie, extra) in [
        ("the bridge header, no session", "POST", None, vec![]),
        (
            "the header of the machine route, no session",
            "POST",
            None,
            vec![("x-hornhoof", "machine/1")],
        ),
        (
            "a delegated agent request, no session",
            "GET",
            None,
            vec![("x-hornhoof", "bridge")],
        ),
        (
            "a cookie that names no session",
            "POST",
            Some("hh_local_3000=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            vec![],
        ),
    ] {
        let path = if method == "GET" {
            SLICE.to_owned()
        } else {
            format!("{SLICE}/approve")
        };
        let reply = send(
            local,
            false,
            method,
            &path,
            cookie,
            (method != "GET").then(|| approve_body("1.0-aaaaaaaaaaaa")),
            &extra,
        )
        .await;
        assert!(
            matches!(
                reply.status,
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
            ) && reply.body.get("candidates").is_none()
                && reply.body.get("approval").is_none(),
            "{what}: {} {}",
            reply.status,
            reply.body
        );
    }
    // What the work dispatch and the ports hand to the router from inside (no guard in front): the local owner of the
    // dispatch, an access of the owner flag with an id that is bound to nothing, and a request marked delegated.
    for (what, delegated, access) in [
        (
            "the access of the work dispatch",
            false,
            Some(("local-owner", true)),
        ),
        (
            "an owner flag that is not the binding",
            false,
            Some(("captain", true)),
        ),
        (
            "delegated, with the bound id",
            true,
            Some((delegated_id, false)),
        ),
        ("delegated, no access", true, None),
    ] {
        let mut request = Request::builder()
            .method("POST")
            .uri(format!("{SLICE}/approve"))
            .header(header::HOST, "127.0.0.1")
            .header("x-hornhoof", "bridge")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(approve_body("1.0-aaaaaaaaaaaa").to_string()))
            .unwrap();
        if let Some((id, owner)) = access {
            request.extensions_mut().insert(app_core::access::Access {
                user: Some(app_core::access::Principal {
                    id: id.into(),
                    name: id.into(),
                    email: String::new(),
                    owner,
                }),
                external: false,
                begin: std::sync::Arc::new(|_| None),
                end: std::sync::Arc::new(String::new),
            });
        }
        if delegated {
            request.extensions_mut().insert(app_core::access::Delegated);
        }
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        assert_eq!(status, StatusCode::FORBIDDEN, "{what}: {body}");
        assert!(
            matches!(
                body["code"].as_str(),
                Some("not_interactive" | "not_system_owner")
            ),
            "{what}: refused for another reason than the proof of the person: {body}"
        );
        assert!(
            body.get("candidates").is_none() && body.get("approval").is_none(),
            "{what}: {body}"
        );
    }

    // The machine: its one route accepts a signed inbound request and no other path; a machine header does not open
    // the canon either.
    let machine = send(
        public,
        true,
        "POST",
        &format!("{SLICE}/approve"),
        None,
        Some(approve_body("1.0-aaaaaaaaaaaa")),
        &[("x-hornhoof", "machine/1")],
    )
    .await;
    assert!(
        matches!(
            machine.status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ),
        "{} {}",
        machine.status,
        machine.body
    );
}

#[tokio::test]
#[ignore]
async fn scenario() {
    let system_dir = PathBuf::from(std::env::var("APP_SYSTEM_DIR").unwrap());
    let data_dir = PathBuf::from(std::env::var("APP_DATA_DIR").unwrap());
    let selective = option_env!("APP_SLICE").is_some();
    // The listeners of `main`: one table of sessions, the local guard, the same guard with a published address, the
    // external guard.
    let sessions = Sessions::default();
    let published = Publication::new(0, Some(format!("https://{PUBLIC}")));
    install_catalog();
    let router = app();
    let local = secured(
        router.clone(),
        Gate {
            external: false,
            publication: Publication::new(0, None),
            sessions: sessions.clone(),
        },
    );
    let local_published = secured(
        router.clone(),
        Gate {
            external: false,
            publication: published.clone(),
            sessions: sessions.clone(),
        },
    );
    let public = secured(
        router.clone(),
        Gate {
            external: true,
            publication: published,
            sessions,
        },
    );

    if !has("shared/canon-approval") {
        assert!(selective, "the full build lost shared/canon-approval");
        for (label, listener, remote) in [("local", &local, false), ("public", &public, true)] {
            for (method, path) in [
                ("GET", SLICE.to_owned()),
                ("POST", format!("{SLICE}/approve")),
            ] {
                for (what, cookie, extra) in [
                    ("anonymous", None, vec![]),
                    ("machine header", None, vec![("x-hornhoof", "machine/1")]),
                    (
                        "bogus cookie",
                        Some("hh_local_3000=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
                        vec![],
                    ),
                ] {
                    let reply = send(
                        listener,
                        remote,
                        method,
                        &path,
                        cookie,
                        (method != "GET").then(|| approve_body("1.0-aaaaaaaaaaaa")),
                        &extra,
                    )
                    .await;
                    assert!(
                        matches!(
                            reply.status,
                            StatusCode::UNAUTHORIZED
                                | StatusCode::FORBIDDEN
                                | StatusCode::NOT_FOUND
                        ) && reply.body.get("candidates").is_none()
                            && reply.body.get("approval").is_none(),
                        "{label} {method} {path} ({what}): {} {}",
                        reply.status,
                        reply.body
                    );
                }
            }
        }
        assert!(!system_dir.join("canon/active.json").exists());
        assert!(!system_dir.join("canon/approvals").exists());
        return;
    }

    if !has("shared/membership") {
        assert!(selective, "the full build lost shared/membership");
        assert_negative_doors(&router, &local, &public, "captain").await;
        let reply = send(&public, true, "GET", SLICE, None, None, &[]).await;
        assert_eq!(
            (reply.status, reply.body["error"].as_str()),
            (StatusCode::FORBIDDEN, Some("Доступ закрыт")),
            "{}",
            reply.body
        );
        assert!(reply.body.get("candidates").is_none(), "{}", reply.body);
        let reply = send(
            &public,
            true,
            "POST",
            &format!("{SLICE}/approve"),
            None,
            Some(approve_body("1.0-aaaaaaaaaaaa")),
            &[],
        )
        .await;
        assert_eq!(
            (reply.status, reply.body["error"].as_str()),
            (StatusCode::FORBIDDEN, Some("Доступ закрыт")),
            "{}",
            reply.body
        );
        assert!(!system_dir.join("canon/active.json").exists());
        assert!(!system_dir.join("canon/approvals").exists());
        return;
    }

    // The captain sets the project up and invites two members; both come in through the real acceptance.
    let setup = send(
        &local,
        false,
        "POST",
        "/api/shared/membership/setup",
        None,
        Some(json!({ "email": "cap@example.test", "name": "Captain" })),
        &[],
    )
    .await;
    assert_eq!(setup.status, StatusCode::OK, "{}", setup.body);
    let captain = setup.cookie.unwrap();
    let mut members = Vec::new();
    for (email, name) in [("bob@example.test", "Bob"), ("eve@example.test", "Eve")] {
        let invited = send(
            &local,
            false,
            "POST",
            "/api/shared/membership/invitations",
            Some(&captain),
            Some(json!({ "email": email })),
            &[],
        )
        .await;
        assert_eq!(invited.status, StatusCode::OK, "{}", invited.body);
        let token = invited.body["token"].as_str().unwrap().to_owned();
        let joined = send(
            &local,
            false,
            "POST",
            "/api/shared/membership/accept",
            None,
            Some(json!({ "email": email, "name": name, "token": token })),
            &[],
        )
        .await;
        assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
        members.push((
            joined.cookie.unwrap(),
            joined.body["user"]["id"].as_str().unwrap().to_owned(),
        ));
    }
    let ((bob, bob_id), (eve, _)) = (members[0].clone(), members[1].clone());
    // Bob again, now through the published address: an external session of the same person.
    let again = send(
        &local_published,
        false,
        "POST",
        "/api/shared/membership/invitations",
        Some(&captain),
        Some(json!({ "email": "bob@example.test" })),
        &[],
    )
    .await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    let entered = send(
        &public,
        true,
        "POST",
        "/api/shared/membership/redeem",
        None,
        Some(json!({ "token": again.body["token"] })),
        &[],
    )
    .await;
    assert_eq!(entered.status, StatusCode::OK, "{}", entered.body);
    let bob_external = entered.cookie.unwrap();

    // Nobody is bound yet: nobody decides, not even the captain.
    for cookie in [&captain, &bob] {
        let reply = send(&local, false, "GET", SLICE, Some(cookie), None, &[]).await;
        assert_eq!(
            (reply.status, code(&reply)),
            (StatusCode::FORBIDDEN, "not_system_owner"),
            "{}",
            reply.body
        );
    }

    // The operator binds Bob on the machine, by the command, typing the identifier.
    let accounts = app_platform::catalog::get()
        .session_users(&app_platform::storage::Store::new(
            data_dir.clone(),
            1 << 20,
        ))
        .unwrap();
    let mut shown = Vec::new();
    super::system_owner::run(
        &["bind".into(), "--principal".into(), bob_id.clone()],
        &accounts,
        app_platform::system::System::configured().unwrap(),
        1,
        &mut format!("{bob_id}\n").as_bytes(),
        &mut shown,
    )
    .unwrap();
    assert!(system_dir.join("owner.json").is_file());

    // Passes: the bound owner, signed in locally.
    let reply = send(&local, false, "GET", SLICE, Some(&bob), None, &[]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["principal_id"], json!(bob_id));
    let unknown = send(
        &local,
        false,
        "POST",
        &format!("{SLICE}/approve"),
        Some(&bob),
        Some(approve_body("1.0-aaaaaaaaaaaa")),
        &[],
    )
    .await;
    assert_eq!(
        (unknown.status, code(&unknown)),
        (StatusCode::NOT_FOUND, "unknown_release"),
        "past the proofs, the request is read"
    );

    // `not_system_owner`: the captain and another member, signed in, not bound.
    for cookie in [&captain, &eve] {
        let reply = send(&local, false, "GET", SLICE, Some(cookie), None, &[]).await;
        assert_eq!(
            (reply.status, code(&reply)),
            (StatusCode::FORBIDDEN, "not_system_owner"),
            "{}",
            reply.body
        );
        assert!(reply.body.get("candidates").is_none(), "{}", reply.body);
        let reply = send(
            &local,
            false,
            "POST",
            &format!("{SLICE}/approve"),
            Some(cookie),
            Some(approve_body("1.0-aaaaaaaaaaaa")),
            &[],
        )
        .await;
        assert_eq!(
            (reply.status, code(&reply)),
            (StatusCode::FORBIDDEN, "not_system_owner"),
            "{}",
            reply.body
        );
    }

    assert_negative_doors(&router, &local, &public, &bob_id).await;

    // The bound owner through the external listener: the slice is not served there (and its own proof refuses an
    // external session as well: the slice tests).
    let reply = send(&public, true, "GET", SLICE, Some(&bob_external), None, &[]).await;
    // The slice declares itself closed on the published address: the guard of the listener refuses before the slice.
    assert_eq!(
        (reply.status, reply.body["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("Доступ закрыт")),
        "{}",
        reply.body
    );
    assert!(reply.body.get("candidates").is_none(), "{}", reply.body);
    let reply = send(
        &public,
        true,
        "POST",
        &format!("{SLICE}/approve"),
        Some(&bob_external),
        Some(approve_body("1.0-aaaaaaaaaaaa")),
        &[],
    )
    .await;
    // The slice declares itself closed on the published address: the guard of the listener refuses before the slice.
    assert_eq!(
        (reply.status, reply.body["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("Доступ закрыт")),
        "{}",
        reply.body
    );
    assert!(!system_dir.join("canon/active.json").exists());
    assert!(!system_dir.join("canon/approvals").exists());
}
