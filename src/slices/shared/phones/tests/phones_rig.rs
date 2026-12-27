//! Support of the phone registry and lending tests: a stand-in adb that lists what a test says, the machines that say what
//! a test says, the people of the project and the calls a client makes. Every serial, model and name here is made up, and
//! the records live in a temporary store of the test.
use super::super::TempDir;
use super::keys::Keys;
use super::lending::{Lending, Machine, Work};
use super::registry::{Holds, Phone, Registry, SLICE_ID};
use super::tests::{json_body, request};
use super::*;
use app_platform::storage::{DEFAULT_QUOTA_BYTES, Store};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tower::ServiceExt;

// A USB phone and one on Wi-Fi, each with a transport of its own.
pub(super) const TWO: &str = "List of devices attached\nUSBPHONE01 device usb:1-1 model:Usb_One transport_id:7\n192.0.2.7:5555 device model:Wifi_Two transport_id:11\n\n";
// The same USB phone under another serial (another cable), and the Wi-Fi phone gone.
pub(super) const MOVED: &str =
    "List of devices attached\nUSBPHONE09 device usb:1-2 model:Usb_One transport_id:7\n\n";
pub(super) const MOVED_AGAIN: &str =
    "List of devices attached\nUSBPHONE10 device usb:1-3 model:Usb_One transport_id:7\n\n";
// The serial of the first phone, now answered by the other physical phone.
pub(super) const SWAPPED: &str =
    "List of devices attached\nUSBPHONE01 device usb:1-1 model:Usb_One transport_id:11\n\n";
pub(super) const NO_PHONE: &str = "List of devices attached\n\n";
pub(super) const OFFLINE: &str = "List of devices attached\nUSBPHONE01 offline transport_id:7\n\n";
pub(super) const UNAUTHORIZED: &str =
    "List of devices attached\nUSBPHONE01 unauthorized transport_id:7\n\n";

/// What the stand-in answers to the identity question of a transport: serial, maker, emulator flag, Android user.
pub(super) fn identity_of(transport: &str) -> Vec<u8> {
    match transport {
        "7" | "8" => b"PHONEAAA1\nBrand\n\n0\n".to_vec(),
        // Two phones that call themselves the same.
        "21" => b"PHONECCC3\nBrand\n\n0\nGalaxy S24+\n".to_vec(),
        "22" => b"PHONEDDD4\nBrand\n\n0\nGalaxy S24+\n".to_vec(),
        // An emulator: the kernel says qemu.
        "9" => b"EMUPHONE01\nGoogle\n1\n0\n".to_vec(),
        // A crowd of phones, each its own: the serial is the transport's.
        n if n.len() == 3 => format!("CROWD{n}\nMaker\n\n0\n").into_bytes(),
        _ => b"PHONEBBB2\nMaker\n\n0\n".to_vec(),
    }
}
/// The keys of the tests: the hash of what the phone says it is, as the registry made it before the machines did.
pub(super) struct Made;
impl Keys for Made {
    fn key(&self, maker: &str, serial: &str) -> Result<String> {
        Ok(format!(
            "{:x}",
            Sha256::digest(format!("android:{maker}:{serial}"))
        ))
    }
}
pub(super) use super::phones_found::*;
pub(super) use super::phones_stand::Stand;

/// Whether an agent holds every phone of a registry test of its own.
#[derive(Default)]
pub(super) struct Fixed {
    pub(super) held: AtomicBool,
}
impl Holds for Fixed {
    fn held(&self, _: &str) -> bool {
        self.held.load(Ordering::SeqCst)
    }
}

/// What the machines say of themselves: whatever the test sets.
#[derive(Default)]
pub(super) struct Facts {
    machines: Mutex<HashMap<String, Machine>>,
}
impl Facts {
    pub(super) fn machine(&self, id: &str, state: Machine) {
        self.machines.lock().unwrap().insert(id.into(), state);
    }
}
impl Work for Facts {
    fn machine(&self, machine: &str) -> Machine {
        let machines = self.machines.lock().unwrap();
        machines.get(machine).copied().unwrap_or(Machine::Offline)
    }
}

