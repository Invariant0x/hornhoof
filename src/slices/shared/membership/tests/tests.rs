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
        .layer(Extension(SignOut(Arc::new(|_| {}))))
        .layer(Extension(user.clone()))
        .oneshot(req)
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let data = to_bytes(body, 16_384).await.unwrap();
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
        // Tests run side by side and a Mac's clock moves in microseconds: the count keeps their folders apart.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        Self(std::env::temp_dir().join(format!(
            "hh-membership-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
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
        json!({"setup":true,"members":[],"user":null,"external":true,"mailReady":false,"closed":false})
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
    assert_eq!(first["invitation"]["login"], false);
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
    // Opened at another address than the public one: said so, and the link stays good.
    assert_eq!(
        call(&app, &local, "/accept", Some(registration.clone()))
            .await
            .0,
        421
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
    assert_eq!(issued["invitation"]["login"], true);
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
async fn an_invitation_outlives_a_restart_of_the_ship() {
    let f = Fixture::new();
    // Each run of the ship opens a new tunnel to the same address.
    let run = || {
        let publication = Publication::new(5454, None);
        publication.set(Some("https://team.example.test".to_owned()));
        routes(f.store(), None).layer(Extension(publication))
    };
    let app = run();
    let first = call(&app, &access(None, false), "/setup", Some(owner()))
        .await
        .1;
    let captain = access(Some(principal(&first)), false);
    let leo = json!({"email":"leo@example.test"});
    let issued = call(&app, &captain, "/invitations", Some(leo)).await.1;
    let token = issued["token"].as_str().unwrap();
    // Only the digest of the secret is kept.
    let kept = f.store().read_json::<Value>(DOCUMENT).unwrap().unwrap();
    assert!(!kept.to_string().contains(token));
    // A link made at this computer while the tunnel is not up yet leaves the public ones alone.
    let down = routes(f.store(), None).layer(Extension(Publication::new(5454, None)));
    let mia = json!({"email":"mia@example.test"});
    assert_eq!(
        call(&down, &captain, "/invitations", Some(mia)).await.0,
        200
    );
    let joined = json!({"email":"leo@example.test","name":"Leo","token":token});
    let guest = access(None, true);
    assert_eq!(call(&run(), &guest, "/accept", Some(joined)).await.0, 200);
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
    for viewer in [&online, &captain] {
        assert_eq!(call(&app, viewer, "/profile", Some(owner())).await.0, 409);
    }
    let unchanged = call(&app, &captain, "/", None).await.1;
    assert_eq!(unchanged["user"], first["user"]);
    let name = json!({"name":"Mira", "email":"first@example.test"});
    let (status, renamed, _) = call(&app, &captain, "/profile", Some(name)).await;
    assert_eq!(status, 200);
    assert_eq!(renamed["user"]["name"], "Mira");
    let captain = access(Some(principal(&renamed)), false);
    let (status, pending, _) = call(
        &app,
        &captain,
        "/email",
        Some(json!({"email":"MIRA@example.test","language":"ru"})),
    )
    .await;
    assert_eq!(status, 202);
    assert_eq!(pending, json!({"accepted":true}));
    let note = mail.try_recv().unwrap();
    assert_eq!(note.to, "mira@example.test");
    assert_eq!(note.subject, "Подтвердите новую почту в Hornhoof");
    let ticket = note.text.split_once("/#email=").unwrap().1;
    assert_eq!(
        call(&app, &captain, "/", None).await.1["user"],
        renamed["user"]
    );
    let (status, current, headers) =
        call(&app, &captain, "/redeem", Some(json!({"token":ticket}))).await;
    assert_eq!(status, 200);
    assert_eq!(claim(ticket).await.0, 403);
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
    let grant = links
        .issue(captain, scope.clone(), Purpose::Login, 100)
        .unwrap();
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
                101,
                None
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
                101,
                None
            )
            .is_none()
    );
    assert!(
        links
            .redeem(&doc, &grant.token, &scope, 700, None)
            .is_none()
    );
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

