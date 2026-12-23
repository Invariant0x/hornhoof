//! The side of this computer as a machine of the project. `local_phones` tells which phones adb lists now, each once, by
//! the key the machines make of it, its model and how it is plugged in. How adb names a phone, the maker and the hardware
//! serial stay here; an emulator, a phone whose key cannot be made and every phone past the thirty-second are not told.
//! `phone_act` does on the phone with a key what an agent of the server asked, by the verbs and rules of a local agent;
//! the queue and the lease are the server's. adb is asked outside every lock.
use super::{
    Error,
    adb::Device,
    agent::{self, Verb},
    driver::{self, DEADLINE},
    machines::{FRAME_MOST, ORDER_MAX_MS},
    screen::{Screen, Screens},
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
    for device in devices.into_iter().filter(|d| d.status == "device") {
        let Some(key) = key_of(bridge, device.clone()).await else {
            continue;
        };
        if told.iter().any(|t| t["hardwareKey"] == key.as_str()) {
            continue;
        }
        let transport = if device.wireless { "wifi" } else { "usb" };
        told.push(json!({
            "hardwareKey": key,
            "model": device.model,
            "transport": transport,
            "status": device.status,
        }));
        if told.len() == MOST {
            break;
        }
    }
    Ok(Value::Array(told))
}
/// The key of the phone on this device, made by the machines from what the phone says it is; `None` when it cannot be.
async fn key_of(bridge: &Bridge, device: Device) -> Option<String> {
    let binding = bridge.adb.bind_device(device).await.ok()?;
    let (maker, serial) = (&binding.identity.maker, &binding.identity.serial);
    bridge.keys.key_async(maker, serial).await.ok()
}

/// The answer of `phone_act`, in the words `finish_order` takes: done (a capture's with its picture) or refused with a code.
pub(super) async fn act(bridge: &Bridge, input: Value) -> Value {
    match ordered(bridge, input).await {
        Ok(None) => json!({ "status": "done" }),
        Ok(Some(png)) => {
            let frame = json!({ "mime": "image/png", "base64": STANDARD.encode(png) });
            json!({ "status": "done", "frame": frame })
        }
        Err(code) => json!({ "status": { "refused": { "code": code } } }),
    }
}
/// Reads the order whole (else `invalid`, nothing is looked at) and does it within its limit.
async fn ordered(bridge: &Bridge, input: Value) -> Result<Option<Vec<u8>>, &'static str> {
    let order: Ordered = serde_json::from_value(input).map_err(|_| "invalid")?;
    // The verb and its arguments are read as the reply of a local agent is.
    let reply = json!({ "phone": { "id": "-", "do": order.verb, "args": order.args } });
    let verb = agent::parse(&reply.to_string()).ok_or("invalid")?.verb;
    if order.limit_ms == 0 {
        return Err("invalid");
    }
    let own = Instant::now() + Duration::from_millis(order.limit_ms.min(ORDER_MAX_MS));
    let until = DEADLINE.try_with(|d| own.min(*d)).unwrap_or(own);
    DEADLINE
        .scope(until, on_phone(bridge, &order.hardware_key, verb))
        .await
}
/// The phone with this key, unless it is stopped here or a person has its screen; then the one command.
async fn on_phone(bridge: &Bridge, key: &str, verb: Verb) -> Result<Option<Vec<u8>>, &'static str> {
    let records = bridge.registry.list().map_err(|_| "not_connected")?;
    let stopped = records.iter().any(|p| p.hardware_key == key && !p.lending);
    if stopped || bridge.pause.is_paused() {
        return Err("not_connected");
    }
    let device = with_key(bridge, key).await.ok_or("not_connected")?;
    let screen = Screen::new(bridge.current.clone(), bridge.pause.clone());
    if screen.held(&device.serial) {
        return Err("not_connected");
    }
    let done = match verb {
        Verb::Capture => match driver::shoot(bridge, Some(device), None).await {
            Ok(png) if png.len() > FRAME_MOST => return Err("invalid"),
            taken => taken.map(Some),
        },
        verb => driver::on_adb(bridge, Some(device), verb, None)
            .await
            .map(|()| None),
    };
    done.map_err(|err| match err {
        Error::Timeout => "timeout",
        Error::Delivered => "timeout_delivered",
        Error::Invalid | Error::Text | Error::App | Error::Screen => "invalid",
        _ => "not_connected",
    })
}
/// The device adb lists now whose phone has this key.
async fn with_key(bridge: &Bridge, key: &str) -> Option<Device> {
    let devices = bridge.adb.list(&bridge.salt).await.ok()?;
    for device in devices.into_iter().filter(|d| d.status == "device") {
        if key_of(bridge, device.clone()).await.as_deref() == Some(key) {
            return Some(device);
        }
    }
    None
}
