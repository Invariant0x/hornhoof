//! Deterministic crew-life simulation: finite items, character, needs, shared
//! goods and crew-initiated furniture moves. No I/O and no system clock: the
//! caller passes the context and the target life-seconds to [`advance`].
//!
//! Time: `seconds` are real unpaused seconds; ship hours = seconds / 600
//! (clock = 07:00 + seconds * 6 / 3600 h). One ship day = 14 400 seconds.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[path = "biography.rs"]
pub mod biography;
#[path = "progression.rs"]
pub mod progression;

pub const DAY: f64 = 14_400.0;
const HOUR: f64 = 600.0;
const FIRST_REFILL: f64 = 13_800.0; // 06:00 of ship day one
const MAX_EVENTS: usize = 80;
/// A member missing from the context this long (life seconds) really left.
const ABSENT_GRACE: f64 = 30.0;
const PICK: f64 = 2.0;
const PUT: f64 = 2.0;
const FILL: f64 = 8.0;
const WASH: f64 = 15.0;
const WAIT: f64 = 20.0;
const TICK_WORK: f64 = 30.0;
const MEAL: f64 = 300.0; // 30 ship minutes
const SIP: f64 = 150.0;
const GIVE: f64 = 2.0;
/// Affinity (−100…100) from which somebody brings a friend a drink or food.
const FRIEND_HELP: f64 = 30.0;
const FRIENDS: f64 = 40.0;
const COOLED: f64 = 25.0;
const DECAY_EVERY: f64 = HOUR;
/// At work: hunger below this, energy below this (a sip) or this (a nap) takes the member away from the desk.
const BREAK_HUNGER: f64 = 25.0;
const BREAK_TIRED: f64 = 15.0;
const BREAK_NAP: f64 = 8.0;
const BREAK_RETRY: f64 = 300.0;
const DECAY: f64 = 0.995;
/// Overall pace of growing closer; compatibility and diminishing returns shape it further.
const GAIN: f64 = 0.8;
const HELP_COOLDOWN: f64 = 900.0;
const GOODS_CAP: [i64; 3] = [12, 8, 20]; // tea, cocoa, rations
const HABITS: [&str; 7] = [
    "own-mug",
    "reads-at-table",
    "tidies-others",
    "walks-after-meals",
    "quiet-corner",
    "early-tea",
    "night-snack",
];

// ───────────────────────────── catalog ─────────────────────────────

