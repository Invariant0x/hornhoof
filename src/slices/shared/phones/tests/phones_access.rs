//! Who sees a phone and what: members, outsiders, another project, the phone's own person, and the state a phone
//! shows (V1 store.ts phoneView and routes.ts). On a stand-in adb; nothing identifies a real phone.
use super::phones_rig::*;
use super::registry;
use super::tests::request;
use super::*;
use serde_json::Value;
use std::sync::atomic::Ordering;
use tower::ServiceExt;

#[tokio::test]
async fn a_member_sees_the_phones_and_not_even_the_phones_person_sees_how_adb_names_one() {
    let rig = rig();
    let bridge = rig.local();
    add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let own = views(&bridge, captain()).await;
    assert_eq!(own.len(), 1);
    let text = own[0].to_string();
    assert!(
        own[0].get("endpoint").is_none() && !text.contains("USBPHONE01"),
        "no serial and no address, not even for the phone's own person: {text}"
    );
    assert_eq!(
        own[0]["owner"],
        json!({"id": "captain", "name": "Person captain"})
    );
    let seen = call(
        &bridge,
        who("mate", false),
        Method::GET,
        "/phones",
        Value::Null,
    )
    .await;
    assert_eq!(seen.0, 200);
    let phone = &seen.1["phones"][0];
    assert_eq!(phone["name"], "Kitchen phone");
    assert_eq!(
        phone["owner"],
        json!({"id": "captain", "name": "Person captain"})
    );
    let text = seen.1.to_string();
    assert!(
        !text.contains("USBPHONE01") && !text.contains(&key_of_first()),
        "{text}"
    );
    let one = call(
        &bridge,
        who("mate", false),
        Method::GET,
        &format!("/phones/{}", phone["id"].as_str().unwrap()),
        Value::Null,
    )
    .await;
    assert_eq!(one.0, 200);
    let text = one.1.to_string();
    assert!(
        text.contains("Kitchen phone")
            && !text.contains("USBPHONE01")
            && !text.contains(&key_of_first())
    );
}

#[tokio::test]
async fn an_outsider_and_a_visitor_without_a_person_get_nothing_and_change_nothing() {
    let rig = rig();
    let bridge = rig.local();
    let added = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let id = added.1["id"].as_str().unwrap().to_owned();
    let device = listed(&bridge, "Wifi Two").await;
    for access in [outsider, nobody] {
        for (method, path, data) in [
            (Method::GET, "/phones".to_owned(), Value::Null),
            (Method::GET, format!("/phones/{id}"), Value::Null),
            (
                Method::POST,
                "/phones".to_owned(),
                json!({"device": device, "name": "Sneaked in"}),
            ),
            (Method::POST, format!("/phones/{id}/stop"), json!({})),
            (Method::POST, format!("/phones/{id}/resume"), json!({})),
        ] {
            let answer = call(&bridge, access(), method.clone(), &path, data).await;
            assert_eq!(answer.0, 403, "{method} {path}");
            assert!(!answer.1.to_string().contains("Kitchen"), "{method} {path}");
        }
    }
    let kept = rig.registry(registry::LOCAL).list().unwrap();
    assert_eq!(
        (kept.len(), kept[0].lending, kept[0].generation),
        (1, true, 0)
    );
}

