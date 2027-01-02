//! What people of the project do with the phones of the registry (V1 routes): list, show, add, Stop and Resume. The phones
//! the machines report and the registry does not have are listed for the team to add by an explicit act.
use super::{
    Access, Error, Json, Payload, Result, driver, fleet, lines, nearby,
    pairing::{self, Pairing},
    parse, person, registry,
    session::Bridge,
    view,
};
use app_core::access::Principal;
use axum::{
    Extension,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Addition {
    device: String,
    name: String,
}
pub(super) async fn phones(State(bridge): State<Bridge>) -> Result<Response> {
    let views = view::all(&bridge).await?;
    Ok(Json(json!({"phones":views})).into_response())
}
pub(super) async fn phone(
    State(bridge): State<Bridge>,
    Path(id): Path<String>,
) -> Result<Response> {
    let found = bridge.registry.get(&id)?;
    Ok(shown(&bridge, &found).await)
}
/// The phones seen here and reported by the machines that the registry does not have: what the team may connect, with
/// no key in it.
pub(super) async fn reported(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
) -> Result<Response> {
    person(&access)?;
    Ok(Json(offered(&bridge).await?).into_response())
}
async fn offered(bridge: &Bridge) -> Result<Vec<Value>> {
    let known = bridge.registry.list()?;
    let mut taken: HashSet<String> = known
        .iter()
        .flat_map(|p| [Some(&p.hardware_key), p.serial_mark.as_ref()])
        .flatten()
        .cloned()
        .collect();
    let work = bridge.lending.work();
    let sight = fleet::Sight::new(&*bridge.fleet, &*work);
    taken.extend(fleet::connected(&sight));
    let mut offered = nearby::here(bridge, &known, &mut taken).await?;
    offered.extend(fleet::offered(&sight, &bridge.salt, &mut taken));
    Ok(offered)
}
pub(super) async fn add(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Addition>,
) -> Result<Response> {
    let me = person(&access)?;
    let body = parse(payload)?;
    let added = register(&bridge, me, &body).await?;
    let mut response = shown(&bridge, &added).await;
    *response.status_mut() = StatusCode::CREATED;
    Ok(response)
}
/// Puts a phone that was offered into the project.
async fn register(bridge: &Bridge, who: &Principal, asked: &Addition) -> Result<registry::Phone> {
    let named = {
        let work = bridge.lending.work();
        let sight = fleet::Sight::new(&*bridge.fleet, &*work);
        fleet::found(&sight, &bridge.salt, &asked.device)
    };
    let found = match named {
        Ok(found) => found,
        Err(_) => registry::found(&bridge.adb, &bridge.salt, &*bridge.keys, &asked.device).await?,
    };
    bridge.registry.register(who, found, &asked.name)
}
/// The tool's `found`, `add` and `pair`: the page's own three acts, in words for the agent.
pub(super) async fn tool(bridge: &Bridge, agent: &str, ask: &Value) -> Value {
    let who = Principal {
        name: lines::name_of(agent),
        ..app_platform::documents::crew_principal(agent, agent)
    };
    if bridge.pause.is_paused() {
        return json!({ "refused": driver::message("paused") });
    }
    let word = |key: &str| ask[key].as_str().map(str::trim).filter(|w| !w.is_empty());
    let done = match ask["do"].as_str() {
        Some("found") => offered(bridge).await.map(|all| json!(all).to_string()),
        Some("add") => match (word("phone"), word("name")) {
            (Some(device), Some(name)) => {
                let (device, name) = (device.to_owned(), name.to_owned());
                let added = register(bridge, &who, &Addition { device, name }).await;
                added.map(|phone| format!("{} is in the project.", phone.name))
            }
            _ => Err(Error::Invalid),
        },
        _ => {
            let typed = json!({ "address": word("address"), "code": word("code") });
            match serde_json::from_value::<Pairing>(typed) {
                Ok(typed) => pairing::pair(bridge, &who, typed)
                    .await
                    .map(|phone| format!("{} is paired and in the project.", phone.name)),
                Err(_) => Err(Error::Invalid),
            }
        }
    };
    match done {
        Ok(words) => json!({ "done": words }),
        Err(err) => json!({ "refused": why(err) }),
    }
}
fn why(err: Error) -> &'static str {
    match err {
        Error::Code => "The phone did not take this code: read it from the phone's screen again.",
        Error::NotSeen => "No phone that shows a code is seen at this address.",
        Error::PairedUnseen => "The phone is paired and not seen yet: look for it with found.",
        Error::Invalid => {
            "Not accepted: pair takes address as ip:port and code, add takes phone and name."
        }
        err => err
            .words()
            .unwrap_or_else(|| driver::message(driver::code(err))),
    }
}
pub(super) async fn pair(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Pairing>,
) -> Result<Response> {
    let me = person(&access)?;
    let added = pairing::pair(&bridge, me, parse(payload)?).await?;
    Ok(shown(&bridge, &added).await)
}
/// One phone as it is seen now.
async fn shown(bridge: &Bridge, phone: &registry::Phone) -> Response {
    Json(view::one(bridge, phone).await).into_response()
}
/// Stop and Resume, of the page and of the tool.
pub(super) fn set_lending(bridge: &Bridge, id: &str, lending: bool) -> Result<registry::Phone> {
    let changed = bridge.registry.set_lending(id, lending)?;
    if !lending {
        bridge.lending.stop(id);
    }
    Ok(changed)
}
async fn lend(bridge: Bridge, id: String, lending: bool) -> Result<Response> {
    let changed = set_lending(&bridge, &id, lending)?;
    Ok(shown(&bridge, &changed).await)
}
pub(super) async fn pause_lending(
    State(bridge): State<Bridge>,
    Path(id): Path<String>,
) -> Result<Response> {
    lend(bridge, id, false).await
}
pub(super) async fn resume_lending(
    State(bridge): State<Bridge>,
    Path(id): Path<String>,
) -> Result<Response> {
    lend(bridge, id, true).await
}