#[tokio::test]
async fn a_link_whose_answer_failed_is_good_for_another_try_and_then_spent() {
    let f = Fixture::new();
    let (app, outbox) = emulated(&f);
    let local = access(None, false);
    call(&app, &local, "/setup", Some(owner())).await;
    let asked = json!({"email":"mira@example.test","language":"en"});
    call(&app, &local, "/login", Some(asked)).await;
    let letter = outbox.try_recv().unwrap();
    let ticket = json!({"token": letter.text.split_once("#login=").unwrap().1});
    let broken = Access {
        begin: Arc::new(|_| None),
        ..access(None, false)
    };
    let redeem = |access| call(&app, access, "/redeem", Some(ticket.clone()));
    assert_eq!(redeem(&broken).await.0, 503);
    assert_eq!(redeem(&local).await.0, 200);
    assert_eq!(redeem(&local).await.0, 403);
}

#[tokio::test]
async fn a_strangers_junk_stops_no_sign_in_link_and_nothing_the_crew_does() {
    let f = Fixture::new();
    let (app, outbox) = emulated(&f);
    let app = app.layer(Extension(Publication::new(
        5454,
        Some("https://team.example.test".into()),
    )));
    let mut doc = Membership::default();
    let captain = doc
        .register("captain@example.test".into(), "Captain".into(), None, 1)
        .unwrap();
    let invite = doc.invite("member@example.test".into(), 2, None).unwrap();
    let member = doc
        .register(
            "member@example.test".into(),
            "Member".into(),
            Some(&invite.token),
            3,
        )
        .unwrap();
    f.store().write_json(DOCUMENT, &doc).unwrap();
    let captain = access(Some(captain), true);
    let member = access(Some(member), true);
    let guest = access(None, true);
    let asked = json!({"email":"member@example.test","language":"en"});
    call(&app, &guest, "/login", Some(asked)).await;
    let letter = outbox.try_recv().unwrap();
    let ticket = json!({"token": letter.text.split_once("#login=").unwrap().1});

    for n in 0..40 {
        let token = format!("{n:043}");
        let email = format!("stranger{n}@example.test");
        let junk = json!({ "token": token });
        call(&app, &guest, "/redeem", Some(junk)).await;
        let junk = json!({"email":email,"name":"Stranger","token":token});
        call(&app, &guest, "/accept", Some(junk)).await;
        let junk = json!({"email":email,"language":"en"});
        call(&app, &guest, "/login", Some(junk)).await;
    }

    assert_eq!(call(&app, &guest, "/redeem", Some(ticket)).await.0, 200);
    let invited = json!({"email":"leo@example.test"});
    let (status, issued, _) = call(&app, &captain, "/invitations", Some(invited)).await;
    assert_eq!(status, 200);
    let revoked = json!({"id":issued["invitation"]["id"]});
    assert_eq!(call(&app, &captain, "/revoke", Some(revoked)).await.0, 204);
    let change = json!({"email":"moved@example.test","language":"en"});
    assert_eq!(call(&app, &member, "/email", Some(change)).await.0, 202);
}

