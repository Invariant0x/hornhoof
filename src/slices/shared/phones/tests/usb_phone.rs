//! A USB phone with an `Override size`. The fixtures have the exact shape of
//! output captured on 2026-12-20 from a real phone (`adb devices -l`, the
//! identity probe, `wm size`: spacing, line order, empty qemu line, two size
//! lines), but every value is a made-up stand-in. They must parse, bind, act,
//! fail and recover. No device and no real adb run here.
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

const SERIAL: &str = "Q1ABC12345678901";
const FIRST_TRANSPORT: u32 = 41;
const DEVICES: &str = include_str!("fixtures/usb-phone/devices-l.txt");
const IDENTITY: &str = include_str!("fixtures/usb-phone/identity.txt");
const WM_SIZE: &str = include_str!("fixtures/usb-phone/wm-size.txt");

fn fixture(raw: &str) -> String {
    raw.replace("<serial>", SERIAL)
}

fn size_line(prefix: &str) -> Option<(u32, u32)> {
    let (w, h) = WM_SIZE
        .lines()
        .find_map(|line| line.strip_prefix(prefix))?
        .split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

// The physical panel (1000x2000) is not what screencap and `input` use: with
// an `Override size` both work in that logical space (750x1500).
fn physical() -> (u32, u32) {
    size_line("Physical size: ").unwrap()
}

fn screen() -> (u32, u32) {
    size_line("Override size: ").unwrap_or_else(physical)
}

// The smallest PNG the slice accepts, with the stand-in screen size.
fn png() -> Vec<u8> {
    let (w, h) = screen();
    let mut out = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    out.extend(w.to_be_bytes());
    out.extend(h.to_be_bytes());
    out.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    out.extend(b"\x00\x00\x00\x00IEND\xaeB\x60\x82");
    out
}

/// A USB phone that can be unplugged and plugged back with a new transport id.
struct Phone {
    plugged: AtomicBool,
    transport: AtomicU32,
    calls: Mutex<Vec<String>>,
}

impl Phone {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            plugged: AtomicBool::new(true),
            transport: AtomicU32::new(FIRST_TRANSPORT),
            calls: Mutex::default(),
        })
    }

    fn plug(&self, plugged: bool) {
        if plugged && !self.plugged.load(Ordering::SeqCst) {
            self.transport.fetch_add(1, Ordering::SeqCst);
        }
        self.plugged.store(plugged, Ordering::SeqCst);
    }

    fn bridge(self: &Arc<Self>) -> session::Bridge {
        let phone = self.clone();
        let adb = adb::Adb {
            mock: Some(Arc::new(move |args, _| {
                if !phone.plugged.load(Ordering::SeqCst) {
                    return match args[4] {
                        "devices" => Ok(b"List of devices attached\n\n".to_vec()),
                        _ => Err(Error::Unavailable),
                    };
                }
                let transport = phone.transport.load(Ordering::SeqCst).to_string();
                if args[4] == "devices" {
                    return Ok(format!("{}\n", fixture(DEVICES))
                        .replace(
                            &format!("transport_id:{FIRST_TRANSPORT}"),
                            &format!("transport_id:{transport}"),
                        )
                        .into_bytes());
                }
                assert_eq!((args[4], args[5]), ("-t", transport.as_str()));
                if args[6] == "exec-out" {
                    assert_eq!(&args[7..], ["screencap", "-p"]);
                    return Ok(png());
                }
                assert_eq!(&args[6..8], ["shell", "-T"]);
                phone.calls.lock().unwrap().push(args[8].to_owned());
                if args[8].starts_with("getprop") {
                    return Ok(fixture(IDENTITY).into_bytes());
                }
                Ok(Vec::new())
            })),
            platform: None,
            ..adb::Adb::default()
        };
        session::Bridge::with_pause(adb, session::PauseGate::isolated())
    }

    fn inputs(&self) -> Vec<String> {
        let calls = self.calls.lock().unwrap();
        calls
            .iter()
            .filter(|c| !c.starts_with("getprop"))
            .cloned()
            .collect()
    }
}

// A phone on the cable and the bridge that watches it.
fn plugged_phone() -> (Arc<Phone>, session::Bridge) {
    let phone = Phone::new();
    let bridge = phone.bridge();
    (phone, bridge)
}

fn key(key: actions::Key) -> actions::Operation {
    actions::Operation::Key { key }
}

// The first listed phone, selected: its id and the new session.
async fn selected(bridge: &session::Bridge) -> (String, String) {
    let id = bridge.list().await.unwrap()[0].id.clone();
    let session = bridge.open("a", &id, false).await.unwrap().session;
    (id, session)
}

async fn act(bridge: &session::Bridge, session: &str, op: actions::Operation) -> Result<()> {
    let (frame, _) = bridge.frame("a", session).await?;
    bridge.act("a", session, frame, op).await
}

