use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Request},
};
use serde_json::Value;
use tower::ServiceExt;

fn access(user: Option<Principal>, external: bool) -> Access {
    Access {
        user,
        external,
        begin: Arc::new(|principal| Some(format!("fixture={}; HttpOnly", principal.id))),
        end: Arc::new(|| "fixture=; Max-Age=0; HttpOnly".to_owned()),
    }
}

async fn call(
    app: &Router,
    user: &Access,
    path: &str,
    payload: Option<Value>,
) -> (StatusCode, Value, HeaderMap) {
    let host = if user.external {
        "team.example.test"
    } else {
        "localhost:5454"
    };
    let origin = if user.external {
        "https://team.example.test"
    } else {
        "http://localhost:5454"
    };
    let req = match payload {
        Some(data) => Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::HOST, host)
            .header(header::ORIGIN, origin)
            .body(Body::from(data.to_string())),
        None => Request::get(path)
            .header(header::HOST, host)
            .body(Body::empty()),
    }
    .unwrap();
    let response = app
        .clone()
        .layer(Extension(user.clone()))
        .oneshot(req)
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let data = to_bytes(body, 16_384).await.unwrap();
    assert_eq!(parts.headers[header::CACHE_CONTROL], "no-store");
    let value = if data.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&data).unwrap()
    };
    (parts.status, value, parts.headers)
}