#[tokio::test]
async fn members_change_only_their_own_address_and_only_the_latest_link_works() {
    let f = Fixture::new();
    let (app, outbox) = emulated(&f);
    let app = app.layer(Extension(Publication::new(
        5454,
        Some("https://team.example.test".into()),
    )));
    let mut doc = Membership::default();
    let captain = doc
        .register("captain@example.test".into(), "Captain".into(), None, 1)
        .unwrap();
    let invite = doc.invite("member@example.test".into(), 2, None).unwrap();
    let member = doc
        .register(
            "member@example.test".into(),
            "Member".into(),
            Some(&invite.token),
            3,
        )
        .unwrap();
    f.store().write_json(DOCUMENT, &doc).unwrap();
    let captain = access(Some(captain), true);
    let user = access(Some(member.clone()), true);
    let guest = access(None, true);
    let change = |email: &str| Some(json!({"email":email,"language":"en"}));
    let ticket = || {
        let note = outbox.try_recv().unwrap();
        let token = note
            .text
            .split_once("https://team.example.test/#email=")
            .unwrap()
            .1;
        Some(json!({"token": token}))
    };
    assert_eq!(
        call(&app, &guest, "/email", change("outsider@example.test"))
            .await
            .0,
        403
    );
    assert_eq!(
        call(&app, &user, "/email", change("CAPTAIN@example.test"))
            .await
            .0,
        409
    );
    assert!(outbox.try_recv().is_err());
    assert_eq!(
        call(&app, &user, "/email", change("earlier@example.test"))
            .await
            .0,
        202
    );
    let old = ticket();
    assert_eq!(
        call(&app, &user, "/email", change("new@example.test"))
            .await
            .0,
        202
    );
    let fresh = ticket();
    assert_eq!(call(&app, &guest, "/redeem", old).await.0, 403);
    assert_eq!(call(&app, &captain, "/redeem", fresh.clone()).await.0, 409);
    assert_eq!(
        call(&app, &user, "/", None).await.1["user"]["email"],
        member.email
    );

    // A second pending request for the same email must still lose if the other user confirms first.
    assert_eq!(
        call(&app, &captain, "/email", change("new@example.test"))
            .await
            .0,
        202
    );
    let occupied = ticket();
    let (status, changed, headers) = call(&app, &guest, "/redeem", fresh.clone()).await;
    assert_eq!(status, 200);
    assert!(headers.contains_key(header::SET_COOKIE));
    assert_eq!(changed["user"]["email"], "new@example.test");
    assert_eq!(changed["user"]["id"], member.id);
    assert_eq!(changed["user"]["owner"], false);
    assert_eq!(call(&app, &guest, "/redeem", fresh).await.0, 403);
    assert_eq!(call(&app, &guest, "/redeem", occupied).await.0, 409);
    assert_eq!(
        call(&app, &captain, "/", None).await.1["user"]["email"],
        "captain@example.test"
    );
    assert!(call(&app, &user, "/", None).await.1["user"].is_null());
}

#[tokio::test]
async fn only_the_local_browser_can_open_an_existing_installation_without_a_ticket() {
    let f = Fixture::new();
    let app = routes(f.store(), None);
    let local = access(None, false);
    let desktop = app.clone().layer(Extension(app_core::access::LocalBrowser));
    assert_eq!(
        call(&desktop, &local, "/local", Some(json!({}))).await.0,
        403
    );
    assert_eq!(call(&app, &local, "/setup", Some(owner())).await.0, 200);
    assert_eq!(call(&app, &local, "/local", Some(json!({}))).await.0, 403);
    assert_eq!(
        call(&desktop, &access(None, true), "/local", Some(json!({})))
            .await
            .0,
        403
    );
    let (status, session, headers) = call(&desktop, &local, "/local", Some(json!({}))).await;
    assert_eq!(status, 200);
    assert!(session["user"]["owner"].as_bool().unwrap());
    assert!(headers.contains_key(header::SET_COOKIE));
}

#[tokio::test]
async fn signing_out_at_the_ships_computer_closes_its_door_until_a_link_signs_the_owner_in() {
    let f = Fixture::new();
    let (app, mail) = emulated(&f);
    let desktop = app.clone().layer(Extension(app_core::access::LocalBrowser));
    let nobody = access(None, false);
    let joined = call(&app, &nobody, "/setup", Some(owner())).await.1;
    let captain = access(Some(principal(&joined)), false);
    // Any browser of this computer asks the same way: without a cookie of its own.
    let open = || async { call(&desktop, &nobody, "/local", Some(json!({}))).await };
    let leave = |who: Access| {
        let app = &app;
        async move { call(app, &who, "/logout", Some(json!({}))).await.0 }
    };

    let link = call(
        &app,
        &captain,
        "/invitations",
        Some(json!({"email":"guest@example.test"})),
    )
    .await
    .1;
    let guest = call(
        &app,
        &nobody,
        "/accept",
        Some(json!({"name":"Guest","email":"guest@example.test","token":link["token"]})),
    )
    .await
    .1;
    for other in [
        access(Some(principal(&joined)), true),
        access(Some(principal(&guest)), false),
    ] {
        assert_eq!(leave(other).await, 204);
        assert!(open().await.2.contains_key(header::SET_COOKIE));
    }

    assert_eq!(leave(captain.clone()).await, 204);
    let (status, session, headers) = open().await;
    assert_eq!(status, 200);
    assert!(session["user"].is_null() && session["closed"] == true);
    assert!(!headers.contains_key(header::SET_COOKIE));
    // Those signed in elsewhere do not see a closed door, and it survives a restart.
    let outside = access(None, true);
    assert_eq!(call(&app, &outside, "/", None).await.1["closed"], false);
    let (again, _outbox) = emulated(&f);
    assert_eq!(call(&again, &nobody, "/", None).await.1["closed"], true);
    // A ship that lost its mail has no other way back, so it opens by itself.
    let silent = routes(f.store(), None).layer(Extension(app_core::access::LocalBrowser));
    let opened = call(&silent, &nobody, "/local", Some(json!({}))).await;
    assert!(opened.2.contains_key(header::SET_COOKIE));

    let login = json!({"email":"mira@example.test","language":"en"});
    assert_eq!(call(&app, &nobody, "/login", Some(login)).await.0, 202);
    let letter = mail.try_recv().unwrap();
    let token = letter.text.split_once("#login=").unwrap().1;
    let back = call(&app, &nobody, "/redeem", Some(json!({"token":token}))).await;
    assert_eq!(back.0, 200);
    assert_eq!(back.1["closed"], false);
    assert!(open().await.2.contains_key(header::SET_COOKIE));

    // The link given on this computer by the installer's command opens it too.
    assert_eq!(leave(captain).await, 204);
    let operator = app_platform::owner_link::issue(f.store().as_store()).unwrap();
    let claim = call(&app, &nobody, "/redeem", Some(json!({"token":operator}))).await;
    assert_eq!(claim.0, 200);
    assert!(open().await.2.contains_key(header::SET_COOKIE));
}

