//! Keeps the world in step with the ship: who is aboard, what is built, where the furniture stands and the
//! captain's muster. Nothing here decides for anybody.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{
    Alarm, Person, State, Thing,
    biography::{self, MemoryEntry},
    character, find, places,
    places::{Catalog, Place, Placement},
    progression,
    state::{Event, Newest, Spot, Step},
};

/// A member missing from the context this long (seconds) really left.
const ABSENT_GRACE: f64 = 30.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    pub id: String,
    pub title: String,
}

#[derive(Clone)]
pub struct Context {
    pub members: Vec<Member>,
    /// Lost or exiled members, who leave at once.
    pub lost: BTreeSet<String>,
    /// Member -> the active assignment they work on.
    pub work: BTreeMap<String, Work>,
    pub modules: BTreeSet<u8>,
    pub layout: Vec<Placement>,
    pub catalog: Arc<Catalog>,
    pub alarm: Option<Alarm>,
    /// The ship has no approved goal yet: the officer is asking the captain for it, and a moment of one's own
    /// would ask it over again in the group.
    pub aimless: bool,
    /// Words for the person: what could be built, what stands movable in a compartment.
    pub offers: String,
    /// The compartment the yard is building now.
    pub building: Option<u8>,
    /// The way the ship has sailed; none while it is still moored at the station.
    pub sailed_km: u64,
    pub furniture: BTreeMap<u8, String>,
    /// Public snapshot of the assignments board used for F09 XP progression.
    pub board: Option<progression::BoardSnapshot>,
    pub places: Vec<Place>,
}

impl Context {
    pub fn new(catalog: Arc<Catalog>) -> Self {
        Context {
            members: vec![],
            lost: BTreeSet::new(),
            work: BTreeMap::new(),
            modules: BTreeSet::new(),
            layout: vec![],
            catalog,
            alarm: None,
            aimless: false,
            offers: String::new(),
            building: None,
            sailed_km: 0,
            furniture: BTreeMap::new(),
            board: None,
            places: vec![],
        }
    }
    /// Lays the places out; after the modules and the furniture are filled in.
    pub fn settle(mut self) -> Self {
        // The cabin is always there.
        self.modules.insert(1);
        self.places = self.catalog.there(&self.modules, &self.layout);
        self
    }
    pub fn built(&self, room: u8) -> bool {
        self.modules.contains(&room)
    }
    pub fn place(&self, id: &str) -> Option<&Place> {
        self.places.iter().find(|p| p.id == id)
    }
}

pub fn free_slot(st: &State, place: &Place) -> Option<usize> {
    (0..place.slots.len()).find(|n| {
        !st.things.iter().any(
            |t| matches!(&t.at, Spot::Place { place: id, slot } if *id == place.id && slot == n),
        )
    })
}

/// Whether somebody else stands, sits or lies there, or is on the way to.
pub fn occupied(st: &State, place: &Place, who: &str) -> bool {
    place.single()
        && st
            .people
            .iter()
            .any(|p| p.id != who && p.place.as_deref() == Some(place.id.as_str()))
}

/// The nearest free slot, open places of the same compartment first; the floor when everything is full.
fn nearest_spot(st: &State, cx: &Context, room: u8, from: [f64; 2]) -> Spot {
    cx.places
        .iter()
        .filter_map(|p| Some((p, free_slot(st, p)?)))
        .min_by(|(a, _), (b, _)| {
            let rank = |p: &Place| {
                (
                    p.room != room,
                    p.kind != "surface",
                    places::apart(from, p.approach),
                )
            };
            let (a, b) = (rank(a), rank(b));
            a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2))
        })
        .map_or(Spot::Floor { room, floor: from }, |(p, slot)| Spot::Place {
            place: p.id.clone(),
            slot,
        })
}

/// A free spot of the floor near the middle of a compartment, so that people do not stand in one another.
pub fn floor_spot(st: &State, cx: &Context, room: u8) -> [f64; 2] {
    let center = cx.catalog.center(room);
    let ring = (0..24).map(|n| {
        let angle = n as f64 * std::f64::consts::FRAC_PI_4;
        let reach = 0.8 + (n / 8) as f64 * 0.6;
        [
            center[0] + reach * angle.cos(),
            center[1] + reach * angle.sin(),
        ]
    });
    ring.into_iter()
        .find(|at| {
            !st.people
                .iter()
                .any(|p| p.room == room && places::apart(p.at, *at) < 0.5)
        })
        .unwrap_or(center)
}

