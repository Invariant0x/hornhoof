//! Where a compartment can dock, for an order with no editor on a screen. The sizes and ports are the editor's own
//! (`contract/plan.json`); the geometry answers the same as its `fits`, which `contract/fits.json` holds both to.

use super::super::api::{INVALID, Joint, SOCKET};
use serde::Deserialize;
use std::{collections::HashMap, sync::LazyLock};

#[path = "installed.rs"]
mod scene;
pub(super) use scene::installed;

#[path = "keel.rs"]
mod keel;
pub(super) use keel::Deck;

#[derive(Clone, Copy, Deserialize)]
struct Room {
    id: u8,
    x: f64,
    y: f64,
    w: f64,
    d: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Socket {
    a: u8,
    b: u8,
    start: [f64; 2],
    end: [f64; 2],
    #[serde(default)]
    built_in: bool,
}

/// A door of a room as it lies at home: which way it faces, where, and the room it was drawn against.
#[derive(Clone, Copy, Deserialize)]
struct Door {
    direction: u8,
    point: [f64; 2],
    #[serde(default)]
    peer: u8,
}

#[derive(Deserialize)]
struct Data {
    order: Vec<u8>,
    rooms: Vec<Room>,
    links: Vec<Socket>,
    ports: HashMap<String, Vec<Door>>,
}

static DATA: LazyLock<Data> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../contract/plan.json")).expect("ship plan")
});

const NORMALS: [[f64; 2]; 4] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];

/// A door and its number in the room, which names it: `"10.1"`.
struct Port {
    index: usize,
    door: Door,
}

fn ports(id: u8) -> Vec<Port> {
    if let Some(own) = DATA.ports.get(&id.to_string()) {
        return own
            .iter()
            .enumerate()
            .map(|(index, door)| Port { index, door: *door })
            .collect();
    }
    DATA.links
        .iter()
        .enumerate()
        .filter(|(_, link)| !link.built_in && (link.a == id || link.b == id))
        .map(|(index, link)| {
            let first = link.a == id;
            let direction = match (link.start[0] != link.end[0], first) {
                (true, true) => 0,
                (true, false) => 2,
                (false, true) => 1,
                (false, false) => 3,
            };
            let point = if first { link.start } else { link.end };
            let peer = if first { link.b } else { link.a };
            Port {
                index,
                door: Door {
                    direction,
                    point,
                    peer,
                },
            }
        })
        .collect()
}

fn rotated([x, y]: [f64; 2], turn: u8) -> [f64; 2] {
    let [c, s] = NORMALS[usize::from(turn)];
    [c * x - s * y, s * x + c * y]
}

type Rect = [f64; 4];

fn intersects(a: Rect, b: Rect) -> bool {
    a[2].min(b[2]) - a[0].max(b[0]) > 0.025 && a[3].min(b[3]) - a[1].max(b[1]) > 0.025
}

/// The clear stern opening has a shallower collar.
fn corridor_half(outlet: &str, inlet: &str) -> f64 {
    if outlet == "1.0" || inlet == "1.0" {
        0.74
    } else {
        0.825
    }
}

#[derive(Clone, Copy)]
struct Placed {
    at: Room,
    turn: u8,
    /// The centre at home, for a room that was moved.
    home: Option<[f64; 2]>,
}

impl Placed {
    fn bounds(&self) -> Rect {
        let Room { x, y, w, d, .. } = self.at;
        [x - w / 2.0, y - d / 2.0, x + w / 2.0, y + d / 2.0]
    }

    /// Where a door of this room is, and which way it faces.
    fn door(&self, door: Door) -> ([f64; 2], u8) {
        let point = match self.home {
            None => door.point,
            Some([x, y]) => {
                let [dx, dy] = rotated([door.point[0] - x, door.point[1] - y], self.turn);
                [self.at.x + dx, self.at.y + dy]
            }
        };
        (point, (door.direction + self.turn) % 4)
    }
}

struct Passage {
    outlet: String,
    inlet: String,
    start: [f64; 2],
    end: [f64; 2],
}

/// The pilot's cabin and every room docked to it, in the order they were.
pub(super) struct Hull {
    rooms: Vec<Placed>,
    passages: Vec<Passage>,
}

pub(super) struct Fit {
    pub(super) joint: Joint,
    pub(super) beside: u8,
}

pub(super) fn order() -> impl Iterator<Item = u8> {
    DATA.order.iter().copied()
}

fn home(id: u8) -> Result<Room, &'static str> {
    DATA.rooms
        .iter()
        .find(|room| room.id == id)
        .copied()
        .ok_or(INVALID)
}

/// The room turned and moved so that its door `entry` is `gap` metres out of the door at `out`.
fn place(src: Room, entry: Door, out: ([f64; 2], u8), gap: f64) -> (Placed, [f64; 2]) {
    let (point, direction) = out;
    let turn = (direction + 6 - entry.direction) % 4;
    let normal = NORMALS[usize::from(direction)];
    let end = [point[0] + normal[0] * gap, point[1] + normal[1] * gap];
    let delta = rotated([entry.point[0] - src.x, entry.point[1] - src.y], turn);
    let across = turn % 2 == 1;
    let at = Room {
        x: end[0] - delta[0],
        y: end[1] - delta[1],
        w: if across { src.d } else { src.w },
        d: if across { src.w } else { src.d },
        ..src
    };
    let placed = Placed {
        at,
        turn,
        home: Some([src.x, src.y]),
    };
    (placed, end)
}

