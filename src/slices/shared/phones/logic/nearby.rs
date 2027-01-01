//! The phones seen on and around this computer that the project does not have: ready ones, cables not yet allowed,
//! and phones that announce wireless debugging and are not paired.
use super::{
    Result,
    adb::{Device, Service},
    fleet::Sight,
    mdns,
    registry::{self, Phone},
    session::Bridge,
    view,
};
use futures_util::future::join_all;
use serde_json::{Value, json};
use std::collections::HashSet;

/// Asks a listed phone who it is, once: its key and its name are kept in memory.
pub(super) async fn ask(bridge: &Bridge, device: &Device) {
    let names = &bridge.registry.names;
    if names.was_asked(&device.serial) {
        return;
    }
    let Ok(who) = bridge.adb.identity(device.transport).await else {
        return;
    };
    // Asked even when there is no key yet; another key of the project forgets that, and it is asked again.
    names.ask(&device.serial, "", who.name.clone());
    if let Ok(key) = bridge.keys.key(&who.maker, &who.serial) {
        names.ask(&device.serial, &key, who.name);
    }
}
/// When a phone of this computer is not under its name any more (after a start, its cable pulled, Wi-Fi left), asks
/// the unknown ones and gives the registry the name adb lists it by now. No phone is asked while all are where they
/// were: this runs before every command of an agent.
///
/// A phone carried by cable between this computer and another is followed here, where adb was just looked at: from
/// here when adb no longer lists it and exactly one machine reports it, back here when no machine reports it and adb
/// lists the phone with its key. One both see stays where it is recorded. Who holds it keeps it.
pub(super) async fn recognize(bridge: &Bridge, devices: &[Device]) {
    let names = &bridge.registry.names;
    let Ok(phones) = bridge.registry.list() else {
        return;
    };
    let ready = || devices.iter().filter(|d| d.status == "device");
    let gone = |p: &Phone| !ready().any(|d| d.serial == p.serial);
    let lost: Vec<(&Phone, Vec<String>)> = {
        let work = bridge.lending.work();
        let sight = Sight::new(&*bridge.fleet, &*work);
        let reports = |p: &Phone| sight.reporting(&p.hardware_key).into_iter().map(|r| r.0);
        let at = phones.iter().map(|p| (p, reports(p).collect::<Vec<_>>()));
        at.filter(|(p, at)| {
            p.machine
                .as_ref()
                .map_or_else(|| gone(p), |_| at.is_empty())
        })
        .collect()
    };
    if lost.is_empty() {
        return;
    }
    // One that may have come from another computer is known by its key alone: a name noted before proves nothing.
    let returning = lost.iter().any(|(p, _)| p.machine.is_some());
    for device in ready().filter(|d| returning || !names.knows(&d.serial)) {
        ask(bridge, device).await;
    }
    // A ready phone that did not say who it is may be any of them: then none is said to have left.
    let sure = ready().all(|d| names.knows(&d.serial) || names.asked(&d.serial).is_some());
    for (phone, at) in lost {
        let same = |d: &&Device| names.asked(&d.serial).as_ref() == Some(&phone.hardware_key);
        let listed = devices.iter().any(|d| d.serial == phone.serial);
        match (ready().find(same), &phone.machine, at.as_slice()) {
            (Some(device), from, _) => {
                if from.is_some() {
                    // A record that cannot be written now is moved at the next look.
                    let _ = bridge.registry.attach(&phone.id, None);
                }
                names.note(&phone.hardware_key, &device.serial);
            }
            (None, None, [machine]) if sure && !listed => {
                let _ = bridge.registry.attach(&phone.id, Some(machine));
            }
            _ => {}
        }
    }
}
/// Marks the phones of this computer that are seen connected and have no mark yet.
async fn remember(bridge: &Bridge, devices: &[Device], known: &[Phone]) {
    let names = &bridge.registry.names;
    for phone in known
        .iter()
        .filter(|p| p.machine.is_none() && p.serial_mark.is_none())
    {
        let same = |d: &&Device| {
            d.status == "device" && names.asked(&d.serial).as_ref() == Some(&phone.hardware_key)
        };
        let Some(device) = devices.iter().find(same) else {
            continue;
        };
        let Ok(who) = bridge.adb.identity(device.transport).await else {
            continue;
        };
        if let Some(mark) = mark(bridge, &who.serial) {
            // A record that cannot be written now is marked at the next look.
            let _ = bridge.registry.mark(&phone.id, mark);
        }
    }
}
/// A phone known only by its hardware serial, told apart by the key of it: the same mark on every computer.
pub(super) fn mark(bridge: &Bridge, serial: &str) -> Option<String> {
    bridge.keys.key("serial", serial).ok()
}
/// The hardware serial in the name a phone announces itself by, `adb-<serial>-<random>`; another name as it is.
pub(super) fn serial_in(instance: &str) -> &str {
    let inside = instance
        .strip_prefix("adb-")
        .and_then(|rest| rest.rsplit_once('-'));
    inside.map_or(instance, |(serial, _)| serial)
}