#[test]
fn captured_output_is_accepted_and_keeps_the_serial_private() {
    let (w, h) = screen();
    assert!(w > 0 && h > w, "a portrait phone: {w}x{h}");
    assert_eq!((w, h), (750, 1500));
    assert_ne!(physical(), (w, h), "the phone runs with an Override size");
    assert_eq!(actions::dimensions(&png()), Ok(actions::Size(w, h)));
    let listing = fixture(DEVICES);
    assert!(listing.contains(SERIAL) && listing.contains("usb:"));
    assert!(!DEVICES.contains(SERIAL) && !IDENTITY.contains(SERIAL));
}

#[tokio::test]
async fn usb_phone_is_listed_ready_and_bound_by_its_physical_identity() {
    let (_, bridge) = plugged_phone();
    let devices = bridge.list().await.unwrap();
    assert_eq!(devices.len(), 1);
    let device = &devices[0];
    assert_eq!(device.status, "device");
    assert!(!device.wireless);
    assert_eq!(device.model.as_deref(), Some("Test Phone"));
    assert_eq!(device.id.len(), 64);
    assert!(!device.id.contains(SERIAL));
    let opened = bridge.open("a", &device.id, false).await.unwrap();
    assert_eq!(opened.binding.identity.user, 0);
}

#[tokio::test]
async fn official_actions_use_only_the_fixed_input_forms_one_frame_each() {
    let (phone, bridge) = plugged_phone();
    let (_, session) = selected(&bridge).await;
    let (frame, _) = bridge.frame("a", &session).await.unwrap();
    let home = key(actions::Key::Home);
    bridge.act("a", &session, frame, home).await.unwrap();
    // The frame was consumed by the action: the same number is not reusable.
    let again = key(actions::Key::Back);
    assert_eq!(
        bridge.act("a", &session, frame, again).await.unwrap_err(),
        Error::Stale
    );
    act(&bridge, &session, key(actions::Key::Back))
        .await
        .unwrap();
    let (w, h) = screen();
    // Inside the physical panel but outside the logical space `input` uses.
    let (pw, ph) = physical();
    let (ox, oy) = (900_u16, 1800_u16);
    assert!(u32::from(ox) < pw && u32::from(oy) < ph && u32::from(ox) >= w);
    let outside = actions::Operation::Tap { x: ox, y: oy };
    assert_eq!(
        act(&bridge, &session, outside).await.unwrap_err(),
        Error::Invalid
    );
    assert!(phone.inputs().iter().all(|c| !c.starts_with("input tap")));
    let (x, y) = (w as u16 / 2, h as u16 / 2);
    act(&bridge, &session, actions::Operation::Tap { x, y })
        .await
        .unwrap();
    let swipe = actions::Operation::Swipe {
        x,
        y,
        to_x: x,
        to_y: y / 2,
        ms: 300,
    };
    act(&bridge, &session, swipe).await.unwrap();
    let text = actions::Operation::Text {
        text: "hornhoof".into(),
    };
    act(&bridge, &session, text).await.unwrap();
    assert_eq!(
        phone.inputs(),
        [
            "input keyevent KEYCODE_HOME".to_owned(),
            "input keyevent KEYCODE_BACK".to_owned(),
            format!("input tap {x} {y}"),
            format!("input swipe {x} {y} {x} {} 300", y / 2),
            r#"while IFS= read -r line; do input text "$line" || exit 1; done"#.to_owned(),
        ]
    );
}

#[tokio::test]
async fn unplugging_ends_control_and_a_new_plug_needs_a_new_selection() {
    let (phone, bridge) = plugged_phone();
    let (old_id, session) = selected(&bridge).await;
    bridge.frame("a", &session).await.unwrap();

    phone.plug(false);
    assert!(bridge.list().await.unwrap().is_empty());
    assert_eq!(
        bridge.frame("a", &session).await.unwrap_err(),
        Error::Changed
    );
    assert_eq!(bridge.frame("a", &session).await.unwrap_err(), Error::Gone);
    assert_eq!(
        bridge.open("a", &old_id, false).await.err(),
        Some(Error::Changed)
    );

    // Recovery: the same phone is back, but ADB gave it a new transport. The
    // old selection and the old session stay dead; only a fresh one works.
    phone.plug(true);
    let devices = bridge.list().await.unwrap();
    assert_eq!(devices.len(), 1);
    assert_ne!(devices[0].id, old_id);
    assert_eq!(
        bridge.open("a", &old_id, false).await.err(),
        Some(Error::Changed)
    );
    assert_eq!(bridge.frame("a", &session).await.unwrap_err(), Error::Gone);
    let fresh = bridge
        .open("a", &devices[0].id, false)
        .await
        .unwrap()
        .session;
    assert_ne!(fresh, session);
    // The dead session does not come back to life once a new one is open.
    assert_eq!(bridge.frame("a", &session).await.unwrap_err(), Error::Gone);
    act(&bridge, &fresh, key(actions::Key::Home)).await.unwrap();
    assert_eq!(phone.inputs(), ["input keyevent KEYCODE_HOME"]);
}
