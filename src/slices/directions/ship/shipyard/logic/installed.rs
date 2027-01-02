//! Preserve the editor's turns and offsets. Its gap is clear space, while the picture and
//! collision deck also include sleeves on both ends. Adding a module never moves an old one.
use super::{Hull, Joint, NORMALS, Passage, Room, SOCKET};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const SLEEVES: f64 = 0.72;
// Keep the hatch centre at least 30 cm of wall + 60 cm of opening + 8 cm of lining from a corner.
const END_CLEARANCE: f64 = 0.98;

impl Room {
    fn center(self) -> [f64; 2] {
        [self.x, self.y]
    }
    fn half(self, axis: usize) -> f64 {
        [self.w, self.d][axis] / 2.
    }

    fn install(self, parent: Room, source: Room, axis: usize, out: f64, separation: f64) -> Self {
        let along = 1 - axis;
        let mut center = self.center();
        center[axis] =
            parent.center()[axis] + out * (parent.half(axis) + separation + self.half(axis));
        center[along] += parent.center()[along] - source.center()[along];
        if parent.id == 1 {
            // The pilot's three hatches have fixed centres on the physical hull.
            let reach = self.half(along) - END_CLEARANCE;
            center[along] = center[along].clamp(
                parent.center()[along] - reach,
                parent.center()[along] + reach,
            );
        }
        Self {
            x: center[0],
            y: center[1],
            ..self
        }
    }
}

struct Fitted {
    hull: Hull,
    placed: BTreeMap<u8, Room>,
    rooms: Vec<Value>,
}

fn module(key: &str) -> Result<u8, &'static str> {
    key.split_once('.')
        .and_then(|(id, _)| id.parse().ok())
        .ok_or(SOCKET)
}

impl Fitted {
    fn new(hull: Hull) -> Self {
        let first = hull.rooms[0].at;
        // This is the distance between the outer faces of the cabin hatches.
        let cabin = Room {
            w: 12.04,
            d: 4.8,
            ..first
        };
        Self {
            hull,
            placed: BTreeMap::from([(1, cabin)]),
            rooms: Vec::new(),
        }
    }

    fn source(&self, id: u8) -> Result<&super::Placed, &'static str> {
        self.hull.rooms.iter().find(|r| r.at.id == id).ok_or(SOCKET)
    }

    /// The old plan stored door centres on the editor hull. If adapting to the wider
    /// cabin would clip a neighbour, slide the new room the shortest possible distance
    /// along the same wall. The gap, rotation and every installed room stay fixed.
    fn clear_of_neighbours(
        &self,
        room: Room,
        parent: Room,
        side: usize,
    ) -> Result<Room, &'static str> {
        let axis = 1 - side;
        let reach = room.half(side) - END_CLEARANCE
            + if parent.id == 1 {
                0.
            } else {
                parent.half(side) - END_CLEARANCE
            };
        let wanted = room.center()[side];
        let blocked: Vec<_> = self
            .placed
            .values()
            .filter(|other| {
                (other.center()[axis] - room.center()[axis]).abs()
                    < room.half(axis) + other.half(axis) - 0.02
            })
            .map(|other| {
                let margin = room.half(side) + other.half(side);
                [other.center()[side] - margin, other.center()[side] + margin]
            })
            .collect();
        let free = |at: &f64| {
            (*at - parent.center()[side]).abs() <= reach + 1e-6
                && blocked
                    .iter()
                    .all(|[lo, hi]| *at <= lo + 1e-6 || *at >= hi - 1e-6)
        };
        let nearest = std::iter::once(wanted)
            .chain(blocked.iter().flatten().copied())
            .filter(free)
            .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
            .ok_or(SOCKET)?;
        Ok(if side == 0 {
            Room { x: nearest, ..room }
        } else {
            Room { y: nearest, ..room }
        })
    }

    fn passage(&mut self, link: &Passage) -> Result<Value, &'static str> {
        let a = module(&link.outlet)?;
        let b = module(&link.inlet)?;
        let parent = *self.placed.get(&a).ok_or(SOCKET)?;
        let origin = self.source(a)?.at;
        let direction = self.hull.door(&link.outlet).ok_or(SOCKET)?.1;
        if self.hull.door(&link.inlet).ok_or(SOCKET)?.1 != (direction + 2) % 4 {
            return Err(SOCKET);
        }
        let k = usize::from(direction % 2);
        let out = NORMALS[usize::from(direction)][k];
        let j = 1 - k;
        let child = if let Some(existing) = self.placed.get(&b) {
            *existing
        } else {
            let gap = (link.end[k] - link.start[k]).abs();
            let source = self.source(b)?;
            let projected = source.at.install(parent, origin, k, out, gap + SLEEVES);
            let r = self.clear_of_neighbours(projected, parent, j)?;
            self.rooms
                .push(json!({"id":b,"x":r.x,"y":r.y,"w":r.w,"d":r.d,"turn":source.turn}));
            self.placed.insert(b, r);
            r
        };
        let mut start = parent.center();
        let mut end = child.center();
        start[k] += out * parent.half(k);
        end[k] -= out * child.half(k);
        // A second connection joins two already fixed rooms. Align holes in their common span.
        let min = (start[j] - parent.half(j)).max(end[j] - child.half(j)) + END_CLEARANCE;
        let max = (start[j] + parent.half(j)).min(end[j] + child.half(j)) - END_CLEARANCE;
        if min > max + 1e-6 || !(0.01..=20.).contains(&((end[k] - start[k]) * out)) {
            return Err(SOCKET);
        }
        if a != 1 {
            start[j] = (link.start[j] + start[j] - origin.center()[j]).clamp(min, max.max(min));
        }
        end[j] = start[j];
        Ok(json!({"a":a,"b":b,"start":start,"end":end}))
    }
}

pub(in super::super) fn installed(joints: &[Joint]) -> Result<Value, &'static str> {
    let mut deck = Fitted::new(Hull::of(joints)?);
    let passages = std::mem::take(&mut deck.hull.passages);
    let links = passages
        .iter()
        .map(|l| deck.passage(l))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"rooms":deck.rooms,"links":links}))
}

#[cfg(test)]
#[path = "../tests/installed_tests.rs"]
mod tests;