#[derive(Clone, Debug, Deserialize)]
pub struct InitCfg {
    pub threshold: f64,
    pub min_gain: f64,
    pub ideal: f64,
    pub seconds: f64,
    pub patience: u8,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Surface {
    pub id: String,
    pub room: u8,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub furniture: Option<u32>,
    pub slots: Vec<[f64; 3]>,
    pub approach: [f64; 2],
    pub seats: Vec<String>,
    #[serde(default, skip_serializing)]
    pub capacity: Option<usize>,
    /// Exists only while this module is built (a refit adds it).
    #[serde(default, skip_serializing)]
    pub with_module: Option<u8>,
    /// Exists only while this module is NOT built (a refit takes it away).
    #[serde(default, skip_serializing)]
    pub without_module: Option<u8>,
    /// Places that take over the things living here, in this order, while this one is absent.
    #[serde(default, skip_serializing)]
    pub stand_ins: Vec<String>,
}
impl Surface {
    /// The place is really there: its room is built (the first room always is) and its refit condition holds.
    pub fn exists(&self, modules: &BTreeSet<u8>) -> bool {
        (self.room == 1 || modules.contains(&self.room)) && self.present(modules)
    }
    pub fn present(&self, modules: &BTreeSet<u8>) -> bool {
        self.with_module.is_none_or(|m| modules.contains(&m))
            && self.without_module.is_none_or(|m| !modules.contains(&m))
    }
}
#[derive(Clone, Debug, Deserialize)]
pub struct KitItem {
    pub kind: String,
    pub count: usize,
    pub home: Option<String>,
    pub homes: Option<Vec<String>>,
    pub state: Option<String>,
    #[serde(default)]
    pub claim: bool,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Kit {
    pub room: u8,
    pub items: Vec<KitItem>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Candidate {
    pub room: u8,
    pub x: f64,
    pub y: f64,
    pub turn: i64,
    pub reason: String,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Home {
    pub pivot: [f64; 2],
}
#[derive(Clone, Debug, Deserialize)]
pub struct Catalog {
    pub speed: f64,
    pub interroom: f64,
    pub rooms: BTreeMap<String, [f64; 2]>,
    pub furniture: BTreeMap<String, Home>,
    pub initiative: InitCfg,
    pub surfaces: Vec<Surface>,
    pub kits: Vec<Kit>,
    pub candidates: BTreeMap<String, Vec<Candidate>>,
}

impl Catalog {
    pub fn load() -> Catalog {
        serde_json::from_str(include_str!("catalog.json")).expect("routines/catalog.json")
    }
    fn center(&self, room: u8) -> [f64; 2] {
        self.rooms
            .get(&room.to_string())
            .copied()
            .unwrap_or([0.0, 0.0])
    }
}

// ───────────────────────────── context ─────────────────────────────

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
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub kind: String,
}
/// Evacuation order (mirror of `app_core::alarm::Evacuation`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Alarm {
    pub id: u64,
    pub rooms: BTreeSet<u8>,
    pub safe: Option<u8>,
    pub reason: String,
    pub by: String,
}
#[derive(Clone)]
pub struct Context {
    pub members: Vec<Member>,
    /// Members executing an `active` assignment.
    pub working: BTreeSet<String>,
    pub modules: BTreeSet<u8>,
    pub layout: Vec<Placement>,
    pub catalog: Arc<Catalog>,
    /// Evacuation in force.
    pub alarm: Option<Alarm>,
    /// Member -> id of the active assignment given to them personally.
    pub tasks: BTreeMap<String, String>,
    /// Lost or exiled members who leave the deck immediately without waiting for `ABSENT_GRACE`.
    pub lost: BTreeSet<String>,
    /// Public snapshot of the assignments board used for F09 XP progression.
    pub board: Option<progression::BoardSnapshot>,
}
impl Context {
    pub fn new(catalog: Arc<Catalog>) -> Self {
        Context {
            members: vec![],
            working: BTreeSet::new(),
            modules: BTreeSet::new(),
            layout: vec![],
            catalog,
            alarm: None,
            tasks: BTreeMap::new(),
            lost: BTreeSet::new(),
            board: None,
        }
    }
    fn usable(&self, room: u8) -> bool {
        room == 1 || self.modules.contains(&room)
    }
    /// Usable and not being evacuated: where daily life may happen.
    fn open(&self, room: u8) -> bool {
        self.usable(room) && !self.alarm.as_ref().is_some_and(|a| a.rooms.contains(&room))
    }
}

// ───────────────────────────── state ─────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Traits {
    pub patience: u8,
    pub tidiness: u8,
    pub sociability: u8,
    pub chronotype: String,
    pub drink: String,
    pub habits: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Needs {
    pub energy: f64,
    pub nourishment: f64,
    pub social: f64,
    pub comfort: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Place {
    Surface { surface: String, slot: usize },
    Person { person: String },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub home: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub state: String,
    pub at: Place,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved: Option<String>,
    #[serde(default)]
    pub claim: bool,
    /// Who used it last (eating or drinking).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_by: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Goods {
    pub tea: i64,
    pub cocoa: i64,
    pub rations: i64,
    pub reserve: i64,
    pub order: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Social {
    pub surface: String,
    pub room: u8,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Event {
    pub at: f64,
    pub who: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<BTreeMap<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Initiative {
    pub id: String,
    pub by: String,
    pub code: u32,
    pub reason: String,
    pub from: Option<Placement>,
    pub to: Placement,
    pub gain: f64,
    pub at: f64,
    pub state: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Route {
    pub value: f64,
    pub count: f64,
    pub at: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Pending {
    pub id: String,
    pub by: String,
    pub code: u32,
    pub reason: String,
    pub from: Option<Placement>,
    pub to: Placement,
    pub gain: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum UseKind {
    Eat,
    Drink,
    Read,
    Rest,
    Chat,
    Sleep,
    Walk,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum Target {
    Surface { id: String },
    Home,
    Near,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Go {
        surface: String,
    },
    Pick {
        item: String,
    },
    Put {
        target: Target,
        leave: bool,
    },
    Fill {
        surface: String,
    },
    Wash,
    Use {
        kind: UseKind,
        secs: f64,
        item: Option<String>,
        seat: Option<String>,
        surface: Option<String>,
        with: Option<String>,
    },
    Wait {
        secs: f64,
    },
    Move {
        code: u32,
        cand: usize,
    },
    Work,
    /// Hand the item in hand to somebody standing in the same room.
    Give {
        to: String,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub op: Op,
    pub since: f64,
    pub until: f64,
    pub room: u8,
    pub surface: Option<String>,
    pub seat: Option<String>,
    pub item: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Invite {
    pub from: String,
    pub surface: String,
    pub at: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub traits: Traits,
    pub needs: Needs,
    pub needs_t: f64,
    pub room: u8,
    pub pos: [f64; 2],
    pub at_surface: Option<String>,
    pub holding: Option<String>,
    pub activity: String,
    pub motive: String,
    pub step: Option<Step>,
    pub plan: VecDeque<Op>,
    pub hold: bool,
    /// Reserved seat or bunk id for the current plan.
    pub seat: Option<String>,
    pub waited: f64,
    pub next_drink: f64,
    pub last_meal: f64,
    pub woke_at: f64,
    pub invite: Option<Invite>,
    /// Plan activity to return to after a blocking wait.
    pub resume: String,
    /// Set while the member is missing from the context; removed after `ABSENT_GRACE`.
    #[serde(default)]
    pub absent_since: Option<f64>,
    /// A helper may bring something again after this time.
    #[serde(default)]
    pub next_help: f64,
    /// Somebody already looks after this person until this time.
    #[serde(default)]
    pub cared: f64,
    /// At work, the member stepped away for this reason (hunger, tired, exhausted) or is dealing with a gift.
    #[serde(default)]
    pub on_break: Option<String>,
    /// No new break before this time.
    #[serde(default)]
    pub next_break: f64,
    /// F05: persistent biography, temperament, wardrobe style and bounded personal memory.
    #[serde(default)]
    pub biography: biography::Biography,
    /// F09: 10-level server-side XP progression derived from accepted board results.
    #[serde(default)]
    pub progress: progression::PersonProgress,
}
/// Transient audit record of one pick/put (not persisted).
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    pub item: String,
    pub person: String,
    pub surface: String,
    pub room: u8,
    pub pick: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub seed: u64,
    pub rng: u64,
    pub t: f64,
    pub revision: u64,
    pub initiative: bool,
    pub people: Vec<Person>,
    pub items: Vec<Item>,
    pub installed: BTreeSet<u8>,
    /// What the last refit looked at (modules, installed rooms, number of things); it looks again when this changes.
    #[serde(default)]
    pub refit_key: u64,
    pub goods: Goods,
    pub social: Option<Social>,
    pub events: Vec<Event>,
    pub initiatives: Vec<Initiative>,
    pub reverted: BTreeSet<u32>,
    pub cooldown: BTreeMap<u32, f64>,
    pub routes: BTreeMap<String, Route>,
    pub meetings: BTreeMap<u8, u32>,
    pub rearranging: BTreeMap<u32, String>,
    pub pending: Vec<Pending>,
    pub next_refill: f64,
    pub next_id: u64,
    /// Pairwise affinity −100…100, key `a|b` with a < b.
    #[serde(default)]
    pub relations: BTreeMap<String, f64>,
    /// Times the pair helped each other.
    #[serde(default)]
    pub helped: BTreeMap<String, u32>,
    #[serde(default)]
    pub friends: BTreeSet<String>,
    /// `item|person`: a dirty item somebody tidy already took offence at.
    #[serde(default)]
    pub grudges: BTreeSet<String>,
    #[serde(default)]
    pub next_decay: f64,
    /// Evacuation as last seen; persisted so it is raised again after a restart.
    #[serde(default)]
    pub alarm: Option<Alarm>,
    /// F05/F09: flattened careers and deduplicated progression ledger.
    #[serde(flatten, default)]
    pub ledger: progression::Ledger,
    #[serde(skip)]
    pub moves: Vec<Moved>,
}

pub enum Effect {
    Furniture {
        initiative_id: String,
        by: String,
        by_name: String,
        code: u32,
        /// Kept for the effect log; the host applies only `to`.
        #[allow(dead_code)]
        from: Option<Placement>,
        to: Placement,
    },
}

impl State {
    pub fn new(seed: u64) -> State {
        State {
            seed,
            rng: seed ^ 0xA5A5_5A5A_1234_5678,
            t: 0.0,
            revision: 1,
            initiative: true,
            people: vec![],
            items: vec![],
            installed: BTreeSet::new(),
            refit_key: 0,
            goods: Goods {
                tea: 12,
                cocoa: 8,
                rations: 20,
                reserve: 60,
                order: 80.0,
            },
            social: None,
            events: vec![],
            initiatives: vec![],
            reverted: BTreeSet::new(),
            cooldown: BTreeMap::new(),
            routes: BTreeMap::new(),
            meetings: BTreeMap::new(),
            rearranging: BTreeMap::new(),
            pending: vec![],
            next_refill: FIRST_REFILL,
            next_id: 1,
            relations: BTreeMap::new(),
            helped: BTreeMap::new(),
            friends: BTreeSet::new(),
            grudges: BTreeSet::new(),
            next_decay: DECAY_EVERY,
            alarm: None,
            ledger: progression::Ledger::default(),
            moves: vec![],
        }
    }
    fn rnd(&mut self) -> f64 {
        (mix(&mut self.rng) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn pick(&mut self, n: usize) -> usize {
        ((self.rnd() * n as f64) as usize).min(n.saturating_sub(1))
    }
}

fn mix(z: &mut u64) -> u64 {
    *z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut x = *z;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// Character depends only on the installation seed and the member id.
pub fn traits_for(seed: u64, id: &str) -> Traits {
    let mut z = seed ^ fnv(id);
    let mut r = |n: usize| (mix(&mut z) % n as u64) as usize;
    let patience = 1 + r(5) as u8;
    let tidiness = 1 + r(5) as u8;
    let sociability = 1 + r(5) as u8;
    let chronotype = ["early", "even", "late"][r(3)].to_owned();
    let drink = ["tea", "cocoa", "water"][r(3)].to_owned();
    let a = r(HABITS.len());
    let mut b = r(HABITS.len() - 1);
    if b >= a {
        b += 1;
    }
    Traits {
        patience,
        tidiness,
        sociability,
        chronotype,
        drink,
        habits: vec![HABITS[a].to_owned(), HABITS[b].to_owned()],
    }
}

// ───────────────────────────── geometry ─────────────────────────────

#[derive(Clone, Debug)]
pub struct Eff {
    pub room: u8,
    pub kind: String,
    pub furniture: Option<u32>,
    pub slots: Vec<[f64; 3]>,
    pub approach: [f64; 2],
    pub seats: Vec<String>,
    pub capacity: usize,
}
pub struct Geo {
    pub surfaces: BTreeMap<String, Eff>,
}

fn rotate(d: [f64; 2], turn: i64) -> [f64; 2] {
    let mut d = d;
    for _ in 0..turn.rem_euclid(4) {
        d = [-d[1], d[0]];
    }
    d
}
fn transform(p: [f64; 2], pivot: [f64; 2], pose: (f64, f64, i64)) -> [f64; 2] {
    let d = rotate([p[0] - pivot[0], p[1] - pivot[1]], pose.2);
    [pose.0 + d[0], pose.1 + d[1]]
}
fn pose_of(cat: &Catalog, layout: &[Placement], code: u32) -> Option<(f64, f64, i64)> {
    if let Some(p) = layout
        .iter()
        .find(|p| p.code == code && p.hidden != Some(true))
    {
        return Some((p.x, p.y, p.turn));
    }
    let home = cat.furniture.get(&code.to_string())?;
    Some((home.pivot[0], home.pivot[1], 0))
}
impl Geo {
    #[cfg(test)]
    pub fn new(cat: &Catalog, layout: &[Placement]) -> Geo {
        Geo::for_modules(cat, layout, None)
    }
    /// Surfaces that exist with the given built modules (`None`: all of them).
    pub fn for_modules(cat: &Catalog, layout: &[Placement], modules: Option<&BTreeSet<u8>>) -> Geo {
        let mut surfaces = BTreeMap::new();
        for s in cat.surfaces.iter().filter(|s| {
            modules.is_none_or(|m| s.present(m) && (s.room == 1 || m.contains(&s.room)))
        }) {
            let mut slots = s.slots.clone();
            let mut approach = s.approach;
            if let Some(code) = s.furniture
                && let (Some(home), Some(pose)) = (
                    cat.furniture.get(&code.to_string()),
                    pose_of(cat, layout, code),
                )
            {
                for slot in &mut slots {
                    let q = transform([slot[0], slot[1]], home.pivot, pose);
                    *slot = [q[0], q[1], slot[2]];
                }
                approach = transform(approach, home.pivot, pose);
            }
            surfaces.insert(
                s.id.clone(),
                Eff {
                    room: s.room,
                    kind: s.kind.clone(),
                    furniture: s.furniture,
                    slots,
                    approach,
                    seats: s.seats.clone(),
                    capacity: s.capacity.unwrap_or(1),
                },
            );
        }
        Geo { surfaces }
    }
}
fn euclid(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}
fn dist(cat: &Catalog, ra: u8, a: [f64; 2], rb: u8, b: [f64; 2]) -> f64 {
    if ra == rb {
        euclid(a, b)
    } else {
        let (ca, cb) = (cat.center(ra), cat.center(rb));
        (euclid(a, ca) + euclid(ca, cb) + euclid(cb, b)) * cat.interroom
    }
}
pub fn ship_hour(t: f64) -> f64 {
    (7.0 + t / HOUR).rem_euclid(24.0)
}
fn wake_hour(traits: &Traits) -> f64 {
    match traits.chronotype.as_str() {
        "early" => 6.0,
        "late" => 8.0,
        _ => 7.0,
    }
}
/// Small-talk templates that make sense at this ship hour: 0 and 9 are night talk (22-06),
/// 8 is a morning greeting (06-10), 1-7 and 10-13 fit any time.
pub fn chat_topics(hour: f64) -> Vec<u8> {
    let mut topics: Vec<u8> = (1..=7).chain(10..=13).collect();
    if !(6.0..22.0).contains(&hour) {
        topics.extend([0, 9]);
    } else if hour < 10.0 {
        topics.push(8);
    }
    topics
}
fn in_bed_window(traits: &Traits, t: f64) -> bool {
    let wake = wake_hour(traits);
    let bed = (wake + 16.0) % 24.0;
    let h = ship_hour(t);
    if bed < wake {
        h >= bed && h < wake
    } else {
        h >= bed || h < wake
    }
}

// ───────────────────────── persistence ─────────────────────────

const EXACT: &str = "\u{1}f64:";

fn freeze(v: &mut Value) {
    match v {
        Value::Number(n) if n.is_f64() => {
            *v = Value::String(format!(
                "{EXACT}{:016x}",
                n.as_f64().unwrap_or(0.0).to_bits()
            ));
        }
        Value::Array(a) => a.iter_mut().for_each(freeze),
        Value::Object(o) => o.values_mut().for_each(freeze),
        _ => {}
    }
}
fn thaw(v: &mut Value) {
    match v {
        Value::String(s) => {
            if let Some(bits) = s
                .strip_prefix(EXACT)
                .and_then(|h| u64::from_str_radix(h, 16).ok())
                && let Some(n) = serde_json::Number::from_f64(f64::from_bits(bits))
            {
                *v = Value::Number(n);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(thaw),
        Value::Object(o) => o.values_mut().for_each(thaw),
        _ => {}
    }
}
/// JSON for the state file. Floats are stored as exact bit patterns, because
/// text round-trips of `f64` are not bit-exact and a restart must not change the course of life.
pub fn to_persisted(st: &State) -> Value {
    let mut v = serde_json::to_value(st).unwrap_or(Value::Null);
    freeze(&mut v);
    v
}
pub fn from_persisted(mut v: Value) -> Result<State, String> {
    thaw(&mut v);
    serde_json::from_value(v).map_err(|e| e.to_string())
}

// ───────────────────────── public operations ─────────────────────────

pub fn set_hold(st: &mut State, id: &str, hold: bool) -> bool {
    let Some(p) = st.people.iter_mut().find(|p| p.id == id) else {
        return false;
    };
    if p.hold != hold {
        p.hold = hold;
        st.revision += 1;
    }
    true
}
pub fn set_initiative(st: &mut State, enabled: bool) {
    if st.initiative != enabled {
        st.initiative = enabled;
        st.revision += 1;
    }
}
/// What the owner must write to the decor record to undo an initiative.
pub fn revert_target(
    st: &State,
    id: &str,
) -> Result<(u32, Option<Placement>, Placement), (u16, &'static str)> {
    let Some(i) = st.initiatives.iter().find(|i| i.id == id) else {
        return Err((404, "There is no such rearrangement"));
    };
    if i.state != "done" {
        return Err((409, "The rearrangement is already undone"));
    }
    Ok((i.code, i.from.clone(), i.to.clone()))
}
pub fn mark_reverted(st: &mut State, id: &str) {
    let now = st.t;
    let Some(i) = st.initiatives.iter_mut().find(|i| i.id == id) else {
        return;
    };
    i.state = "reverted".into();
    let (code, who) = (i.code, i.by.clone());
    st.reverted.insert(code);
    push_event(
        st,
        now,
        &who,
        "rearrange.reverted",
        &[("code", code.into())],
        None,
        None,
    );
    st.revision += 1;
}
pub fn apply_furniture_result(st: &mut State, id: &str, result: Result<(), String>) {
    let Some(k) = st.pending.iter().position(|p| p.id == id) else {
        return;
    };
    let p = st.pending.remove(k);
    let now = st.t;
    match result {
        Ok(()) => {
            push_event(
                st,
                now,
                &p.by,
                "rearrange.done",
                &[("code", p.code.into()), ("gain", p.gain.round().into())],
                Some(p.to.room),
                None,
            );
            st.cooldown.insert(p.code, now + DAY);
            st.initiatives.push(Initiative {
                id: p.id,
                by: p.by,
                code: p.code,
                reason: p.reason,
                from: p.from,
                to: p.to,
                gain: p.gain.round(),
                at: now,
                state: "done".into(),
            });
            let keep = st.initiatives.len().saturating_sub(40);
            st.initiatives.drain(..keep);
        }
        Err(_) => {
            push_event(
                st,
                now,
                &p.by,
                "rearrange.blocked",
                &[("code", p.code.into())],
                Some(p.to.room),
                None,
            );
            st.cooldown.insert(p.code, now + DAY);
        }
    }
    st.revision += 1;
}
pub use progression::ensure_profiles;

fn push_event(
    st: &mut State,
    at: f64,
    who: &str,
    key: &str,
    params: &[(&str, Value)],
    room: Option<u8>,
    item: Option<&str>,
) {
    st.events.push(Event {
        at,
        who: who.to_owned(),
        key: key.to_owned(),
        params: if params.is_empty() {
            None
        } else {
            Some(
                params
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect(),
            )
        },
        room,
        item: item.map(str::to_owned),
    });
    let extra = st.events.len().saturating_sub(MAX_EVENTS);
    st.events.drain(..extra);
    biography::record_life_event(st, at, who, key, params, item);
}

/// Bring a saved state in line with the current catalog after surfaces, slots or kit homes changed.
/// Items on vanished surfaces or slots (or sharing a slot) are laid back at their home, else at the
/// nearest free slot of the room they lay in. Everything else (people, character, needs, time,
/// journal) is kept; running steps are dropped because they may point at old surfaces.
/// Returns the number of moved items. Identity violations are left for `check` to reject.
/// Kit items of rooms that are installed but absent from the state (the catalog grew a place for them).
/// Where the things of the installed kits live with the modules built now. A thing lives at its own home while
/// that place is there; otherwise at the first stand-in with a free slot, else at a closed locker with room, else
/// at the first stand-in or locker whatever it holds (it is then laid wherever there is a free slot).
pub struct Homes {
    pub canon: BTreeMap<String, String>,
    pub target: BTreeMap<String, String>,
}

impl Homes {
    pub fn new(cat: &Catalog, modules: &BTreeSet<u8>, installed: &BTreeSet<u8>) -> Homes {
        let mut canon = BTreeMap::new();
        let mut order = vec![];
        for kit in cat.kits.iter().filter(|k| installed.contains(&k.room)) {
            let mut counters: BTreeMap<&str, usize> = BTreeMap::new();
            for spec in &kit.items {
                for n in 0..spec.count {
                    let c = counters.entry(spec.kind.as_str()).or_insert(0);
                    let id = format!("{}-{:02}-{}", spec.kind, kit.room, *c);
                    *c += 1;
                    let home = spec
                        .homes
                        .as_ref()
                        .and_then(|h| h.get(n).cloned())
                        .or_else(|| spec.home.clone())
                        .unwrap_or_default();
                    order.push(id.clone());
                    canon.insert(id, home);
                }
            }
        }
        let there = |id: &str| {
            cat.surfaces
                .iter()
                .find(|s| s.id == id)
                .filter(|s| s.exists(modules))
        };
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        let mut target = BTreeMap::new();
        for id in &order {
            let c = &canon[id];
            if there(c).is_some() {
                *count.entry(c.as_str()).or_default() += 1;
                target.insert(id.clone(), c.clone());
            }
        }
        let lockers: Vec<&Surface> = cat
            .surfaces
            .iter()
            .filter(|s| s.kind == "locker" && s.exists(modules))
            .collect();
        for id in &order {
            let c = &canon[id];
            if c.is_empty() || target.contains_key(id) {
                continue;
            }
            let cands: Vec<&Surface> = cat
                .surfaces
                .iter()
                .find(|s| s.id == *c)
                .map(|s| s.stand_ins.iter().filter_map(|n| there(n)).collect())
                .unwrap_or_default();
            let free = |s: &Surface| count.get(s.id.as_str()).copied().unwrap_or(0) < s.slots.len();
            let pick = cands
                .iter()
                .find(|s| free(s))
                .or_else(|| lockers.iter().find(|s| free(s)))
                .or_else(|| cands.first())
                .or_else(|| lockers.first());
            if let Some(s) = pick {
                *count.entry(s.id.as_str()).or_default() += 1;
                target.insert(id.clone(), s.id.clone());
            }
        }
        Homes { canon, target }
    }

    /// The home a kit item should have now, if its present one is stale (not there, or a stand-in whose original is back).
    pub fn change(&self, cat: &Catalog, modules: &BTreeSet<u8>, item: &Item) -> Option<String> {
        let target = self.target.get(&item.id)?;
        if *target == item.home {
            return None;
        }
        let surface = |id: &str| cat.surfaces.iter().find(|s| s.id == id);
        let there = |id: &str| surface(id).is_some_and(|s| s.exists(modules));
        let canon = self
            .canon
            .get(&item.id)
            .map(String::as_str)
            .unwrap_or_default();
        let stale = !there(&item.home)
            || !there(canon)
            || (there(canon)
                && item.home != canon
                && (surface(canon).is_some_and(|c| c.stand_ins.contains(&item.home))
                    || (surface(&item.home).is_some_and(|h| h.kind == "locker")
                        && surface(canon).is_some_and(|c| c.kind != "locker"))));
        stale.then(|| target.clone())
    }
}

pub fn kit_gap(st: &State, cat: &Catalog, modules: &BTreeSet<u8>) -> Vec<Item> {
    let have: BTreeSet<&str> = st.items.iter().map(|i| i.id.as_str()).collect();
    let homes = Homes::new(cat, modules, &st.installed);
    let mut out = vec![];
    for kit in cat.kits.iter().filter(|k| st.installed.contains(&k.room)) {
        let mut counters: BTreeMap<&str, usize> = BTreeMap::new();
        for spec in &kit.items {
            for n in 0..spec.count {
                let c = counters.entry(spec.kind.as_str()).or_insert(0);
                let id = format!("{}-{:02}-{}", spec.kind, kit.room, *c);
                *c += 1;
                if have.contains(id.as_str()) {
                    continue;
                }
                let own = spec
                    .homes
                    .as_ref()
                    .and_then(|h| h.get(n).cloned())
                    .or_else(|| spec.home.clone())
                    .unwrap_or_default();
                let home = homes.target.get(&id).cloned().unwrap_or(own);
                out.push(Item {
                    id,
                    kind: spec.kind.clone(),
                    home,
                    owner: None,
                    state: spec.state.clone().unwrap_or_else(|| "clean".into()),
                    at: Place::Surface {
                        surface: "(new)".into(),
                        slot: 0,
                    },
                    reserved: None,
                    claim: false,
                    used_by: None,
                });
            }
        }
    }
    out
}

/// Things an older catalog made that the kit no longer has: same kind and room as a kit item, but past its count.
pub fn extras(st: &State, cat: &Catalog) -> Vec<String> {
    let mut out = vec![];
    for it in &st.items {
        let mut parts = it.id.rsplitn(3, '-');
        let (Some(n), Some(room), Some(kind)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(n), Ok(room)) = (n.parse::<usize>(), room.parse::<u8>()) else {
            continue;
        };
        let Some(kit) = cat.kits.iter().find(|k| k.room == room) else {
            continue;
        };
        let count: usize = kit
            .items
            .iter()
            .filter(|s| s.kind == kind)
            .map(|s| s.count)
            .sum();
        if count > 0
            && n >= count
            && it.owner.is_none()
            && it.used_by.is_none()
            && matches!(it.at, Place::Surface { .. })
        {
            out.push(it.id.clone());
        }
    }
    out
}

pub fn migrate(st: &mut State, cat: &Catalog) -> usize {
    let extra = extras(st, cat);
    st.items.retain(|i| !extra.contains(&i.id));
    let surfaces: BTreeMap<&str, &Surface> =
        cat.surfaces.iter().map(|s| (s.id.as_str(), s)).collect();

    // Current homes by kit position, with the stand-ins of places that are not there.
    let homes = Homes::new(cat, &st.installed, &st.installed);
    let mut moved: Vec<String> = vec![];
    for it in &mut st.items {
        if let Some(h) = homes.target.get(&it.id)
            && *h != it.home
        {
            moved.push(format!("{}:{}>{}", it.id, it.home, h));
            it.home = h.clone();
        }
    }
    let mut taken: BTreeSet<(String, usize)> = BTreeSet::new();
    let mut lost: Vec<usize> = vec![];
    for (k, it) in st.items.iter().enumerate() {
        if let Place::Surface { surface, slot } = &it.at {
            let ok = surfaces
                .get(surface.as_str())
                .is_some_and(|s| *slot < s.slots.len() && s.exists(&st.installed));
            if !ok || !taken.insert((surface.clone(), *slot)) {
                lost.push(k);
            }
        }
    }
    for &k in &lost {
        let it = &st.items[k];
        let room_of_id = it.id.split('-').nth(1).and_then(|r| r.parse::<u8>().ok());
        // The room it was in if that room is still there, else the room its kit belongs to.
        let old_room = match &it.at {
            Place::Surface { surface, .. } => surfaces
                .get(surface.as_str())
                .filter(|s| s.exists(&st.installed))
                .map(|s| s.room),
            _ => None,
        }
        .or(room_of_id.filter(|r| *r == 1 || st.installed.contains(r)))
        .unwrap_or(1);
        let free = |id: &str, taken: &BTreeSet<(String, usize)>| {
            surfaces
                .get(id)
                .filter(|s| s.exists(&st.installed))
                .and_then(|s| (0..s.slots.len()).find(|n| !taken.contains(&(id.to_owned(), *n))))
        };
        let mut target = free(&it.home, &taken).map(|n| (it.home.clone(), n));
        if target.is_none() {
            target = cat
                .surfaces
                .iter()
                .filter(|s| {
                    s.room == old_room && !matches!(s.kind.as_str(), "sink" | "bunk" | "locker")
                })
                .find_map(|s| free(&s.id, &taken).map(|n| (s.id.clone(), n)));
        }
        if target.is_none() {
            target = cat
                .surfaces
                .iter()
                .filter(|s| !matches!(s.kind.as_str(), "sink" | "bunk" | "locker"))
                .find_map(|s| free(&s.id, &taken).map(|n| (s.id.clone(), n)));
        }
        if let Some((surface, slot)) = target {
            taken.insert((surface.clone(), slot));
            st.items[k].at = Place::Surface { surface, slot };
        }
    }
    for it in &mut st.items {
        it.reserved = None;
    }
    for p in &mut st.people {
        p.step = None;
        p.plan.clear();
        p.seat = None;
        p.waited = 0.0;
        p.resume = String::new();
        p.invite = None;
        if p.at_surface
            .as_deref()
            .is_some_and(|s| !surfaces.contains_key(s))
        {
            p.at_surface = None;
        }
    }
    st.rearranging.clear();
    st.pending.clear();
    if st
        .social
        .as_ref()
        .is_some_and(|s| !surfaces.contains_key(s.surface.as_str()))
    {
        st.social = None;
    }
    let now = st.t;
    if !lost.is_empty() || !moved.is_empty() || !extra.is_empty() {
        let mut params: Vec<(&str, Value)> = vec![(
            "items",
            ((lost.len() + moved.len() + extra.len()) as u64).into(),
        )];
        if !moved.is_empty() {
            params.push(("moved", moved.join(",").into()));
        }
        if !extra.is_empty() {
            params.push(("removed", extra.join(",").into()));
        }
        push_event(st, now, "", "life.migrated", &params, None, None);
    }
    st.revision += 1;
    lost.len()
}

/// Structural invariants. Called after every step in tests and on load.
pub fn check(st: &State, cat: &Catalog) -> Result<(), String> {
    check_in(st, cat, &st.installed)
}

/// The same, knowing which modules are built right now: nothing may lie on a place that is not there.
pub fn check_in(st: &State, cat: &Catalog, modules: &BTreeSet<u8>) -> Result<(), String> {
    let surfaces: BTreeMap<&str, &Surface> =
        cat.surfaces.iter().map(|s| (s.id.as_str(), s)).collect();
    let homes = Homes::new(cat, modules, &st.installed);
    let mut ids = BTreeSet::new();
    let mut slots = BTreeSet::new();
    let mut hands: BTreeMap<&str, &str> = BTreeMap::new();
    for item in &st.items {
        if !ids.insert(item.id.as_str()) {
            return Err(format!("duplicate item {}", item.id));
        }
        if !["clean", "full", "dirty", "in-use"].contains(&item.state.as_str()) {
            return Err(format!("{}: bad state {}", item.id, item.state));
        }
        if item.state == "full" && !["mug", "flask"].contains(&item.kind.as_str()) {
            return Err(format!("{} is full but is a {}", item.id, item.kind));
        }
        if item.state == "dirty" && !["mug", "plate", "bowl"].contains(&item.kind.as_str()) {
            return Err(format!("{} is dirty but is a {}", item.id, item.kind));
        }
        match &item.at {
            Place::Surface { surface, slot } => {
                let Some(s) = surfaces.get(surface.as_str()) else {
                    return Err(format!("{} is on unknown surface {surface}", item.id));
                };
                if *slot >= s.slots.len() {
                    return Err(format!("{} slot {slot} out of range on {surface}", item.id));
                }
                // Things of a room that is not built wait where they lay when nowhere else has room.
                let kit_room = item
                    .id
                    .split('-')
                    .nth(1)
                    .and_then(|r| r.parse::<u8>().ok())
                    .unwrap_or(1);
                if !s.exists(modules) && (kit_room == 1 || modules.contains(&kit_room)) {
                    return Err(format!(
                        "{} is on {surface}, which is not there now",
                        item.id
                    ));
                }
                if !slots.insert((surface.as_str(), *slot)) {
                    return Err(format!("two items in {surface}#{slot}"));
                }
            }
            Place::Person { person } => {
                if hands.insert(person.as_str(), item.id.as_str()).is_some() {
                    return Err(format!("{person} holds more than one item"));
                }
            }
        }
        if !surfaces.contains_key(item.home.as_str()) {
            return Err(format!(
                "{}: home {} is not in the catalog",
                item.id, item.home
            ));
        }
        if let Some(now) = homes.change(cat, modules, item) {
            return Err(format!(
                "{}: home {} is not right now (should be {now})",
                item.id, item.home
            ));
        }
        let room = item.id.split('-').nth(1).and_then(|r| r.parse::<u8>().ok());
        if !room.is_some_and(|r| st.installed.contains(&r)) {
            return Err(format!(
                "{} belongs to a kit that was never installed",
                item.id
            ));
        }
    }
    for p in &st.people {
        let held = hands.get(p.id.as_str()).copied();
        if held != p.holding.as_deref() {
            return Err(format!(
                "{} holding {:?} but items say {:?}",
                p.id, p.holding, held
            ));
        }
    }
    if hands.keys().any(|h| !st.people.iter().any(|p| p.id == *h)) {
        return Err("item held by a person who does not exist".into());
    }
    for p in &st.people {
        if let Some(Step {
            op: Op::Use { item: Some(id), .. },
            surface,
            ..
        }) = &p.step
        {
            let Some(it) = st.items.iter().find(|i| i.id == *id) else {
                return Err(format!("{} uses a missing item {id}", p.id));
            };
            let ok = match &it.at {
                Place::Person { person } => *person == p.id,
                Place::Surface { surface: at, .. } => surface.as_deref() == Some(at.as_str()),
            };
            if !ok {
                return Err(format!(
                    "{} uses {id} which is neither in hand nor on {:?}",
                    p.id, surface
                ));
            }
        }
    }
    for p in &st.people {
        if let Some(Step {
            op: Op::Give { to },
            item,
            ..
        }) = &p.step
        {
            if p.holding.is_none() || p.holding != *item {
                return Err(format!("{} gives {item:?} but holds {:?}", p.id, p.holding));
            }
            if !st.people.iter().any(|q| q.id == *to) {
                return Err(format!("{} gives to {to} who does not exist", p.id));
            }
        }
    }
    // A reservation lives only as long as the plan that made it.
    for it in &st.items {
        let Some(who) = &it.reserved else { continue };
        match st.people.iter().find(|p| p.id == *who) {
            None => return Err(format!("{} is reserved by {who} who does not exist", it.id)),
            Some(p) if p.step.is_none() && p.plan.is_empty() => {
                return Err(format!(
                    "{} is still reserved by {who} who has nothing planned",
                    it.id
                ));
            }
            _ => {}
        }
    }
    for (key, v) in &st.relations {
        let known = key.split_once('|').is_some_and(|(a, b)| {
            a < b
                && [a, b]
                    .iter()
                    .all(|id| st.people.iter().any(|p| p.id == *id))
        });
        if !known || !(-100.0..=100.0).contains(v) {
            return Err(format!("bad relation {key}={v}"));
        }
    }
    if let Some(a) = &st.alarm {
        for p in st
            .people
            .iter()
            .filter(|p| !p.hold && p.absent_since.is_none())
        {
            let step_room = p.step.as_ref().map(|s| s.room);
            if (a.rooms.contains(&p.room) || step_room.is_some_and(|r| a.rooms.contains(&r)))
                && p.activity != "evacuate"
            {
                return Err(format!(
                    "{} is in a room under evacuation ({}) doing {}",
                    p.id, p.room, p.activity
                ));
            }
        }
    }
    let g = &st.goods;
    if g.tea < 0
        || g.cocoa < 0
        || g.rations < 0
        || g.reserve < 0
        || !(0.0..=100.0).contains(&g.order)
    {
        return Err(format!("goods out of range: {g:?}"));
    }
    for p in &st.people {
        for v in [
            p.needs.energy,
            p.needs.nourishment,
            p.needs.social,
            p.needs.comfort,
        ] {
            if !(0.0..=100.0).contains(&v) {
                return Err(format!("{} needs out of range", p.id));
            }
        }
    }
    Ok(())
}

// ───────────────────────────── advance ─────────────────────────────

/// Pass unseen ship time without executing a single step, refill or social
/// event. Preserve the fraction of an in-flight action already completed.
pub fn skip_unseen(st: &mut State, seconds: f64) {
    if seconds <= 0.0 {
        return;
    }
    st.t += seconds;
    for p in &mut st.people {
        p.needs_t += seconds;
        if let Some(step) = &mut p.step {
            step.since += seconds;
            step.until += seconds;
        }
    }
    for (deadline, period) in [
        (&mut st.next_decay, DECAY_EVERY),
        (&mut st.next_refill, DAY),
    ] {
        if *deadline <= st.t {
            *deadline += (((st.t - *deadline) / period).floor() + 1.0) * period;
        }
    }
    st.revision += 1;
}

/// Membership and evacuation orders also matter to workers without a viewer.
/// Do not dispatch plans, move people or produce any furniture effects here.
pub fn sync_crew(st: &mut State, cx: &Context) {
    let geo = Geo::for_modules(&cx.catalog, &cx.layout, Some(&cx.modules));
    let mut sim = Sim::new(st, cx, &geo);
    sim.sync();
    sim.mirror_alarm();
}

pub fn advance(st: &mut State, cx: &Context, to_seconds: f64) -> Vec<Effect> {
    let geo = Geo::for_modules(&cx.catalog, &cx.layout, Some(&cx.modules));
    let mut sim = Sim::new(st, cx, &geo);
    sim.run(to_seconds);
    sim.fx
}

struct Sim<'a> {
    st: &'a mut State,
    cx: &'a Context,
    geo: &'a Geo,
    cat: &'a Catalog,
    now: f64,
    fx: Vec<Effect>,
}

pub(super) fn pair_key(a: &str, b: &str) -> String {
    if a < b {
        format!("{a}|{b}")
    } else {
        format!("{b}|{a}")
    }
}

fn go(s: &str) -> Op {
    Op::Go {
        surface: s.to_owned(),
    }
}

impl<'a> Sim<'a> {
    fn new(st: &'a mut State, cx: &'a Context, geo: &'a Geo) -> Self {
        Self {
            now: st.t,
            st,
            cx,
            geo,
            cat: &cx.catalog,
            fx: vec![],
        }
    }

    fn run(&mut self, to: f64) {
        if to < self.st.t {
            return;
        }
        self.now = self.st.t;
        if self.st.next_decay <= 0.0 {
            self.st.next_decay = ((self.now / DECAY_EVERY).floor() + 1.0) * DECAY_EVERY;
        }
        self.sync();
        if let Some(board) = self.cx.board.as_ref() {
            progression::sync_board(self.st, board, self.now);
        }
        self.watch_alarm();
        // Work interrupts daily life at once; the captain's hold overrides everything.
        // The captain's hold takes effect on this very tick: the running step is dropped
        // (nothing moves: items stay in hand or on their slot) and plans are cleared.
        for i in 0..self.st.people.len() {
            let p = &self.st.people[i];
            if p.hold && (p.step.is_some() || !p.plan.is_empty() || p.activity != "hold") {
                self.settle(i);
                self.cancel(i);
                let p = &mut self.st.people[i];
                p.activity = "hold".into();
                p.motive = "motive.hold".into();
                self.st.revision += 1;
            }
        }
        for i in 0..self.st.people.len() {
            let working = self.cx.working.contains(&self.st.people[i].id);
            if !working && self.st.people[i].on_break.is_some() {
                self.st.people[i].on_break = None;
            }
            let p = &self.st.people[i];
            if working
                && p.on_break.is_none()
                && !p.hold
                && p.absent_since.is_none()
                && p.activity != "work"
                && p.activity != "rearrange"
                && !self.evacuating(i)
            {
                let slept = match &p.step {
                    Some(Step {
                        op:
                            Op::Use {
                                kind: UseKind::Sleep,
                                ..
                            },
                        since,
                        ..
                    }) => Some((self.now - since).max(0.0)),
                    _ => (p.activity == "sleep").then_some(0.0),
                };
                self.settle(i);
                self.cancel(i);
                let id = self.st.people[i].id.clone();
                let room = self.st.people[i].room;
                if let Some(slept) = slept {
                    // Only an assignment given to this very person gets here: a shared one has no owner.
                    let task = self.cx.tasks.get(&id).cloned().unwrap_or_default();
                    self.event(
                        &id,
                        "work.woken",
                        &[
                            ("task", task.into()),
                            ("slept", (slept.round() as i64).into()),
                        ],
                        Some(room),
                        None,
                    );
                }
                self.event(&id, "work.interrupt", &[], Some(room), None);
                self.st.revision += 1;
            }
        }
        for i in 0..self.st.people.len() {
            let p = &self.st.people[i];
            if p.step.is_none() && !p.hold && p.absent_since.is_none() {
                self.next_step(i);
            }
        }
        loop {
            let mut best: Option<(f64, usize)> = None;
            for (i, p) in self.st.people.iter().enumerate() {
                if let Some(s) = &p.step
                    && best.is_none_or(|(t, _)| s.until < t)
                {
                    best = Some((s.until, i));
                }
            }
            let (refill, decay) = (self.st.next_refill, self.st.next_decay);
            let timer = refill.min(decay);
            if timer <= to && best.is_none_or(|(t, _)| timer <= t) {
                self.now = timer.max(self.now);
                if decay <= refill {
                    self.decay();
                } else {
                    self.refill();
                }
                continue;
            }
            let Some((t, i)) = best else { break };
            if t > to {
                break;
            }
            self.now = t.max(self.now);
            self.settle(i);
            self.complete(i);
            self.next_step(i);
            self.st.revision += 1;
        }
        self.now = to;
        self.st.t = to;
    }

    // ── relations ──
    fn rel_add(&mut self, a: &str, b: &str, delta: f64) {
        if a == b {
            return;
        }
        let key = pair_key(a, b);
        let now = self.st.relations.get(&key).copied().unwrap_or(0.0);
        // Diminishing returns: the closer to the ends, the smaller the step; people who suit each other
        // grow closer faster. Losses shrink towards −100 and bite harder between friends.
        let compat = self.compatibility(a, b);
        // Those who suit each other can go all the way; those who do not level off earlier.
        let ceiling = 44.0 + 56.0 * (compat - 0.3) / 1.4;
        let delta = if delta >= 0.0 {
            delta * GAIN * (1.0 - now / ceiling).max(0.0) * compat.powf(1.5)
        } else {
            delta * (1.0 + now / 100.0).max(0.0)
        };
        let v = self.st.relations.entry(key.clone()).or_insert(0.0);
        *v = (*v + delta).clamp(-100.0, 100.0);
        let v = *v;
        if v >= FRIENDS && self.st.friends.insert(key.clone()) {
            self.event(a, "relation.friends", &[("with", b.into())], None, None);
        } else if v < COOLED && self.st.friends.remove(&key) {
            self.event(a, "relation.cooled", &[("with", b.into())], None, None);
        }
        self.st.revision += 1;
    }
    /// How well two characters suit each other, 0.3…1.7: similar sociability and tidiness, the same drink,
    /// overlapping daily rhythm. It scales how fast positive affinity grows.
    fn compatibility(&self, a: &str, b: &str) -> f64 {
        let mut h = self.st.seed
            ^ pair_key(a, b)
                .bytes()
                .fold(0xcbf2_9ce4_8422_2325_u64, |h, c| {
                    (h ^ u64::from(c)).wrapping_mul(0x0100_0000_01b3)
                });
        // Chemistry nobody can list: a fixed, per-pair nudge so that even alike people are not all alike to each other.
        let chemistry = 0.3 + 1.4 * (mix(&mut h) >> 11) as f64 / (1u64 << 53) as f64;
        (self.likeness(a, b) * chemistry).clamp(0.3, 1.7)
    }
    /// Likeness of traits alone, 0.3…1.7.
    fn likeness(&self, a: &str, b: &str) -> f64 {
        let (Some(x), Some(y)) = (
            self.st.people.iter().find(|p| p.id == a),
            self.st.people.iter().find(|p| p.id == b),
        ) else {
            return 1.0;
        };
        let (x, y) = (&x.traits, &y.traits);
        let close = |p: u8, q: u8| 1.0 - (f64::from(p) - f64::from(q)).abs() / 4.0;
        let rhythm = |c: &str| -> f64 {
            match c {
                "early" => 0.0,
                "late" => 2.0,
                _ => 1.0,
            }
        };
        let chrono = 1.0 - (rhythm(&x.chronotype) - rhythm(&y.chronotype)).abs() / 2.0;
        let drink = if x.drink == y.drink { 1.0 } else { 0.0 };
        0.3 + 1.4
            * (0.35 * close(x.sociability, y.sociability)
                + 0.25 * close(x.tidiness, y.tidiness)
                + 0.15 * drink
                + 0.25 * chrono)
    }
    fn affinity(&self, a: &str, b: &str) -> f64 {
        self.st
            .relations
            .get(&pair_key(a, b))
            .copied()
            .unwrap_or(0.0)
    }
    /// Affinity fades slowly towards zero, once per ship hour.
    fn decay(&mut self) {
        self.st.next_decay += DECAY_EVERY;
        if self.st.relations.is_empty() {
            return;
        }
        for v in self.st.relations.values_mut() {
            *v *= DECAY;
        }
        self.st.relations.retain(|_, v| v.abs() >= 0.05);
        let cooled: Vec<String> = self
            .st
            .friends
            .iter()
            .filter(|k| self.st.relations.get(*k).copied().unwrap_or(0.0) < COOLED)
            .cloned()
            .collect();
        for key in cooled {
            self.st.friends.remove(&key);
            if let Some((a, b)) = key.split_once('|') {
                let (a, b) = (a.to_owned(), b.to_owned());
                self.event(&a, "relation.cooled", &[("with", b.into())], None, None);
            }
        }
        self.st.revision += 1;
    }

    // ── evacuation ──
    /// The order currently in force is mirrored into the state (it is saved and raised again after a restart).
    fn mirror_alarm(&mut self) {
        let cur = self.cx.alarm.clone();
        if cur != self.st.alarm {
            match (&self.st.alarm, &cur) {
                (_, Some(a)) if self.st.alarm.as_ref().is_none_or(|old| old.id != a.id) => {
                    let rooms = a
                        .rooms
                        .iter()
                        .map(|r| r.to_string())
                        .collect::<Vec<_>>()
                        .join(",");
                    let params: Vec<(&str, Value)> = vec![
                        ("rooms", rooms.into()),
                        ("reason", a.reason.clone().into()),
                        ("by", a.by.clone().into()),
                    ];
                    self.event("", "evacuation.start", &params, None, None);
                }
                (Some(_), None) => self.event("", "evacuation.over", &[], None, None),
                _ => {}
            }
            self.st.alarm = cur;
            self.st.revision += 1;
        }
    }

    fn watch_alarm(&mut self) {
        self.mirror_alarm();
        let Some(a) = self.cx.alarm.clone() else {
            return;
        };
        for i in 0..self.st.people.len() {
            let p = &self.st.people[i];
            if p.hold || p.absent_since.is_some() {
                continue;
            }
            let in_zone = a.rooms.contains(&p.room);
            let heading = p
                .step
                .as_ref()
                .is_some_and(|s| matches!(s.op, Op::Go { .. }) && a.rooms.contains(&s.room));
            if in_zone && (p.activity != "evacuate" || heading) {
                self.start_evacuation(i);
            } else if !in_zone && heading {
                // Walking into a room that is now closed: stop and think again.
                self.settle(i);
                self.cancel(i);
                self.st.people[i].activity = "rest".into();
                self.st.revision += 1;
            }
        }
    }
    fn evacuating(&self, i: usize) -> bool {
        let Some(a) = &self.cx.alarm else {
            return false;
        };
        let p = &self.st.people[i];
        p.activity == "evacuate" || a.rooms.contains(&p.room)
    }
    /// Drop the step, put what is in hand on the nearest free slot of this room (or keep it), walk out.
    fn start_evacuation(&mut self, i: usize) {
        self.settle(i);
        self.cancel(i);
        self.put_down_here(i);
        let target = self.evacuation_surface(i);
        let p = &mut self.st.people[i];
        p.activity = "evacuate".into();
        p.motive = "motive.evacuate".into();
        match target {
            Some(s) => p.plan.push_back(go(&s)),
            // Nowhere to go: stay and wait.
            None => p.plan.push_back(Op::Wait { secs: 30.0 }),
        }
        self.st.revision += 1;
    }
    fn put_down_here(&mut self, i: usize) {
        let Some(item) = self.st.people[i].holding.clone() else {
            return;
        };
        let Some(k) = self.item(&item) else { return };
        let Some((surface, slot)) = self.put_slot(i, k, &Target::Near) else {
            return;
        };
        let (me, room) = (self.st.people[i].id.clone(), self.st.people[i].room);
        self.st.items[k].at = Place::Surface {
            surface: surface.clone(),
            slot,
        };
        self.st.people[i].holding = None;
        self.st.moves.push(Moved {
            item,
            person: me,
            surface,
            room,
            pick: false,
        });
    }
    fn evacuation_surface(&self, i: usize) -> Option<String> {
        let a = self.cx.alarm.as_ref()?;
        let p = &self.st.people[i];
        let mut rooms: Vec<u8> = self
            .geo
            .surfaces
            .values()
            .map(|e| e.room)
            .filter(|r| self.cx.open(*r))
            .collect();
        rooms.sort_unstable();
        rooms.dedup();
        let room = match a.safe.filter(|s| rooms.contains(s)) {
            Some(s) => s,
            None => *rooms.iter().min_by(|x, y| {
                let d = |r: &u8| dist(self.cat, p.room, p.pos, *r, self.cat.center(*r));
                d(x).total_cmp(&d(y))
            })?,
        };
        // Anything in the room will do for standing in it, a bunk too, when a refit left nothing else.
        self.nearest_surface(i, |_, e| {
            e.room == room && !matches!(e.kind.as_str(), "sink" | "bunk" | "locker")
        })
        .or_else(|| self.nearest_surface(i, |_, e| e.room == room && e.kind != "locker"))
    }

    // ── bookkeeping ──
    fn event(
        &mut self,
        who: &str,
        key: &str,
        params: &[(&str, Value)],
        room: Option<u8>,
        item: Option<&str>,
    ) {
        let now = self.now;
        push_event(self.st, now, who, key, params, room, item);
    }
    fn settle(&mut self, i: usize) {
        let now = self.now;
        let p = &mut self.st.people[i];
        let h = (now - p.needs_t).max(0.0) / HOUR;
        p.needs_t = now;
        if h == 0.0 {
            return;
        }
        let (e, n, s, c) = match p.activity.as_str() {
            "sleep" => (12.0, -3.0, -0.5, 6.0),
            "rest" => (-1.5, -7.0, -2.5, 8.0),
            "read" => (-3.0, -7.0, -3.0, 4.0),
            "chat" => (-3.0, -7.0, 8.0, 1.0),
            "eat" | "drink" => (-3.0, -7.0, -2.0, 2.0),
            _ => (-3.2, -7.0, -3.0, -2.0),
        };
        let n_ = &mut p.needs;
        n_.energy = (n_.energy + e * h).clamp(0.0, 100.0);
        n_.nourishment = (n_.nourishment + n * h).clamp(0.0, 100.0);
        n_.social = (n_.social + s * h).clamp(0.0, 100.0);
        n_.comfort = (n_.comfort + c * h).clamp(0.0, 100.0);
    }
    fn bump(&mut self, i: usize, f: impl Fn(&mut Needs)) {
        let n = &mut self.st.people[i].needs;
        f(n);
        n.energy = n.energy.clamp(0.0, 100.0);
        n.nourishment = n.nourishment.clamp(0.0, 100.0);
        n.social = n.social.clamp(0.0, 100.0);
        n.comfort = n.comfort.clamp(0.0, 100.0);
    }
    fn order(&mut self, delta: f64) {
        self.st.goods.order = (self.st.goods.order + delta).clamp(0.0, 100.0);
    }
    fn refill(&mut self) {
        let g = &mut self.st.goods;
        let caps = GOODS_CAP;
        let mut took = 0;
        for (value, cap) in [
            (&mut g.tea, caps[0]),
            (&mut g.cocoa, caps[1]),
            (&mut g.rations, caps[2]),
        ] {
            let need = (cap - *value).max(0).min(g.reserve);
            *value += need;
            g.reserve -= need;
            took += need;
        }
        self.st.next_refill += DAY;
        if took > 0 {
            let (t, c, r, v) = (g.tea, g.cocoa, g.rations, g.reserve);
            self.event(
                "",
                "goods.restocked",
                &[
                    ("tea", t.into()),
                    ("cocoa", c.into()),
                    ("rations", r.into()),
                    ("reserve", v.into()),
                ],
                None,
                None,
            );
            self.st.revision += 1;
        }
    }

    /// Register new members, retire departed ones, and install kits of newly built rooms.
    fn sync(&mut self) {
        // Members missing from the context are only marked absent: a short gap (membership not
        // yet published, a failed read) must not erase anybody. After `ABSENT_GRACE` they leave
        // and what they carry is put down right where they stand.
        let alive: BTreeSet<&str> = self.cx.members.iter().map(|m| m.id.as_str()).collect();
        let now = self.now;
        let mut leaving = vec![];
        for i in 0..self.st.people.len() {
            if alive.contains(self.st.people[i].id.as_str()) {
                if self.st.people[i].absent_since.take().is_some() {
                    self.st.revision += 1;
                }
                continue;
            }
            if self.st.people[i].absent_since.is_none() {
                self.cancel(i);
                self.st.people[i].absent_since = Some(now);
                self.st.people[i].motive = "motive.away".into();
                self.st.revision += 1;
            }
            if self.cx.lost.contains(self.st.people[i].id.as_str())
                || now - self.st.people[i].absent_since.unwrap_or(now) >= ABSENT_GRACE
            {
                leaving.push(i);
            }
        }
        for &i in leaving.iter().rev() {
            if let Some(item) = self.st.people[i].holding.clone() {
                let k = self.st.items.iter().position(|it| it.id == item).unwrap();
                let (room, pos) = (self.st.people[i].room, self.st.people[i].pos);
                self.place_anywhere(k, Some((room, pos)));
                if matches!(self.st.items[k].at, Place::Surface { .. }) {
                    self.st.people[i].holding = None;
                } else {
                    // Nowhere to put it at all: it stays in hand and the person stays.
                    continue;
                }
            }
            let removed = self.st.people.remove(i);
            let gone = removed.id;
            progression::archive_career(
                &mut self.st.ledger.careers,
                &gone,
                removed.biography,
                removed.progress,
                self.cx.lost.contains(&gone),
            );
            let mine = |k: &String| k.split('|').any(|x| x == gone);
            self.st.relations.retain(|k, _| !mine(k));
            self.st.helped.retain(|k, _| !mine(k));
            self.st.friends.retain(|k| !mine(k));
            self.st.revision += 1;
        }
        // New rooms.
        let mut rooms: Vec<u8> = self.cx.modules.iter().copied().collect();
        if !rooms.contains(&1) {
            rooms.insert(0, 1);
        }
        let fresh: Vec<u8> = rooms
            .into_iter()
            .filter(|r| {
                !self.st.installed.contains(r) && self.cat.kits.iter().any(|k| k.room == *r)
            })
            .collect();
        let first = self.st.items.len();
        for &room in &fresh {
            self.st.installed.insert(room);
        }
        // Homes are settled for all new rooms together, so that stand-ins and owners do not take each other's places.
        let homes = Homes::new(self.cat, &self.cx.modules, &self.st.installed);
        for &room in &fresh {
            let Some(kit) = self.cat.kits.iter().find(|k| k.room == room) else {
                continue;
            };
            let mut counters: BTreeMap<String, usize> = BTreeMap::new();
            for spec in &kit.items {
                for n in 0..spec.count {
                    let c = counters.entry(spec.kind.clone()).or_insert(0);
                    let id = format!("{}-{:02}-{}", spec.kind, room, c);
                    *c += 1;
                    let own = spec
                        .homes
                        .as_ref()
                        .and_then(|h| h.get(n).cloned())
                        .or_else(|| spec.home.clone())
                        .unwrap_or_default();
                    let home = homes.target.get(&id).cloned().unwrap_or(own);
                    self.st.items.push(Item {
                        id,
                        kind: spec.kind.clone(),
                        home,
                        owner: None,
                        state: spec.state.clone().unwrap_or_else(|| "clean".into()),
                        at: Place::Person {
                            person: String::new(),
                        },
                        reserved: None,
                        claim: spec.claim,
                        used_by: None,
                    });
                }
            }
            self.st.revision += 1;
        }
        // First everything onto its own home, then what did not fit anywhere with room.
        for k in first..self.st.items.len() {
            let home = self.st.items[k].home.clone();
            if let Some(slot) = self.free_slot(&home) {
                self.st.items[k].at = Place::Surface {
                    surface: home,
                    slot,
                };
            }
        }
        for k in first..self.st.items.len() {
            if matches!(&self.st.items[k].at, Place::Person { person } if person.is_empty()) {
                self.place_anywhere(k, None);
            }
        }
        self.refit();
        if self.st.social.is_none() {
            let table = self
                .geo
                .surfaces
                .iter()
                .find(|(_, e)| e.kind == "table" && e.seats.len() >= 2 && self.cx.open(e.room));
            if let Some((id, e)) = table {
                self.st.social = Some(Social {
                    surface: id.clone(),
                    room: e.room,
                });
                self.st.revision += 1;
            }
        }
        // New people.
        for m in &self.cx.members.clone() {
            if let Some(p) = self.st.people.iter_mut().find(|p| p.id == m.id) {
                if p.name != m.name {
                    p.name = m.name.clone();
                    self.st.revision += 1;
                }
                progression::refresh_person(p, self.st.seed);
                continue;
            }
            let traits = traits_for(self.st.seed, &m.id);
            let now = self.now;
            let (biography, progress) = progression::restore_or_init_profile(
                &mut self.st.ledger.careers,
                self.st.seed,
                &m.id,
                &traits,
                now,
            );
            let mut person = Person {
                id: m.id.clone(),
                name: m.name.clone(),
                kind: m.kind.clone(),
                traits,
                needs: Needs {
                    energy: 80.0,
                    nourishment: 70.0,
                    social: 70.0,
                    comfort: 70.0,
                },
                needs_t: now,
                room: 1,
                pos: self.cat.center(1),
                at_surface: None,
                holding: None,
                activity: "rest".into(),
                motive: "motive.arrived".into(),
                step: None,
                plan: VecDeque::new(),
                hold: false,
                seat: None,
                waited: 0.0,
                next_drink: now + 300.0 + 100.0 * (fnv(&m.id) % 10) as f64,
                last_meal: now - 1800.0,
                woke_at: now,
                invite: None,
                resume: String::new(),
                absent_since: None,
                next_help: 0.0,
                on_break: None,
                next_break: 0.0,
                cared: 0.0,
                biography,
                progress,
            };
            biography::ensure_biography(&mut person, self.st.seed);
            if let Some(k) = self
                .st
                .items
                .iter()
                .position(|it| it.claim && it.owner.is_none())
            {
                self.st.items[k].owner = Some(m.id.clone());
            }
            self.st.people.push(person.clone());
            let i = self.st.people.len() - 1;
            if let Some(bed) = self.pick_bed(i) {
                let e = &self.geo.surfaces[&bed];
                person.room = e.room;
                person.pos = e.approach;
                person.at_surface = Some(bed);
                self.st.people[i] = person;
            }
            self.st.revision += 1;
        }
    }

    /// A refit (module 12 built or removed) changes which places exist: things that lay on a place that is
    /// gone are laid down nearby, and kit things whose place has appeared are added (once, by their id).
    fn refit(&mut self) {
        let key = self
            .cx
            .modules
            .iter()
            .map(|r| u64::from(*r))
            .chain([1000])
            .chain(self.st.installed.iter().map(|r| 2000 + u64::from(*r)))
            .chain([9000 + self.st.items.len() as u64])
            .fold(0xcbf2_9ce4_8422_2325_u64, |h, v| {
                (h ^ v).wrapping_mul(0x0100_0000_01b3)
            })
            >> 16;
        let stranded = self.st.items.iter().any(|i| matches!(&i.at, Place::Surface { surface, .. } if !self.geo.surfaces.contains_key(surface)));
        if key == self.st.refit_key && !stranded {
            return;
        }
        if self.st.refit_key != 0 && key != self.st.refit_key {
            // The places changed under everybody's feet: plans that point at the old ones are dropped.
            for i in 0..self.st.people.len() {
                if self.st.people[i].step.is_some() || !self.st.people[i].plan.is_empty() {
                    self.settle(i);
                    self.cancel(i);
                    self.st.people[i].at_surface = self.st.people[i]
                        .at_surface
                        .take()
                        .filter(|s| self.geo.surfaces.contains_key(s));
                }
            }
        }
        self.st.refit_key = key;
        // Things whose place is taken over by another (or given back) change their home: the same thing, a new place.
        let mut moved: Vec<String> = vec![];
        let homes = Homes::new(self.cat, &self.cx.modules, &self.st.installed);
        for item in &mut self.st.items {
            if let Some(home) = homes.change(self.cat, &self.cx.modules, item) {
                moved.push(format!("{}:{}>{}", item.id, item.home, home));
                item.home = home;
            }
        }
        // An older refit once added blankets for places that are only a stand-in now.
        let removed = extras(self.st, self.cat);
        self.st.items.retain(|i| !removed.contains(&i.id));
        let dropped = removed.len();
        let mut relaid = 0;
        for k in 0..self.st.items.len() {
            let Place::Surface { surface, .. } = &self.st.items[k].at else {
                continue;
            };
            if self.geo.surfaces.contains_key(surface) || self.st.items[k].state == "in-use" {
                continue;
            }
            let home_here = self.geo.surfaces.contains_key(&self.st.items[k].home);
            let room = self.st.items[k]
                .id
                .split('-')
                .nth(1)
                .and_then(|r| r.parse::<u8>().ok())
                .unwrap_or(1);
            let near = if home_here {
                None
            } else {
                Some((room, self.cat.center(room)))
            };
            let old = std::mem::replace(
                &mut self.st.items[k].at,
                Place::Person {
                    person: String::new(),
                },
            );
            self.place_anywhere(k, near);
            if matches!(&self.st.items[k].at, Place::Person { person } if person.is_empty()) {
                // Nowhere to go (every open place is full): it waits where it lay until the room comes back.
                self.st.items[k].at = old;
                continue;
            }
            relaid += 1;
        }
        let gap = kit_gap(self.st, self.cat, &self.cx.modules);
        let added = gap
            .iter()
            .map(|i| i.id.clone())
            .collect::<Vec<_>>()
            .join(",");
        let count = gap.len();
        for item in gap {
            self.st.items.push(item);
            let k = self.st.items.len() - 1;
            self.st.items[k].at = Place::Person {
                person: String::new(),
            };
            self.place_anywhere(k, None);
        }
        if relaid + count + moved.len() + dropped > 0 {
            let mut params: Vec<(&str, Value)> = vec![(
                "items",
                ((relaid + count + moved.len() + dropped) as u64).into(),
            )];
            if !added.is_empty() {
                params.push(("added", added.into()));
            }
            if !moved.is_empty() {
                params.push(("moved", moved.join(",").into()));
            }
            if !removed.is_empty() {
                params.push(("removed", removed.join(",").into()));
            }
            self.event("", "life.migrated", &params, None, None);
            self.st.revision += 1;
        }
    }

    // ── items ──
    fn item(&self, id: &str) -> Option<usize> {
        self.st.items.iter().position(|i| i.id == id)
    }
    fn free_slot(&self, surface: &str) -> Option<usize> {
        let eff = self.geo.surfaces.get(surface)?;
        (0..eff.slots.len()).find(|n| {
            !self.st.items.iter().any(|it| matches!(&it.at, Place::Surface { surface: s, slot } if s == surface && slot == n))
        })
    }
    /// Place an item on its home surface, else on the nearest surface with a free slot.
    fn place_anywhere(&mut self, k: usize, near: Option<(u8, [f64; 2])>) {
        let home = self.st.items[k].home.clone();
        let mut target = if near.is_none() {
            self.free_slot(&home).map(|s| (home.clone(), s))
        } else {
            None
        };
        if target.is_none() {
            let (room, pos) = near.unwrap_or((1, self.cat.center(1)));
            let mut best: Option<(f64, String, usize)> = None;
            // Open surfaces first; closed storage only when there is nowhere else.
            for storage in [false, true] {
                for (id, e) in &self.geo.surfaces {
                    if matches!(e.kind.as_str(), "sink" | "bunk") || (e.kind == "locker") != storage
                    {
                        continue;
                    }
                    if let Some(s) = self.free_slot(id) {
                        // The same room always beats another one; only then the distance counts.
                        let d = dist(self.cat, room, pos, e.room, e.approach)
                            + if e.room == room { 0.0 } else { 1e6 };
                        if best.as_ref().is_none_or(|b| d < b.0) {
                            best = Some((d, id.clone(), s));
                        }
                    }
                }
                if best.is_some() {
                    break;
                }
            }
            target = best.map(|(_, id, s)| (id, s));
        }
        if let Some((surface, slot)) = target {
            self.st.items[k].at = Place::Surface { surface, slot };
        }
    }
    fn usable_surface(&self, id: &str) -> bool {
        self.geo
            .surfaces
            .get(id)
            .is_some_and(|e| self.cx.open(e.room))
    }
    fn person_dist(&self, i: usize, surface: &str) -> f64 {
        let p = &self.st.people[i];
        match self.geo.surfaces.get(surface) {
            Some(e) => dist(self.cat, p.room, p.pos, e.room, e.approach),
            None => f64::MAX,
        }
    }
    fn nearest_surface(&self, i: usize, pred: impl Fn(&str, &Eff) -> bool) -> Option<String> {
        let mut best: Option<(f64, &String)> = None;
        for (id, e) in &self.geo.surfaces {
            if !self.cx.open(e.room) || !pred(id, e) {
                continue;
            }
            let d = self.person_dist(i, id);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, id));
            }
        }
        best.map(|b| b.1.clone())
    }
    fn nearest_item(&self, i: usize, pred: impl Fn(&Item) -> bool) -> Option<usize> {
        let me = &self.st.people[i].id;
        let mut best: Option<(f64, usize)> = None;
        for (k, it) in self.st.items.iter().enumerate() {
            let Place::Surface { surface, .. } = &it.at else {
                continue;
            };
            if !self.usable_surface(surface)
                || it.reserved.as_ref().is_some_and(|r| r != me)
                || !pred(it)
            {
                continue;
            }
            let d = self.person_dist(i, surface);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, k));
            }
        }
        best.map(|b| b.1)
    }
    fn surface_of(&self, k: usize) -> Option<String> {
        match &self.st.items[k].at {
            Place::Surface { surface, .. } => Some(surface.clone()),
            _ => None,
        }
    }
    fn sink_for(&self, i: usize) -> Option<String> {
        self.nearest_surface(i, |_, e| e.kind == "sink")
    }
    fn reserve(&mut self, i: usize, k: usize) {
        let id = self.st.people[i].id.clone();
        self.st.items[k].reserved = Some(id);
    }
    fn busy(&self, i: usize, surface: &str) -> bool {
        self.st.people.iter().enumerate().any(|(j, p)| {
            j != i
                && p.step.as_ref().is_some_and(|s| {
                    s.surface.as_deref() == Some(surface)
                        && matches!(s.op, Op::Wash | Op::Fill { .. })
                })
        })
    }
    fn seat_taken(&self, i: usize, seat: &str) -> bool {
        self.st
            .people
            .iter()
            .enumerate()
            .any(|(j, p)| j != i && p.seat.as_deref() == Some(seat))
    }
    fn release(&mut self, i: usize) {
        let id = self.st.people[i].id.clone();
        for it in &mut self.st.items {
            if it.reserved.as_deref() == Some(id.as_str()) {
                it.reserved = None;
            }
        }
        let code: Vec<u32> = self
            .st
            .rearranging
            .iter()
            .filter(|(_, v)| **v == id)
            .map(|(k, _)| *k)
            .collect();
        for c in code {
            self.st.rearranging.remove(&c);
        }
        let p = &mut self.st.people[i];
        p.seat = None;
        if p.activity != "wait" {
            p.waited = 0.0;
        }
    }
    fn cancel(&mut self, i: usize) {
        if let Some(Step {
            op:
                Op::Use {
                    kind,
                    item: Some(item),
                    ..
                },
            ..
        }) = self.st.people[i].step.clone()
            && let Some(k) = self.item(&item)
        {
            let it = &mut self.st.items[k];
            if it.state == "in-use" {
                it.state = if matches!(kind, UseKind::Read) || it.kind == "flask" {
                    "clean"
                } else {
                    "dirty"
                }
                .into();
            }
        }
        self.release(i);
        let p = &mut self.st.people[i];
        p.plan.clear();
        p.step = None;
    }
}

// ───────────────────────────── stepping ─────────────────────────────

enum Begin {
    Started,
    Abort,
    Replan,
}

impl<'a> Sim<'a> {
    fn next_step(&mut self, i: usize) {
        for _ in 0..12 {
            if self.st.people[i].hold {
                self.release(i);
                let p = &mut self.st.people[i];
                p.plan.clear();
                p.step = None;
                p.activity = "hold".into();
                p.motive = "motive.hold".into();
                return;
            }
            if self.st.people[i].plan.is_empty() {
                self.release(i);
                self.plan_person(i);
                if self.st.people[i].plan.is_empty() {
                    let p = &mut self.st.people[i];
                    p.activity = "rest".into();
                    p.motive = "motive.idle".into();
                    p.plan.push_back(Op::Wait { secs: 60.0 });
                }
            }
            let Some(op) = self.st.people[i].plan.pop_front() else {
                continue;
            };
            match self.begin(i, op) {
                Begin::Started => return,
                Begin::Replan => continue,
                Begin::Abort => {
                    self.release(i);
                    self.st.people[i].plan.clear();
                }
            }
        }
        let p = &mut self.st.people[i];
        p.activity = "rest".into();
        p.motive = "motive.idle".into();
        p.plan.clear();
        self.begin(i, Op::Wait { secs: 60.0 });
    }

    /// Wait for a busy station by patience, then reroute or give up.
    fn block(&mut self, i: usize, op: Op, surface: &str) -> Begin {
        let now = self.now;
        let (patience, id, room) = {
            let p = &self.st.people[i];
            (p.traits.patience as f64, p.id.clone(), p.room)
        };
        let kind = self.geo.surfaces[surface].kind.clone();
        self.st.people[i].waited += WAIT;
        if self.st.people[i].waited <= patience * 30.0 {
            let p = &mut self.st.people[i];
            if p.activity != "wait" {
                p.resume = p.activity.clone();
                p.activity = "wait".into();
            }
            p.motive = "motive.queue".into();
            p.plan.push_front(op);
            p.step = Some(Step {
                op: Op::Wait { secs: WAIT },
                since: now,
                until: now + WAIT,
                room,
                surface: Some(surface.to_owned()),
                seat: None,
                item: None,
            });
            return Begin::Started;
        }
        self.st.people[i].waited = 0.0;
        self.event(
            &id,
            "wait.gaveup",
            &[("surface", surface.into())],
            Some(room),
            None,
        );
        let alt = self.nearest_surface(i, |id, e| {
            e.kind == kind && id != surface && !self.busy(i, id)
        });
        let p = &mut self.st.people[i];
        if let Some(alt) = alt {
            p.plan.push_front(op);
            p.plan.push_front(go(&alt));
        } else {
            p.plan.clear();
            if p.holding.is_some() {
                p.plan.push_back(Op::Put {
                    target: Target::Near,
                    leave: true,
                });
            }
        }
        Begin::Replan
    }

    fn begin(&mut self, i: usize, op: Op) -> Begin {
        let now = self.now;
        let speed = self.cat.speed;
        {
            let p = &mut self.st.people[i];
            if !matches!(op, Op::Wait { .. }) && p.activity == "wait" && !p.resume.is_empty() {
                p.activity = std::mem::take(&mut p.resume);
            }
        }
        let (room, held, at) = {
            let p = &self.st.people[i];
            (p.room, p.holding.clone(), p.at_surface.clone())
        };
        let mut step = Step {
            op: op.clone(),
            since: now,
            until: now,
            room,
            surface: None,
            seat: None,
            item: held.clone(),
        };
        match &op {
            Op::Go { surface } => {
                let Some(e) = self.geo.surfaces.get(surface) else {
                    return Begin::Abort;
                };
                if !self.cx.open(e.room) {
                    return Begin::Abort;
                }
                let d = if at.as_deref() == Some(surface) && room == e.room {
                    0.0
                } else {
                    self.person_dist(i, surface)
                };
                step.until = now + (d / speed).max(0.5);
                step.room = e.room;
                step.surface = Some(surface.clone());
            }
            Op::Pick { item } => {
                let Some(k) = self.item(item) else {
                    return Begin::Abort;
                };
                let me = self.st.people[i].id.clone();
                let it = &self.st.items[k];
                let Place::Surface { surface, .. } = &it.at else {
                    return Begin::Abort;
                };
                let in_room = self
                    .geo
                    .surfaces
                    .get(surface)
                    .is_some_and(|e| e.room == room);
                if held.is_some() || !in_room || it.reserved.as_ref().is_some_and(|r| *r != me) {
                    return Begin::Abort;
                }
                step.surface = Some(surface.clone());
                step.item = Some(item.clone());
                step.until = now + PICK;
            }
            Op::Put { target, .. } => {
                step.until = now + if held.is_some() { PUT } else { 0.5 };
                if let Target::Surface { id } = target {
                    step.surface = Some(id.clone());
                }
            }
            Op::Fill { surface } => {
                let Some(it) = held.as_ref().and_then(|h| self.item(h)) else {
                    return Begin::Abort;
                };
                let Some(e) = self.geo.surfaces.get(surface) else {
                    return Begin::Abort;
                };
                if !["mug", "flask"].contains(&self.st.items[it].kind.as_str()) || e.room != room {
                    return Begin::Abort;
                }
                if self.busy(i, surface) {
                    return self.block(i, op.clone(), surface);
                }
                step.surface = Some(surface.clone());
                step.until = now + FILL;
            }
            Op::Wash => {
                let Some(surface) = at.clone() else {
                    return Begin::Abort;
                };
                let sink = self
                    .geo
                    .surfaces
                    .get(&surface)
                    .is_some_and(|e| e.kind == "sink" && e.room == room);
                if held.is_none() || !sink {
                    return Begin::Abort;
                }
                if self.busy(i, &surface) {
                    return self.block(i, op.clone(), &surface);
                }
                step.surface = Some(surface);
                step.until = now + WASH;
            }
            Op::Use {
                kind,
                secs,
                item,
                seat,
                surface,
                with,
            } => {
                let mut with = with.clone();
                if let Some(id) = item {
                    let Some(k) = self.item(id) else {
                        return Begin::Abort;
                    };
                    let reachable = match &self.st.items[k].at {
                        Place::Person { person } => *person == self.st.people[i].id,
                        Place::Surface { surface, .. } => self
                            .geo
                            .surfaces
                            .get(surface)
                            .is_some_and(|e| e.room == room),
                    };
                    // The item must be in hand or lie on the very surface the step is at.
                    let on_step_surface = match (&self.st.items[k].at, surface) {
                        (Place::Person { .. }, _) => true,
                        (Place::Surface { surface: at, .. }, Some(want)) => at == want,
                        _ => false,
                    };
                    if !reachable || !on_step_surface {
                        return Begin::Abort;
                    }
                    if matches!(kind, UseKind::Eat | UseKind::Drink | UseKind::Read) {
                        self.st.items[k].state = "in-use".into();
                    }
                    if matches!(kind, UseKind::Eat | UseKind::Drink) {
                        self.use_relations(i, k, surface.as_deref());
                    }
                }
                if matches!(kind, UseKind::Eat) {
                    if self.st.goods.rations > 0 {
                        self.st.goods.rations -= 1;
                    } else {
                        with = Some("basic".into());
                        let id = self.st.people[i].id.clone();
                        self.event(&id, "eat.basic", &[], Some(room), None);
                    }
                    self.st.people[i].last_meal = now;
                }
                step.until = now + secs.max(1.0);
                step.seat = seat.clone();
                step.surface = surface.clone().or(at);
                step.item = item.clone();
                step.op = Op::Use {
                    kind: kind.clone(),
                    secs: *secs,
                    item: item.clone(),
                    seat: seat.clone(),
                    surface: surface.clone(),
                    with,
                };
            }
            Op::Wait { secs } => step.until = now + secs.max(0.5),
            Op::Give { to } => {
                let Some(j) = self.st.people.iter().position(|q| q.id == *to) else {
                    return Begin::Abort;
                };
                if held.is_none() || !self.can_receive(j, room) {
                    return Begin::Abort;
                }
                step.until = now + GIVE;
                step.surface = at;
            }
            Op::Move { code, .. } => {
                step.until = now + self.cat.initiative.seconds;
                step.surface = self
                    .geo
                    .surfaces
                    .iter()
                    .find(|(_, e)| e.furniture == Some(*code))
                    .map(|(id, _)| id.clone());
            }
            Op::Work => {
                step.until = now + TICK_WORK;
                step.surface = at;
            }
        }
        self.st.people[i].step = Some(step);
        Begin::Started
    }

    fn complete(&mut self, i: usize) {
        let Some(step) = self.st.people[i].step.take() else {
            return;
        };
        let me = self.st.people[i].id.clone();
        match step.op.clone() {
            Op::Go { surface } => {
                let e = self.geo.surfaces[&surface].clone();
                let prev = self.st.people[i].at_surface.clone();
                let metres = (step.until - step.since) * self.cat.speed;
                if self.st.people[i].holding.is_some()
                    && let Some(prev) = prev
                    && prev != surface
                {
                    self.route(&prev, &surface, metres);
                }
                let p = &mut self.st.people[i];
                p.room = e.room;
                p.pos = e.approach;
                p.at_surface = Some(surface);
                if self.st.people[i].activity == "evacuate"
                    && self
                        .cx
                        .alarm
                        .as_ref()
                        .is_some_and(|a| !a.rooms.contains(&e.room))
                {
                    self.event(&me, "evacuation.safe", &[], Some(e.room), None);
                }
            }
            Op::Pick { item } => {
                let k = self.item(&item).unwrap();
                let surface = self.surface_of(k).unwrap_or_default();
                self.st.items[k].at = Place::Person { person: me.clone() };
                self.st.people[i].holding = Some(item.clone());
                let room = self.st.people[i].room;
                self.st.moves.push(Moved {
                    item,
                    person: me,
                    surface,
                    room,
                    pick: true,
                });
            }
            Op::Put { target, leave } => {
                let Some(item) = self.st.people[i].holding.clone() else {
                    return;
                };
                let k = self.item(&item).unwrap();
                match self.put_slot(i, k, &target) {
                    Some((surface, slot)) => {
                        let home = self.st.items[k].home == surface;
                        self.st.items[k].at = Place::Surface {
                            surface: surface.clone(),
                            slot,
                        };
                        self.st.people[i].holding = None;
                        let room = self.st.people[i].room;
                        self.st.moves.push(Moved {
                            item: item.clone(),
                            person: me.clone(),
                            surface,
                            room,
                            pick: false,
                        });
                        if home && self.st.people[i].activity == "tidy" {
                            self.order(1.5);
                            self.event(&me, "tidy.done", &[], Some(room), Some(&item));
                        }
                        let (kind, owner) = (
                            self.st.items[k].kind.clone(),
                            self.st.items[k].owner.clone(),
                        );
                        if home
                            && kind == "mug"
                            && let Some(owner) = owner.filter(|o| *o != me)
                        {
                            // Somebody brought a mug back to where its owner keeps it.
                            self.rel_add(&me, &owner, 2.0);
                        }
                        if leave && !home {
                            self.order(-1.0);
                            self.event(&me, "item.left", &[], Some(room), Some(&item));
                        }
                    }
                    None => self.st.people[i].motive = "motive.nowhere".into(),
                }
            }
            Op::Fill { surface } => {
                let Some(item) = self.st.people[i].holding.clone() else {
                    return;
                };
                let k = self.item(&item).unwrap();
                if self.geo.surfaces[&surface].kind == "stove" {
                    let drink = self.fill_drink(i);
                    let g = &mut self.st.goods;
                    let slot = match drink.as_str() {
                        "tea" => Some(&mut g.tea),
                        "cocoa" => Some(&mut g.cocoa),
                        _ => None,
                    };
                    if let Some(stock) = slot {
                        if *stock > 0 {
                            *stock -= 1;
                        } else {
                            let room = self.st.people[i].room;
                            self.event(
                                &me,
                                "goods.empty",
                                &[("goods", drink.as_str().into())],
                                Some(room),
                                None,
                            );
                        }
                    }
                }
                self.st.items[k].state = "full".into();
            }
            Op::Wash => {
                let Some(item) = self.st.people[i].holding.clone() else {
                    return;
                };
                let k = self.item(&item).unwrap();
                self.st.items[k].state = "clean".into();
                let room = self.st.people[i].room;
                self.event(&me, "item.washed", &[], Some(room), Some(&item));
                if self.st.people[i].activity == "help"
                    && let Some(friend) = self.st.items[k].used_by.take().filter(|f| *f != me)
                {
                    self.event(
                        &me,
                        "help.dishes",
                        &[("with", friend.clone().into())],
                        Some(room),
                        Some(&item),
                    );
                    self.helped_each_other(&me, &friend);
                }
            }
            Op::Use {
                kind, item, with, ..
            } => {
                if kind == UseKind::Eat {
                    self.eat_together(i, &step);
                }
                self.finish_use(i, kind, item, with)
            }
            Op::Give { to } => self.give(i, &to),
            Op::Wait { .. } => {}
            Op::Move { code, cand } => self.finish_move(i, code, cand),
            Op::Work => {
                if self.cx.working.contains(&me) {
                    // Hungry, worn out or handed something: think again instead of working on.
                    if (self.st.people[i].holding.is_some()
                        && self.st.people[i].on_break.as_deref() == Some("gift"))
                        || self.break_reason(i).is_some()
                    {
                        self.st.people[i].plan.clear();
                    } else {
                        self.st.people[i].plan.push_front(Op::Work);
                    }
                }
            }
        }
    }

    /// A drink poured for somebody else is the one that person likes.
    fn fill_drink(&self, i: usize) -> String {
        let for_whom = self.st.people[i].plan.iter().find_map(|op| match op {
            Op::Give { to } => self.st.people.iter().find(|q| q.id == *to),
            _ => None,
        });
        for_whom.unwrap_or(&self.st.people[i]).traits.drink.clone()
    }
    fn can_receive(&self, j: usize, room: u8) -> bool {
        let q = &self.st.people[j];
        q.room == room
            && q.holding.is_none()
            && !q.hold
            && q.absent_since.is_none()
            && !matches!(q.activity.as_str(), "sleep" | "hold" | "evacuate")
            && self.cx.open(room)
    }
    fn helped_each_other(&mut self, a: &str, b: &str) {
        *self.st.helped.entry(pair_key(a, b)).or_insert(0) += 1;
        self.rel_add(a, b, 6.0);
    }
    /// The item passes from hand to hand; the receiver at once carries on with it.
    fn give(&mut self, i: usize, to: &str) {
        let Some(item) = self.st.people[i].holding.clone() else {
            return;
        };
        let (Some(j), Some(k)) = (
            self.st.people.iter().position(|q| q.id == to),
            self.item(&item),
        ) else {
            return;
        };
        let room = self.st.people[i].room;
        if !self.can_receive(j, room) {
            return;
        }
        let me = self.st.people[i].id.clone();
        self.st.items[k].at = Place::Person {
            person: to.to_owned(),
        };
        self.st.items[k].reserved = None;
        self.st.people[i].holding = None;
        self.st.people[j].holding = Some(item.clone());
        if self.cx.working.contains(to) {
            // Handed over at the desk: dealt with, and then the work goes on.
            self.st.people[j].on_break = Some("gift".into());
        }
        let key = if matches!(self.st.items[k].kind.as_str(), "plate" | "bowl") {
            "help.food"
        } else {
            "help.drink"
        };
        self.event(&me, key, &[("with", to.into())], Some(room), Some(&item));
        self.helped_each_other(&me, to);
        self.settle(j);
        self.cancel(j);
        self.next_step(j);
    }
    /// Sitting down with somebody at the same table over a meal brings people closer.
    fn eat_together(&mut self, i: usize, step: &Step) {
        let me = self.st.people[i].id.clone();
        let Some(table) = step.surface.clone() else {
            return;
        };
        let mates: Vec<String> = self
            .st
            .people
            .iter()
            .enumerate()
            .filter(|(j, q)| {
                *j != i
                    && q.step.as_ref().is_some_and(|s| {
                        matches!(
                            s.op,
                            Op::Use {
                                kind: UseKind::Eat,
                                ..
                            }
                        ) && s.surface.as_deref() == Some(table.as_str())
                    })
            })
            .map(|(_, q)| q.id.clone())
            .collect();
        for other in mates {
            self.rel_add(&me, &other, 2.0);
        }
    }
    /// Taking a mug somebody keeps for themselves, or eating where an untidy person left a mess, costs affinity.
    fn use_relations(&mut self, i: usize, k: usize, surface: Option<&str>) {
        let me = self.st.people[i].id.clone();
        self.st.items[k].used_by = Some(me.clone());
        let (kind, owner) = (
            self.st.items[k].kind.clone(),
            self.st.items[k].owner.clone(),
        );
        if kind == "mug"
            && let Some(owner) = owner.filter(|o| *o != me)
            && self
                .st
                .people
                .iter()
                .any(|q| q.id == owner && q.traits.habits.iter().any(|h| h == "own-mug"))
        {
            self.rel_add(&owner, &me, -4.0);
        }
        if self.st.people[i].traits.tidiness < 4 {
            return;
        }
        let Some(surface) = surface else { return };
        let mess: Vec<(String, String)> = self
            .st
            .items
            .iter()
            .filter(|it| {
                it.state == "dirty"
                    && matches!(&it.at, Place::Surface { surface: s, .. } if s == surface)
            })
            .filter_map(|it| {
                it.used_by
                    .clone()
                    .filter(|u| *u != me)
                    .map(|u| (it.id.clone(), u))
            })
            .collect();
        for (item, by) in mess {
            let by_untidy = self
                .st
                .people
                .iter()
                .any(|q| q.id == by && q.traits.tidiness <= 2);
            if by_untidy && self.st.grudges.insert(format!("{item}|{me}")) {
                self.rel_add(&by, &me, -3.0);
            }
        }
        let dirty: BTreeSet<&str> = self
            .st
            .items
            .iter()
            .filter(|it| it.state == "dirty")
            .map(|it| it.id.as_str())
            .collect();
        self.st
            .grudges
            .retain(|g| g.split('|').next().is_some_and(|id| dirty.contains(id)));
    }

    fn put_slot(&self, i: usize, k: usize, target: &Target) -> Option<(String, usize)> {
        let room = self.st.people[i].room;
        let try_surface = |id: &str| -> Option<(String, usize)> {
            let e = self.geo.surfaces.get(id)?;
            if e.room != room {
                return None;
            }
            self.free_slot(id).map(|s| (id.to_owned(), s))
        };
        let wanted = match target {
            Target::Surface { id } => return try_surface(id),
            Target::Home => try_surface(&self.st.items[k].home),
            Target::Near => None,
        };
        wanted.or_else(|| {
            let pos = self.st.people[i].pos;
            let mut best: Option<(f64, String, usize)> = None;
            for (id, e) in &self.geo.surfaces {
                if e.room != room || matches!(e.kind.as_str(), "sink" | "bunk" | "locker") {
                    continue;
                }
                if let Some(s) = self.free_slot(id) {
                    let d = euclid(pos, e.approach);
                    if best.as_ref().is_none_or(|b| d < b.0) {
                        best = Some((d, id.clone(), s));
                    }
                }
            }
            best.map(|(_, id, s)| (id, s))
        })
    }

    fn route(&mut self, a: &str, b: &str, metres: f64) {
        let key = if a < b {
            format!("{a}>{b}")
        } else {
            format!("{b}>{a}")
        };
        let now = self.now;
        let r = self.st.routes.entry(key).or_insert(Route {
            value: 0.0,
            count: 0.0,
            at: now,
        });
        let k = (-(now - r.at).max(0.0) / DAY).exp();
        r.value = r.value * k + metres;
        r.count = r.count * k + 1.0;
        r.at = now;
    }

    fn finish_use(&mut self, i: usize, kind: UseKind, item: Option<String>, with: Option<String>) {
        let now = self.now;
        let me = self.st.people[i].id.clone();
        let room = self.st.people[i].room;
        let k = item.as_deref().and_then(|id| self.item(id));
        match kind {
            UseKind::Eat => {
                let gain = if with.as_deref() == Some("basic") {
                    25.0
                } else {
                    45.0
                };
                self.bump(i, |n| n.nourishment += gain);
                if let Some(k) = k {
                    self.st.items[k].state = "dirty".into();
                }
                self.after_dirty(i, k);
            }
            UseKind::Drink => {
                let r = self.st.rnd();
                self.st.people[i].next_drink = now + (1.5 + 2.0 * r) * HOUR;
                self.bump(i, |n| {
                    n.comfort += 8.0;
                    n.energy += 4.0;
                });
                if let Some(k) = k {
                    let flask = self.st.items[k].kind == "flask";
                    self.st.items[k].state = if flask { "clean" } else { "dirty" }.into();
                }
                self.after_dirty(i, k);
            }
            UseKind::Read => {
                self.bump(i, |n| n.comfort += 12.0);
                if let Some(k) = k {
                    self.st.items[k].state = "clean".into();
                }
            }
            UseKind::Rest => self.bump(i, |n| n.comfort += 10.0),
            UseKind::Walk => self.bump(i, |n| n.comfort += 5.0),
            UseKind::Sleep => {
                self.st.people[i].woke_at = now;
                if self.st.people[i]
                    .traits
                    .habits
                    .iter()
                    .any(|h| h == "early-tea")
                {
                    self.st.people[i].next_drink = now;
                }
            }
            UseKind::Chat => {
                let partner = with.and_then(|w| self.st.people.iter().position(|p| p.id == w));
                match partner {
                    Some(j)
                        if self.st.people[j].room == room
                            && self.st.people[j].activity != "sleep" =>
                    {
                        let topics = chat_topics(ship_hour(now));
                        let (roll, pick) = (self.st.rnd(), self.st.pick(topics.len()));
                        let topic = biography::pick_chat_topic(
                            &self.st.people[i].biography,
                            &topics,
                            roll,
                            pick,
                        );
                        let other = self.st.people[j].id.clone();
                        self.bump(i, |n| n.social += 30.0);
                        self.bump(j, |n| n.social += 30.0);
                        self.rel_add(&me, &other, 3.0);
                        *self.st.meetings.entry(room).or_insert(0) += 1;
                        self.event(
                            &me,
                            "chat.line",
                            &[("topic", topic.into()), ("with", other.into())],
                            Some(room),
                            None,
                        );
                    }
                    _ => self.event(&me, "chat.missed", &[], Some(room), None),
                }
            }
        }
    }

    /// A dirty item left on the table either gets cleaned by the planned follow-up or is left out.
    fn after_dirty(&mut self, i: usize, k: Option<usize>) {
        let Some(k) = k else { return };
        let cleaning = matches!(self.st.people[i].plan.front(), Some(Op::Pick { .. }));
        let dirty = self.st.items[k].state == "dirty";
        if !cleaning
            && dirty
            && self
                .surface_of(k)
                .is_some_and(|s| s != self.st.items[k].home)
        {
            let me = self.st.people[i].id.clone();
            let room = self.st.people[i].room;
            let id = self.st.items[k].id.clone();
            self.order(-1.0);
            self.event(&me, "item.left", &[], Some(room), Some(&id));
        }
    }

    // ── routes and initiative ──
    fn route_values(&self, surface: &str) -> Vec<(String, f64, f64)> {
        let now = self.now;
        self.st
            .routes
            .iter()
            .filter_map(|(key, r)| {
                let (a, b) = key.split_once('>')?;
                let other = if a == surface {
                    b
                } else if b == surface {
                    a
                } else {
                    return None;
                };
                let k = (-(now - r.at).max(0.0) / DAY).exp();
                Some((other.to_owned(), r.value * k, r.count * k))
            })
            .collect()
    }
    /// (extra carried metres per day, metres the candidate saves) for one furniture code.
    fn evaluate(&self, code: u32, cand: &Candidate) -> (f64, f64) {
        let Some(home) = self.cat.furniture.get(&code.to_string()) else {
            return (0.0, 0.0);
        };
        let (mut extra, mut gain) = (0.0, 0.0);
        for s in self
            .cat
            .surfaces
            .iter()
            .filter(|s| s.furniture == Some(code) && s.room == cand.room)
        {
            let Some(now_eff) = self.geo.surfaces.get(&s.id) else {
                continue;
            };
            let moved = transform(s.approach, home.pivot, (cand.x, cand.y, cand.turn));
            for (other, value, count) in self.route_values(&s.id) {
                let Some(o) = self.geo.surfaces.get(&other) else {
                    continue;
                };
                if o.room != cand.room || o.furniture == Some(code) {
                    continue;
                }
                extra += value - count * self.cat.initiative.ideal;
                let (d0, d1) = (
                    euclid(now_eff.approach, o.approach),
                    euclid(moved, o.approach),
                );
                if d1 < d0 {
                    gain += value * (d0 - d1) / d0.max(0.05);
                }
            }
        }
        (extra, gain)
    }
    fn movable(&self, code: u32) -> bool {
        if self.st.reverted.contains(&code)
            || self.st.rearranging.contains_key(&code)
            || self.st.cooldown.get(&code).is_some_and(|t| *t > self.now)
            || self.st.pending.iter().any(|p| p.code == code)
        {
            return false;
        }
        // Furniture whose place is not in the ship now (a refit took it away) is not rearranged.
        if !self
            .geo
            .surfaces
            .values()
            .any(|e| e.furniture == Some(code))
        {
            return false;
        }
        // An entry without `by` is the captain's.
        !self
            .cx
            .layout
            .iter()
            .any(|p| p.code == code && p.by.is_none())
    }
    fn plan_rearrange(&mut self, i: usize) -> bool {
        let cfg = self.cat.initiative.clone();
        let p = &self.st.people[i];
        if !self.st.initiative || p.traits.patience > cfg.patience || p.holding.is_some() {
            return false;
        }
        let mut best: Option<(f64, u32, usize)> = None;
        for (code, cands) in &self.cat.candidates {
            let Ok(code) = code.parse::<u32>() else {
                continue;
            };
            if !self.movable(code) {
                continue;
            }
            for (n, c) in cands
                .iter()
                .enumerate()
                .filter(|(_, c)| c.reason == "route")
            {
                let (extra, gain) = self.evaluate(code, c);
                if extra > cfg.threshold && gain >= cfg.min_gain && best.is_none_or(|b| gain > b.0)
                {
                    best = Some((gain, code, n));
                }
            }
        }
        let Some((_, code, cand)) = best else {
            return false;
        };
        self.start_move(i, code, cand, "motive.route")
    }
    fn start_move(&mut self, i: usize, code: u32, cand: usize, motive: &str) -> bool {
        let Some(site) = self
            .geo
            .surfaces
            .iter()
            .filter(|(_, e)| e.furniture == Some(code) && self.cx.open(e.room))
            .map(|(id, _)| id.clone())
            .next()
        else {
            return false;
        };
        let id = self.st.people[i].id.clone();
        self.st.rearranging.insert(code, id);
        let p = &mut self.st.people[i];
        p.activity = "rearrange".into();
        p.motive = motive.into();
        p.plan = VecDeque::from([go(&site), Op::Move { code, cand }]);
        true
    }
    fn finish_move(&mut self, i: usize, code: u32, cand: usize) {
        self.st.rearranging.remove(&code);
        let Some(c) = self
            .cat
            .candidates
            .get(&code.to_string())
            .and_then(|v| v.get(cand))
            .cloned()
        else {
            return;
        };
        let me = self.st.people[i].id.clone();
        let name = self.st.people[i].name.clone();
        let (reason, gain) = if c.reason == "route" {
            let (extra, gain) = self.evaluate(code, &c);
            if !self.movable(code) || extra <= 0.0 {
                return;
            }
            ("route", gain)
        } else {
            if !self.movable(code) {
                return;
            }
            ("social", 1.0)
        };
        let from = self
            .cx
            .layout
            .iter()
            .find(|p| p.code == code)
            .map(|p| Placement {
                by: None,
                ..p.clone()
            });
        let to = Placement {
            code,
            room: c.room,
            x: c.x,
            y: c.y,
            turn: c.turn,
            hidden: None,
            by: Some(me.clone()),
        };
        let id = format!("init-{}", self.st.next_id);
        self.st.next_id += 1;
        self.st.pending.push(Pending {
            id: id.clone(),
            by: me.clone(),
            code,
            reason: reason.into(),
            from: from.clone(),
            to: to.clone(),
            gain,
        });
        self.fx.push(Effect::Furniture {
            initiative_id: id,
            by: me,
            by_name: name,
            code,
            from,
            to,
        });
    }
    fn plan_social_place(&mut self, i: usize) -> bool {
        if !self.st.initiative || self.st.people[i].traits.sociability < 4 {
            return false;
        }
        let Some((&room, &n)) = self.st.meetings.iter().max_by_key(|(_, n)| **n) else {
            return false;
        };
        if n < 3 {
            return false;
        }
        let best = self
            .geo
            .surfaces
            .iter()
            .filter(|(_, e)| {
                e.room == room
                    && matches!(e.kind.as_str(), "table" | "desk")
                    && self.cx.open(e.room)
            })
            .max_by_key(|(_, e)| e.seats.len())
            .map(|(id, e)| (id.clone(), e.seats.len()));
        match best {
            Some((id, seats)) if seats >= 2 => {
                if self.st.social.as_ref().is_none_or(|s| s.surface != id) {
                    self.st.social = Some(Social {
                        surface: id.clone(),
                        room,
                    });
                    let me = self.st.people[i].id.clone();
                    self.event(
                        &me,
                        "social.set",
                        &[("surface", id.into())],
                        Some(room),
                        None,
                    );
                    self.st.revision += 1;
                }
                false
            }
            _ => {
                for (code, cands) in &self.cat.candidates {
                    let Ok(code) = code.parse::<u32>() else {
                        continue;
                    };
                    if let Some(n) = cands
                        .iter()
                        .position(|c| c.reason == "social" && c.room == room)
                        && self.movable(code)
                        && self.start_move(i, code, n, "motive.social")
                    {
                        return true;
                    }
                }
                false
            }
        }
    }
}

// ───────────────────────────── planning ─────────────────────────────

fn use_op(
    kind: UseKind,
    secs: f64,
    item: Option<&str>,
    seat: Option<&str>,
    surface: Option<&str>,
    with: Option<&str>,
) -> Op {
    Op::Use {
        kind,
        secs,
        item: item.map(str::to_owned),
        seat: seat.map(str::to_owned),
        surface: surface.map(str::to_owned),
        with: with.map(str::to_owned),
    }
}

impl<'a> Sim<'a> {
    fn set_plan(&mut self, i: usize, activity: &str, motive: &str, ops: Vec<Op>) -> bool {
        let p = &mut self.st.people[i];
        p.activity = activity.into();
        p.motive = motive.into();
        p.plan = ops.into();
        true
    }
    fn habit(&self, i: usize, name: &str) -> bool {
        self.st.people[i].traits.habits.iter().any(|h| h == name)
    }

    fn plan_person(&mut self, i: usize) {
        self.settle(i);
        let id = self.st.people[i].id.clone();
        if self
            .cx
            .alarm
            .as_ref()
            .is_some_and(|a| a.rooms.contains(&self.st.people[i].room))
        {
            self.start_evacuation(i);
            return;
        }
        if self.cx.working.contains(&id) {
            if !self.plan_work_break(i) {
                self.plan_work(i);
            }
            return;
        }
        if self.st.people[i].holding.is_some() && self.plan_holding(i) {
            return;
        }
        let (bed, energy) = (
            in_bed_window(&self.st.people[i].traits, self.now),
            self.st.people[i].needs.energy,
        );
        if (bed || energy < 12.0) && self.plan_sleep(i, !bed) {
            return;
        }
        if let Some(inv) = self.st.people[i].invite.take()
            && self.now - inv.at < 400.0
            && self.st.people[i].holding.is_none()
            && self.usable_surface(&inv.surface)
        {
            let secs = 50.0;
            let seat = self.free_seat_at(i, &inv.surface);
            let ops = vec![
                go(&inv.surface),
                use_op(
                    UseKind::Chat,
                    secs,
                    None,
                    seat.as_deref(),
                    Some(&inv.surface),
                    Some(&inv.from),
                ),
            ];
            self.st.people[i].seat = seat;
            self.set_plan(i, "chat", "motive.invited", ops);
            return;
        }
        if self.plan_help(i) {
            return;
        }
        if self.cx.alarm.is_none() && (self.plan_rearrange(i) || self.plan_social_place(i)) {
            return;
        }
        let n = self.st.people[i].needs.clone();
        let h = ship_hour(self.now);
        let t = self.st.people[i].traits.clone();
        let mut options: Vec<(&str, f64)> = Vec::new();
        let meal_time =
            (7.0..9.0).contains(&h) || (12.0..14.0).contains(&h) || (18.0..20.0).contains(&h);
        let eat = if n.nourishment < 55.0 {
            6.0
        } else if n.nourishment < 78.0 && meal_time {
            2.5
        } else if self.habit(i, "night-snack") && !(4.0..22.0).contains(&h) && n.nourishment < 90.0
        {
            3.0
        } else {
            0.0
        };
        options.push(("eat", eat));
        let sip = if self.now >= self.st.people[i].next_drink {
            4.0
        } else {
            0.2
        };
        options.push(("drink", sip));
        options.push((
            "read",
            0.8 + if self.habit(i, "reads-at-table") {
                1.5
            } else {
                0.0
            } + if n.comfort < 50.0 { 1.5 } else { 0.0 },
        ));
        let chat = if n.social < 65.0 {
            1.0 + t.sociability as f64 * 0.6
        } else {
            0.3
        };
        options.push(("chat", chat));
        let tidy = if self.tidy_target(i).is_some() {
            (match t.tidiness {
                4 | 5 => 3.0,
                3 => 1.2,
                _ => 0.15,
            }) + if self.habit(i, "tidies-others") {
                1.5
            } else {
                0.0
            }
        } else {
            0.0
        };
        options.push(("tidy", tidy));
        options.push(("rest", 0.8 + if n.energy < 40.0 { 3.0 } else { 0.0 }));
        let walk = if self.habit(i, "walks-after-meals")
            && self.now - self.st.people[i].last_meal < 900.0
        {
            5.0
        } else {
            0.2
        };
        options.push(("walk", walk));
        biography::apply_free_time_weights(&self.st.people[i].biography, &mut options);
        options.retain(|o| o.1 > 0.0);
        while !options.is_empty() {
            let total: f64 = options.iter().map(|o| o.1).sum();
            let mut roll = self.st.rnd() * total;
            let mut k = options.len() - 1;
            for (n, o) in options.iter().enumerate() {
                if roll < o.1 {
                    k = n;
                    break;
                }
                roll -= o.1;
            }
            let ok = match options[k].0 {
                "eat" => self.plan_eat(i),
                "drink" => self.plan_drink(i),
                "read" => self.plan_read(i),
                "chat" => self.plan_chat(i),
                "tidy" => self.plan_tidy(i),
                "walk" => self.plan_walk(i),
                _ => self.plan_rest(i),
            };
            if ok {
                return;
            }
            options.remove(k);
        }
    }

    // ── helping a friend ──
    fn near_rooms(&self, a: u8, b: u8) -> bool {
        a == b || euclid(self.cat.center(a), self.cat.center(b)) <= 12.0
    }
    /// A free friend brings somebody who is worn out or hungry a drink or a dish, or washes up what a friend left.
    /// Everything is done with the real items: pick, walk, hand over.
    fn plan_help(&mut self, i: usize) -> bool {
        let now = self.now;
        let (me, room) = (self.st.people[i].id.clone(), self.st.people[i].room);
        {
            let p = &self.st.people[i];
            if p.holding.is_some()
                || now < p.next_help
                || p.needs.energy < 25.0
                || p.needs.nourishment < 25.0
                || !self.cx.open(room)
            {
                return false;
            }
        }
        // Who needs something, most in need first.
        let mut wanted: Vec<(f64, usize, bool)> = vec![];
        for (j, q) in self.st.people.iter().enumerate() {
            if j == i
                || now < q.cared
                || !self.near_rooms(room, q.room)
                || !self.cx.open(q.room)
                || self.affinity(&me, &q.id) < FRIEND_HELP
            {
                continue;
            }
            // Somebody at work is looked after too: the gift comes to the desk and the work goes on after.
            if q.holding.is_some()
                || q.hold
                || q.absent_since.is_some()
                || q.on_break.is_some()
                || matches!(q.activity.as_str(), "sleep" | "hold" | "evacuate" | "help")
            {
                continue;
            }
            if q.needs.nourishment < 40.0 {
                wanted.push((q.needs.nourishment, j, true));
            } else if q.needs.energy < 35.0 {
                wanted.push((q.needs.energy, j, false));
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, j, food) in wanted {
            if self.plan_bring(i, j, food) {
                return true;
            }
        }
        self.plan_wash_for_friend(i)
    }
    fn plan_bring(&mut self, i: usize, j: usize, food: bool) -> bool {
        let to = self.st.people[j].id.clone();
        let drink = self.st.people[j].traits.drink.clone();
        let vessel = if food {
            self.nearest_item(i, |it| {
                matches!(it.kind.as_str(), "plate" | "bowl") && it.state == "clean"
            })
        } else {
            self.nearest_item(i, |it| {
                it.kind == "flask" && it.state == "full" && drink == "water"
            })
            .or_else(|| {
                self.nearest_item(i, |it| {
                    it.kind == "mug" && it.owner.is_none() && it.state == "clean"
                })
            })
        };
        let Some(k) = vessel else { return false };
        let Some(from) = self.surface_of(k) else {
            return false;
        };
        let id = self.st.items[k].id.clone();
        let mut ops = vec![go(&from), Op::Pick { item: id }];
        if self.st.items[k].kind == "mug" {
            let station = if drink == "water" || self.st.goods.tea + self.st.goods.cocoa == 0 {
                self.sink_for(i)
            } else {
                let kettle = self.nearest_item(i, |it| it.kind == "kettle");
                let kroom = kettle
                    .and_then(|kk| self.surface_of(kk))
                    .and_then(|s| self.geo.surfaces.get(&s).map(|e| e.room));
                kroom
                    .and_then(|r| self.nearest_surface(i, |_, e| e.kind == "stove" && e.room == r))
                    .or_else(|| self.sink_for(i))
            };
            let Some(station) = station else { return false };
            ops.push(go(&station));
            ops.push(Op::Fill { surface: station });
        }
        // Go where the friend is, then hand it over.
        let (room, pos) = (self.st.people[j].room, self.st.people[j].pos);
        let Some(spot) = self
            .geo
            .surfaces
            .iter()
            .filter(|(id, e)| {
                e.room == room
                    && self.usable_surface(id)
                    && !matches!(e.kind.as_str(), "sink" | "bunk" | "locker")
            })
            .min_by(|a, b| euclid(pos, a.1.approach).total_cmp(&euclid(pos, b.1.approach)))
            .map(|(id, _)| id.clone())
        else {
            return false;
        };
        ops.push(go(&spot));
        ops.push(Op::Give { to });
        self.reserve(i, k);
        let now = self.now;
        self.st.people[j].cared = now + HELP_COOLDOWN;
        self.st.people[i].next_help = now + HELP_COOLDOWN;
        self.set_plan(
            i,
            "help",
            if food {
                "motive.help_food"
            } else {
                "motive.help_drink"
            },
            ops,
        )
    }
    fn plan_wash_for_friend(&mut self, i: usize) -> bool {
        let me = self.st.people[i].id.clone();
        let Some(k) = self.nearest_item(i, |it| {
            it.state == "dirty"
                && it
                    .used_by
                    .as_ref()
                    .is_some_and(|u| *u != me && self.affinity(&me, u) >= FRIEND_HELP)
                && matches!(&it.at, Place::Surface { surface, .. } if *surface != it.home)
        }) else {
            return false;
        };
        let (Some(from), Some(sink)) = (self.surface_of(k), self.sink_for(i)) else {
            return false;
        };
        let id = self.st.items[k].id.clone();
        let mut ops = vec![
            go(&from),
            Op::Pick { item: id.clone() },
            go(&sink),
            Op::Wash,
        ];
        ops.extend(self.home_trip(&id));
        self.reserve(i, k);
        self.st.people[i].next_help = self.now + HELP_COOLDOWN;
        self.set_plan(i, "help", "motive.help_dishes", ops)
    }

    /// Why somebody at work has to step away now, if they do.
    fn break_reason(&self, i: usize) -> Option<&'static str> {
        let p = &self.st.people[i];
        if self.now < p.next_break {
            return None;
        }
        if p.needs.energy < BREAK_NAP {
            Some("exhausted")
        } else if p.needs.nourishment < BREAK_HUNGER {
            Some("hunger")
        } else if p.needs.energy < BREAK_TIRED {
            Some("tired")
        } else {
            None
        }
    }
    /// A short break at work: eat, sip or nap by the shortest way, then back to the desk. A gift handed over at
    /// the desk is dealt with the same way, quietly. Returns false when the work goes on.
    fn plan_work_break(&mut self, i: usize) -> bool {
        let id = self.st.people[i].id.clone();
        let room = self.st.people[i].room;
        if self.st.people[i].holding.is_some()
            && self.st.people[i].on_break.as_deref() == Some("gift")
            && self.plan_holding(i)
        {
            return true;
        }
        let Some(reason) = self.break_reason(i) else {
            if let Some(r) = self.st.people[i].on_break.take() {
                if r != "gift" {
                    self.event(
                        &id,
                        "work.resume",
                        &[("reason", r.into())],
                        Some(room),
                        None,
                    );
                }
                self.st.revision += 1;
            }
            return false;
        };
        let planned = match reason {
            "exhausted" => self.plan_sleep(i, true),
            "hunger" => self.build_eat(i, None),
            _ => self.build_drink(i, None),
        };
        if !planned {
            // Nothing to eat or no bed: try again later, work meanwhile.
            self.st.people[i].next_break = self.now + BREAK_RETRY;
            return false;
        }
        if self.st.people[i].on_break.as_deref() != Some(reason) {
            self.event(
                &id,
                "work.break",
                &[("reason", reason.into())],
                Some(room),
                None,
            );
            self.st.revision += 1;
        }
        self.st.people[i].on_break = Some(reason.into());
        // The next break of the same kind waits at least an hour.
        self.st.people[i].next_break = self.now + HOUR;
        true
    }

    fn plan_work(&mut self, i: usize) {
        let desk = self.nearest_surface(i, |_, e| e.kind == "desk");
        let mut ops = vec![Op::Put {
            target: Target::Near,
            leave: false,
        }];
        if let Some(d) = &desk {
            ops.push(go(d));
            ops.push(Op::Put {
                target: Target::Near,
                leave: false,
            });
        }
        ops.push(Op::Work);
        self.set_plan(i, "work", "motive.task", ops);
    }

    /// Something was left in hand (interrupt, hold, blocked wash): finish its trip.
    fn plan_holding(&mut self, i: usize) -> bool {
        let Some(k) = self.st.people[i]
            .holding
            .as_deref()
            .and_then(|h| self.item(h))
        else {
            return false;
        };
        let (id, kind, state) = (
            self.st.items[k].id.clone(),
            self.st.items[k].kind.clone(),
            self.st.items[k].state.clone(),
        );
        self.reserve(i, k);
        match (kind.as_str(), state.as_str()) {
            ("mug" | "flask", "full" | "clean") if kind == "mug" || state == "full" => {
                self.build_drink(i, Some(id))
            }
            ("plate" | "bowl", "clean") => self.build_eat(i, Some(id)),
            ("mug" | "plate" | "bowl", "dirty") => {
                let Some(sink) = self.sink_for(i) else {
                    return false;
                };
                let mut ops = vec![go(&sink), Op::Wash];
                ops.extend(self.home_trip(&id));
                self.set_plan(i, "tidy", "motive.finish", ops)
            }
            _ => {
                let ops = self.home_trip(&id);
                self.set_plan(i, "tidy", "motive.finish", ops)
            }
        }
    }
    fn home_trip(&self, item: &str) -> Vec<Op> {
        let home = self
            .item(item)
            .map(|k| self.st.items[k].home.clone())
            .unwrap_or_default();
        if self.usable_surface(&home) {
            vec![
                go(&home),
                Op::Put {
                    target: Target::Home,
                    leave: false,
                },
            ]
        } else {
            vec![Op::Put {
                target: Target::Near,
                leave: false,
            }]
        }
    }

    // ── sleep ──
    fn pick_bed(&self, i: usize) -> Option<String> {
        let mut best: Option<(bool, f64, &String)> = None;
        for (id, e) in &self.geo.surfaces {
            if e.kind != "bunk" || !self.cx.open(e.room) {
                continue;
            }
            let used = self
                .st
                .people
                .iter()
                .enumerate()
                .filter(|(j, p)| *j != i && p.seat.as_deref() == Some(id.as_str()))
                .count();
            if used >= e.capacity {
                continue;
            }
            let key = (e.capacity > 1, self.person_dist(i, id));
            if best.is_none_or(|b| key < (b.0, b.1)) {
                best = Some((key.0, key.1, id));
            }
        }
        best.map(|b| b.2.clone())
    }
    fn plan_sleep(&mut self, i: usize, nap: bool) -> bool {
        let Some(bed) = self.pick_bed(i) else {
            return false;
        };
        let hold = self.st.people[i].holding.is_some();
        let jitter = (self.st.rnd() - 0.5) * 120.0;
        let secs = if nap {
            1200.0 + jitter
        } else {
            let wake = wake_hour(&self.st.people[i].traits);
            let left = (wake - ship_hour(self.now)).rem_euclid(24.0) * HOUR;
            (left + jitter).max(60.0)
        };
        let mut ops = vec![];
        if hold {
            ops.push(Op::Put {
                target: Target::Near,
                leave: false,
            });
        }
        ops.push(go(&bed));
        ops.push(use_op(UseKind::Sleep, secs, None, None, Some(&bed), None));
        self.st.people[i].seat = Some(bed);
        self.set_plan(
            i,
            "sleep",
            if nap { "motive.tired" } else { "motive.night" },
            ops,
        )
    }

    // ── seating ──
    fn free_seat_at(&self, i: usize, surface: &str) -> Option<String> {
        self.geo
            .surfaces
            .get(surface)?
            .seats
            .iter()
            .find(|s| !self.seat_taken(i, s))
            .cloned()
    }
    /// A seat to use something at. `serve` means an item will be put down on that surface, so it needs a free slot.
    fn choose_seat(&self, i: usize, serve: bool) -> Option<(String, Option<String>)> {
        let t = &self.st.people[i].traits;
        let quiet = self.habit(i, "quiet-corner");
        let mut best: Option<(f64, String, String)> = None;
        for (id, e) in &self.geo.surfaces {
            if !self.cx.open(e.room)
                || !matches!(e.kind.as_str(), "table" | "desk")
                || id.contains("-desk-") && e.seats.is_empty()
            {
                continue;
            }
            let Some(seat) = self.free_seat_at(i, id) else {
                continue;
            };
            if serve && self.free_slot(id).is_none() {
                continue;
            }
            let d = self.person_dist(i, id);
            let mut score = if quiet { -d } else { d };
            if t.sociability >= 4 && self.st.social.as_ref().is_some_and(|s| s.surface == *id) {
                score -= 20.0;
            }
            if !quiet && t.sociability < 4 && e.kind == "desk" {
                score -= 3.0;
            }
            if best.as_ref().is_none_or(|b| score < b.0) {
                best = Some((score, id.clone(), seat));
            }
        }
        if let Some((_, id, seat)) = best {
            return Some((id, Some(seat)));
        }
        self.nearest_surface(i, |id, e| {
            matches!(e.kind.as_str(), "table" | "desk" | "counter" | "shelf")
                && (!serve || self.free_slot(id).is_some())
        })
        .map(|s| (s, None))
    }

    // ── eat / drink / read ──
    fn plan_eat(&mut self, i: usize) -> bool {
        self.build_eat(i, None)
    }
    fn build_eat(&mut self, i: usize, held: Option<String>) -> bool {
        let dish = match &held {
            Some(h) => self.item(h),
            None => self
                .nearest_item(i, |it| {
                    matches!(it.kind.as_str(), "plate" | "bowl") && it.state == "clean"
                })
                .or_else(|| {
                    self.nearest_item(i, |it| {
                        matches!(it.kind.as_str(), "plate" | "bowl") && it.state == "dirty"
                    })
                }),
        };
        let Some(k) = dish else { return false };
        let Some((table, seat)) = self.choose_seat(i, true) else {
            return false;
        };
        let id = self.st.items[k].id.clone();
        let dirty = self.st.items[k].state == "dirty";
        let mut ops = vec![];
        if held.is_none() {
            let Some(from) = self.surface_of(k) else {
                return false;
            };
            ops.push(go(&from));
            ops.push(Op::Pick { item: id.clone() });
        }
        if dirty {
            let Some(sink) = self.sink_for(i) else {
                return false;
            };
            ops.push(go(&sink));
            ops.push(Op::Wash);
        }
        ops.push(go(&table));
        ops.push(Op::Put {
            target: Target::Surface { id: table.clone() },
            leave: false,
        });
        ops.push(use_op(
            UseKind::Eat,
            MEAL,
            Some(&id),
            seat.as_deref(),
            Some(&table),
            None,
        ));
        self.add_cleanup(i, &id, &mut ops);
        self.reserve(i, k);
        self.st.people[i].seat = seat;
        self.set_plan(
            i,
            "eat",
            if self.st.people[i].needs.nourishment < 55.0 {
                "motive.hungry"
            } else {
                "motive.meal"
            },
            ops,
        )
    }
    fn add_cleanup(&mut self, i: usize, item: &str, ops: &mut Vec<Op>) {
        let tidy = self.st.people[i].traits.tidiness;
        let clean = tidy >= 4 || (tidy == 3 && self.st.rnd() < 0.5);
        let Some(sink) = self.sink_for(i) else { return };
        if clean {
            ops.push(Op::Pick {
                item: item.to_owned(),
            });
            ops.push(go(&sink));
            ops.push(Op::Wash);
            ops.extend(self.home_trip(item));
        }
    }
    fn effective_drink(&mut self, i: usize) -> String {
        let want = self.st.people[i].traits.drink.clone();
        let g = &self.st.goods;
        if (want == "tea" && g.tea == 0) || (want == "cocoa" && g.cocoa == 0) {
            return "water".into();
        }
        want
    }
    fn plan_drink(&mut self, i: usize) -> bool {
        self.build_drink(i, None)
    }
    fn build_drink(&mut self, i: usize, held: Option<String>) -> bool {
        let me = self.st.people[i].id.clone();
        let patience = self.st.people[i].traits.patience as f64;
        // Vessel.
        let mut vessel = held.as_deref().and_then(|h| self.item(h));
        if vessel.is_none()
            && self.habit(i, "own-mug")
            && let Some(m) = self
                .st
                .items
                .iter()
                .position(|it| it.kind == "mug" && it.owner.as_deref() == Some(me.as_str()))
        {
            let it = &self.st.items[m];
            let free = matches!(&it.at, Place::Surface { .. })
                && it.reserved.as_ref().is_none_or(|r| *r == me);
            if free {
                vessel = Some(m);
            } else if self.st.people[i].waited < patience * 30.0 {
                // Somebody else has it: wait, then fall back to a shared mug.
                self.st.people[i].waited += WAIT;
                self.st.people[i].resume = String::new();
                return self.set_plan(i, "wait", "motive.mug_busy", vec![Op::Wait { secs: WAIT }]);
            }
        }
        let flask = vessel.is_none() && self.effective_drink(i) == "water" && self.st.rnd() < 0.5;
        if vessel.is_none() && flask {
            vessel = self.nearest_item(i, |it| it.kind == "flask" && it.state == "full");
        }
        if vessel.is_none() {
            vessel = self
                .nearest_item(i, |it| {
                    it.kind == "mug" && it.owner.is_none() && it.state == "clean"
                })
                .or_else(|| {
                    self.nearest_item(i, |it| {
                        it.kind == "mug" && it.owner.is_none() && it.state == "dirty"
                    })
                });
        }
        if vessel.is_none() {
            // Nothing of the shared kind is left: borrow a clean mug somebody keeps for themselves.
            vessel = self.nearest_item(i, |it| {
                it.kind == "mug"
                    && it.owner.as_ref().is_some_and(|o| *o != me)
                    && it.state == "clean"
            });
        }
        let Some(k) = vessel else { return false };
        let drink = self.effective_drink(i);
        let id = self.st.items[k].id.clone();
        let kind = self.st.items[k].kind.clone();
        let state = self.st.items[k].state.clone();
        let Some((table, seat)) = self.choose_seat(i, kind == "mug") else {
            return false;
        };
        let mut ops = vec![];
        if held.is_none() {
            let Some(from) = self.surface_of(k) else {
                return false;
            };
            ops.push(go(&from));
            ops.push(Op::Pick { item: id.clone() });
        }
        if state == "dirty" {
            let Some(sink) = self.sink_for(i) else {
                return false;
            };
            ops.push(go(&sink));
            ops.push(Op::Wash);
        }
        if kind == "mug" && state != "full" {
            let station = if drink == "water" {
                self.sink_for(i)
            } else {
                // The kettle may live in a locker; the heat is wherever the stove of its room is.
                let kettle = self.nearest_item(i, |it| it.kind == "kettle");
                let room = kettle
                    .and_then(|kk| self.surface_of(kk))
                    .and_then(|s| self.geo.surfaces.get(&s).map(|e| e.room));
                room.and_then(|r| self.nearest_surface(i, |_, e| e.kind == "stove" && e.room == r))
                    .or_else(|| self.sink_for(i))
            };
            let Some(station) = station else { return false };
            ops.push(go(&station));
            ops.push(Op::Fill { surface: station });
        }
        ops.push(go(&table));
        if kind == "mug" {
            ops.push(Op::Put {
                target: Target::Surface { id: table.clone() },
                leave: false,
            });
            ops.push(use_op(
                UseKind::Drink,
                SIP,
                Some(&id),
                seat.as_deref(),
                Some(&table),
                None,
            ));
            self.add_cleanup(i, &id, &mut ops);
        } else {
            // A flask stays in hand while drinking, then is refilled and returned by the tidy.
            ops.push(use_op(
                UseKind::Drink,
                SIP,
                Some(&id),
                seat.as_deref(),
                Some(&table),
                None,
            ));
            if self.st.people[i].traits.tidiness >= 3
                && let Some(sink) = self.sink_for(i)
            {
                ops.push(go(&sink));
                ops.push(Op::Fill { surface: sink });
                ops.extend(self.home_trip(&id));
            }
            ops.push(Op::Put {
                target: Target::Near,
                leave: true,
            });
        }
        self.reserve(i, k);
        self.st.people[i].seat = seat;
        let motive = if self.habit(i, "early-tea") && self.now - self.st.people[i].woke_at < 1800.0
        {
            "motive.morning"
        } else {
            "motive.thirsty"
        };
        self.set_plan(i, "drink", motive, ops)
    }
    fn plan_read(&mut self, i: usize) -> bool {
        let Some(k) = self.nearest_item(i, |it| {
            matches!(it.kind.as_str(), "book" | "tablet") && it.state == "clean"
        }) else {
            return false;
        };
        let Some((table, seat)) = self.choose_seat(i, false) else {
            return false;
        };
        let Some(from) = self.surface_of(k) else {
            return false;
        };
        let id = self.st.items[k].id.clone();
        let secs = 400.0;
        let mut ops = vec![
            go(&from),
            Op::Pick { item: id.clone() },
            go(&table),
            use_op(
                UseKind::Read,
                secs,
                Some(&id),
                seat.as_deref(),
                Some(&table),
                None,
            ),
        ];
        if self.st.people[i].traits.tidiness >= 3 {
            ops.extend(self.home_trip(&id));
        } else {
            ops.push(Op::Put {
                target: Target::Surface { id: table },
                leave: true,
            });
        }
        self.reserve(i, k);
        self.st.people[i].seat = seat;
        self.set_plan(i, "read", "motive.read", ops)
    }

    // ── tidy ──
    fn tidy_target(&self, i: usize) -> Option<usize> {
        let me = &self.st.people[i];
        let others = self.habit(i, "tidies-others") || me.traits.tidiness >= 4;
        self.nearest_item(i, |it| {
            let out = match &it.at {
                Place::Surface { surface, .. } => *surface != it.home,
                _ => false,
            };
            out && it.state != "in-use"
                && !matches!(it.kind.as_str(), "kettle" | "blanket" | "toolkit")
                && (it.owner.is_none() || it.owner.as_deref() == Some(me.id.as_str()) || others)
        })
    }
    fn plan_tidy(&mut self, i: usize) -> bool {
        let Some(k) = self.tidy_target(i) else {
            return false;
        };
        let Some(from) = self.surface_of(k) else {
            return false;
        };
        let id = self.st.items[k].id.clone();
        let mut ops = vec![go(&from), Op::Pick { item: id.clone() }];
        if self.st.items[k].state == "dirty" {
            let Some(sink) = self.sink_for(i) else {
                return false;
            };
            ops.push(go(&sink));
            ops.push(Op::Wash);
        }
        ops.extend(self.home_trip(&id));
        self.reserve(i, k);
        self.set_plan(i, "tidy", "motive.tidy", ops)
    }

    // ── chat / rest / walk ──
    fn meeting_place(&self, i: usize) -> Option<String> {
        if let Some(s) = &self.st.social
            && self.usable_surface(&s.surface)
        {
            return Some(s.surface.clone());
        }
        self.nearest_surface(i, |_, e| e.kind == "table" && e.seats.len() >= 2)
            .or_else(|| self.nearest_surface(i, |_, e| matches!(e.kind.as_str(), "table" | "desk")))
    }
    fn plan_chat(&mut self, i: usize) -> bool {
        let me = self.st.people[i].id.clone();
        let mut partner: Option<(f64, usize)> = None;
        for (j, q) in self.st.people.iter().enumerate() {
            if j == i
                || q.hold
                || q.absent_since.is_some()
                || q.invite.is_some()
                || self.cx.working.contains(&q.id)
                || matches!(
                    q.activity.as_str(),
                    "sleep" | "work" | "hold" | "rearrange" | "chat"
                )
            {
                continue;
            }
            let p = &self.st.people[i];
            let d = dist(self.cat, p.room, p.pos, q.room, q.pos);
            if partner.is_none_or(|b| d < b.0) {
                partner = Some((d, j));
            }
        }
        let Some((_, j)) = partner else { return false };
        let Some(place) = self.meeting_place(i) else {
            return false;
        };
        let other = self.st.people[j].id.clone();
        let seat = self.free_seat_at(i, &place);
        let ops = vec![
            go(&place),
            use_op(
                UseKind::Chat,
                70.0,
                None,
                seat.as_deref(),
                Some(&place),
                Some(&other),
            ),
        ];
        self.st.people[j].invite = Some(Invite {
            from: me,
            surface: place,
            at: self.now,
        });
        self.st.people[i].seat = seat;
        self.set_plan(i, "chat", "motive.lonely", ops)
    }
    fn plan_rest(&mut self, i: usize) -> bool {
        let Some((surface, seat)) = self.choose_seat(i, false) else {
            return false;
        };
        let r = self.st.rnd();
        let ops = vec![
            go(&surface),
            use_op(
                UseKind::Rest,
                100.0 + 100.0 * r,
                None,
                seat.as_deref(),
                Some(&surface),
                None,
            ),
        ];
        self.st.people[i].seat = seat;
        self.set_plan(i, "rest", "motive.rest", ops)
    }
    fn plan_walk(&mut self, i: usize) -> bool {
        let room = self.st.people[i].room;
        let mut rooms: Vec<u8> = self
            .geo
            .surfaces
            .values()
            .filter(|e| e.room != room && self.cx.open(e.room))
            .map(|e| e.room)
            .collect();
        rooms.sort_unstable();
        rooms.dedup();
        if rooms.is_empty() {
            return false;
        }
        let target = rooms[self.st.pick(rooms.len())];
        let Some(surface) = self
            .geo
            .surfaces
            .iter()
            .find(|(_, e)| {
                e.room == target && matches!(e.kind.as_str(), "table" | "desk" | "shelf")
            })
            .map(|(id, _)| id.clone())
        else {
            return false;
        };
        let ops = vec![
            go(&surface),
            use_op(UseKind::Walk, 40.0, None, None, Some(&surface), None),
        ];
        self.set_plan(i, "walk", "motive.walk", ops)
    }
}

// ───────────────────────────── snapshot ─────────────────────────────

#[derive(Serialize)]
pub struct LifeStep {
    pub kind: &'static str,
    pub room: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seat: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
    pub since: f64,
    pub until: f64,
}
#[derive(Serialize)]
pub struct LifeRelation {
    pub with: String,
    pub affinity: i64,
    pub helped: u32,
}
#[derive(Serialize)]
pub struct LifePerson {
    pub id: String,
    pub name: String,
    pub traits: Traits,
    pub needs: Needs,
    pub room: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holding: Option<String>,
    pub activity: String,
    pub motive: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<LifeStep>,
    pub relations: Vec<LifeRelation>,
    pub biography: biography::Biography,
    pub progress: progression::PersonProgress,
}
#[derive(Serialize)]
pub struct LifeSurface {
    pub id: String,
    pub room: u8,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub furniture: Option<u32>,
    pub slots: Vec<[f64; 3]>,
    pub approach: [f64; 2],
    pub seats: Vec<String>,
}
#[derive(Serialize)]
pub struct LifeItem {
    pub id: String,
    pub kind: String,
    pub home: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub state: String,
    pub at: Place,
}
#[derive(Serialize)]
pub struct Snapshot {
    pub revision: u64,
    pub seconds: f64,
    pub paused: bool,
    pub initiative: bool,
    pub people: Vec<LifePerson>,
    pub items: Vec<LifeItem>,
    pub surfaces: Vec<LifeSurface>,
    pub goods: Goods,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub social: Option<Social>,
    pub events: Vec<Event>,
    pub initiatives: Vec<Initiative>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alarm: Option<LifeAlarm>,
}
#[derive(Serialize)]
pub struct LifeAlarm {
    pub id: u64,
    pub rooms: Vec<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safe: Option<u8>,
    pub reason: String,
    pub by: String,
}

fn step_kind(op: &Op) -> &'static str {
    match op {
        Op::Go { .. } => "go",
        Op::Pick { .. } => "pick",
        Op::Put { .. } => "put",
        Op::Fill { .. } => "fill",
        Op::Wash => "wash",
        Op::Use { .. } | Op::Work => "use",
        Op::Wait { .. } => "wait",
        Op::Move { .. } => "move-furniture",
        Op::Give { .. } => "give",
    }
}

/// Client view. Needs are projected to `seconds` so the numbers are current between steps.
pub fn snapshot(st: &State, cx: &Context, paused: bool) -> Snapshot {
    let people = st
        .people
        .iter()
        .map(|p| {
            let mut needs = p.needs.clone();
            let h = (st.t - p.needs_t).max(0.0) / HOUR;
            let (e, n, s, c) = match p.activity.as_str() {
                "sleep" => (12.0, -3.0, -0.5, 6.0),
                "rest" => (-1.5, -7.0, -2.5, 8.0),
                "chat" => (-3.0, -7.0, 8.0, 1.0),
                _ => (-3.2, -7.0, -3.0, -1.0),
            };
            needs.energy = (needs.energy + e * h).clamp(0.0, 100.0);
            needs.nourishment = (needs.nourishment + n * h).clamp(0.0, 100.0);
            needs.social = (needs.social + s * h).clamp(0.0, 100.0);
            needs.comfort = (needs.comfort + c * h).clamp(0.0, 100.0);
            LifePerson {
                id: p.id.clone(),
                name: p.name.clone(),
                traits: p.traits.clone(),
                needs,
                room: p.room,
                holding: p.holding.clone(),
                activity: p.activity.clone(),
                motive: p.motive.clone(),
                step: p.step.as_ref().map(|s| LifeStep {
                    kind: step_kind(&s.op),
                    room: s.room,
                    surface: s.surface.clone(),
                    seat: s.seat.clone(),
                    item: s.item.clone(),
                    with: match &s.op {
                        Op::Give { to } => Some(to.clone()),
                        Op::Use { with: Some(w), .. } if w != "basic" => Some(w.clone()),
                        _ => None,
                    },
                    since: s.since,
                    until: s.until,
                }),
                relations: relations_of(st, &p.id),
                biography: p.biography.clone(),
                progress: p.progress.clone(),
            }
        })
        .collect();
    let surfaces = cx
        .catalog
        .surfaces
        .iter()
        .filter(|s| cx.usable(s.room) && s.present(&cx.modules))
        .map(|s| {
            // Source-frame positions without the current layout: the client carries the surface with its furniture.
            LifeSurface {
                id: s.id.clone(),
                room: s.room,
                kind: s.kind.clone(),
                furniture: s.furniture,
                slots: s.slots.clone(),
                approach: s.approach,
                seats: s.seats.clone(),
            }
        })
        .collect();
    Snapshot {
        revision: st.revision,
        seconds: st.t,
        paused,
        initiative: st.initiative,
        people,
        items: st
            .items
            .iter()
            .map(|i| LifeItem {
                id: i.id.clone(),
                kind: i.kind.clone(),
                home: i.home.clone(),
                owner: i.owner.clone(),
                state: i.state.clone(),
                at: i.at.clone(),
            })
            .collect(),
        surfaces,
        goods: st.goods.clone(),
        social: st.social.clone(),
        events: st.events.clone(),
        initiatives: st.initiatives.clone(),
        alarm: st.alarm.as_ref().map(|a| LifeAlarm {
            id: a.id,
            rooms: a.rooms.iter().copied().collect(),
            safe: a.safe,
            reason: a.reason.clone(),
            by: a.by.clone(),
        }),
    }
}

/// One compact, purely descriptive line about each person in English, Russian and Portuguese
/// (what work agents may read about their colleagues): traits, routine, drink, habits, close ties.
pub fn character_lines(st: &State) -> Vec<(String, [String; 3])> {
    lines(st, false)
}

/// The same characters as a way of speaking, for the model; the card keeps `character_lines`.
pub fn voice_lines(st: &State) -> Vec<(String, [String; 3])> {
    lines(st, true)
}

fn lines(st: &State, spoken: bool) -> Vec<(String, [String; 3])> {
    // The traits as a way of speaking, low to high: a number cannot be heard in an answer.
    const TALK: [[&str; 3]; 3] = [
        [
            "speaks briefly and a bit dryly, without small talk or jokes",
            "говорит коротко и суховато, без вступлений, болтовни и шуток",
            "fala pouco e um tanto seco, sem conversa fiada nem piadas",
        ],
        [
            "speaks evenly and friendly, with a joke now and then",
            "говорит ровно и по-свойски, изредка шутит",
            "fala com calma e de modo amigável, às vezes brinca",
        ],
        [
            "speaks openly and lively, likes a joke",
            "говорит открыто и живо, любит пошутить",
            "fala de modo aberto e animado, gosta de brincar",
        ],
    ];
    const PACE: [[&str; 3]; 3] = [
        [
            "goes straight to the conclusion and does not like dragging",
            "сразу выдаёт вывод и не любит тянуть",
            "vai direto à conclusão e não gosta de enrolar",
        ],
        [""; 3],
        [
            "is in no hurry and explains calmly",
            "не торопит и объясняет спокойно",
            "não tem pressa e explica com calma",
        ],
    ];
    const DETAIL: [[&str; 3]; 3] = [
        [
            "speaks of the gist, roughly, without small details",
            "говорит о сути, примерно, без мелких подробностей",
            "fala do essencial, por alto, sem miudezas",
        ],
        [""; 3],
        [
            "likes exact numbers, dates and order",
            "любит точные цифры, сроки и порядок",
            "gosta de números e prazos exatos, e de ordem",
        ],
    ];
    let band = |v: u8| match v {
        0..=2 => 0,
        3 => 1,
        _ => 2,
    };
    const CHRONO: [(&str, [&str; 3]); 3] = [
        ("early", ["early riser", "жаворонок", "madrugador"]),
        (
            "even",
            ["keeps regular hours", "ровный режим", "rotina regular"],
        ),
        ("late", ["night owl", "сова", "noturno"]),
    ];
    const DRINK: [(&str, [&str; 3]); 3] = [
        ("tea", ["tea", "чай", "chá"]),
        ("cocoa", ["cocoa", "какао", "cacau"]),
        ("water", ["water", "воду", "água"]),
    ];
    const HABIT: [(&str, [&str; 3]); 7] = [
        ("own-mug", ["own mug", "своя кружка", "caneca própria"]),
        (
            "reads-at-table",
            ["reads at the table", "читает за столом", "lê à mesa"],
        ),
        (
            "tidies-others",
            [
                "tidies up after others",
                "убирает за другими",
                "arruma depois dos outros",
            ],
        ),
        (
            "walks-after-meals",
            [
                "walks after meals",
                "гуляет после еды",
                "caminha depois de comer",
            ],
        ),
        (
            "quiet-corner",
            [
                "prefers a quiet corner",
                "любит тихий угол",
                "prefere um canto quieto",
            ],
        ),
        ("early-tea", ["morning tea", "утренний чай", "chá da manhã"]),
        (
            "night-snack",
            ["night snacks", "ночные перекусы", "lanches noturnos"],
        ),
    ];
    let word = |table: &[(&str, [&str; 3])], key: &str, l: usize| {
        table
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, w)| w[l])
            .unwrap_or(key)
            .to_owned()
    };
    st.people
        .iter()
        .map(|p| {
            let t = &p.traits;
            let name_of = |id: &str| {
                st.people
                    .iter()
                    .find(|q| q.id == id)
                    .map(|q| q.name.clone())
                    .unwrap_or_else(|| id.to_owned())
            };
            let mut close: Vec<(i64, String)> = vec![];
            let mut tense: Vec<(i64, String)> = vec![];
            for r in relations_of(st, &p.id) {
                let key = pair_key(&p.id, &r.with);
                if st.friends.contains(&key) {
                    close.push((-r.affinity, name_of(&r.with)));
                } else if r.affinity <= -30 {
                    tense.push((r.affinity, name_of(&r.with)));
                }
            }
            close.sort();
            tense.sort();
            let names = |v: &[(i64, String)]| {
                v.iter()
                    .take(2)
                    .map(|x| x.1.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let line = |l: usize| {
                let mut s = if spoken {
                    [
                        TALK[band(t.sociability)][l],
                        PACE[band(t.patience)][l],
                        DETAIL[band(t.tidiness)][l],
                    ]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("; ")
                } else {
                    let (pa, ti, so) = match l {
                        0 => ("Patience", "tidiness", "sociability"),
                        1 => ("Терпение", "аккуратность", "общительность"),
                        _ => ("Paciência", "organização", "sociabilidade"),
                    };
                    let mut s = format!(
                        "{pa} {}/5, {ti} {}/5, {so} {}/5; {}; ",
                        t.patience,
                        t.tidiness,
                        t.sociability,
                        word(&CHRONO, &t.chronotype, l)
                    );
                    s += &match l {
                        0 => format!("drinks {}", word(&DRINK, &t.drink, l)),
                        1 => format!("пьёт {}", word(&DRINK, &t.drink, l)),
                        _ => format!("bebe {}", word(&DRINK, &t.drink, l)),
                    };
                    if !t.habits.is_empty() {
                        let habits = t
                            .habits
                            .iter()
                            .map(|h| word(&HABIT, h, l))
                            .collect::<Vec<_>>()
                            .join(", ");
                        s += &match l {
                            0 => format!("; habits: {habits}"),
                            1 => format!("; привычки: {habits}"),
                            _ => format!("; hábitos: {habits}"),
                        };
                    }
                    s
                };
                if !close.is_empty() {
                    s += &match l {
                        0 => format!("; close to {}", names(&close)),
                        1 => format!("; дружит с {}", names(&close)),
                        _ => format!("; próximo de {}", names(&close)),
                    };
                }
                if !tense.is_empty() {
                    s += &match l {
                        0 => format!("; strained with {}", names(&tense)),
                        1 => format!("; в напряжении с {}", names(&tense)),
                        _ => format!("; em tensão com {}", names(&tense)),
                    };
                }
                s += &match spoken {
                    true => biography::voice_suffix(&p.biography, l),
                    false => biography::character_suffix(&p.biography, l),
                };
                s
            };
            (p.id.clone(), [line(0), line(1), line(2)])
        })
        .collect()
}

/// The strongest relations of one person (at most five), as they see them.
fn relations_of(st: &State, id: &str) -> Vec<LifeRelation> {
    let mut all: Vec<LifeRelation> = st
        .relations
        .iter()
        .filter_map(|(key, v)| {
            let (a, b) = key.split_once('|')?;
            let with = if a == id {
                b
            } else if b == id {
                a
            } else {
                return None;
            };
            let affinity = v.round() as i64;
            (affinity != 0).then(|| LifeRelation {
                with: with.to_owned(),
                affinity,
                helped: st.helped.get(key).copied().unwrap_or(0),
            })
        })
        .collect();
    all.sort_by(|x, y| {
        y.affinity
            .abs()
            .cmp(&x.affinity.abs())
            .then(x.with.cmp(&y.with))
    });
    all.truncate(5);
    all
}

#[cfg(test)]
#[path = "../tests/model_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/profile_tests.rs"]
mod profile_tests;
