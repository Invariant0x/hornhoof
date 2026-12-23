//! What a person is told of a phone of the project (V1 store.ts phoneView). How adb names the phone (its serial or
//! address) and its physical key go to nobody, not even to the phone's own person.
use super::{
    Result,
    adb::Device,
    fleet::Sight,
    lines, nearby,
    presence::{self, Connection, Listing},
    registry::{Holds, Phone},
    session::Bridge,
};
use app_core::access::Principal;
use serde_json::{Value, json};

/// What adb lists now. A server that does not answer lists nothing, and says so: every phone is then away.
pub(super) async fn listed(bridge: &Bridge, wanted: bool) -> Listing {
    if !wanted {
        return Listing {
            devices: Vec::new(),
            down: false,
            unnamed: false,
        };
    }
    let listing = match bridge.adb.list(&bridge.salt).await {
        Ok(devices) => {
            nearby::recognize(bridge, &devices).await;
            Listing {
                unnamed: devices
                    .iter()
                    .any(|d| d.status == "device" && !bridge.registry.names.knows(&d.serial)),
                devices,
                down: false,
            }
        }
        Err(_) => Listing {
            devices: Vec::new(),
            down: true,
            unnamed: false,
        },
    };
    // A taking is answered from the last look.
    *bridge.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(listing.clone());
    listing
}

/// Every phone of the project as it is seen now.
pub(super) async fn all(bridge: &Bridge) -> Result<Vec<Value>> {
    let any = !bridge.registry.list()?.is_empty();
    let listing = listed(bridge, any).await;
    let work = bridge.lending.work();
    let sight = Sight::new(&*bridge.fleet, &*work);
    let phones = bridge.registry.list()?;
    Ok(phones
        .iter()
        .map(|p| of(bridge, p, &listing, &sight))
        .collect())
}
/// One phone as it is seen now.
pub(super) async fn one(bridge: &Bridge, phone: &Phone) -> Value {
    let listing = listed(bridge, true).await;
    let work = bridge.lending.work();
    let sight = Sight::new(&*bridge.fleet, &*work);
    let phone = bridge
        .registry
        .get(&phone.id)
        .unwrap_or_else(|_| phone.clone());
    of(bridge, &phone, &listing, &sight)
}

/// Attribution is personal.
pub(super) fn seen_by(bridge: &Bridge, me: &Principal, mut view: Value) -> Value {
    let id = view["id"].as_str().unwrap_or_default();
    let phone = bridge.registry.get(id).ok();
    if let (Some(phone), Some(object)) = (phone, view.as_object_mut())
        && phone.owner == me.id
    {
        object.insert("mine".into(), json!(true));
    }
    view
}

/// offline: it is not there ready. owner: its person stopped it. busy: a session holds it. available: free.
fn of(bridge: &Bridge, phone: &Phone, listed: &Listing, sight: &Sight) -> Value {
    let link = bridge.link(phone, listed, sight);
    let holds: &dyn Holds = &*bridge.registry.holds;
    let (model, transport) = presence::kind(phone, listed, sight);
    let online = link.connection == Connection::Ready;
    let state = if !online {
        "offline"
    } else if !phone.lending {
        "owner"
    } else if holds.held(&phone.id) {
        "busy"
    } else {
        "available"
    };
    let mut view = json!({
        "id": phone.id,
        "name": phone.name,
        "owner": {"id": phone.owner, "name": phone.owner_name},
        "machine": phone.machine,
        "model": model,
        "transport": transport,
        "lending": phone.lending,
        "state": state,
        "online": online,
        "connection": link.connection.name(),
        "problem": link.problem.map(|p| p.name()),
    });
    if let Some(agent) = bridge.lending.holder(&phone.id) {
        view["holder"] = lines::name_of(&agent).into();
    }
    // What the person's screen of a phone of this computer is opened by.
    let here =
        |d: &&Device| phone.machine.is_none() && d.status == "device" && d.serial == phone.serial;
    if let Some(device) = listed.devices.iter().find(here) {
        view["screen"] = device.id.clone().into();
    }
    view
}