pub(super) struct Rig {
    folder: TempDir,
    pub(super) stand: Stand,
    pub(super) fixed: Arc<Fixed>,
    pub(super) facts: Arc<Facts>,
    /// What this process has seen of how adb names the phones: shared by the registries of the rig, one process.
    names: Arc<registry::Names>,
}
pub(super) fn rig() -> Rig {
    // A refusal names the member who holds the phone, and reading the name asks the catalog.
    super::super::ensure_catalog();
    let rig = Rig {
        folder: super::super::resources().temp("phones-registry").unwrap(),
        stand: Stand::default(),
        fixed: Arc::default(),
        facts: Arc::default(),
        names: Arc::default(),
    };
    rig.stand.show(TWO);
    rig
}
impl Rig {
    fn open(&self) -> registry::Open {
        let root: PathBuf = self.folder.path().to_path_buf();
        Arc::new(move || Store::new(root.clone(), DEFAULT_QUOTA_BYTES).for_slice(SLICE_ID))
    }
    /// The registry of one project over this rig's store; two projects over it share the file, not the phones.
    pub(super) fn registry(&self, project: &str) -> Registry {
        let mut registry = self.cold(project);
        registry.names = self.names.clone();
        registry
    }
    /// The registry of a process that has just started: the store, and nothing seen of adb yet.
    pub(super) fn cold(&self, project: &str) -> Registry {
        Registry::new(project, self.open(), self.fixed.clone())
    }
    /// The lending of one project over this rig's store and the machines of the test.
    pub(super) fn lending(&self, project: &str) -> Lending {
        self.lending_over(project, self.facts.clone())
    }
    /// The same over other machines (the ones the bridge is joined to).
    pub(super) fn lending_over(&self, project: &str, work: Arc<dyn Work>) -> Lending {
        let mut lending = Lending::new(project, self.open(), work);
        lending.registry.names = self.names.clone();
        lending
    }
    /// The file the registry keeps its phones in, as the store has it.
    pub(super) fn stored(&self) -> String {
        let store = (self.open())().unwrap();
        let book = store.read_json::<Value>(registry::PATH).unwrap();
        book.unwrap().to_string()
    }
    pub(super) fn bridge(&self, registry: Registry) -> Bridge {
        let mut bridge = Bridge::with_pause(self.stand.adb(), session::PauseGate::isolated());
        bridge.registry = registry;
        bridge.keys = Arc::new(Made);
        bridge
    }
    /// A bridge whose registry and lending are this one.
    pub(super) fn bridge_on(&self, lending: &Lending) -> Bridge {
        let mut bridge = self.bridge(lending.registry.clone());
        bridge.lending = lending.clone();
        bridge.connect();
        bridge
    }
    pub(super) fn local(&self) -> Bridge {
        self.bridge(self.registry(registry::LOCAL))
    }
}

pub(super) fn principal(id: &str, owner: bool) -> Principal {
    Principal {
        id: id.into(),
        name: format!("Person {id}"),
        email: String::new(),
        owner,
    }
}
pub(super) fn who(id: &str, owner: bool) -> Access {
    Access {
        external: false,
        user: Some(principal(id, owner)),
        begin: Arc::new(|_| None),
        end: Arc::new(String::new),
    }
}
pub(super) fn outsider() -> Access {
    Access {
        external: true,
        ..who("captain", true)
    }
}
pub(super) fn nobody() -> Access {
    Access {
        user: None,
        ..who("captain", true)
    }
}
pub(super) fn captain() -> Access {
    who("captain", true)
}

pub(super) async fn call(
    bridge: &Bridge,
    access: Access,
    method: Method,
    path: &str,
    data: Value,
) -> (u16, Value) {
    let response = routes(bridge.clone())
        .layer(Extension(access))
        .oneshot(request(method, path, data))
        .await
        .unwrap();
    (response.status().as_u16(), json_body(response).await)
}
/// The id the client is given for the listed phone of this model.
pub(super) async fn listed(bridge: &Bridge, model: &str) -> String {
    let (status, body) = call(bridge, captain(), Method::GET, "/", Value::Null).await;
    assert_eq!(status, 200);
    body["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["model"] == model)
        .unwrap_or_else(|| panic!("{model} is listed"))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}
pub(super) async fn add_phone(
    bridge: &Bridge,
    access: Access,
    model: &str,
    name: &str,
) -> (u16, Value) {
    let device = listed(bridge, model).await;
    call(
        bridge,
        access,
        Method::POST,
        "/phones",
        json!({"device": device, "name": name}),
    )
    .await
}
pub(super) async fn views(bridge: &Bridge, access: Access) -> Vec<Value> {
    let (status, body) = call(bridge, access, Method::GET, "/phones", Value::Null).await;
    assert_eq!(status, 200);
    body["phones"].as_array().unwrap().clone()
}
/// A phone of the second person, kept in the registry of this rig: it is not the owner's own.
pub(super) fn mates_phone(rig: &Rig) -> (Registry, Phone) {
    let registry = rig.registry(registry::LOCAL);
    let phone = registry
        .register(
            &principal("mate", false),
            found_first("USBPHONE01"),
            "Mate phone",
        )
        .unwrap();
    (registry, phone)
}
