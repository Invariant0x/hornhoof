//! Focused ports of V1 phone-adb, phone-identity, phone-session and access tests.
//! The real executable is disabled in test builds.
use super::*;
use app_core::{
    access::Principal,
    activity::{self, Source, State as ActivityState},
};
use axum::body::{Body, to_bytes};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};
use tower::ServiceExt;

static ADB_SIGNAL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const DEVICES: &str = "List of devices attached\nSIMULATED_USB device usb:1-2 model:Test_Phone transport_id:7\nadb-SIMULATED._adb-tls-connect._tcp device model:Wireless transport_id:9\nUNKNOWN unauthorized transport_id:3\nOFFLINE offline transport_id:4\nemulator-5554 device transport_id:5\n\n";

const VIDEO: &[u8] = &[0, 0, 0, 1, 0x65, 1, 2, 3];

struct Fake {
    switched: AtomicBool,
    /// The video stays open instead of ending after `VIDEO`.
    live: AtomicBool,
    android_user: AtomicU32,
    devices: Mutex<String>,
    list_error: Mutex<Option<Error>>,
    action_error: Mutex<Option<Error>>,
    calls: Mutex<Vec<String>>,
    inputs: Mutex<Vec<Vec<u8>>>,
}
impl Default for Fake {
    fn default() -> Self {
        Self {
            switched: AtomicBool::new(false),
            live: AtomicBool::new(false),
            android_user: AtomicU32::new(0),
            devices: Mutex::new(DEVICES.to_owned()),
            list_error: Mutex::new(None),
            action_error: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
            inputs: Mutex::new(Vec::new()),
        }
    }
}
impl Fake {
    fn adb(self: &Arc<Self>) -> adb::Adb {
        let fake = self.clone();
        let expected_host = server::Platform::current(false).unwrap().host_args();
        adb::Adb {
            mock: Some(Arc::new(move |args, stdin| {
                assert_eq!(&args[..4], expected_host);
                if args[4] == "devices" {
                    assert_eq!(&args[4..], ["devices", "-l"]);
                    if let Some(err) = *fake.list_error.lock().unwrap() {
                        return Err(err);
                    }
                    return Ok(fake.devices.lock().unwrap().as_bytes().to_vec());
                }
                assert_eq!(args[4], "-t");
                assert!(matches!(args[5], "7" | "9"));
                let command = args[8];
                fake.calls.lock().unwrap().push(command.to_owned());
                if !stdin.is_empty() {
                    fake.inputs.lock().unwrap().push(stdin.to_vec());
                }
                if args[6] == "exec-out" && args[7] == "screenrecord" {
                    fake.calls.lock().unwrap().push(args[9..].join(" "));
                    let live = fake.live.load(Ordering::SeqCst);
                    return Ok(if live { Vec::new() } else { VIDEO.to_vec() });
                }
                if args[6] == "exec-out" {
                    assert_eq!(&args[7..], ["screencap", "-p"]);
                    return Ok(STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap());
                }
                assert_eq!(&args[6..8], ["shell", "-T"]);
                if !command.starts_with("getprop")
                    && let Some(err) = *fake.action_error.lock().unwrap()
                {
                    return Err(err);
                }
                let out = if command.starts_with("getprop") {
                    let user = fake.android_user.load(Ordering::SeqCst);
                    if fake.switched.load(Ordering::SeqCst) {
                        format!("ANOTHER\nBrand\n0\n{user}\n")
                    } else {
                        format!("PHONE123\nBrand\n\n{user}\n")
                    }
                } else if command.starts_with("dumpsys window") {
                    "cur=1080x2401\n".to_owned()
                } else if command.contains("android.intent.action.SEND") {
                    "Status: ok\n".to_owned()
                } else if command.contains("--projection _id") {
                    "Row: 0 _id=31\n".to_owned()
                } else if command.contains("--projection _size") {
                    "Row: 0 _size=36\n".to_owned()
                } else {
                    String::new()
                };
                Ok(out.into_bytes())
            })),
            platform: None,
            ..adb::Adb::default()
        }
    }