/// Returns whether anything changed.
pub fn sync(st: &mut State, cx: &Context) -> bool {
    let before = st.clone();
    leave(st, cx);
    arrivals(st, cx);
    install(st, cx);
    resettle(st, cx);
    join(st, cx);
    muster(st, cx);
    *st != before
}

/// A short gap (membership not yet published) erases nobody; after it they leave and what they carry
/// is put down where they stand.
fn leave(st: &mut State, cx: &Context) {
    let t = st.t;
    let mut gone = vec![];
    for p in &mut st.people {
        if cx.members.iter().any(|m| m.id == p.id) {
            p.absent_since = None;
            continue;
        }
        let since = *p.absent_since.get_or_insert(t);
        if cx.lost.contains(&p.id) || t - since >= ABSENT_GRACE {
            gone.push(p.id.clone());
        }
    }
    // What they held lies where they stood; who they are stays in the file, for when they come back.
    for id in gone {
        let Some(i) = st.people.iter().position(|p| p.id == id) else {
            continue;
        };
        let person = st.people.remove(i);
        if let Some(held) = &person.holding
            && let Some(thing) = st.things.iter_mut().find(|t| t.id == *held)
        {
            thing.at = Spot::Floor {
                room: person.room,
                floor: person.at,
            };
        }
        progression::archive_career(
            &mut st.ledger.careers,
            &id,
            person.biography,
            person.progress,
        );
        st.event(&id, "left", &[], None);
    }
}

/// Who had a compartment built: the colleague whose order the events keep, else it was the captain.
pub fn ordered_by(st: &State, room: u8) -> Option<&str> {
    let ordered =
        |e: &&Event| e.key == "built" && e.params.as_ref().is_some_and(|p| p["room"] == room);
    st.events.iter().rev().find(ordered).map(|e| e.who.as_str())
}

/// Notes the compartment that is new aboard. What was there when the world first looked is no news.
fn arrivals(st: &mut State, cx: &Context) {
    // With nobody to tell there is also no ship to go by yet.
    if cx.members.is_empty() {
        return;
    }
    let new: Vec<u8> = cx.modules.difference(&st.known).copied().collect();
    if !st.known.is_empty()
        && let Some(&room) = new.last()
    {
        let by = ordered_by(st, room).map(str::to_owned);
        st.newest = Some(Newest { room, by });
    }
    st.known.extend(new);
}

/// The things of every built compartment are brought aboard once, by their ids.
fn install(st: &mut State, cx: &Context) {
    for kit in cx.catalog.kits.iter().filter(|k| cx.built(k.room)) {
        let mut count = BTreeMap::<&str, usize>::new();
        for spec in &kit.things {
            let n = count.entry(&spec.kind).or_default();
            let id = format!("{}-{:02}-{}", spec.kind, kit.room, n);
            *n += 1;
            if st.thing(&id).is_some() {
                continue;
            }
            let home = cx.place(&spec.place);
            let at = match home.and_then(|p| Some((p, free_slot(st, p)?))) {
                Some((p, slot)) => Spot::Place {
                    place: p.id.clone(),
                    slot,
                },
                None => nearest_spot(st, cx, kit.room, cx.catalog.center(kit.room)),
            };
            st.things.push(Thing {
                id,
                kind: spec.kind.clone(),
                owner: None,
                state: spec.state.clone(),
                at,
                claim: spec.claim,
            });
        }
    }
}

/// What a refit or moved furniture leaves behind: a thing whose place is gone goes to the nearest free one,
/// a person whose place is gone stands up.
fn resettle(st: &mut State, cx: &Context) {
    let mut seen = BTreeSet::new();
    let lost: Vec<usize> = (0..st.things.len())
        .filter(|&i| match &st.things[i].at {
            Spot::Place { place, slot } => {
                cx.place(place).is_none_or(|p| *slot >= p.slots.len())
                    || !seen.insert((place.clone(), *slot))
            }
            Spot::Person { person } => st.person(person).is_none(),
            Spot::Floor { room, .. } => !cx.built(*room),
        })
        .collect();
    for i in lost {
        let kit = st.things[i].id.rsplit('-').nth(1);
        let room = kit
            .and_then(|r| r.parse().ok())
            .filter(|r| cx.built(*r))
            .unwrap_or(1);
        let spot = nearest_spot(st, cx, room, cx.catalog.center(room));
        st.things[i].at = spot;
    }
    for i in 0..st.people.len() {
        if st.people[i].step.as_ref().is_some_and(|s| s.end.is_some()) {
            continue;
        }
        let used = st.people[i].place.clone();
        let place = used.as_deref().and_then(|id| cx.place(id));
        if used.is_some() && place.is_none() {
            let p = &mut st.people[i];
            p.place = None;
            p.pose = "stand".into();
        }
        if let Some(place) = place {
            // Moved furniture takes its people along.
            let at = if place.single() {
                [place.at[0], place.at[1]]
            } else {
                find::free_spot(st, &st.people[i].id, place)
            };
            let p = &mut st.people[i];
            (p.room, p.at) = (place.room, at);
        } else if !cx.built(st.people[i].room) {
            let at = floor_spot(st, cx, 1);
            let p = &mut st.people[i];
            (p.room, p.at, p.pose) = (1, at, "stand".into());
            (p.step, p.steps) = (None, Default::default());
        }
    }
}