impl Hull {
    /// The hull of a stored ship.
    pub(super) fn of(joints: &[Joint]) -> Result<Self, &'static str> {
        let mut hull = Self {
            rooms: vec![Placed {
                at: home(1)?,
                turn: 0,
                home: None,
            }],
            passages: vec![],
        };
        for joint in joints {
            let out = hull.door(&joint.parent).ok_or(SOCKET)?;
            let entry = ports(joint.id)
                .into_iter()
                .find(|p| format!("{}.{}", joint.id, p.index) == joint.entry)
                .ok_or(SOCKET)?;
            let (placed, end) = place(home(joint.id)?, entry.door, out, joint.gap);
            hull.rooms.push(placed);
            hull.passages.push(Passage {
                outlet: joint.parent.clone(),
                inlet: joint.entry.clone(),
                start: out.0,
                end,
            });
            for more in &joint.connections {
                let start = hull.door(&more.parent).ok_or(SOCKET)?.0;
                let end = hull.door(&more.entry).ok_or(SOCKET)?.0;
                hull.passages.push(Passage {
                    outlet: more.parent.clone(),
                    inlet: more.entry.clone(),
                    start,
                    end,
                });
            }
        }
        Ok(hull)
    }

    pub(super) fn has(&self, id: u8) -> bool {
        self.rooms.iter().any(|room| room.at.id == id)
    }

    fn door(&self, key: &str) -> Option<([f64; 2], u8)> {
        let (id, index) = key.split_once('.')?;
        let (id, index) = (id.parse::<u8>().ok()?, index.parse::<usize>().ok()?);
        let room = self.rooms.iter().find(|room| room.at.id == id)?;
        let port = ports(id).into_iter().find(|p| p.index == index)?;
        Some(room.door(port.door))
    }

    /// The ground taken by rooms and passages.
    fn spans(&self) -> Vec<Rect> {
        let mut boxes: Vec<Rect> = self.rooms.iter().map(Placed::bounds).collect();
        for p in &self.passages {
            let ([x, y], [a, b]) = (p.start, p.end);
            if (a - x).hypot(b - y) < 0.03 {
                continue;
            }
            let half = corridor_half(&p.outlet, &p.inlet);
            let u = if (x - a).abs() < 0.01 { half } else { 0.0 };
            let v = if u != 0.0 { 0.0 } else { half };
            boxes.push([a.min(x) - u, b.min(y) - v, a.max(x) + u, b.max(y) + v]);
        }
        boxes
    }

    /// The free doors: nothing docked to them and room in front.
    fn free(&self, boxes: &[Rect]) -> Vec<(String, u8, ([f64; 2], u8))> {
        let mut free = vec![];
        for room in &self.rooms {
            let id = room.at.id;
            for port in ports(id) {
                let key = format!("{id}.{}", port.index);
                if self
                    .passages
                    .iter()
                    .any(|p| p.inlet == key || p.outlet == key)
                {
                    continue;
                }
                let (point, direction) = room.door(port.door);
                let [dx, dy] = NORMALS[usize::from(direction)];
                let (x, y) = (point[0] + dx * 0.52, point[1] + dy * 0.52);
                let front = [x - 0.2, y - 0.2, x + 0.2, y + 0.2];
                if !boxes.iter().any(|b| intersects(*b, front)) {
                    free.push((key, id, (point, direction)));
                }
            }
        }
        free
    }

    /// For each free door, the shortest passage in whole metres at which this room fits.
    pub(super) fn fits(&self, id: u8) -> Vec<Fit> {
        let Ok(src) = home(id) else {
            return vec![];
        };
        if self.has(id) {
            return vec![];
        }
        let boxes = self.spans();
        let mut fits = vec![];
        for (key, beside, out) in self.free(&boxes) {
            let mut entries = ports(id);
            // The door drawn against this neighbour is tried first.
            entries.sort_by_key(|p| p.door.peer != beside);
            'gaps: for gap in 0..=5u8 {
                for entry in &entries {
                    let metres = f64::from(gap);
                    let (placed, end) = place(src, entry.door, out, metres);
                    let inlet = format!("{id}.{}", entry.index);
                    let half = corridor_half(&key, &inlet);
                    let normal = NORMALS[usize::from(out.1)];
                    let (rx, ry) = (half * normal[1].abs(), half * normal[0].abs());
                    let [x, y] = out.0;
                    let corridor = [
                        x.min(end[0]) - rx,
                        y.min(end[1]) - ry,
                        x.max(end[0]) + rx,
                        y.max(end[1]) + ry,
                    ];
                    if boxes.iter().any(|b| intersects(*b, placed.bounds()))
                        || (gap > 0 && boxes.iter().any(|b| intersects(*b, corridor)))
                    {
                        continue;
                    }
                    fits.push(Fit {
                        joint: Joint {
                            id,
                            parent: key.clone(),
                            entry: inlet,
                            gap: metres,
                            w: None,
                            d: None,
                            station: None,
                            closed: Vec::new(),
                            connections: vec![],
                        },
                        beside,
                    });
                    break 'gaps;
                }
            }
        }
        fits
    }
}