    fn bridge(self: &Arc<Self>) -> Bridge {
        Bridge::with_pause(self.adb(), session::PauseGate::isolated())
    }
}

fn phone_signal(subject: &str) -> Option<ActivityState> {
    activity::snapshot()
        .into_iter()
        .find(|s| s.source == Source::Phone && s.subject == subject)
        .map(|s| s.state)
}
pub(super) fn access(owner: bool, external: bool) -> Access {
    Access {
        external,
        user: Some(Principal {
            id: "captain".into(),
            name: "Owner".into(),
            email: String::new(),
            owner,
        }),
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}
pub(super) fn request(method: Method, path: &str, data: Value) -> Request {
    Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost:3000")
        .header("origin", "http://localhost:3000")
        .header("x-hornhoof", "bridge")
        .header("content-type", "application/json")
        .body(Body::from(data.to_string()))
        .unwrap()
}
pub(super) async fn json_body(response: Response) -> Value {
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap()
}

#[tokio::test]
async fn all_members_can_list_phones_but_not_cross_origins_or_run_shell() {
    let fake = Arc::new(Fake::default());
    for who in [access(false, false), access(true, false)] {
        let r = routes(fake.bridge())
            .layer(Extension(who))
            .oneshot(request(Method::GET, "/", Value::Null))
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
    }
    fake.calls.lock().unwrap().clear();
    let app = routes(fake.bridge()).layer(Extension(access(true, false)));
    for header in ["host", "origin", "x-hornhoof"] {
        let mut req = request(Method::POST, "/open", json!({"device":"anything"}));
        req.headers_mut().insert(header, "unknown".parse().unwrap());
        assert_eq!(app.clone().oneshot(req).await.unwrap().status(), 403);
    }
    let op = json!({"kind":"shell","script":"sensitive test value"});
    let r = app
        .oneshot(request(
            Method::POST,
            "/action",
            json!({"session":"x","operation":op}),
        ))
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    assert_eq!(json_body(r).await, json!({"error":"invalid"}));
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn listing_open_and_stop_are_separate_from_frames_and_mutations() {
    let fake = Arc::new(Fake::default());
    let app = routes(fake.bridge()).layer(Extension(access(true, false)));
    let devices = json_body(
        app.clone()
            .oneshot(request(Method::GET, "/", Value::Null))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(devices["devices"].as_array().unwrap().len(), 4);
    assert_eq!(devices["devices"][1]["wireless"], true);
    assert!(!devices.to_string().contains("SIMULATED"));
    assert!(fake.calls.lock().unwrap().is_empty());
    let selection = json!({"device":devices["devices"][0]["id"]});
    let bound = json_body(
        app.clone()
            .oneshot(request(Method::POST, "/open", selection))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(bound["device"]["model"], "Test Phone");
    assert!(!bound.to_string().contains("PHONE123"));
    assert!(!fake.calls.lock().unwrap().iter().any(|s| s == "-p"));
    let token = json!({"session":bound["session"]});
    let frame = app
        .clone()
        .oneshot(request(Method::POST, "/frame", token.clone()))
        .await
        .unwrap();
    assert_eq!(frame.headers()[header::CONTENT_TYPE], "image/png");
    assert_eq!(frame.headers()[header::CACHE_CONTROL], "private, no-store");
    let video = app
        .clone()
        .oneshot(request(Method::POST, "/video", token.clone()))
        .await
        .unwrap();
    assert_eq!(video.headers()["x-phone-size"], "1080x2401");
    assert_eq!(video.headers()[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(to_bytes(video.into_body(), 1024).await.unwrap(), VIDEO);
    let action = json!({"session":bound["session"],"operation":{"kind":"tap","x":0,"y":0}});
    let asked = fake.calls.lock().unwrap().len();
    assert_eq!(
        app.clone()
            .oneshot(request(Method::POST, "/action", action))
            .await
            .unwrap()
            .status(),
        204
    );
    // A press is one command: who the phone is was asked when it was opened.
    assert_eq!(fake.calls.lock().unwrap()[asked..], ["input tap 0 0"]);
    let calls = fake.calls.lock().unwrap().join("\n");
    // Woken when opened; the video is half the screen, even on both sides.
    assert!(calls.contains("input keyevent KEYCODE_WAKEUP"));
    assert!(calls.contains("--size 540x1200 "));
    assert_eq!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.as_str() == "input tap 0 0")
            .count(),
        1
    );
    assert_eq!(
        app.clone()
            .oneshot(request(Method::POST, "/stop", token.clone()))
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        app.oneshot(request(Method::POST, "/frame", token))
            .await
            .unwrap()
            .status(),
        410
    );
}

#[tokio::test]
async fn new_selection_and_changed_physical_identity_end_old_control() {
    let fake = Arc::new(Fake::default());
    let bridge = fake.bridge();
    let devices = bridge.adb.list(&bridge.salt).await.unwrap();
    assert!(bridge.open("a", &devices[2].id, false).await.is_err());
    let a = bridge
        .open("a", &devices[0].id, false)
        .await
        .unwrap()
        .session;
    assert_eq!(bridge.frame("other", &a).await.unwrap_err(), Error::Gone);
    let b = bridge
        .open("a", &devices[1].id, false)
        .await
        .unwrap()
        .session;
    assert_eq!(bridge.frame("a", &a).await.unwrap_err(), Error::Gone);
    bridge.stop("a", &a).unwrap();
    bridge.frame("a", &b).await.unwrap();
    let denied = actions::Operation::Draft {
        text: "not requested".into(),
        photo: None,
    };
    assert_eq!(
        bridge.act("a", &b, denied).await.unwrap_err(),
        Error::Denied
    );
    assert!(
        !fake
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.starts_with("input ") && !s.ends_with("WAKEUP"))
    );
}

#[tokio::test]
async fn closing_the_screen_closes_an_open_video() {
    let (fake, bridge, session) = open_usb_session(false).await;
    fake.live.store(true, Ordering::SeqCst);
    let (_, mut video) = bridge.video("a", &session).await.unwrap();
    bridge.stop("a", &session).unwrap();
    let end = async { while video.recv().await.is_some() {} };
    tokio::time::timeout(Duration::from_secs(1), end)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_new_transport_is_the_same_phone_only_if_it_says_so() {
    let (fake, bridge, session) = open_usb_session(false).await;
    let moved = DEVICES
        .replace("transport_id:7", "transport_id:9")
        .replacen(
            "model:Wireless transport_id:9",
            "model:Wireless transport_id:8",
            1,
        );
    *fake.devices.lock().unwrap() = moved.clone();
    bridge.video("a", &session).await.unwrap();
    // The phone behind a new transport says it is another one: the screen ends.
    fake.switched.store(true, Ordering::SeqCst);
    *fake.devices.lock().unwrap() = DEVICES.to_owned();
    assert_eq!(
        bridge.video("a", &session).await.map(|_| ()),
        Err(Error::Changed)
    );
    let home = actions::Operation::Key {
        key: actions::Key::Home,
    };
    assert_eq!(
        bridge.act("a", &session, home).await.unwrap_err(),
        Error::Gone
    );
}

#[tokio::test]
async fn text_goes_on_stdin_and_never_into_a_command() {
    let fake = Arc::new(Fake::default());
    let bridge = fake.bridge();
    let devices = bridge.adb.list(&bridge.salt).await.unwrap();
    let a = bridge
        .open("a", &devices[0].id, false)
        .await
        .unwrap()
        .session;
    bridge
        .act(
            "a",
            &a,
            actions::Operation::Text {
                text: "Свой 'draft' $HOME %s".into(),
            },
        )
        .await
        .unwrap();
    let commands = fake.calls.lock().unwrap().join("\n");
    assert!(!commands.contains("draft") && !commands.contains("ENTER"));
    let fed = fake.inputs.lock().unwrap()[0].clone();
    assert!(fed.starts_with(b"dex\n") && fed.ends_with("Свой 'draft' $HOME %s".as_bytes()));
}

#[tokio::test]
async fn draft_handoff_uses_only_new_image_uri_and_never_taps_a_publish_button() {
    let fake = Arc::new(Fake::default());
    let bridge = fake.bridge();
    let devices = bridge.adb.list(&bridge.salt).await.unwrap();
    let a = bridge
        .open("a", &devices[0].id, true)
        .await
        .unwrap()
        .session;
    let mut photo = vec![255, 216, 255, 192, 0, 11, 8, 0, 1, 0, 1];
    photo.resize(34, 0);
    photo.extend([255, 217]);
    let text = "Привет!\nHello! ☀";
    bridge
        .act(
            "a",
            &a,
            actions::Operation::Draft {
                text: text.to_owned(),
                photo: Some(STANDARD.encode(&photo)),
            },
        )
        .await
        .unwrap();
    let commands = fake.calls.lock().unwrap().join("\n");
    assert!(
        !commands.contains("Привет")
            && !commands.contains("input tap")
            && !commands.contains("install ")
    );
    assert!(commands.contains("android.intent.action.SEND"));
    assert!(
        commands
            .contains("--eu android.intent.extra.STREAM content://media/external/images/media/31")
    );
    assert_eq!(
        *fake.inputs.lock().unwrap(),
        vec![photo, text.as_bytes().to_vec()]
    );
}

#[tokio::test]
async fn platform_selection_picks_trusted_macos_homebrew_and_linux_docker_paths() {
    use server::{Endpoint, Platform, resolve_endpoint};

    assert_eq!(
        resolve_endpoint(Platform::MacOs, |p| p == "/opt/homebrew/bin/adb"),
        Some(Endpoint {
            program: "/opt/homebrew/bin/adb",
            host: "127.0.0.1",
            port: "5037",
        })
    );
    assert_eq!(
        resolve_endpoint(Platform::MacOs, |p| p == "/usr/local/bin/adb"),
        Some(Endpoint {
            program: "/usr/local/bin/adb",
            host: "127.0.0.1",
            port: "5037",
        })
    );
    assert_eq!(
        resolve_endpoint(Platform::MacOs, |p| {
            matches!(p, "/opt/homebrew/bin/adb" | "/usr/local/bin/adb")
        }),
        Some(Endpoint {
            program: "/opt/homebrew/bin/adb",
            host: "127.0.0.1",
            port: "5037",
        })
    );
    assert_eq!(
        resolve_endpoint(Platform::MacOs, |p| p == "/usr/bin/adb"),
        None
    );
    assert_eq!(
        resolve_endpoint(Platform::LinuxDocker, |p| p == "/usr/bin/adb"),
        Some(Endpoint {
            program: "/usr/bin/adb",
            host: "host.docker.internal",
            port: "5037",
        })
    );
    assert_eq!(
        resolve_endpoint(Platform::LinuxDocker, |p| p == "/opt/homebrew/bin/adb"),
        None
    );

    let seen = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    for (platform, expected_host) in [
        (Platform::MacOs, "127.0.0.1"),
        (Platform::LinuxDocker, "host.docker.internal"),
    ] {
        let log = seen.clone();
        let client = adb::Adb {
            mock: Some(Arc::new(move |args, _| {
                log.lock()
                    .unwrap()
                    .push(args.iter().map(|s| (*s).to_owned()).collect());
                Ok(b"List of devices attached\n\n".to_vec())
            })),
            platform: Some(platform),
            ..adb::Adb::default()
        };
        assert!(client.list(&[0_u8; 32]).await.unwrap().is_empty());
        let last = seen.lock().unwrap().pop().unwrap();
        assert_eq!(
            last,
            vec!["-H", expected_host, "-P", "5037", "devices", "-l"]
        );
    }
}

#[tokio::test]
async fn wireless_and_usb_hints_never_expose_serial_or_network_address() {
    let fake = Arc::new(Fake::default());
    *fake.devices.lock().unwrap() = "List of devices attached\n192.168.1.42:5555 device model:moto_g54_5G transport_id:9\nadb-MOTO99._adb-tls-connect._tcp. device model:Motorola_Edge transport_id:11\nUSB_SERIAL_99 device usb:14200000 model:Pixel_8 transport_id:7\n\n".to_owned();
    let app = routes(fake.bridge()).layer(Extension(access(true, false)));
    let body = json_body(
        app.clone()
            .oneshot(request(Method::GET, "/", Value::Null))
            .await
            .unwrap(),
    )
    .await;
    let raw = body.to_string();
    assert!(!raw.contains("192.168.1.42"));
    assert!(!raw.contains("5555"));
    assert!(!raw.contains("MOTO99"));
    assert!(!raw.contains("USB_SERIAL_99"));
    assert!(!raw.contains("14200000"));
    let list = body["devices"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[0]["wireless"], true);
    assert_eq!(list[1]["wireless"], true);
    assert_eq!(list[2]["wireless"], false);
    // Requesting a non-existent device ID never falls back to another connected device.
    let missing = app
        .oneshot(request(
            Method::POST,
            "/open",
            json!({"device": "0".repeat(64)}),
        ))
        .await
        .unwrap();
    assert_eq!(missing.status(), 409);
}

#[tokio::test]
async fn read_only_list_timeout_and_unavailable_report_adb_and_recover_stale_signal() {
    let _guard = ADB_SIGNAL_LOCK.lock().await;
    let fake = Arc::new(Fake::default());
    let mut slow_adb = fake.adb();
    slow_adb.delay = Some(Duration::from_millis(80));
    slow_adb.list_timeout = Some(Duration::from_millis(20));
    let slow_bridge = Bridge::with_pause(slow_adb, session::PauseGate::isolated());
    let app = routes(slow_bridge.clone()).layer(Extension(access(true, false)));
    let timed_out = app
        .oneshot(request(Method::GET, "/", Value::Null))
        .await
        .unwrap();
    assert_eq!(timed_out.status(), 504);
    assert_eq!(json_body(timed_out).await, json!({"error": "timeout"}));
    assert_eq!(phone_signal("adb"), Some(ActivityState::Timeout));

    // Once discovery responds again on the same bridge, the stale adb signal recovers.
    let mut fast_bridge = slow_bridge;
    fast_bridge.adb.delay = None;
    fast_bridge.adb.list_timeout = None;
    assert_eq!(fast_bridge.list().await.unwrap().len(), 4);
    assert_eq!(phone_signal("adb"), Some(ActivityState::Recovered));

    // Unavailable discovery reports Offline on fixed "adb" and recovers on healthy list.
    *fake.list_error.lock().unwrap() = Some(Error::Unavailable);
    let unavailable = routes(fast_bridge.clone())
        .layer(Extension(access(true, false)))
        .oneshot(request(Method::GET, "/", Value::Null))
        .await
        .unwrap();
    assert_eq!(unavailable.status(), 503);
    assert_eq!(
        json_body(unavailable).await,
        json!({"error": "unavailable"})
    );
    assert_eq!(phone_signal("adb"), Some(ActivityState::Offline));

    *fake.list_error.lock().unwrap() = None;
    assert_eq!(fast_bridge.list().await.unwrap().len(), 4);
    assert_eq!(phone_signal("adb"), Some(ActivityState::Recovered));
}

#[tokio::test]
async fn device_timeout_ends_nothing_reports_opaque_id_and_recovers_when_stale() {
    let fake = Arc::new(Fake::default());
    let bridge = fake.bridge();
    let devices = bridge.list().await.unwrap();
    let dev_id = devices[0].id.clone();
    let session = bridge.open("a", &dev_id, false).await.unwrap().session;
    bridge.frame("a", &session).await.unwrap();

    *fake.action_error.lock().unwrap() = Some(Error::Timeout);
    assert_eq!(
        bridge
            .act("a", &session, actions::Operation::Tap { x: 0, y: 0 })
            .await
            .unwrap_err(),
        Error::Timeout
    );
    assert_eq!(phone_signal(&dev_id), Some(ActivityState::Timeout));

    *fake.action_error.lock().unwrap() = None;

    // A list that still shows the same device does not prematurely clear its fault.
    bridge.list().await.unwrap();
    assert_eq!(phone_signal(&dev_id), Some(ActivityState::Timeout));

    // When the faulted transport disappears from fresh discovery, the stale signal recovers.
    *fake.devices.lock().unwrap() = "List of devices attached\n\n".to_owned();
    assert!(bridge.list().await.unwrap().is_empty());
    assert_eq!(phone_signal(&dev_id), Some(ActivityState::Recovered));
}

#[tokio::test]
async fn pause_and_fast_resume_prevent_gesture_input_and_file_transfer_replay() {
    let fake = Arc::new(Fake::default());
    let pause = session::PauseGate::isolated();
    let bridge = Bridge::with_pause(fake.adb(), pause.clone());
    let devices = bridge.list().await.unwrap();
    let dev_id = devices[0].id.clone();
    let session = bridge.open("a", &dev_id, true).await.unwrap().session;
    bridge.frame("a", &session).await.unwrap();
    let calls_after_open = fake.calls.lock().unwrap().len();

    // Even a fast pause-then-resume invalidates the prior session and prevents replay.
    pause.set(true);
    pause.set(false);
    let mut photo = vec![255, 216, 255, 192, 0, 11, 8, 0, 1, 0, 1];
    photo.resize(34, 0);
    photo.extend([255, 217]);
    for op in [
        actions::Operation::Tap { x: 0, y: 0 },
        actions::Operation::Text {
            text: "never replay".into(),
        },
        actions::Operation::Draft {
            text: "draft".into(),
            photo: Some(STANDARD.encode(&photo)),
        },
    ] {
        assert_eq!(
            bridge.act("a", &session, op).await.unwrap_err(),
            Error::Gone
        );
    }
    assert_eq!(fake.calls.lock().unwrap().len(), calls_after_open);
    assert_eq!(phone_signal(&dev_id), Some(ActivityState::Cancelled));

    // While actively paused, opening a new session is also rejected.
    pause.set(true);
    assert_eq!(
        bridge.open("a", &dev_id, false).await.err(),
        Some(Error::Gone)
    );
    assert_eq!(phone_signal(&dev_id), Some(ActivityState::Cancelled));

    // After unpausing, fresh discovery recovers the cancelled signal.
    pause.set(false);
    bridge.list().await.unwrap();
    assert_eq!(phone_signal(&dev_id), Some(ActivityState::Recovered));
}

async fn open_usb_session(draft: bool) -> (Arc<Fake>, Bridge, String) {
    let fake = Arc::new(Fake::default());
    let bridge = fake.bridge();
    let devices = bridge.adb.list(&bridge.salt).await.unwrap();
    let session = bridge
        .open("a", &devices[0].id, draft)
        .await
        .unwrap()
        .session;
    (fake, bridge, session)
}

#[tokio::test]
async fn swipe_navigation_keys_and_ascii_text_bounds_are_enforced() {
    let (fake, bridge, session) = open_usb_session(false).await;
    for op in [
        actions::Operation::Swipe {
            x: 0,
            y: 0,
            to_x: 0,
            to_y: 0,
            ms: 250,
        },
        actions::Operation::Key {
            key: actions::Key::Back,
        },
        actions::Operation::Key {
            key: actions::Key::Home,
        },
    ] {
        bridge.act("a", &session, op).await.unwrap();
    }
    let ran = fake.calls.lock().unwrap().join("\n");
    assert!(ran.contains("input swipe 0 0 0 0 250"));
    assert!(ran.contains("input keyevent KEYCODE_BACK"));
    assert!(ran.contains("input keyevent KEYCODE_HOME"));

    assert_eq!(
        bridge
            .act(
                "a",
                &session,
                actions::Operation::Swipe {
                    x: 0,
                    y: 0,
                    to_x: 0,
                    to_y: 0,
                    ms: 6000,
                },
            )
            .await
            .unwrap_err(),
        Error::Invalid
    );
    for bad in ["", &"a".repeat(4097)] {
        assert_eq!(
            bridge
                .act(
                    "a",
                    &session,
                    actions::Operation::Text {
                        text: bad.to_owned(),
                    },
                )
                .await
                .unwrap_err(),
            Error::Text
        );
    }
}

#[tokio::test]
async fn draft_text_only_and_photo_validation_block_exif_and_empty_drafts() {
    let (fake, bridge, session) = open_usb_session(true).await;
    bridge
        .act(
            "a",
            &session,
            actions::Operation::Draft {
                text: "Черновик заметки для ручной проверки".into(),
                photo: None,
            },
        )
        .await
        .unwrap();
    let cmds = fake.calls.lock().unwrap().join("\n");
    assert!(cmds.contains("android.intent.action.SEND") && cmds.contains("-t text/plain"));
    assert!(!cmds.contains("content insert"));

    for bad in ["   ".to_owned(), "x".repeat(3001)] {
        assert_eq!(
            bridge
                .act(
                    "a",
                    &session,
                    actions::Operation::Draft {
                        text: bad,
                        photo: None,
                    },
                )
                .await
                .unwrap_err(),
            Error::Invalid
        );
    }
    let mut exif_jpeg = vec![
        255, 216, 255, 225, 0, 8, 69, 120, 105, 102, 0, 0, 255, 192, 0, 11, 8, 0, 1, 0, 1,
    ];
    exif_jpeg.resize(40, 0);
    exif_jpeg.extend([255, 217]);
    assert_eq!(
        bridge
            .act(
                "a",
                &session,
                actions::Operation::Draft {
                    text: "С фото".into(),
                    photo: Some(STANDARD.encode(&exif_jpeg)),
                },
            )
            .await
            .unwrap_err(),
        Error::Photo
    );
}

#[tokio::test]
async fn failed_open_and_unknown_ids_release_lease_and_bound_faulted_map() {
    let fake = Arc::new(Fake::default());
    let pause = session::PauseGate::isolated();
    let bridge = Bridge::with_pause(fake.adb(), pause.clone());

    // 100 failed opens with non-existent device IDs neither retain a dead Lease nor grow faulted map.
    for i in 0..100_u32 {
        let missing = format!("{i:064x}");
        assert_eq!(
            bridge.open("a", &missing, false).await.err(),
            Some(Error::Changed)
        );
    }
    assert_eq!(bridge.debug_state_counts(), (false, 0));

    // Even under pause bursts with distinct IDs, faulted map stays strictly bounded (<= 64)
    // with deterministic FIFO eviction (oldest entries evicted, newest preserved).
    pause.set(true);
    for i in 0..90_u32 {
        let id = format!("{i:064x}");
        assert_eq!(bridge.open("a", &id, false).await.err(), Some(Error::Gone));
    }
    let (has_lease, faulted) = bridge.debug_state_counts();
    assert!(!has_lease);
    assert_eq!(faulted, 64, "faulted map should cap at 64, got {faulted}");
    assert!(!bridge.debug_faulted_contains(&format!("{:064x}", 0_u32)));
    assert!(bridge.debug_faulted_contains(&format!("{:064x}", 89_u32)));
}