#[tokio::test]
async fn a_phone_of_another_project_is_neither_seen_nor_reachable_from_this_one() {
    let rig = rig();
    let there = rig.registry("project-a");
    let here = rig.registry("project-b");
    let theirs = there
        .register(
            &principal("captain", true),
            found_first("USBPHONE01"),
            "Phone of A",
        )
        .unwrap();
    assert!(
        here.list().unwrap().is_empty(),
        "the file is shared, the phones are not"
    );
    assert_eq!(here.get(&theirs.id).unwrap_err(), Error::NotAllowed);
    assert_eq!(
        here.set_lending(&principal("captain", true), &theirs.id, false)
            .unwrap_err(),
        Error::NotAllowed
    );
    let bridge = rig.bridge(here.clone());
    assert_eq!(
        call(
            &bridge,
            captain(),
            Method::GET,
            &format!("/phones/{}", theirs.id),
            Value::Null
        )
        .await,
        (403, json!({"error": "phone_not_allowed"}))
    );
    assert_eq!(
        call(
            &bridge,
            captain(),
            Method::POST,
            &format!("/phones/{}/stop", theirs.id),
            json!({})
        )
        .await,
        (403, json!({"error": "phone_not_allowed"}))
    );
    assert_eq!(views(&bridge, captain()).await.len(), 0);
    let own = here
        .register(
            &principal("captain", true),
            found_first("USBPHONE01"),
            "Phone of B",
        )
        .unwrap();
    assert_ne!(
        own.id, theirs.id,
        "the same physical phone is a separate record in each project"
    );
    assert_eq!(
        (there.list().unwrap().len(), here.list().unwrap().len()),
        (1, 1)
    );
    assert_eq!(there.get(&theirs.id).unwrap().name, "Phone of A");
    assert!(there.get("no-such-phone").is_err());
}

#[tokio::test]
async fn two_members_can_stop_and_resume_a_shared_phone() {
    let rig = rig();
    let (registry, mine) = mates_phone(&rig);
    let bridge = rig.bridge(registry.clone());
    let stop = format!("/phones/{}/stop", mine.id);
    let resume = format!("/phones/{}/resume", mine.id);
    assert_eq!(
        call(&bridge, captain(), Method::POST, &stop, json!({}))
            .await
            .0,
        200
    );
    let stopped = registry.get(&mine.id).unwrap();
    assert_eq!(
        (stopped.lending, stopped.generation),
        (false, 1),
        "Stop fences what ran before it"
    );
    assert_eq!(
        call(
            &bridge,
            who("second", false),
            Method::POST,
            &resume,
            json!({})
        )
        .await
        .0,
        200
    );
    let lent = registry.get(&mine.id).unwrap();
    assert_eq!(
        (lent.lending, lent.generation),
        (true, 1),
        "Resume only lends again"
    );
}

/// What a member sees of the one phone: its state, how many wait and whether adb lists it.
async fn state_of(bridge: &Bridge) -> (String, u64, bool) {
    let all = views(bridge, who("mate", false)).await;
    (
        all[0]["state"].as_str().unwrap().to_owned(),
        all[0]["queued"].as_u64().unwrap(),
        all[0]["online"].as_bool().unwrap(),
    )
}

#[tokio::test]
async fn the_state_of_a_phone_follows_adb_the_lending_and_the_queue() {
    let rig = rig();
    let bridge = rig.local();
    let added = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let id = added.1["id"].as_str().unwrap().to_owned();
    assert_eq!(state_of(&bridge).await, ("available".into(), 0, true));
    rig.fixed.held.store(true, Ordering::SeqCst);
    rig.fixed.waiting.store(2, Ordering::SeqCst);
    assert_eq!(state_of(&bridge).await, ("busy".into(), 2, true));
    rig.fixed.held.store(false, Ordering::SeqCst);
    rig.fixed.waiting.store(0, Ordering::SeqCst);
    call(
        &bridge,
        captain(),
        Method::POST,
        &format!("/phones/{id}/stop"),
        json!({}),
    )
    .await;
    assert_eq!(state_of(&bridge).await, ("owner".into(), 0, true));
    call(
        &bridge,
        captain(),
        Method::POST,
        &format!("/phones/{id}/resume"),
        json!({}),
    )
    .await;
    assert_eq!(state_of(&bridge).await.0, "available");
    for list in [NO_PHONE, UNAUTHORIZED] {
        rig.stand.show(list);
        assert_eq!(
            state_of(&bridge).await,
            ("offline".into(), 0, false),
            "{list}"
        );
    }
}

