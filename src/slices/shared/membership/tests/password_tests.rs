//! Sign-in by email and password.
use super::*;

const SITE: &str = "https://team.example.test";

fn ship(f: &Fixture) -> Router {
    routes(f.store()).layer(Extension(Publication::new(5454, Some(SITE.to_owned()))))
}

async fn sign_in(app: &Router, external: bool, email: &str, password: &str) -> (StatusCode, Value) {
    let body = json!({"email":email,"password":password});
    let answer = call(app, &access(None, external), "/login", Some(body)).await;
    (answer.0, answer.1)
}

/// An installation from before passwords: an owner and a member without any.
fn older(f: &Fixture) -> (Principal, Principal) {
    let doc = json!({"accounts":[
        {"id":"captain","name":"Mira","email":"mira@example.test"},
        {"id":"member-1","name":"Leo","email":"leo@example.test"}
    ],"invitations":[]});
    f.store().write_json(DOCUMENT, &doc).unwrap();
    let doc: Membership = serde_json::from_value(doc).unwrap();
    let mut members = doc.members();
    (members.next().unwrap(), members.next().unwrap())
}

async fn set(app: &Router, who: &Access, body: Value) -> (StatusCode, Value) {
    let answer = call(app, who, "/password", Some(body)).await;
    (answer.0, answer.1)
}

#[tokio::test]
async fn one_signs_in_from_outside_and_neither_the_password_nor_its_hash_is_given_out() {
    let f = Fixture::new();
    let app = ship(&f);
    let local = access(None, false);
    let (status, first) = {
        let answer = call(&app, &local, "/setup", Some(owner())).await;
        (answer.0, answer.1)
    };
    assert_eq!((status, &first["password"]), (StatusCode::OK, &json!(true)));
    let (status, inside) = sign_in(&app, true, "MIRA@example.test", PASSWORD).await;
    assert_eq!(status, 200);
    assert_eq!(inside["user"]["id"], "captain");

    let doc = f.store().read_json::<Membership>(DOCUMENT).unwrap().unwrap();
    let kept = doc.password_of("captain").unwrap();
    let captain = access(Some(principal(&first)), false);
    let seen = call(&app, &captain, "/", None).await.1;
    for answer in [&first, &inside, &seen] {
        let text = answer.to_string();
        assert!(!text.contains(PASSWORD) && !text.contains(&kept), "{text}");
    }
    let record = std::fs::read_to_string(f.0.join(DOCUMENT)).unwrap();
    assert!(!record.contains(PASSWORD));

    // PBKDF2-HMAC-SHA256, 600 000 rounds, 16 bytes of salt.
    let (salt, hash) = kept.split_once('.').unwrap();
    let decode = |text: &str| {
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD_NO_PAD, text).unwrap()
    };
    assert_eq!(decode(salt).len(), 16);
    ring::pbkdf2::verify(
        ring::pbkdf2::PBKDF2_HMAC_SHA256,
        std::num::NonZeroU32::new(600_000).unwrap(),
        &decode(salt),
        PASSWORD.as_bytes(),
        &decode(hash),
    )
    .unwrap();
    assert_ne!(password::hash(PASSWORD).unwrap(), kept);
}

#[tokio::test]
async fn a_short_password_registers_nobody() {
    let f = Fixture::new();
    let app = ship(&f);
    let body = json!({"name":"Mira","email":"mira@example.test","password":"seven77"});
    let answer = call(&app, &access(None, false), "/setup", Some(body)).await;
    assert_eq!(answer.0, 422);
    assert!(!answer.1.to_string().contains("seven77"));
    assert!(f.store().read_json::<Value>(DOCUMENT).unwrap().is_none());
}

#[tokio::test]
async fn an_unknown_address_no_password_and_a_wrong_one_are_answered_alike() {
    let f = Fixture::new();
    let app = ship(&f);
    older(&f);
    let none = sign_in(&app, true, "mira@example.test", PASSWORD).await;
    let unknown = sign_in(&app, true, "nobody@example.test", PASSWORD).await;
    let mut doc = f.store().read_json::<Membership>(DOCUMENT).unwrap().unwrap();
    doc.set_password("member-1", Some(password::hash(PASSWORD).unwrap()));
    f.store().write_json(DOCUMENT, &doc).unwrap();
    let wrong = sign_in(&app, true, "leo@example.test", "not the one").await;
    assert_eq!(none.0, 403);
    assert_eq!(none, unknown);
    assert_eq!(none, wrong);
    // The same work in every case.
    let kept = doc.password_of("member-1");
    let time = |kept: Option<&str>| {
        let began = std::time::Instant::now();
        assert!(!password::matches("not the one", kept));
        began.elapsed()
    };
    let real = time(kept.as_deref());
    assert!(time(None) > real / 3);
}

#[tokio::test]
async fn guesses_are_limited_and_junk_outside_locks_nobody_out_at_this_computer() {
    let f = Fixture::new();
    let app = ship(&f);
    call(&app, &access(None, false), "/setup", Some(owner())).await;
    for _ in 0..8 {
        assert_eq!(sign_in(&app, true, "mira@example.test", "guess").await.0, 403);
    }
    assert_eq!(sign_in(&app, true, "mira@example.test", PASSWORD).await.0, 429);
    for n in 0..40 {
        let stranger = format!("stranger{n}@example.test");
        sign_in(&app, true, &stranger, "guess").await;
    }
    assert_eq!(sign_in(&app, true, "leo@example.test", "guess").await.0, 429);
    assert_eq!(sign_in(&app, false, "mira@example.test", PASSWORD).await.0, 200);
}

