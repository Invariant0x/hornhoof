//! The shipyard's record and its prices. Who may change it is in `document.rs`, the crew's orders are in
//! `operations.rs`, and `boot.rs` finishes every order by the server's clock.
use axum::{Json, Router, routing::get};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::LazyLock};

#[path = "items.rs"]
mod items;
pub(super) use items::Item;

/// Physical floor in plan axes. The closed wall indices are local to the unturned room.
pub(super) struct ItemRoom<'a> {
    pub(super) center: [f64; 2],
    pub(super) size: [f64; 2],
    pub(super) turn: u8,
    pub(super) closed: &'a [u8],
}

pub(super) const RECORD: &str = "directions/ship/shipyard";
pub(super) const INVALID: &str = "Check the ship's modules and the order.";
pub(super) const SOCKET: &str = "Check the passage length and the free ports.";

#[derive(Deserialize)]
pub(super) struct Rules {
    pub(super) duration: u64,
    pub(super) prices: Vec<u32>,
    #[serde(rename = "baseArea")]
    base_area: f64,
    #[serde(rename = "areaStep")]
    area_step: f64,
}
pub(super) static RULES: LazyLock<Rules> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../contract/rules.json")).expect("shipyard rules")
});

/// Whether the ship is the one of the world, also while the world is still on its way.
pub(super) fn mounted() -> bool {
    app_platform::ports::update::world().is_some()
}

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) items: Vec<Item>,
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
    #[serde(
        default,
        deserialize_with = "metres",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) w: Option<f64>,
    #[serde(
        default,
        deserialize_with = "metres",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) d: Option<f64>,
    #[serde(
        default,
        deserialize_with = "metres",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) station: Option<f64>,
    /// Sealed local walls. A closure is chosen only before ordering.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) closed: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) connections: Vec<Connection>,
}

// Missing dimensions mean a classic joint. A supplied field must hold a number, even on an old ship.
fn metres<'de, D: Deserializer<'de>>(data: D) -> Result<Option<f64>, D::Error> {
    f64::deserialize(data).map(Some)
}

impl Joint {
    pub(super) fn fitted(&self) -> bool {
        self.w.is_some() || self.d.is_some() || self.station.is_some() || !self.closed.is_empty()
    }

    pub(super) fn price(&self) -> Result<u32, &'static str> {
        let base = cost(self.id)?;
        let Some((w, d)) = self.w.zip(self.d) else {
            return Ok(base);
        };
        // One unit for each started increment beyond the standard floor. Decimal inputs like
        // 5.4 × 5 must not cross the threshold due to floating point roundoff.
        let extra = ((w * d - RULES.base_area - 1e-9).max(0.) / RULES.area_step).ceil();
        base.checked_add(extra as u32).ok_or(INVALID)
    }

    fn valid_gap(&self) -> bool {
        let scaled = self.gap * 10_000.;
        (0.0..=5.0).contains(&self.gap) && (scaled - scaled.round()).abs() <= 1e-8
    }

    pub(super) fn sockets(&self) -> impl Iterator<Item = (&str, &str)> {
        std::iter::once((self.parent.as_str(), self.entry.as_str())).chain(
            self.connections
                .iter()
                .map(|c| (c.parent.as_str(), c.entry.as_str())),
        )
    }

    fn lock_classic(
        &self,
        built: &HashSet<u8>,
        taken: &mut HashSet<(u8, u8)>,
    ) -> Result<(), &'static str> {
        if self.connections.len() > 3 {
            return Err(SOCKET);
        }
        for (parent, entry) in self.sockets() {
            let parent = port(parent)?;
            let entry = port(entry)?;
            if !built.contains(&parent.0)
                || entry.0 != self.id
                || !taken.insert(parent)
                || !taken.insert(entry)
            {
                return Err(SOCKET);
            }
        }
        Ok(())
    }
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
pub(super) fn port(key: &str) -> Result<(u8, u8), &'static str> {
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
    /// The first accepted joint fixes the hull even if the package changes during a build.
    pub(super) fn spine(&self, mounted: bool) -> bool {
        self.joints
            .first()
            .or_else(|| self.job.as_ref().map(|job| &job.joint))
            .map_or(mounted, Joint::fitted)
    }

    /// The stored ship; with no record yet, the pilot's cabin alone.
    pub(super) fn stored(value: &Value) -> Result<Self, &'static str> {
        if value.is_null() {
            return Ok(Self {
                ids: vec![1],
                joints: vec![],
                items: vec![],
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
        let spine = self.spine(false);
        for (id, joint) in modules {
            cost(id)?;
            if joint.id != id || built.contains(&id) {
                return Err(INVALID);
            }
            if joint.fitted() != spine || !joint.valid_gap() {
                return Err(SOCKET);
            }
            // A fitted hull checks hatches on the physical deck. A side may have many stations.
            if !spine {
                joint.lock_classic(&built, &mut taken)?;
            }
            built.insert(id);
        }
        if spine {
            super::operations::verify_spine(self)?;
        } else if !self.items.is_empty() {
            return Err(INVALID);
        }
        Ok(())
    }
}