// NEW (not a changed test): the screen of one person is not taken over by another, while the same person
// choosing another phone ends the screen they had (that one is the base test in tests.rs, unchanged).
#[tokio::test]
async fn a_second_person_does_not_take_the_live_screen_of_the_first() {
    let rig = rig();
    let bridge = rig.local();
    let (usb, wifi) = (
        listed(&bridge, "Usb One").await,
        listed(&bridge, "Wifi Two").await,
    );
    let first = bridge.open("a", &usb, false).await.unwrap().session;
    assert_eq!(
        bridge.open("b", &wifi, false).await.err(),
        Some(Error::Busy),
        "another person does not displace it"
    );
    assert_ne!(
        bridge.frame("a", &first).await.err(),
        Some(Error::Gone),
        "the first screen is still theirs"
    );
    let again = bridge.open("a", &wifi, false).await.unwrap().session;
    assert_ne!(again, first);
    assert_eq!(
        bridge.frame("a", &first).await.unwrap_err(),
        Error::Gone,
        "the same person choosing another phone ends the screen they had"
    );
}

/// Every answer under /phones is private: `Cache-Control: private, no-store` and `X-Content-Type-Options: nosniff`.
async fn heads(
    bridge: &Bridge,
    access: Access,
    method: Method,
    path: &str,
    body: Value,
) -> (u16, bool, bool) {
    let response = routes(bridge.clone())
        .layer(Extension(access))
        .oneshot(request(method, path, body))
        .await
        .unwrap();
    let kept = |name| response.headers().get(name).map(|v| v.as_bytes().to_vec());
    (
        response.status().as_u16(),
        kept(header::CACHE_CONTROL).as_deref() == Some(b"private, no-store".as_slice()),
        kept(header::X_CONTENT_TYPE_OPTIONS).as_deref() == Some(b"nosniff".as_slice()),
    )
}

#[tokio::test]
async fn every_answer_under_phones_is_private_no_store_and_nosniff() {
    let rig = rig();
    let bridge = rig.local();
    let (_, added) = add_phone(&bridge, captain(), "Usb One", "Kitchen phone").await;
    let id = added["id"].as_str().unwrap().to_owned();
    let device = listed(&bridge, "Usb One").await;
    let (one, mate) = (format!("/phones/{id}"), who("mate", false));
    let asks = [
        (
            Method::GET,
            "/phones".to_owned(),
            captain(),
            Value::Null,
            200,
        ),
        (
            Method::POST,
            "/phones".into(),
            captain(),
            json!({"device": device, "name": "Again"}),
            201,
        ),
        (Method::POST, "/phones".into(), captain(), json!({}), 400),
        (Method::GET, one.clone(), captain(), Value::Null, 200),
        (Method::GET, one.clone(), outsider(), Value::Null, 403),
        (
            Method::GET,
            "/phones/unknown".into(),
            captain(),
            Value::Null,
            404,
        ),
        (
            Method::POST,
            format!("{one}/stop"),
            captain(),
            json!({}),
            200,
        ),
        (
            Method::POST,
            format!("{one}/stop"),
            mate.clone(),
            json!({}),
            200,
        ),
        (
            Method::POST,
            format!("{one}/resume"),
            captain(),
            json!({}),
            200,
        ),
        (Method::POST, format!("{one}/resume"), mate, json!({}), 200),
        (Method::GET, "/phones".into(), outsider(), Value::Null, 403),
        (Method::GET, "/phones".into(), nobody(), Value::Null, 403),
    ];
    for (method, path, access, body, status) in asks {
        let said = heads(&bridge, access, method.clone(), &path, body).await;
        assert_eq!(said, (status, true, true), "{method} {path}");
    }
}

#[tokio::test]
async fn a_path_under_phones_that_no_route_has_is_not_found_and_just_as_private() {
    let rig = rig();
    let bridge = rig.local();
    for path in ["/phones/x/y", "/phones/x/stop/more"] {
        let said = heads(&bridge, captain(), Method::GET, path, Value::Null).await;
        assert_eq!(said, (404, true, true), "{path}");
    }
}
