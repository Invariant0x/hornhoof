//! The side of this computer as a machine of the project. `local_phones` tells which phones adb lists now, each once, by
//! the key the machines make of it, its model and how it is plugged in. How adb names a phone, the maker and the hardware
//! serial stay here; an emulator, a phone whose key cannot be made and every phone past the thirty-second are not told.
//! `phone_act` does on the phone with a key what an agent of the server asked, by the verbs and rules of a local agent;
//! who holds the phone is the server's to say. adb is asked outside every lock.
use super::{
    Error,
    adb::{Device, Identity},
    driver::{self, DEADLINE, Reached, Verb},
    lines,
    machines::{FRAME_MOST, ORDER_MAX_MS},
    nearby,
    pairing::{self, Pairing},
    session::Bridge,
};
use app_platform::operations::OperationError;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[cfg(test)]
#[path = "../tests/phones_act.rs"]
mod phones_act;

/// The most phones told at once.
const MOST: usize = 32;
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Ordered {
    hardware_key: String,
    verb: String,
    args: Value,
    limit_ms: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

/// The phones of this computer, as `[{hardwareKey, model, transport, status}]`; adb that does not answer lists none.
pub(super) async fn phones(bridge: &Bridge, input: Value) -> Result<Value, OperationError> {
    serde_json::from_value::<Empty>(input)
        .map_err(|_| OperationError::Invalid("the input of the operation"))?;
    let devices = bridge.adb.list(&bridge.salt).await.unwrap_or_default();
    let mut told: Vec<Value> = Vec::new();
    for device in devices.iter().filter(|d| d.status == "device") {
        let Some((key, who)) = key_of(bridge, device.clone()).await else {
            continue;
        };
        if told.iter().any(|t| t["hardwareKey"] == key.as_str()) {
            continue;
        }
        let transport = if device.wireless { "wifi" } else { "usb" };
        let mut phone = json!({
            "hardwareKey": key,
            "model": who.name.as_ref().or(device.model.as_ref()),
            "transport": transport,
            "status": device.status,
        });
        if let Some(mark) = nearby::mark(bridge, &who.serial).await {
            phone["serialMark"] = mark.into();
        }
        told.push(phone);
    }
    told.extend(not_ready(bridge, &devices).await);
    told.truncate(MOST);
    Ok(Value::Array(told))
}
/// What is near and not ready: a cable not allowed yet, a phone announced and not paired; and, as `offline`, the mark
/// of one announced that is connected here, so the server offers it from no other computer.
async fn not_ready(bridge: &Bridge, devices: &[Device]) -> Vec<Value> {
    let said = |key: String, transport: &str, status: &str| json!({"hardwareKey": key, "model": "Android", "transport": transport, "status": status});
    let mut told = Vec::new();
    for device in devices.iter().filter(|d| d.status == "unauthorized") {
        if let Some(mark) = nearby::mark(bridge, &device.serial).await {
            told.push(said(mark, "usb", "unauthorized"));
        }
    }
    for service in nearby::announced(bridge).await {
        if let Some(mark) = nearby::mark(bridge, nearby::serial_in(&service.instance)).await {
            let here = nearby::listed(devices, &service);
            told.push(said(
                mark,
                "wifi",
                if here { "offline" } else { "unpaired" },
            ));
        }
    }
    told
}
/// The key of the phone on this device, made by the machines from what the phone says it is, and what it says;
/// `None` when the key cannot be made.
async fn key_of(bridge: &Bridge, device: Device) -> Option<(String, Identity)> {
    let binding = bridge.adb.bind_device(device).await.ok()?;
    let (maker, serial) = (&binding.identity.maker, &binding.identity.serial);
    let key = bridge.keys.key_async(maker, serial).await.ok()?;
    Some((key, binding.identity))
}

/// The answer of `phone_act`, in the words `finish_order` takes: done, with what was printed or the screen, or refused
/// with a code.
pub(super) async fn act(bridge: &Bridge, input: Value) -> Value {
    match ordered(bridge, input).await {
        Ok(Reached::Output(output)) => json!({ "status": "done", "output": output }),
        Ok(Reached::Png(png)) => {
            let frame = json!({ "mime": "image/png", "base64": STANDARD.encode(png) });
            json!({ "status": "done", "frame": frame })
        }
        Err(code) => json!({ "status": { "refused": { "code": code } } }),
    }
}
/// Reads the order whole (else `invalid`, nothing is looked at) and does it within its limit.
async fn ordered(bridge: &Bridge, input: Value) -> Result<Reached, &'static str> {
    let order: Ordered = serde_json::from_value(input).map_err(|_| "invalid")?;
    if order.limit_ms == 0 {
        return Err("invalid");
    }
    let own = Instant::now() + Duration::from_millis(order.limit_ms.min(ORDER_MAX_MS));
    let until = DEADLINE.try_with(|d| own.min(*d)).unwrap_or(own);
    if order.verb == "pair" {
        let asked: Pairing = serde_json::from_value(order.args).map_err(|_| "invalid")?;
        return DEADLINE.scope(until, pair(bridge, asked, until)).await;
    }
    // The verb and its arguments are read as those of a line are.
    let verb = lines::order(&order.verb, order.args).ok_or("invalid")?;
    DEADLINE
        .scope(until, on_phone(bridge, &order.hardware_key, verb))
        .await
}
/// Pairs a phone with this computer for the server: its key and model, or the word of why not. What has not arrived
/// a second before the order is over is said to be unseen, so the answer is in time.
async fn pair(bridge: &Bridge, asked: Pairing, until: Instant) -> Result<Reached, &'static str> {
    if bridge.pause.is_paused() {
        return Err("not_connected");
    }
    let last = until - Duration::from_secs(1);
    let joined = tokio::time::timeout_at(last.into(), pairing::join(bridge, &asked)).await;
    let said = match joined.unwrap_or(Err(Error::PairedUnseen)) {
        Ok(device) => {
            let model = device.model.clone();
            let (key, who) = key_of(bridge, device).await.ok_or("not_connected")?;
            format!("{key} {}", who.name.or(model).unwrap_or_default())
        }
        Err(Error::Code) => "code".to_owned(),
        Err(Error::PairedUnseen) => "paired_unseen".to_owned(),
        Err(Error::Unavailable | Error::NotThere(_)) => "cannot".to_owned(),
        Err(_) => return Err("not_connected"),
    };
    Ok(Reached::Output(said))
}
/// The phone with this key, unless it is stopped here; then the one command.
async fn on_phone(bridge: &Bridge, key: &str, verb: Verb) -> Result<Reached, &'static str> {
    let records = bridge.registry.list().map_err(|_| "not_connected")?;
    let stopped = records.iter().any(|p| p.hardware_key == key && !p.lending);
    if stopped || bridge.pause.is_paused() {
        return Err("not_connected");
    }
    let device = with_key(bridge, key).await.ok_or("not_connected")?;
    let done = match driver::on_adb(bridge, Some(device), verb).await {
        Ok(Reached::Png(png)) if png.len() > FRAME_MOST => return Err("invalid"),
        done => done,
    };
    done.map_err(|err| match err {
        Error::Timeout => "timeout",
        Error::Delivered => "timeout_delivered",
        Error::Invalid | Error::Screen => "invalid",
        _ => "not_connected",
    })
}
/// The device adb lists now whose phone has this key. The one that had it last is asked first, so that an order costs
/// one question.
async fn with_key(bridge: &Bridge, key: &str) -> Option<Device> {
    let names = &bridge.registry.names;
    let mut devices = bridge.adb.list(&bridge.salt).await.ok()?;
    let last = names.serial(key);
    devices.sort_by_key(|d| d.serial != last);
    for device in devices.into_iter().filter(|d| d.status == "device") {
        let Ok(who) = bridge.adb.identity(device.transport).await else {
            continue;
        };
        let made = bridge.keys.key_async(&who.maker, &who.serial).await;
        if made.is_ok_and(|made| made == key) {
            names.note(key, &device.serial);
            return Some(device);
        }
    }
    None
}
