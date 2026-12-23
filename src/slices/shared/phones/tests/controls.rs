//! Who may do what with a phone, and which phones can be controlled at all, on a recording stand-in for adb:
//! it answers like a phone and notes every call. Nothing identifies a real device: serials and models are made up.
use super::tests::{access, json_body, request};
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
// A USB phone, two paired over Wi-Fi (an address and an mDNS name), and four that cannot be controlled:
// not allowed, offline, without a transport, an emulator (which is not listed at all).
const LIST: &str = "List of devices attached\nUSBPHONE01 device usb:1-1 model:Usb_One transport_id:7\n192.0.2.7:5555 device model:Wifi_One transport_id:11\nadb-WIFIPHONE02._adb-tls-connect._tcp device model:Wifi_Two transport_id:9\nUNAUTH0001 unauthorized transport_id:3\nOFFLINE0001 offline transport_id:4\nNOTRANSP0001 device model:No_Id\nemulator-5554 device transport_id:5\n\n";

type Calls = Arc<Mutex<Vec<Vec<String>>>>;

fn answer(args: &[&str]) -> Result<Vec<u8>> {
    Ok(match &args[4..] {
        ["devices", "-l"] => LIST.as_bytes().to_vec(),
        ["-t", _, "exec-out", ..] => STANDARD.decode(PNG).unwrap(),
        ["-t", _, "shell", "-T", command] if command.starts_with("getprop") => {
            b"PHONE0001\nBrand\n\n0\n".to_vec()
        }
        _ => Vec::new(),
    })
}

/// A bridge over an adb that answers and notes each call.
fn stand() -> (Bridge, Calls) {
    let calls = Calls::default();
    let seen = calls.clone();
    let adb = adb::Adb {
        mock: Some(Arc::new(move |args, _| {
            seen.lock()
                .unwrap()
                .push(args.iter().map(|a| (*a).to_owned()).collect());
            answer(args)
        })),
        ..adb::Adb::default()
    };
    (
        Bridge::with_pause(adb, session::PauseGate::isolated()),
        calls,
    )
}

async fn list(app: &Router) -> Vec<Value> {
    let listing = app
        .clone()
        .oneshot(request(Method::GET, "/", Value::Null))
        .await
        .unwrap();
    json_body(listing).await["devices"]
        .as_array()
        .unwrap()
        .clone()
}

async fn post(app: &Router, path: &str, data: Value) -> (u16, Value) {
    let response = app
        .clone()
        .oneshot(request(Method::POST, path, data))
        .await
        .unwrap();
    let status = response.status().as_u16();
    if status == 200 && path == "/frame" {
        return (status, Value::Null);
    }
    if status == 204 {
        return (status, Value::Null);
    }
    (status, json_body(response).await)
}

#[tokio::test]
async fn a_phone_paired_over_wifi_is_opened_seen_and_tapped_through_its_own_transport() {
    for (model, transport) in [("Wifi One", "11"), ("Wifi Two", "9"), ("Usb One", "7")] {
        let (bridge, calls) = stand();
        let app = routes(bridge).layer(Extension(access(true, false)));
        let devices = list(&app).await;
        let phone = devices
            .iter()
            .find(|d| d["model"] == model)
            .expect("listed");
        assert_eq!(phone["status"], "device");
        assert_eq!(phone["wireless"], model.starts_with("Wifi"), "{model}");
        let opened = post(&app, "/open", json!({"device": phone["id"]})).await;
        assert_eq!(opened.0, 200, "{model}");
        let session = opened.1["session"].clone();
        assert_eq!(
            post(&app, "/frame", json!({"session": session})).await.0,
            200
        );
        let tap = json!({"session": session, "sequence": 1, "operation": {"kind": "tap", "x": 0, "y": 0}});
        assert_eq!(post(&app, "/action", tap).await.0, 204, "{model}");
        let calls = calls.lock().unwrap();
        assert!(
            calls
                .iter()
                .any(|c| c.get(8).map(String::as_str) == Some("input tap 0 0")),
            "{model}"
        );
        for call in calls.iter().filter(|c| c[4] != "devices") {
            assert_eq!(
                call[4..6],
                ["-t", transport],
                "every call goes to the transport of the one phone: {call:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_phone_that_is_not_allowed_offline_unverified_or_an_emulator_is_never_opened() {
    let (bridge, calls) = stand();
    let app = routes(bridge).layer(Extension(access(true, false)));
    let devices = list(&app).await;
    assert!(
        !devices.iter().any(|d| d.to_string().contains("emulator")),
        "an emulator is not listed"
    );
    let blocked: Vec<_> = devices.iter().filter(|d| d["status"] != "device").collect();
    let states: Vec<_> = blocked
        .iter()
        .map(|d| d["status"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["unauthorized", "offline", "unverified"]);
    let mut ids: Vec<Value> = blocked.iter().map(|d| d["id"].clone()).collect();
    ids.push(json!("emulator-5554"));
    for id in ids {
        let opened = post(&app, "/open", json!({"device": id})).await;
        assert_eq!(opened, (409, json!({"error": "changed"})), "{id}");
    }
    let calls = calls.lock().unwrap();
    assert!(
        calls.iter().all(|c| c[4] == "devices"),
        "only the list was asked, never a shell or a picture"
    );
}

#[tokio::test]
async fn a_draft_is_refused_unless_the_phone_was_opened_for_one_and_adb_is_not_asked() {
    let (bridge, calls) = stand();
    let app = routes(bridge).layer(Extension(access(true, false)));
    let phone = list(&app)
        .await
        .into_iter()
        .find(|d| d["model"] == "Usb One")
        .unwrap();
    let opened = post(
        &app,
        "/open",
        json!({"device": phone["id"], "draft": false}),
    )
    .await;
    assert_eq!(opened.0, 200);
    let session = opened.1["session"].clone();
    assert_eq!(
        post(&app, "/frame", json!({"session": session})).await.0,
        200
    );
    let asked = calls.lock().unwrap().len();
    let draft = json!({"session": session, "sequence": 1, "operation": {"kind": "draft", "text": "a note", "photo": null}});
    assert_eq!(
        post(&app, "/action", draft).await,
        (403, json!({"error": "denied"}))
    );
    assert_eq!(
        calls.lock().unwrap().len(),
        asked,
        "a refused draft costs no call to adb"
    );
}

#[tokio::test]
async fn wrong_origin_or_no_session_is_rejected_before_adb() {
    let (bridge, calls) = stand();
    let no_one = Access {
        user: None,
        ..access(true, false)
    };
    let who = [access(true, true), no_one];
    for actor in who {
        let app = routes(bridge.clone()).layer(Extension(actor));
        let get = app
            .clone()
            .oneshot(request(Method::GET, "/", Value::Null))
            .await
            .unwrap();
        assert_eq!(get.status(), 403);
        for draft in [true, false] {
            assert_eq!(
                post(&app, "/open", json!({"device": "anything", "draft": draft}))
                    .await
                    .0,
                403
            );
        }
        for path in ["/frame", "/stop"] {
            assert_eq!(
                post(&app, path, json!({"session": "anything"})).await.0,
                403,
                "{path}"
            );
        }
        let any =
            json!({"session": "x", "sequence": 1, "operation": {"kind": "key", "key": "home"}});
        assert_eq!(post(&app, "/action", any).await.0, 403);
    }
    assert!(
        calls.lock().unwrap().is_empty(),
        "adb is never asked for someone who may not"
    );
}