fn principal(session: &Value) -> Principal {
    let user = &session["user"];
    Principal {
        id: user["id"].as_str().unwrap().to_owned(),
        name: user["name"].as_str().unwrap().to_owned(),
        email: user["email"].as_str().unwrap().to_owned(),
        owner: user["owner"].as_bool().unwrap(),
    }
}

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
                "hh-membership-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            )))
    }
    fn store(&self) -> SliceStore {
        Store::new(self.0.clone(), 1024 * 1024)
            .for_slice(SLICE_ID)
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn emulated(f: &Fixture) -> (Router, std::sync::mpsc::Receiver<mail::Message>) {
    let (send, receive) = std::sync::mpsc::channel();
    let app = routes(f.store(), Some(Arc::new(move |m| send.send(m).unwrap())));
    (app, receive)
}
fn owner() -> Value {
    json!({"name":" Mira ","email":"MIRA@example.test"})
}

#[tokio::test]
async fn setup_join_reissue_and_revoke() {
    let f = Fixture::new();
    let publication = Publication::new(5454, None);
    publication.set(Some("https://team.example.test".to_owned()));
    let app = routes(f.store(), None).layer(Extension(publication.clone()));
    let local = access(None, false);
    let guest = access(None, true);
    assert_eq!(
        call(&app, &guest, "/", None).await.1,
        json!({"setup":true,"members":[],"user":null,"external":true,"mailReady":false})
    );
    assert_eq!(call(&app, &guest, "/setup", Some(owner())).await.0, 403);
    let (code, first, headers) = call(&app, &local, "/setup", Some(owner())).await;
    assert_eq!(code, 200);
    assert_eq!(
        first["user"],
        json!({"id":"captain","email":"mira@example.test","name":"Mira","owner":true})
    );
    assert_eq!(headers[header::SET_COOKIE], "fixture=captain; HttpOnly");
    assert_eq!(call(&app, &local, "/setup", Some(owner())).await.0, 409);
    let captain = access(Some(principal(&first)), false);
    let issue = || {
        call(
            &app,
            &captain,
            "/invitations",
            Some(json!({"email":"leo@example.test"})),
        )
    };
    let revoke = |issued: &Value| {
        call(
            &app,
            &captain,
            "/revoke",
            Some(json!({"id":issued["invitation"]["id"]})),
        )
    };
    let first = issue().await.1;
    assert_eq!(first["login"], false);
    assert_eq!(issue().await.0, 409);
    assert_eq!(
        call(&app, &captain, "/invitations", None).await.1,
        json!([first["invitation"]])
    );
    assert_eq!(revoke(&first).await.0, 204);
    let mut registration = json!({"email":"leo@example.test","name":"Leo","token":first["token"]});
    assert_eq!(
        call(&app, &guest, "/accept", Some(registration.clone()))
            .await
            .0,
        403
    );
    let invite = issue().await.1;
    registration["token"] = invite["token"].clone();
    let mut wrong = registration.clone();
    wrong["email"] = json!("different@example.test");
    assert_eq!(call(&app, &guest, "/accept", Some(wrong)).await.0, 403);
    assert_eq!(
        call(&app, &local, "/accept", Some(registration.clone()))
            .await
            .0,
        403
    );
    let (a, b) = tokio::join!(
        call(&app, &guest, "/accept", Some(registration.clone())),
        call(&app, &guest, "/accept", Some(registration.clone()))
    );
    let (joined, replay) = if a.0 == 200 { (a, b) } else { (b, a) };
    assert_eq!(joined.0, 200);
    assert_eq!(replay.0, 403);
    assert_eq!(joined.1["members"].as_array().unwrap().len(), 2);
    assert_eq!(joined.1["user"]["owner"], false);
    let member = access(Some(principal(&joined.1)), true);
    assert_eq!(call(&app, &member, "/invitations", None).await.0, 403);
    assert_eq!(
        call(
            &app,
            &captain,
            "/invitations",
            Some(json!({"email":"mira@example.test"}))
        )
        .await
        .0,
        403
    );
    let issued = issue().await.1;
    assert_eq!(issued["login"], true);
    assert_eq!(revoke(&issued).await.0, 204);
    let redeem = |link: &Value| {
        call(
            &app,
            &guest,
            "/redeem",
            Some(json!({"token":link["token"]})),
        )
    };
    assert_eq!(redeem(&issued).await.0, 403);
    let stale = issue().await.1;
    publication.set(Some("https://team.example.test".into()));
    assert_eq!(redeem(&stale).await.0, 403);
    let live = issue().await.1;
    assert_eq!(redeem(&live).await.1["user"], joined.1["user"]);
    assert_eq!(redeem(&live).await.0, 403);
    assert_eq!(
        call(
            &app,
            &captain,
            "/profile",
            Some(json!({"email":"leo@example.test","name":"Mira"}))
        )
        .await
        .0,
        409
    );
    let (code, _, headers) = call(&app, &member, "/logout", Some(json!({}))).await;
    assert_eq!(code, 204);
    assert_eq!(headers[header::SET_COOKIE], "fixture=; Max-Age=0; HttpOnly");
}
#[tokio::test]
async fn email_does_not_disclose_accounts_or_return_tokens() {
    let f = Fixture::new();
    let (app, mail) = emulated(&f);
    let local = access(None, false);
    let data = call(&app, &local, "/setup", Some(owner())).await.1;
    assert_eq!(data["mailReady"], true);
    let login = |email: &str| {
        call(
            &app,
            &local,
            "/login",
            Some(json!({"email":email,"language":"pt-BR"})),
        )
    };
    let response = login("mira@example.test").await;
    assert_eq!(response.0, 202);
    assert_eq!(response.1, json!({"accepted":true}));
    assert!(response.2.get(header::SET_COOKIE).is_none());
    assert_eq!(login("missing@example.test").await.1, response.1);
    assert_eq!(login("mira@example.test").await.1, response.1);
    let letter = mail.try_recv().unwrap();
    assert!(mail.try_recv().is_err());
    assert_eq!(letter.subject, "Entrar no Hornhoof");
    assert_eq!(letter.to, "mira@example.test");
    let token = letter
        .text
        .split_once("http://localhost:5454/#login=")
        .unwrap()
        .1;
    assert_eq!(token.len(), 43);
    assert!(
        !std::fs::read_to_string(f.0.join(DOCUMENT))
            .unwrap()
            .contains(token)
    );
    let payload = json!({"token":token});
    let (a, b) = tokio::join!(
        call(&app, &local, "/redeem", Some(payload.clone())),
        call(&app, &local, "/redeem", Some(payload))
    );
    let (ok, denied) = if a.0 == 200 { (a, b) } else { (b, a) };
    assert_eq!(ok.1["user"], data["user"]);
    assert_eq!(denied.0, 403);
    assert!(denied.2.get(header::SET_COOKIE).is_none());
    assert_eq!(
        call(
            &app,
            &local,
            "/login",
            Some(json!({"email":"mira@example.test","origin":"https://foreign.example.test"}))
        )
        .await
        .0,
        422
    );
}
#[tokio::test]
async fn legacy_account_and_operator_link_survive_upgrade_but_old_logins_expire_on_edit() {
    let f = Fixture::new();
    let store = f.store();
    let (app, mail) = emulated(&f);
    let local = access(None, false);
    let operator = app_platform::owner_link::issue(store.as_store()).unwrap();
    let claim = |token: &str| call(&app, &local, "/redeem", Some(json!({"token":token})));
    assert_eq!(claim(&operator).await.0, 403);
    store.write_json(DOCUMENT,&json!({"accounts":[{"id":"captain","name":"Original","email":"first@example.test","password_hash":"legacy-fixture"}],"invitations":[]})).unwrap();
    let guest = access(None, true);
    let remote = app.clone().layer(Extension(Publication::new(
        5454,
        Some("https://team.example.test".into()),
    )));
    assert_eq!(
        call(&remote, &guest, "/redeem", Some(json!({"token":operator})))
            .await
            .0,
        403
    );
    let first = claim(&operator).await.1;
    assert_eq!(first["user"]["email"], "first@example.test");
    assert!(!first.to_string().contains("legacy-fixture"));
    assert_eq!(claim(&operator).await.0, 403);
    let previous = app_platform::owner_link::issue(store.as_store()).unwrap();
    call(
        &app,
        &local,
        "/login",
        Some(json!({"email":"first@example.test","language":"ru"})),
    )
    .await;
    let msg = mail.try_recv().unwrap();
    assert_eq!(msg.subject, "Вход в Hornhoof");
    let token = msg.text.split_once("#login=").unwrap().1;
    let captain = access(Some(principal(&first)), false);
    let online = access(Some(principal(&first)), true);
    assert_eq!(call(&app, &online, "/profile", Some(owner())).await.0, 403);
    let (status, current, headers) = call(&app, &captain, "/profile", Some(owner())).await;
    assert_eq!(status, 200);
    assert!(headers.contains_key(header::SET_COOKIE));
    assert_eq!(current["user"]["email"], "mira@example.test");
    assert!(
        !std::fs::read_to_string(f.0.join(DOCUMENT))
            .unwrap()
            .contains("password_hash")
    );
    let stale = call(&app, &captain, "/", None).await.1;
    assert!(stale["user"].is_null() && stale["members"] == json!([]));
    assert_eq!(claim(&previous).await.0, 403);
    assert_eq!(claim(token).await.0, 403);
}
#[test]
fn expiration_scope_and_input_validation() {
    let mut doc = Membership::default();
    let captain = doc
        .register("captain@example.test".into(), "Name".into(), None, 0)
        .unwrap();
    let scope = Scope {
        external: false,
        audience: "http://localhost:1111".into(),
    };
    let mut links = Links::default();
    let grant = links.issue(captain, scope.clone(), false, 100).unwrap();
    assert_eq!(grant.invitation.expires_at, 700);
    assert!(
        links
            .redeem(
                &doc,
                &grant.token,
                &Scope {
                    external: true,
                    ..scope.clone()
                },
                101
            )
            .is_none()
    );
    assert!(
        links
            .redeem(
                &doc,
                &grant.token,
                &Scope {
                    audience: "http://localhost:2222".into(),
                    ..scope.clone()
                },
                101
            )
            .is_none()
    );
    assert!(links.redeem(&doc, &grant.token, &scope, 700).is_none());
    let invite = doc.invite("other@example.test".into(), 100, None).unwrap();
    assert!(
        doc.eligible(
            "other@example.test",
            Some(&invite.token),
            invite.invitation.expires_at
        )
        .is_err()
    );
    let mut window = Window::default();
    for _ in 0..8 {
        window.admit("one").unwrap()
    }
    assert_eq!(window.admit("one").unwrap_err().0, 429);
    assert!(model::profile("  ").is_err() && model::profile("Жан").is_ok());
    assert!(model::email("a@-domain.test").is_err());
    assert_eq!(instance(Some("ship-2".into())), "ship-2");
    assert_eq!(instance(Some("unsafe extra".into())), "keel");
}
