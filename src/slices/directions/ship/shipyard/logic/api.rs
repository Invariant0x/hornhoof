//! The shipyard's record and its prices. Who may change it is in `document.rs`, the crew's orders are in
//! `operations.rs`, and `boot.rs` finishes every order by the server's clock.
use axum::{Json, Router, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::LazyLock};

pub(super) const RECORD: &str = "directions/ship/shipyard";
pub(super) const INVALID: &str = "Check the ship's modules and the order.";
pub(super) const SOCKET: &str = "Check the passage length and the free ports.";

#[derive(Deserialize)]
pub(super) struct Rules {
    pub(super) duration: u64,
    pub(super) prices: Vec<u32>,
}
pub(super) static RULES: LazyLock<Rules> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../contract/rules.json")).expect("shipyard rules")
});

pub(super) fn router() -> Router {
    Router::new().route("/", get(capabilities))
}

async fn capabilities() -> Json<Value> {
    Json(json!({
        "unit":"materials","canQueue":false,"requiresDock":true,"selection":"single",
        "duration": RULES.duration,"ownerOnly":false
    }))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ship {
    pub(super) ids: Vec<u8>,
    #[serde(default)]
    pub(super) joints: Vec<Joint>,
    #[serde(default)]
    pub(super) credits: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) job: Option<Order>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Order {
    pub(super) id: u8,
    pub(super) elapsed: f64,
    pub(super) duration: u64,
    pub(super) joint: Joint,
    /// Written by earlier versions: read and dropped.
    #[serde(default, rename = "startedAt", skip_serializing)]
    pub(super) _started_at: Option<u64>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Joint {
    pub(super) id: u8,
    pub(super) parent: String,
    pub(super) entry: String,
    pub(super) gap: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) connections: Vec<Connection>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Connection {
    pub(super) parent: String,
    pub(super) entry: String,
}

pub(super) fn cost(id: u8) -> Result<u32, &'static str> {
    let index = id.checked_sub(1).ok_or(INVALID)?;
    RULES.prices.get(usize::from(index)).copied().ok_or(INVALID)
}

// Port keys encode module.slot.
fn port(key: &str) -> Result<(u8, u8), &'static str> {
    let (part, slot) = key.split_once('.').ok_or(SOCKET)?;
    let number = |s: &str| {
        if s.len() > 2
            || !s.bytes().all(|c| c.is_ascii_digit())
            || (s.len() > 1 && s.starts_with('0'))
        {
            return Err(SOCKET);
        }
        s.parse::<u8>().map_err(|_| SOCKET)
    };
    Ok((number(part)?, number(slot)?))
}

impl Ship {
    /// The stored ship; with no record yet, the pilot's cabin alone.
    pub(super) fn stored(value: &Value) -> Result<Self, &'static str> {
        if value.is_null() {
            return Ok(Self {
                ids: vec![1],
                joints: vec![],
                credits: 0,
                job: None,
            });
        }
        serde_json::from_value(value.clone()).map_err(|_| INVALID)
    }

    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if self.ids.first() != Some(&1)
            || self.ids.len() > RULES.prices.len()
            || self.ids.len() != self.joints.len() + 1
        {
            return Err(INVALID);
        }
        if self.job.as_ref().is_some_and(|job| {
            job.duration != RULES.duration || !(0.0..=RULES.duration as f64).contains(&job.elapsed)
        }) {
            return Err(INVALID);
        }
        let modules = self
            .ids
            .iter()
            .skip(1)
            .copied()
            .zip(&self.joints)
            .chain(self.job.iter().map(|j| (j.id, &j.joint)));
        let mut built = HashSet::from([1u8]);
        let mut taken = HashSet::new();
        for (id, joint) in modules {
            cost(id)?;
            if joint.id != id || built.contains(&id) {
                return Err(INVALID);
            }
            let precision = joint.gap * 10_000.;
            if joint.connections.len() > 3
                || !(0.0..=5.0).contains(&joint.gap)
                || (precision - precision.round()).abs() > 1e-8
            {
                return Err(SOCKET);
            }
            let ports = std::iter::once((&joint.parent, &joint.entry))
                .chain(joint.connections.iter().map(|c| (&c.parent, &c.entry)));
            for (parent, entry) in ports {
                let parent = port(parent)?;
                let entry = port(entry)?;
                if !built.contains(&parent.0)
                    || entry.0 != id
                    || !taken.insert(parent)
                    || !taken.insert(entry)
                {
                    return Err(SOCKET);
                }
            }
            built.insert(id);
        }
        Ok(())
    }
}