/// Whether adb lists the phone that announces this.
pub(super) fn listed(devices: &[Device], service: &Service) -> bool {
    let address = service.address.to_string();
    devices.iter().any(|d| {
        d.serial == address
            || d.serial.starts_with(&service.instance)
            || service.instance.starts_with(&format!("adb-{}-", d.serial))
    })
}
/// The phones announcing wireless debugging near this computer. A computer whose adb has no mDNS hears none.
pub(super) async fn announced(bridge: &Bridge) -> Vec<Service> {
    let mut said = bridge.adb.mdns().await.unwrap_or_default();
    said.retain(|s| s.kind == registry::CONNECT_SERVICE);
    said
}

/// Asks each phone of this computer that is not on line and was connected at an address what port it has there now,
/// and connects it: the port is another once Wi-Fi debugging was switched off and on, or the phone restarted, and a
/// ship that has just started has no connection at all. Says whether any answered.
pub(super) async fn back(bridge: &Bridge, devices: &[Device]) -> bool {
    let away = |p: &Phone| {
        let there = |d: &Device| d.status == "device" && d.serial == p.serial;
        p.machine.is_none() && !devices.iter().any(there)
    };
    let Ok(phones) = bridge.registry.list() else {
        return false;
    };
    let lost = phones.iter().filter(|p| away(p)).filter_map(|p| p.ip);
    let asks = lost.map(|ip| mdns::ask((ip, bridge.adb.asks).into()));
    let heard: Vec<Service> = join_all(asks).await.into_iter().flatten().collect();
    for service in &heard {
        let _ = bridge.adb.connect(service.address).await;
    }
    !heard.is_empty()
}

/// What a person may connect from this computer, each phone once: by cable before Wi-Fi. `taken` are the keys and
/// marks of phones that are shown or connected already, here or on another computer.
pub(super) async fn here(
    bridge: &Bridge,
    known: &[Phone],
    taken: &mut HashSet<String>,
) -> Result<Vec<Value>> {
    let mut devices = view::listed(bridge, true).await.devices;
    devices.sort_by_key(|d| d.wireless);
    // The pool tells phones apart by their keys, so every one of them is asked here.
    for device in devices.iter().filter(|d| d.status == "device") {
        ask(bridge, device).await;
    }
    remember(bridge, &devices, known).await;
    let mut found = Vec::new();
    for device in &devices {
        let transport = if device.wireless { "wifi" } else { "usb" };
        let mut entry = json!({"ref": device.id, "model": device.model, "transport": transport});
        match device.status {
            "device" => {
                let key = bridge.registry.names.asked(&device.serial);
                if key.is_some_and(|key| !taken.insert(key)) {
                    continue;
                }
                if let Some(name) = bridge.registry.names.own_name(&device.serial) {
                    entry["model"] = name.into();
                }
            }
            "unauthorized"
                if !known.iter().any(|p| p.serial == device.serial)
                    && mark(bridge, &device.serial).is_none_or(|m| taken.insert(m)) =>
            {
                entry["state"] = "unauthorized".into();
            }
            _ => continue,
        }
        found.push(entry);
    }
    // Without mDNS the window takes an address.
    for service in announced(bridge).await {
        let mark = mark(bridge, serial_in(&service.instance));
        if listed(&devices, &service) {
            taken.extend(mark);
            continue;
        }
        let same = |p: &&Phone| mark.is_some() && p.serial_mark == mark;
        if let Some(phone) = known.iter().find(same) {
            // A phone of the project that is off line and near: paired, it connects now; not paired, its card
            // leads to the window. One of another computer is that computer's to connect.
            if phone.machine.is_none() {
                let _ = bridge.adb.connect(service.address).await;
            }
        } else if mark.is_none_or(|mark| taken.insert(mark)) {
            let address = service.address.to_string();
            found.push(json!({"ref": address, "model": null, "transport": "wifi", "state": "unpaired", "address": address}));
        }
    }
    Ok(found)
}