/// Refresh identity, voice and what accepted work earned, without the legacy movement or order loop.
pub fn profiles(st: &mut State, cx: &Context) {
    leave(st, cx);
    join(st, cx);
    if let Some(board) = &cx.board {
        let t = st.t;
        progression::sync_board(st, board, t);
    }
}

fn join(st: &mut State, cx: &Context) {
    for m in &cx.members {
        if let Some(p) = st.people.iter_mut().find(|p| p.id == m.id) {
            p.name.clone_from(&m.name);
            progression::refresh_person(p, st.seed);
            continue;
        }
        let traits = character::traits_for(st.seed, &m.id);
        let (biography, progress) = progression::restore_or_init_profile(
            &mut st.ledger.careers,
            st.seed,
            &m.id,
            &traits,
            st.t,
        );
        let at = floor_spot(st, cx, 1);
        if let Some(mug) = st.things.iter_mut().find(|t| t.claim && t.owner.is_none()) {
            mug.owner = Some(m.id.clone());
        }
        st.people.push(Person {
            id: m.id.clone(),
            name: m.name.clone(),
            traits,
            room: 1,
            at,
            facing: 0.0,
            place: None,
            pose: "stand".into(),
            holding: None,
            doing: String::new(),
            manner: None,
            with: vec![],
            until: None,
            steps: Default::default(),
            step: None,
            hold: false,
            told: String::new(),
            nudged: true,
            absent_since: None,
            biography,
            progress,
        });
        st.event(&m.id, "joined", &[], None);
    }
}

/// The captain's general muster: everybody in the named compartments walks out.
fn muster(st: &mut State, cx: &Context) {
    if st.alarm != cx.alarm {
        match &cx.alarm {
            Some(a) if st.alarm.as_ref().is_none_or(|old| old.id != a.id) => {
                let by = a.by.clone();
                st.event("", "evacuation.start", &[("by", by.into())], None);
            }
            None => st.event("", "evacuation.over", &[], None),
            _ => {}
        }
        st.alarm.clone_from(&cx.alarm);
    }
    let Some(alarm) = st.alarm.clone() else {
        return;
    };
    for i in 0..st.people.len() {
        let p = &st.people[i];
        let heading = |s: &Step| {
            s.end
                .as_ref()
                .is_some_and(|end| !alarm.rooms.contains(&end.room))
        };
        if p.hold || !alarm.rooms.contains(&p.room) || p.step.as_ref().is_some_and(heading) {
            continue;
        }
        let Some(safe) = safe_room(cx, &alarm, p.room, p.at) else {
            continue;
        };
        let p = &mut st.people[i];
        p.halt(st.t);
        p.steps = [super::decision::Act::Walk {
            room: safe.to_string(),
            at: None,
        }]
        .into();
        p.told = "The captain called a general muster: you are leaving the compartment.".into();
    }
}

/// The compartment the muster names, else the nearest one it does not empty.
pub fn safe_room(cx: &Context, alarm: &Alarm, from: u8, at: [f64; 2]) -> Option<u8> {
    let open = |r: &u8| cx.built(*r) && !alarm.rooms.contains(r);
    alarm.safe.filter(open).or_else(|| {
        cx.catalog
            .rooms
            .keys()
            .copied()
            .filter(open)
            .min_by(|a, b| {
                let way = |r: &u8| cx.catalog.way((from, at), (*r, cx.catalog.center(*r)));
                way(a).total_cmp(&way(b))
            })
    })
}

pub fn remember_muster(person: &mut Person, alarm: u64, t: f64) {
    biography::record_memory(
        &mut person.biography,
        MemoryEntry {
            id: format!("evac:{}:{alarm}", person.id),
            at: t,
            kind: "life".into(),
            key: "memory.evacuated".into(),
            ..MemoryEntry::default()
        },
    );
}