#[tokio::test]
async fn an_older_owner_sets_a_password_at_the_ships_computer_and_changes_it_outside_with_the_old() {
    let f = Fixture::new();
    let app = ship(&f);
    let (captain, _) = older(&f);
    let home = access(Some(captain.clone()), false);
    let away = access(Some(captain), true);
    assert_eq!(set(&app, &access(None, false), json!({"password":PASSWORD})).await.0, 403);
    assert_eq!(set(&app, &home, json!({"password":"short"})).await.0, 422);
    let (status, session) = set(&app, &home, json!({"password":PASSWORD})).await;
    assert_eq!((status, &session["password"]), (StatusCode::OK, &json!(true)));
    assert_eq!(sign_in(&app, true, "mira@example.test", PASSWORD).await.0, 200);

    let next = "battery staple";
    assert_eq!(set(&app, &away, json!({"password":next})).await.0, 403);
    let wrong = json!({"password":next,"current":"guess"});
    assert_eq!(set(&app, &away, wrong).await.0, 403);
    let right = json!({"password":next,"current":PASSWORD});
    assert_eq!(set(&app, &away, right).await.0, 200);
    assert_eq!(sign_in(&app, true, "mira@example.test", PASSWORD).await.0, 403);
    assert_eq!(sign_in(&app, true, "mira@example.test", next).await.0, 200);
    // Forgotten: at the ship's computer the old one is not asked.
    assert_eq!(set(&app, &home, json!({"password":PASSWORD})).await.0, 200);
}

/// The ship, and whose other sign-ins it ended.
fn watched(f: &Fixture) -> (Router, Arc<Mutex<Vec<String>>>) {
    let ended = Arc::new(Mutex::new(Vec::new()));
    let told = ended.clone();
    let app = ship(f).layer(Extension(SignOut(Arc::new(move |id| {
        told.lock().unwrap().push(id.to_owned())
    }))));
    (app, ended)
}

#[tokio::test]
async fn a_changed_password_ends_the_other_sign_ins() {
    let f = Fixture::new();
    let (app, ended) = watched(&f);
    let (captain, _) = older(&f);
    set(&app, &access(Some(captain), false), json!({"password":PASSWORD})).await;
    assert_eq!(ended.lock().unwrap().as_slice(), ["captain"]);
}

#[tokio::test]
async fn the_owners_link_erases_a_forgotten_password_and_a_removed_member_cannot_enter() {
    let f = Fixture::new();
    let (app, ended) = watched(&f);
    let (captain, leo) = crew(&app, true).await;
    let link = call(&app, &captain, "/invitations", Some(leo)).await.1;
    // Made at the published address, as the tunnel of this ship gives it.
    let (status, signed_in) = {
        let token = json!({"token": link["token"]});
        let answer = call(&app, &access(None, true), "/redeem", Some(token)).await;
        (answer.0, answer.1)
    };
    assert_eq!((status, &signed_in["password"]), (StatusCode::OK, &json!(false)));
    assert_eq!(json!(*ended.lock().unwrap()), json!([signed_in["user"]["id"]]));
    assert_eq!(sign_in(&app, true, "leo@example.test", PASSWORD).await.0, 403);
    let away = access(Some(principal(&signed_in)), true);
    assert_eq!(set(&app, &away, json!({"password":"battery staple"})).await.0, 200);

    let id = json!({"id": signed_in["user"]["id"]});
    assert_eq!(call(&app, &captain, "/remove", Some(id)).await.0, 204);
    let gone = sign_in(&app, true, "leo@example.test", "battery staple").await;
    assert_eq!(gone.0, 403);
    assert_eq!(set(&app, &away, json!({"password":PASSWORD})).await.0, 403);
}

#[tokio::test]
async fn the_address_is_changed_directly_when_it_is_free() {
    let f = Fixture::new();
    let app = ship(&f);
    let (captain, _) = crew(&app, true).await;
    let change = |email: &str| Some(json!({"email":email,"name":"Mira"}));
    assert_eq!(call(&app, &captain, "/profile", change("LEO@example.test")).await.0, 409);
    assert_eq!(call(&app, &captain, "/profile", change("not an address")).await.0, 422);
    let (status, moved, headers) =
        call(&app, &captain, "/profile", change("new@example.test")).await;
    assert_eq!(status, 200);
    assert!(headers.contains_key(header::SET_COOKIE));
    assert_eq!(moved["user"]["email"], "new@example.test");
    assert_eq!(sign_in(&app, true, "new@example.test", PASSWORD).await.0, 200);
    assert_eq!(sign_in(&app, true, "mira@example.test", PASSWORD).await.0, 403);
}

#[tokio::test]
async fn outside_the_address_is_changed_with_the_current_password() {
    let f = Fixture::new();
    let app = ship(&f);
    let (captain, _) = crew(&app, true).await;
    let away = access(captain.user.clone(), true);
    let change = |email: &str, current: &str| {
        Some(json!({"email":email,"name":"Mira","current":current}))
    };
    let moved = "new@example.test";
    assert_eq!(call(&app, &away, "/profile", change(moved, "")).await.0, 403);
    assert_eq!(call(&app, &away, "/profile", change(moved, "guess")).await.0, 403);
    // The name alone is changed without it.
    let kept = change("mira@example.test", "");
    assert_eq!(call(&app, &away, "/profile", kept).await.0, 200);
    let right = change(moved, PASSWORD);
    assert_eq!(call(&app, &away, "/profile", right).await.0, 200);
    assert_eq!(sign_in(&app, true, moved, PASSWORD).await.0, 200);
}
