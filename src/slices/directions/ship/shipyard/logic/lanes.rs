//! The fixed passage frame is implicit in every fitted ship. Its plan, reserved floor and
//! selectable walls are derived from the same dimensions as the pilot's editor.
use super::{EPS, Hatch, NORMALS, Rect, overlaps, port};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::LazyLock;

#[derive(Serialize, Deserialize)]
struct Run {
    id: u8,
    offset: f64,
}

#[derive(Serialize, Deserialize)]
struct Cross {
    id: u8,
    to: u8,
    station: f64,
}

#[derive(Deserialize)]
struct FixedRoom {
    id: u8,
    w: f64,
    d: f64,
}

#[derive(Deserialize)]
pub(super) struct Size {
    pub(super) w: f64,
    pub(super) d: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Keel {
    passages: Vec<Run>,
    crossings: Vec<Cross>,
    cabin: FixedRoom,
    hold: FixedRoom,
    pub(super) initial: Size,
    pub(super) start: f64,
    pub(super) stern: f64,
    pub(super) home: [f64; 2],
    face: f64,
    pub(super) sleeve: f64,
    lane: f64,
    pub(super) walls: f64,
    pub(super) corridor: f64,
    pub(super) crossing: f64,
    pub(super) touch: f64,
    pub(super) min_side: f64,
    pub(super) max_side: f64,
    world_span: f64,
    floor_inset: f64,
    path_half: f64,
}

pub(super) static KEEL: LazyLock<Keel> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../contract/keel.json")).expect("ship passages")
});

const SIDES: [(&str, u8); 2] = [("p", 1), ("s", 3)];

impl Keel {
    fn stations(&self) -> [f64; 2] {
        [self.start + self.crossing, self.stern - self.crossing]
    }

    fn extent(&self) -> [f64; 2] {
        [-self.cabin.w / 2., self.stern + self.sleeve + self.hold.w]
    }

    fn fixed(&self) -> [Rect; 2] {
        let [x, y] = self.home;
        let bow = self.cabin.w / 2.;
        let stern = x - self.stern - self.sleeve;
        [
            [
                x - bow,
                y - self.cabin.d / 2.,
                x + bow,
                y + self.cabin.d / 2.,
            ],
            [
                stern - self.hold.w,
                y - self.hold.d / 2.,
                stern,
                y + self.hold.d / 2.,
            ],
        ]
    }

    pub(super) fn ends(&self) -> impl Iterator<Item = Hatch> {
        self.passages
            .iter()
            .filter(|run| run.offset != 0.)
            .flat_map(|run| {
                [(0, self.start), (2, self.stern)].map(|(direction, station)| Hatch {
                    parent: run.id,
                    direction,
                    start: [self.home[0] - station, self.home[1] + run.offset],
                })
            })
    }

    pub(super) fn sides(&self) -> impl Iterator<Item = (u8, String, u8)> {
        self.passages.iter().flat_map(|run| {
            SIDES.map(|(suffix, direction)| (run.id, format!("{}.{suffix}", run.id), direction))
        })
    }

    pub(super) fn hatch(&self, key: &str, station: f64) -> Option<Hatch> {
        let [first, last] = self.stations();
        if !(first..=last).contains(&station) {
            return None;
        }
        let (id, side) = key.split_once('.')?;
        let run = self.passages.iter().find(|run| run.id.to_string() == id)?;
        let (_, direction) = SIDES.into_iter().find(|(name, _)| *name == side)?;
        let [x, y] = self.home;
        let sign = NORMALS[usize::from(direction)][1];
        Some(Hatch {
            parent: run.id,
            direction,
            start: [x - station, y + run.offset + sign * self.face],
        })
    }

    /// Project the selected room wall onto a passage. Only secondary links use a transverse wall.
    pub(super) fn project(&self, key: &str, [x, y]: [f64; 2]) -> Option<Hatch> {
        if let Some(hatch) = self.hatch(key, self.home[0] - x) {
            return Some(hatch);
        }
        let (parent, direction @ (0 | 2)) = port(key).ok()? else {
            return None;
        };
        let (cross, offset) = self.crosses().find(|(c, _)| c.id == parent)?;
        // Leave the full walkable mouth past the sleeve and the lining.
        let margin = self.face + self.sleeve + self.floor_inset + self.path_half;
        let at = y - self.home[1];
        if at < offset.min(0.) + margin - EPS || at > offset.max(0.) - margin + EPS {
            return None;
        }
        let sign = NORMALS[usize::from(direction)][0];
        Some(Hatch {
            parent,
            direction,
            start: [self.home[0] - cross.station + sign * self.face, y],
        })
    }

    fn crosses(&self) -> impl Iterator<Item = (&Cross, f64)> {
        self.crossings.iter().map(|cross| {
            let run = self
                .passages
                .iter()
                .find(|run| run.id == cross.to)
                .expect("passage");
            (cross, run.offset)
        })
    }

    pub(super) fn reserved(&self) -> impl Iterator<Item = (u8, Rect)> {
        let [x, y] = self.home;
        let runs = self.passages.iter().map(move |run| {
            let at = y + run.offset;
            // The fixed sleeves continue only the centre passage to the pilot cabin and the hold.
            let (aft, fore) = if run.offset == 0. {
                (self.stern + self.sleeve, self.cabin.w / 2.)
            } else {
                (self.stern, self.start)
            };
            (run.id, [x - aft, at - self.lane, x - fore, at + self.lane])
        });
        runs.chain(self.crosses().map(move |(cross, offset)| {
            let at = x - cross.station;
            (
                cross.id,
                [
                    at - self.lane,
                    y + offset.min(0.),
                    at + self.lane,
                    y + offset.max(0.),
                ],
            )
        }))
    }

