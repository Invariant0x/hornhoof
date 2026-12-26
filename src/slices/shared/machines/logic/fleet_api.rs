//! The routes of the fleet: a person's code for their own computer, the list of the machines, and what the rules of the fleet
//! allow with them. For any signed-in person, whichever way they came in, acting for themselves: not an agent acting for a
//! person. Who may revoke a machine is the roles' business; the way in adds nothing to them.
use super::{
    CrewSource, Error, Result, Service,
    directory::online,
    fleet::{agents_by_machine, budget, used_percent},
};
use app_core::access::Publication;
use app_core::access::{Access, Delegated, Principal};
use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::{Ipv4Addr, Ipv6Addr};

/// The person: signed in, and not an agent acting for them.
pub(super) fn person<'a>(
    access: &'a Access,
    delegated: &Option<Extension<Delegated>>,
) -> Result<&'a Principal> {
    if delegated.is_some() {
        return Err(Error::DENIED);
    }
    access.user.as_ref().ok_or(Error::UNAUTHORIZED)
}

/// A second computer cannot reach the first through localhost. Use the published address
/// even when the owner opened the dashboard locally. A local request still needs a local Host.
pub(super) fn origin_of(
    external: bool,
    publication: &Publication,
    headers: &HeaderMap,
) -> Result<String> {
    if external {
        return publication
            .origin()
            .filter(|origin| origin.starts_with("https://"))
            .ok_or(Error::DENIED);
    }
    let mut hosts = headers.get_all(header::HOST).iter();
    let (Some(host), None) = (hosts.next(), hosts.next()) else {
        return Err(Error::DENIED);
    };
    let local = host
        .to_str()
        .ok()
        .and_then(private_origin)
        .ok_or(Error::DENIED)?;
    Ok(publication
        .origin()
        .filter(|s| s.starts_with("https://"))
        .unwrap_or(local))
}
/// `http://<host>` when the Host is this computer (loopback, `localhost`), a private IPv4 network (10/8, 172.16/12, 192.168/16)
/// or a unique local IPv6 address (fc00::/7), with an optional port; the host as given, in lower case.
fn private_origin(host: &str) -> Option<String> {
    if host.is_empty() || host.len() > 100 || host.bytes().any(|b| !b.is_ascii_graphic()) {
        return None;
    }
    let host = host.to_ascii_lowercase();
    let port = if let Some(rest) = host.strip_prefix('[') {
        let (inner, after) = rest.split_once(']')?;
        let ip: Ipv6Addr = inner.parse().ok()?;
        if !(ip.is_loopback() || ip.octets()[0] & 0xfe == 0xfc) {
            return None;
        }
        match after {
            "" => None,
            _ => Some(after.strip_prefix(':')?),
        }
    } else {
        let (name, port) = match host.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host.as_str(), None),
        };
        let this_or_private = name == "localhost"
            || name
                .parse::<Ipv4Addr>()
                .is_ok_and(|ip| ip.is_loopback() || ip.is_private());
        if !this_or_private {
            return None;
        }
        port
    };
    if let Some(port) = port
        && !(port.len() <= 5
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|n| n != 0))
    {
        return None;
    }
    Some(format!("http://{host}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Nothing {}

/// A code for the person's own computer: shown here once, the book keeps its digest.
pub(super) async fn issue_code(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    Extension(publication): Extension<Publication>,
    delegated: Option<Extension<Delegated>>,
    headers: HeaderMap,
    Json(Nothing {}): Json<Nothing>,
) -> Result<Json<Value>> {
    let who = person(&access, &delegated)?;
    let dir = dir.ok_or(Error::STORAGE)?;
    // The door of the machines, when it is on, is where a computer of the person's own network goes: its address and the print of its
    // key are the book's, and nothing of the request. Whoever came by the published address is given that address, as before.
    let door = if access.external {
        None
    } else {
        dir.door_address()?
    };
    // A command for a door that does not listen would lead to a closed port: no code is made, and the one that is out stays.
    if door.is_some() && !dir.door_listening() {
        return Err(Error::DOOR_WAITS);
    }
    let origin = match &door {
        Some((origin, _)) => origin.clone(),
        None => origin_of(access.external, &publication.transport(), &headers)?,
    };
    let issued = dir.update(|book| book.fleet.issue_code(&who.id, &origin))?;
    // The id of this server goes with the code: the computer signs for it and trusts only its signature.
    let mut told = json!({
        "code": issued.code, "origin": issued.origin, "server": dir.identity.id, "expiresAt": issued.expires
    });
    if let Some(site) = publication.origin()
        && site != origin
    {
        told["installer"] = json!(site);
    }
    if let Some((_, fingerprint)) = door {
        told["fingerprint"] = json!(fingerprint);
    }
    Ok(Json(told))
}

/// The end of the person's own code, never the code and never another person's.
pub(super) async fn pending_code(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
) -> Result<Json<Value>> {
    let who = person(&access, &delegated)?;
    let ends = dir
        .ok_or(Error::STORAGE)?
        .read(|book| book.fleet.pending(who))?;
    Ok(Json(json!({"expiresAt": ends})))
}

fn resources(
    cpus: u32,
    bytes: u64,
    cpu: u8,
    ram: u8,
    host: Option<&super::protocol::Hardware>,
) -> Value {
    let mut info =
        json!({"dockerCpus":cpus, "dockerMemory":bytes, "cpuPercent":cpu, "ramPercent":ram});
    if let Some(h) = host {
        info["hostCpus"] = json!(h.host_cpus);
        info["hostMemory"] = json!(h.host_memory);
        info["processor"] = json!(h.processor);
    }
    info
}

fn local_resources(env: &super::client::HostEnv) -> Option<Value> {
    use super::client::{ENV_CPU_PERCENT, ENV_CPUS, ENV_MEMORY, ENV_RAM_PERCENT, hardware};
    Some(resources(
        env(ENV_CPUS)?.parse().ok()?,
        env(ENV_MEMORY)?.parse().ok()?,
        env(ENV_CPU_PERCENT)?.parse().ok()?,
        env(ENV_RAM_PERCENT)?.parse().ok()?,
        hardware(env).as_ref(),
    ))
}

/// The machines of the fleet, for every signed-in person: only public capacity and assignment data.
pub(super) async fn list(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
    crew: Option<Extension<CrewSource>>,
    publication: Option<Extension<Publication>>,
) -> Result<Json<Value>> {
    let who = person(&access, &delegated)?;
    // Where an agent runs is in the crew alone; with no crew to read, the machines are listed with no agents.
    let by_machine = crew
        .and_then(|Extension(source)| source.read())
        .map(|crew| agents_by_machine(&crew))
        .unwrap_or_default();
    let dir = dir.ok_or(Error::STORAGE)?;
    let local = local_resources(&dir.host_env());
    let machines = dir.read(|book| {
        book.fleet
            .machines
            .values()
            .map(|machine| {
                let agents: Vec<&str> = by_machine
                    .get(&machine.id)
                    .map(|set| set.iter().map(String::as_str).collect())
                    .unwrap_or_default();
                // Used percentages are relative to the share reserved for this project.
                let given = budget(machine);
                let taken = book.fleet.taken_on(&machine.id, None);
                json!({
                    "id": machine.id, "name": machine.name, "ownerId": machine.owner_id,
                    "cpuPercent": machine.cpu_percent, "ramPercent": machine.ram_percent,
                    "resources": resources(machine.cores,machine.memory_mb.saturating_mul(1<<20),machine.cpu_percent,machine.ram_percent,machine.hardware.as_ref()),
                    "online": online(machine.seen), "revoked": machine.revoked, "agents": agents,
                    "used": {
                        "cpuPercent": used_percent(given.cores, taken.cores),
                        "ramPercent": used_percent(given.memory_mb, taken.memory_mb)
                    }
                })
            })
            .collect::<Vec<_>>()
    })?;
    // The id of this server and the published address: a joined computer's installation and installer are named by them.
    let mut response = json!({"machines": machines, "you": {"id": who.id, "owner": who.owner}, "server": dir.identity.id});
    if let Some(site) = publication.and_then(|Extension(publication)| publication.origin()) {
        response["installer"] = json!(site);
    }
    if let Some(local) = local {
        response["local"] = local;
    }
    Ok(Json(response))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Revoke {
    machine: String,
}
pub(super) async fn revoke(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
    Json(body): Json<Revoke>,
) -> Result<StatusCode> {
    person(&access, &delegated)?;
    if !super::protocol::valid_id(&body.machine) {
        return Err(Error::INVALID);
    }
    let dir = dir.ok_or(Error::STORAGE)?;
    dir.update(|book| book.fleet.revoke(&body.machine))?;
    dir.report_finished();
    dir.access_ended(&body.machine).await;
    // phones is told before the person is answered; the revocation stands whether phones takes it or not.
    dir.push_state().await;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn door_state(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
) -> Result<Json<Value>> {
    person(&access, &delegated)?;
    dir.ok_or(Error::STORAGE)?.door_state().map(Json)
}
/// Turns the door on, with the interface and the network, or off.
pub(super) async fn door(
    State(dir): State<Service>,
    Extension(access): Extension<Access>,
    delegated: Option<Extension<Delegated>>,
    Json(change): Json<super::door::Change>,
) -> Result<Json<Value>> {
    person(&access, &delegated)?;
    dir.ok_or(Error::STORAGE)?.set_door(change).await.map(Json)
}
