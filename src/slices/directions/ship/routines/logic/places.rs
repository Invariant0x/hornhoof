//! The compartments as data (`contract/places.json`): where one can stand, sit, lie and put a thing.

use std::collections::{BTreeMap, BTreeSet};

use app_platform::documents::cabin_alone;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Placement {
    pub code: u32,
    pub room: u8,
    pub x: f64,
    pub y: f64,
    pub turn: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// A compartment as the shipyard draws it.
#[derive(Clone, Debug)]
pub struct Room {
    pub name: String,
    pub purpose: String,
    pub at: [f64; 2],
    pub size: [f64; 2],
}

#[derive(Clone, Debug, Deserialize)]
pub struct Place {
    /// Metres to the sides of the approach where others stand, for those spots that are free floor.
    #[serde(default = "both_sides")]
    pub aside: Vec<f64>,
    pub id: String,
    pub room: u8,
    pub kind: String,
    pub name: String,
    pub at: [f64; 3],
    /// Which way somebody on it looks, radians; a seat, a bed, a wall or a window has one.
    #[serde(default)]
    pub facing: Option<f64>,
    /// Where a person stands to use it.
    pub approach: [f64; 2],
    #[serde(default)]
    pub slots: Vec<[f64; 3]>,
    /// The furniture group (decor) that carries it.
    #[serde(default)]
    pub furniture: Option<u32>,
    /// There only while this module is built, or only while it is not.
    #[serde(default)]
    pub with_module: Option<u8>,
    #[serde(default)]
    pub without_module: Option<u8>,
    /// Compartment 1 is drawn one way while the ship is it alone and another once anything is built to it.
    #[serde(default)]
    pub alone: Option<bool>,
}

fn both_sides() -> Vec<f64> {
    vec![0.55, -0.55, 1.1, -1.1]
}

impl Place {
    /// A seat, a bed or a wall takes one person; a table, a locker or a window any number.
    pub fn single(&self) -> bool {
        matches!(self.kind.as_str(), "seat" | "bed" | "wall")
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct KitThing {
    pub kind: String,
    pub place: String,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub claim: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Kit {
    pub room: u8,
    pub things: Vec<KitThing>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Catalog {
    /// Metres a second.
    pub speed: f64,
    /// The way between compartments is this much longer than the straight one.
    pub between: f64,
    /// From the shipyard's plan.
    #[serde(skip)]
    pub rooms: BTreeMap<u8, Room>,
    /// The pivot of every furniture group as built, from decor.
    #[serde(skip)]
    pub furniture: BTreeMap<u32, [f64; 2]>,
    pub places: Vec<Place>,
    pub kits: Vec<Kit>,
}

impl Catalog {
    pub fn load() -> Catalog {
        Catalog::parse(include_str!("../contract/places.json"))
    }
    pub fn parse(places: &str) -> Catalog {
        let mut catalog: Catalog = serde_json::from_str(places).expect("routines/places.json");
        let number = |v: &Value| v.as_f64().expect("a number of the drawing");
        let plan: Value = serde_json::from_str(include_str!("../../shipyard/contract/plan.json"))
            .expect("shipyard/plan.json");
        for room in plan["rooms"].as_array().into_iter().flatten() {
            let drawn = Room {
                name: room["en"].as_str().unwrap_or_default().to_owned(),
                purpose: room["for"].as_str().unwrap_or_default().to_owned(),
                at: [number(&room["x"]), number(&room["y"])],
                size: [number(&room["w"]), number(&room["d"])],
            };
            catalog.rooms.insert(number(&room["id"]) as u8, drawn);
        }
        let decor: Value =
            serde_json::from_str(include_str!("../../decor/contract/furniture.json"))
                .expect("decor/furniture.json");
        for piece in decor["entries"].as_array().into_iter().flatten() {
            let pivot = [number(&piece["pivot"][0]), number(&piece["pivot"][1])];
            catalog
                .furniture
                .insert(number(&piece["code"]) as u32, pivot);
        }
        catalog
    }
    pub fn center(&self, room: u8) -> [f64; 2] {
        self.rooms.get(&room).map_or([0.0, 0.0], |r| r.at)
    }
    pub fn room_name(&self, room: u8) -> String {
        self.rooms
            .get(&room)
            .map_or_else(|| format!("compartment {room}"), |r| r.name.clone())
    }
    /// The places that are there now, carried along with their furniture.
    pub fn there(&self, modules: &BTreeSet<u8>, layout: &[Placement]) -> Vec<Place> {
        let mut list = vec![];
        for place in self.places.iter().filter(|p| {
            modules.contains(&p.room)
                && p.with_module.is_none_or(|m| modules.contains(&m))
                && p.without_module.is_none_or(|m| !modules.contains(&m))
                && p.alone.is_none_or(|a| a == cabin_alone(modules))
        }) {
            let mut place = place.clone();
            let moved = place.furniture.and_then(|code| {
                let pose = layout
                    .iter()
                    .find(|p| p.code == code && p.hidden != Some(true))?;
                Some((*self.furniture.get(&code)?, pose))
            });
            if let Some((pivot, pose)) = moved {
                let turn = |p: [f64; 2]| {
                    let mut d = [p[0] - pivot[0], p[1] - pivot[1]];
                    for _ in 0..pose.turn.rem_euclid(4) {
                        d = [-d[1], d[0]];
                    }
                    [pose.x + d[0], pose.y + d[1]]
                };
                for point in place.slots.iter_mut().chain([&mut place.at]) {
                    let q = turn([point[0], point[1]]);
                    *point = [q[0], q[1], point[2]];
                }
                place.approach = turn(place.approach);
                place.room = pose.room;
            }
            list.push(place);
        }
        list
    }
    /// Metres of the walk; between compartments it goes through their middles.
    pub fn way(&self, from: (u8, [f64; 2]), to: (u8, [f64; 2])) -> f64 {
        if from.0 == to.0 {
            return apart(from.1, to.1);
        }
        let (a, b) = (self.center(from.0), self.center(to.0));
        (apart(from.1, a) + apart(a, b) + apart(b, to.1)) * self.between
    }
}

pub fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
