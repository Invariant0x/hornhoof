//! Connecting a phone over Wi-Fi (Android's wireless debugging): paired by the code it shows or by the QR it
//! scanned, found on the computer's adb, and put into the project. This computer and every computer of the project
//! that is on line are asked at once: the one that sees the phone pairs it. The code goes into no log and no record.
use super::{
    Error, Result,
    adb::Device,
    fleet::{Guard, Sight},
    lending::Machine,
    mdns,
    presence,
    registry::{self, CONNECT_SERVICE, Found, PAIRING_SERVICE, Phone},
    session::Bridge,
    view,
};
use app_core::access::Principal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};
use tokio::{task::JoinSet, time::sleep};

/// The key an order to pair goes under: it is for a computer, there is no phone yet.
pub(super) const NO_PHONE: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

/// The names the window's QR gives a phone; a code typed by hand is not tried on them.
const QR_NAME: &str = "hornhoof-";
/// So many looks, a second apart: for the phone's announcement of the code, and for the phone to connect.
const LOOKS_FOR_CODE: usize = 5;
const LOOKS_FOR_PHONE: usize = 10;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pairing {
    /// The six digits of the phone, or the password of the QR.
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    /// The name the QR gave the phone.
    #[serde(skip_serializing_if = "Option::is_none")]
    service: Option<String>,
}
impl Pairing {
    fn checked(&self) -> Result<Option<SocketAddr>> {
        let word = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if self.code.as_deref().is_some_and(|c| !word(c))
            || self
                .service
                .as_deref()
                .is_some_and(|s| !word(s) || !s.starts_with(QR_NAME))
        {
            return Err(Error::Invalid);
        }
        let address = self
            .address
            .as_deref()
            .map(str::parse::<SocketAddr>)
            .transpose();
        address.map_err(|_| Error::Invalid)
    }
}

/// How the phone that was just paired or connected is told among the listed ones.
struct Wanted {
    guid: Option<String>,
    address: SocketAddr,
}
impl Wanted {
    fn is(&self, device: &Device) -> bool {
        let at = |s: &str| {
            s.parse::<SocketAddr>()
                .is_ok_and(|a| a.ip() == self.address.ip())
        };
        self.guid
            .as_deref()
            .is_some_and(|guid| device.serial.starts_with(guid))
            || at(&device.serial)
    }
}

/// The phones that show a code right now, as adb's mDNS tells: the one the QR named, or all shown by hand.
async fn showing(bridge: &Bridge, service: Option<&str>) -> Vec<SocketAddr> {
    let looks = if service.is_some() { 1 } else { LOOKS_FOR_CODE };
    for look in 0..looks {
        if look > 0 {
            sleep(Duration::from_secs(1)).await;
        }
        let seen: Vec<SocketAddr> = bridge
            .adb
            .mdns()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.kind == PAIRING_SERVICE)
            .filter(|s| match service {
                Some(name) => s.instance == name,
                None => !s.instance.starts_with(QR_NAME),
            })
            .map(|s| s.address)
            .collect();
        if !seen.is_empty() {
            return seen;
        }
    }
    Vec::new()
}

/// Pairs with whichever of the phones showing a code takes this one.
async fn paired(bridge: &Bridge, code: &str, at: Vec<SocketAddr>) -> Result<Wanted> {
    // A phone that answered and refused tells more than one that did not answer.
    let mut why = Error::NotSeen;
    for address in at {
        match bridge.adb.pair(address, code).await {
            Ok(Some(guid)) => {
                return Ok(Wanted {
                    guid: Some(guid),
                    address,
                });
            }
            Ok(None) => why = Error::Code,
            Err(Error::NotSeen) => {}
            Err(err) => return Err(err),
        }
    }
    Err(why)
}

/// The phone, once adb lists it ready; one it has not connected to by itself is asked to.
async fn arrived(bridge: &Bridge, wanted: &Wanted) -> Result<Device> {
    let wait = async {
        for look in 0..LOOKS_FOR_PHONE {
            if look > 0 {
                sleep(Duration::from_secs(1)).await;
            }
            let devices = view::listed(bridge, true).await.devices;
            if let Some(device) = devices
                .into_iter()
                .find(|d| d.status == "device" && wanted.is(d))
            {
                return Ok(device);
            }
            let mut same = bridge.adb.mdns().await.unwrap_or_default();
            same.retain(|s| {
                s.kind == CONNECT_SERVICE
                    && (Some(&s.instance) == wanted.guid.as_ref()
                        || s.address.ip() == wanted.address.ip())
            });
            // A server behind Docker's bridge hears no announcement: the phone is asked itself.
            if same.is_empty() {
                let at = SocketAddr::new(wanted.address.ip(), bridge.adb.asks);
                same = mdns::ask(at).await;
            }
            for service in same {
                bridge.adb.connect(service.address).await?;
            }
        }
        Err(Error::PairedUnseen)
    };
    let Ok(until) = super::driver::DEADLINE.try_with(|d| *d) else {
        return wait.await;
    };
    // Leave time to report `paired_unseen` before the order's deadline expires.
    let left = until.saturating_duration_since(Instant::now());
    let budget = left - Duration::from_secs(1).min(left / 2);
    if budget.is_zero() {
        return Err(Error::PairedUnseen);
    }
    tokio::time::timeout(budget, wait)
        .await
        .unwrap_or(Err(Error::PairedUnseen))
}

