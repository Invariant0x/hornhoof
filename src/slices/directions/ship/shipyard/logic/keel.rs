//! Fitted orders use physical wall centres. The same calculation admits the order, offers it to
//! the crew, and projects installed rooms for the deck. Nothing is rounded or repositioned on load.
use super::super::super::api::{Item, ItemRoom, port};
use super::{Fit, Joint, NORMALS, Placed, Rect, Room, SOCKET};
use serde_json::{Value, json};

#[path = "lanes.rs"]
mod lanes;
use lanes::KEEL;

fn overlaps(a: Rect, b: Rect, tolerance: f64) -> bool {
    a[2].min(b[2]) - a[0].max(b[0]) > tolerance && a[3].min(b[3]) - a[1].max(b[1]) > tolerance
}

const EPS: f64 = 1e-6;

struct Berth {
    room: Placed,
    links: Vec<Link>,
}

struct Link {
    parent: u8,
    gap: f64,
    start: [f64; 2],
    end: [f64; 2],
    normal: [f64; 2],
}

impl Link {
    fn passage(&self, half: f64) -> Rect {
        let [x, y] = self.start;
        let [a, b] = self.end;
        let dx = half * self.normal[1].abs();
        let dy = half * self.normal[0].abs();
        [a.min(x) - dx, b.min(y) - dy, a.max(x) + dx, b.max(y) + dy]
    }

    fn clear(&self, room: Rect, others: &Deck<'_>) -> bool {
        let wide = self.passage(KEEL.corridor);
        let narrow = self.passage(KEEL.crossing);
        KEEL.clear(room, narrow, wide, self.parent)
            && others
                .0
                .iter()
                .all(|(_, other)| !overlaps(wide, other.room.bounds(), KEEL.touch))
            && others
                .links()
                .all(|other| !overlaps(narrow, other.passage(KEEL.crossing), KEEL.touch))
    }

    fn opposed(from: Hatch, to: Hatch) -> Result<Self, &'static str> {
        let normal = NORMALS[usize::from(from.direction)];
        let [dx, dy] = [to.start[0] - from.start[0], to.start[1] - from.start[1]];
        let across = dx * normal[1] - dy * normal[0];
        let gap = dx * normal[0] + dy * normal[1] - KEEL.sleeve;
        if (from.direction + 2) % 4 != to.direction
            || across.abs() > EPS
            || !(-EPS..=5. + EPS).contains(&gap)
        {
            return Err(SOCKET);
        }
        Ok(Self {
            parent: from.parent,
            start: from.start,
            end: to.start,
            normal,
            gap: gap.clamp(0., 5.),
        })
    }
}

impl Berth {
    fn fits(&self, others: &Deck<'_>) -> bool {
        let room = self.room.bounds();
        others
            .0
            .iter()
            .all(|(_, other)| !overlaps(room, other.room.bounds(), -KEEL.walls + 1e-9))
            && others
                .links()
                .all(|other| !overlaps(room, other.passage(KEEL.corridor), KEEL.touch))
            && self.links.iter().all(|link| link.clear(room, others))
    }
}

struct Hatch {
    parent: u8,
    direction: u8,
    start: [f64; 2],
}

impl Hatch {
    fn key(&self) -> String {
        format!("{}.{}", self.parent, self.direction)
    }

    fn wall(room: Placed, wall: u8) -> Self {
        let direction = (wall + room.turn) % 4;
        let [dx, dy] = NORMALS[usize::from(direction)];
        let Room { id, x, y, w, d } = room.at;
        Self {
            parent: id,
            direction,
            start: [x + dx * w / 2., y + dy * d / 2.],
        }
    }
}

pub(in super::super) struct Deck<'a>(Vec<(&'a Joint, Berth)>);