    /// Room bounds end at the bow and the rear of the hold. Only the host passage can meet a connector.
    pub(super) fn clear(&self, room: Rect, narrow: Rect, wide: Rect, parent: u8) -> bool {
        let [first, last] = self.extent();
        let within =
            |r: Rect| self.home[0] - r[2] >= first - EPS && self.home[0] - r[0] <= last + EPS;
        let tolerance = if self.crossings.iter().any(|c| c.id == parent) {
            self.touch + EPS
        } else {
            self.touch
        };
        within(room)
            && within(narrow)
            && self.fixed().into_iter().all(|fixed| {
                !overlaps(room, fixed, -self.walls + 1e-9) && !overlaps(wide, fixed, self.touch)
            })
            && self.reserved().all(|(id, lane)| {
                !overlaps(room, lane, self.touch)
                    && (id == parent || !overlaps(narrow, lane, tolerance))
            })
    }

    /// Movement measures the entire walkable Z range, including the paths on the empty side.
    /// Rounding is monotone, so only the outermost floor edges need conversion to 0.1 mm units.
    pub(super) fn within_world(&self, rooms: impl Iterator<Item = Rect>) -> bool {
        let paths = self.passages.iter().map(|run| {
            let z = -(self.home[1] + run.offset);
            (z - self.path_half, z + self.path_half)
        });
        let floors = rooms.map(|[_, y0, _, y1]| (-y1 + self.floor_inset, -y0 - self.floor_inset));
        let (lo, hi) = paths.chain(floors).fold(
            (f64::INFINITY, f64::NEG_INFINITY),
            |(lo, hi), (start, end)| (lo.min(start), hi.max(end)),
        );
        // Match Math.round, including negative values exactly halfway between ticks.
        let ticks = |z: f64| (z * 10_000. + 0.5).floor();
        ticks(hi) - ticks(lo) <= self.world_span * 10_000.
    }

    pub(super) fn fitting(&self) -> Value {
        let ends: Vec<_> = self.ends().map(|h| h.key()).collect();
        let sides: serde_json::Map<_, _> = self
            .sides()
            .map(|(_, key, direction)| {
                let side = if direction == 1 { "port" } else { "starboard" };
                (key, json!(side))
            })
            .collect();
        json!({
            "minSide":self.min_side, "maxSide":self.max_side, "gap":[0,5],
            "worldSpan":self.world_span,"floorInset":self.floor_inset,"pathHalf":self.path_half,
            "sides":sides,"station":self.stations(),"passages":self.passages,"crossings":self.crossings,
            "endPorts":ends,"extent":self.extent(),
            "connections":{"max":3,"fields":["parent","entry"],"crossingWalls":[0,2]},
            "units":"metres", "walls":[0,1,2,3], "stationFrom":"centre of 01, aft",
            "roomParent":"<roomId>.<wall>, omit station", "entry":"<compartment>.<wall>"
        })
    }

    pub(super) fn frame(&self) -> (Vec<Value>, Vec<Value>) {
        let [x, y] = self.home;
        let first = x - self.start;
        let last = x - self.stern;
        let hold = &self.hold;
        let mut rooms: Vec<_> = self
            .passages
            .iter()
            .map(|run| {
                json!({
                    "id":run.id, "x":(first+last)/2., "y":y+run.offset,
                    "w":self.stern-self.start, "d":2.*self.face, "turn":0
                })
            })
            .collect();
        rooms.insert(1,json!({"id":hold.id,"x":last-self.sleeve-hold.w/2.,"y":y,"w":hold.w,"d":hold.d,"turn":0}));
        let mut links = vec![
            json!({"a":self.cabin.id,"b":0,"outlet":format!("{}.0",self.cabin.id),"inlet":"0.0","start":[first+self.sleeve,y],"end":[first,y],"normal":[-1,0],"gap":0}),
            json!({"a":0,"b":hold.id,"outlet":"0.2","inlet":format!("{}.0",hold.id),"start":[last,y],"end":[last-self.sleeve,y],"normal":[-1,0],"gap":0}),
        ];
        for (cross, offset) in self.crosses() {
            let x = x - cross.station;
            let sign = if offset > 0. { 1 } else { -1 };
            let n = f64::from(sign);
            let (out, inlet, outlet, into) = if sign == 1 {
                ("p", 3, 1, "s")
            } else {
                ("s", 1, 3, "p")
            };
            let clear = self.face + self.sleeve;
            rooms.push(json!({
                "id":cross.id, "x":x, "y":y+offset/2., "w":2.*self.face, "d":offset.abs()-2.*clear, "turn":0
            }));
            links.push(json!({
                "a":0, "b":cross.id, "outlet":format!("0.{out}"), "inlet":format!("{}.{inlet}",cross.id),
                "start":[x,y+n*self.face], "end":[x,y+n*clear], "normal":[0,sign], "gap":0
            }));
            links.push(json!({
                "a":cross.id, "b":cross.to, "outlet":format!("{}.{outlet}",cross.id), "inlet":format!("{}.{into}",cross.to),
                "start":[x,y+offset-n*clear], "end":[x,y+offset-n*self.face], "normal":[0,sign], "gap":0
            }));
        }
        (rooms, links)
    }
}