/// Pairs (with a code) or only connects (to a typed address) on the adb of this computer: the phone, ready.
pub(super) async fn join(bridge: &Bridge, asked: &Pairing) -> Result<Device> {
    let address = asked.checked()?;
    // An adb that does not answer sees no phone; the window says why.
    if view::listed(bridge, true).await.down {
        return Err(Error::NotThere(presence::Problem::AdbDown));
    }
    // An ADB server before version 30 has neither pairing nor mDNS: such a computer takes no code and says nothing.
    if asked.code.is_some() && bridge.adb.mdns().await.is_err() {
        return Err(Error::Unavailable);
    }
    if bridge.pause.is_paused() {
        return Err(Error::Gone);
    }
    let wanted = match (&asked.code, address) {
        (Some(code), Some(address)) => paired(bridge, code, vec![address]).await?,
        (Some(code), None) => {
            let at = showing(bridge, asked.service.as_deref()).await;
            if bridge.pause.is_paused() {
                return Err(Error::Gone);
            }
            paired(bridge, code, at).await?
        }
        (None, Some(address)) => {
            // Silence at a typed address is a phone not seen, as with a code.
            bridge.adb.connect(address).await.map_err(|err| match err {
                Error::Timeout => Error::NotSeen,
                err => err,
            })?;
            Wanted {
                guid: None,
                address,
            }
        }
        (None, None) => return Err(Error::Invalid),
    };
    if bridge.pause.is_paused() {
        return Err(Error::Gone);
    }
    arrived(bridge, &wanted).await
}

/// The phone a computer joined, and the model it names.
async fn here(bridge: Bridge, asked: Pairing) -> Result<(Found, Option<String>)> {
    let device = join(&bridge, &asked).await?;
    let found = registry::found(&bridge.adb, &bridge.salt, &*bridge.keys, &device.id).await?;
    let own = bridge.adb.identity(device.transport).await?.name;
    Ok((found, own.or(device.model)))
}
/// The same, asked of another computer. One that does not answer, or is too old to know the order, did not see it.
async fn there(
    bridge: Bridge,
    machine: String,
    asked: Pairing,
    epoch: u64,
) -> Result<(Found, Option<String>)> {
    let order = json!({ "pair": asked });
    let pause = bridge.pause.clone();
    let guard: Guard = Box::new(move || {
        (!pause.paused_since(epoch))
            .then_some(())
            .ok_or(Error::Gone)
    });
    let said = bridge.fleet.order(&machine, NO_PHONE, order, guard).await;
    let said = String::from_utf8(said.map_err(|_| Error::NotSeen)?).map_err(|_| Error::NotSeen)?;
    match said.as_str() {
        "code" => Err(Error::Code),
        "cannot" => Err(Error::Unavailable),
        "paired_unseen" => Err(Error::PairedUnseen),
        said => {
            let (key, model) = said.split_once(' ').ok_or(Error::NotSeen)?;
            let found = Found {
                machine: Some(machine),
                serial: String::new(),
                hardware_key: key.to_owned(),
            };
            Ok((found, Some(model.to_owned()).filter(|m| !m.is_empty())))
        }
    }
}
/// How much a failure tells: a computer that did not see the phone never hides one where the code was wrong.
fn told(err: &Error) -> u8 {
    match err {
        Error::Code => 3,
        Error::PairedUnseen => 2,
        Error::NotSeen => 1,
        _ => 0,
    }
}
/// The computers of the project that are on line and report phones: they have an adb.
fn others(bridge: &Bridge) -> Vec<String> {
    let work = bridge.lending.work();
    let sight = Sight::new(&*bridge.fleet, &*work);
    let on = |m: &String| sight.state(m) == Machine::Online && sight.phones(m).is_some();
    bridge.fleet.machines().into_iter().filter(on).collect()
}

/// Asks every computer at once, takes the first that joined the phone, and connects it to the project.
pub(super) async fn pair(bridge: &Bridge, who: &Principal, asked: Pairing) -> Result<Phone> {
    asked.checked()?;
    if bridge.pause.is_paused() {
        return Err(Error::Gone);
    }
    let epoch = bridge.pause.epoch();
    // Our own server in a bridged container hears no announcement, so with no other computer a QR leads nowhere.
    if asked.service.is_some() && bridge.adb.own.is_some() && others(bridge).is_empty() {
        return Err(Error::NoQr);
    }
    let mut tries = JoinSet::new();
    tries.spawn(here(bridge.clone(), asked.clone()));
    for machine in others(bridge) {
        tries.spawn(there(bridge.clone(), machine, asked.clone(), epoch));
    }
    let mut worst: Option<Error> = None;
    while let Some(tried) = tries.join_next().await {
        match tried.map_err(|_| Error::Unavailable)? {
            Ok((found, model)) => {
                if bridge.pause.paused_since(epoch) {
                    return Err(Error::Gone);
                }
                let name = model.as_deref().unwrap_or("Android");
                let added = bridge.registry.register(who, found, name)?;
                if added.lending {
                    return Ok(added);
                }
                return bridge.registry.set_lending(&added.id, true);
            }
            Err(err) if worst.as_ref().is_none_or(|w| told(&err) > told(w)) => worst = Some(err),
            Err(_) => {}
        }
    }
    Err(worst.unwrap_or(Error::Unavailable))
}