#[tokio::test]
async fn a_ship_without_mail_is_not_closed_by_signing_out() {
    let f = Fixture::new();
    let app = routes(f.store(), None);
    let joined = call(&app, &access(None, false), "/setup", Some(owner()))
        .await
        .1;
    let captain = access(Some(principal(&joined)), false);
    assert_eq!(
        call(&app, &captain, "/logout", Some(json!({}))).await.0,
        204
    );
    assert!(
        !std::fs::read_to_string(f.0.join(DOCUMENT))
            .unwrap()
            .contains("\"signed_out_here\":true")
    );
}

/// F101: a person the captain removed is no member any more: their session and links end, a new invitation
/// makes a new account. Only the captain removes, never themselves; a repeat is not a refusal.
#[tokio::test]
async fn the_captain_removes_a_person() {
    let f = Fixture::new();
    let out = Arc::new(Mutex::new(Vec::new()));
    let ended = out.clone();
    let sign_out = SignOut(Arc::new(move |id| {
        ended.lock().unwrap().push(id.to_owned())
    }));
    let app = routes(f.store(), None).layer(Extension(sign_out));
    let local = access(None, false);
    let first = call(&app, &local, "/setup", Some(owner())).await.1;
    let captain = access(Some(principal(&first)), false);
    let join = || async {
        let body = json!({"email":"leo@example.test"});
        let invite = call(&app, &captain, "/invitations", Some(body)).await.1;
        let body = json!({"email":"leo@example.test","name":"Leo","token":invite["token"]});
        call(&app, &local, "/accept", Some(body)).await.1
    };
    let joined = join().await;
    let leo = access(Some(principal(&joined)), false);
    let remove = |who: &Access, id: &Value| {
        let (app, who, body) = (app.clone(), who.clone(), json!({ "id": id }));
        async move { call(&app, &who, "/remove", Some(body)).await.0 }
    };
    let id = joined["user"]["id"].clone();
    assert_eq!(remove(&leo, &id).await, 403);
    assert_eq!(remove(&captain, &first["user"]["id"]).await, 403);
    assert!(out.lock().unwrap().is_empty());
    assert_eq!(remove(&captain, &id).await, 204);
    assert_eq!(out.lock().unwrap().as_slice(), [id.as_str().unwrap()]);
    assert_eq!(remove(&captain, &id).await, 204);
    let seen = call(&app, &leo, "/", None).await.1;
    assert_eq!(seen["user"], Value::Null);
    let seen = call(&app, &captain, "/", None).await.1;
    assert_eq!(seen["members"].as_array().unwrap().len(), 1);
    assert_ne!(join().await["user"]["id"], id);
}