impl<'a> Deck<'a> {
    pub(in super::super) fn of(
        joints: impl IntoIterator<Item = &'a Joint>,
    ) -> Result<Self, &'static str> {
        let mut deck = Self(Vec::new());
        for joint in joints {
            let berth = deck.place(joint)?;
            deck.0.push((joint, berth));
        }
        Ok(deck)
    }

    fn links(&self) -> impl Iterator<Item = &Link> {
        self.0.iter().flat_map(|(_, berth)| &berth.links)
    }

    fn unoccupied(&self, key: &str) -> Result<Hatch, &'static str> {
        let (parent, wall) = port(key)?;
        if wall > 3
            || self
                .0
                .iter()
                .any(|(j, _)| j.sockets().any(|(a, b)| a == key || b == key))
        {
            return Err(SOCKET);
        }
        if let Some(hatch) = KEEL
            .ends()
            .find(|h| h.parent == parent && h.direction == wall)
        {
            return Ok(hatch);
        }
        let (host, berth) = self.0.iter().find(|(j, _)| j.id == parent).ok_or(SOCKET)?;
        if host.closed.contains(&wall) {
            return Err(SOCKET);
        }
        Ok(Hatch::wall(berth.room, wall))
    }

    fn hatch(&self, joint: &Joint) -> Result<Hatch, &'static str> {
        if let Some(station) = joint.station {
            return KEEL.hatch(&joint.parent, station).ok_or(SOCKET);
        }
        self.unoccupied(&joint.parent)
    }

    fn connect(&self, joint: &Joint, room: Placed, main: Link) -> Result<Vec<Link>, &'static str> {
        let mut links = vec![main];
        for (i, pair) in joint.connections.iter().enumerate() {
            let (id, wall) = port(&pair.entry)?;
            if id != joint.id
                || wall > 3
                || joint.closed.contains(&wall)
                || joint
                    .sockets()
                    .take(i + 1)
                    .any(|(_, entry)| entry == pair.entry)
            {
                return Err(SOCKET);
            }
            let to = Hatch::wall(room, wall);
            let from = match KEEL.project(&pair.parent, to.start) {
                Some(hatch) => hatch,
                None => self.unoccupied(&pair.parent)?,
            };
            let link = Link::opposed(from, to)?;
            let path = link.passage(KEEL.crossing);
            if links.iter().any(|other| {
                other.parent == link.parent
                    || overlaps(path, other.passage(KEEL.crossing), KEEL.touch)
            }) {
                return Err(SOCKET);
            }
            links.push(link);
        }
        Ok(links)
    }

    fn place(&self, joint: &Joint) -> Result<Berth, &'static str> {
        let (id, inlet) = port(&joint.entry)?;
        let (Some(mut w), Some(mut d)) = (joint.w, joint.d) else {
            return Err(SOCKET);
        };
        let side = KEEL.min_side..=KEEL.max_side;
        if id != joint.id
            || inlet > 3
            || joint.closed.len() > 3
            || joint
                .closed
                .iter()
                .enumerate()
                .any(|(i, wall)| *wall > 3 || *wall == inlet || joint.closed[..i].contains(wall))
            || joint.connections.len() > 3
            || !side.contains(&w)
            || !side.contains(&d)
        {
            return Err(SOCKET);
        }
        let Hatch {
            parent,
            direction,
            start,
        } = self.hatch(joint)?;
        let turn = (direction + 6 - inlet) % 4;
        if turn % 2 == 1 {
            std::mem::swap(&mut w, &mut d);
        }
        let normal = NORMALS[usize::from(direction)];
        let [dx, dy] = normal;
        let length = KEEL.sleeve + joint.gap;
        let end = [start[0] + dx * length, start[1] + dy * length];
        let x = end[0] + dx * w / 2.;
        let y = end[1] + dy * d / 2.;
        let room = Placed {
            at: Room { id, x, y, w, d },
            turn,
            home: None,
        };
        let main = Link {
            parent,
            start,
            end,
            normal,
            gap: joint.gap,
        };
        let berth = Berth {
            room,
            links: self.connect(joint, room, main)?,
        };
        if !berth.fits(self) {
            return Err(SOCKET);
        }
        let standing = self.0.iter().map(|(_, b)| b.room.bounds());
        if !KEEL.within_world(standing.chain([room.bounds()])) {
            return Err("This compartment would exceed the ship's maximum width.");
        }
        Ok(berth)
    }

    pub(in super::super) fn floor(&self, id: u8) -> Option<ItemRoom<'_>> {
        let (joint, berth) = self.0.iter().find(|(joint, _)| joint.id == id)?;
        let Room { x, y, w, d, .. } = berth.room.at;
        Some(ItemRoom {
            center: [x, y],
            size: [w, d],
            turn: berth.room.turn,
            closed: &joint.closed,
        })
    }

    pub(in super::super) fn rooms(&self) -> impl Iterator<Item = Value> {
        self.0.iter().map(|(joint, berth)| {
            let Room { id, x, y, w, d } = berth.room.at;
            let mut room = json!({"id":id,"x":x,"y":y,"w":w,"d":d,"turn":berth.room.turn});
            if !joint.closed.is_empty() {
                room["closed"] = json!(joint.closed);
            }
            room
        })
    }

    pub(in super::super) fn installed(&self, items: &[Item]) -> Value {
        let (mut rooms, mut links) = KEEL.frame();
        for ((joint, berth), mut room) in self.0.iter().zip(self.rooms()) {
            let id = joint.id;
            let contents: Vec<_> = items.iter().filter(|item| item.room == id).collect();
            if !contents.is_empty() {
                room["items"] = json!(contents);
            }
            rooms.push(room);
            for ((outlet, inlet), link) in joint.sockets().zip(&berth.links) {
                links.push(json!({
                    "a":link.parent,"b":id,"outlet":outlet,"inlet":inlet,
                    "start":link.start,"end":link.end,"normal":link.normal,"gap":link.gap
                }));
            }
        }
        json!({"rooms":rooms,"links":links})
    }

    pub(in super::super) fn fitting() -> Value {
        KEEL.fitting()
    }

    /// One suggestion for every free side or hatch. Exact orders always go straight through place.
    pub(in super::super) fn fits(&self, id: u8) -> Vec<Fit> {
        let mut fits = Vec::new();
        for (beside, parent, direction) in KEEL.sides() {
            if let Some(joint) = self.first(id, &parent, direction, true) {
                fits.push(Fit { joint, beside });
            }
        }
        for hatch in KEEL.ends() {
            if let Some(joint) = self.first(id, &hatch.key(), hatch.direction, false) {
                fits.push(Fit {
                    joint,
                    beside: hatch.parent,
                });
            }
        }
        for (built, berth) in &self.0 {
            for wall in 0..4 {
                let key = format!("{}.{}", built.id, wall);
                let direction = (wall + berth.room.turn) % 4;
                if let Some(joint) = self.first(id, &key, direction, false) {
                    fits.push(Fit {
                        joint,
                        beside: built.id,
                    });
                }
            }
        }
        fits
    }

    /// A free interval can be shorter than a metre. Test contact points instead of sampling a grid.
    fn stations(&self, width: f64) -> impl Iterator<Item = f64> {
        let half = width / 2.;
        let sides = move |r: Rect, margin: f64| {
            [KEEL.home[0] - r[2] - margin, KEEL.home[0] - r[0] + margin]
        };
        let ends = [
            (KEEL.start + KEEL.stern) / 2.,
            KEEL.start + half,
            KEEL.stern - half,
        ];
        let rooms = self
            .0
            .iter()
            .flat_map(move |(_, b)| sides(b.room.bounds(), half + KEEL.walls));
        let lanes = KEEL.reserved().flat_map(move |(_, r)| sides(r, half));
        let ways = self
            .links()
            .flat_map(move |link| sides(link.passage(KEEL.corridor), half));
        ends.into_iter().chain(rooms).chain(lanes).chain(ways)
    }

    fn first(&self, id: u8, parent: &str, direction: u8, run: bool) -> Option<Joint> {
        let min = KEEL.min_side;
        let (w, d) = (KEEL.initial.w, KEEL.initial.d);
        for (w, d, turn) in [(w, d, 0), (w, d, 1), (min, min, 0)] {
            let inlet = (direction + 6 - turn) % 4;
            let mut joint = Joint {
                id,
                parent: parent.into(),
                entry: format!("{id}.{inlet}"),
                gap: 0.,
                w: Some(w),
                d: Some(d),
                station: None,
                closed: Vec::new(),
                connections: vec![],
            };
            let found = if run {
                self.stations(if turn == 0 { w } else { d }).any(|s| {
                    joint.station = Some(s);
                    self.place(&joint).is_ok()
                })
            } else {
                (0..=5).any(|gap| {
                    joint.gap = f64::from(gap);
                    self.place(&joint).is_ok()
                })
            };
            if found {
                return Some(joint);
            }
        }
        None
    }
}
