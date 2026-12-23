//! What people of the project do with the phones of the registry (V1 routes): list, show, add, Stop and Resume. The phones
//! the machines report and the registry does not have are listed for the team to add by an explicit act.
use super::{
    Access, Json, Payload, Principal, Result, fleet, nearby,
    pairing::{self, Pairing},
    parse, person, registry,
    session::Bridge,
    view,
};
use axum::{
    Extension,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Addition {
    device: String,
    name: String,
}
pub(super) async fn phones(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
) -> Result<Response> {
    let me = person(&access)?;
    let views = view::all(&bridge).await?;
    let told: Vec<_> = views
        .into_iter()
        .map(|v| view::seen_by(&bridge, me, v))
        .collect();
    Ok(Json(json!({"phones":told})).into_response())
}
pub(super) async fn phone(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    Path(id): Path<String>,
) -> Result<Response> {
    let me = person(&access)?;
    let found = bridge.registry.get(&id)?;
    Ok(shown(&bridge, me, &found).await)
}
/// The phones seen here and reported by the machines that the registry does not have: what the team may connect, with
/// no key in it.
pub(super) async fn reported(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
) -> Result<Response> {
    person(&access)?;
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
    let mut offered = nearby::here(&bridge, &known, &mut taken).await?;
    offered.extend(fleet::offered(&sight, &bridge.salt, &mut taken));
    Ok(Json(offered).into_response())
}
pub(super) async fn add(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Addition>,
) -> Result<Response> {
    let me = person(&access)?;
    let body = parse(payload)?;
    let named = {
        let work = bridge.lending.work();
        let sight = fleet::Sight::new(&*bridge.fleet, &*work);
        fleet::found(&sight, &bridge.salt, &body.device)
    };
    let found = match named {
        Ok(found) => found,
        Err(_) => registry::found(&bridge.adb, &bridge.salt, &*bridge.keys, &body.device).await?,
    };
    let added = bridge.registry.register(me, found, &body.name)?;
    let mut response = shown(&bridge, me, &added).await;
    *response.status_mut() = StatusCode::CREATED;
    Ok(response)
}
pub(super) async fn pair(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    payload: Payload<Pairing>,
) -> Result<Response> {
    let me = person(&access)?;
    let added = pairing::pair(&bridge, me, parse(payload)?).await?;
    Ok(shown(&bridge, me, &added).await)
}
/// One phone as its person or a member sees it.
async fn shown(bridge: &Bridge, me: &Principal, phone: &registry::Phone) -> Response {
    let seen = view::seen_by(bridge, me, view::one(bridge, phone).await);
    Json(seen).into_response()
}
async fn lend(bridge: Bridge, access: Access, id: String, lending: bool) -> Result<Response> {
    let me = person(&access)?;
    let changed = bridge.registry.set_lending(me, &id, lending)?;
    if !lending {
        bridge.lending.stop(&id);
    }
    Ok(shown(&bridge, me, &changed).await)
}
pub(super) async fn pause_lending(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    Path(id): Path<String>,
) -> Result<Response> {
    lend(bridge, access, id, false).await
}
pub(super) async fn resume_lending(
    State(bridge): State<Bridge>,
    Extension(access): Extension<Access>,
    Path(id): Path<String>,
) -> Result<Response> {
    lend(bridge, access, id, true).await
}
