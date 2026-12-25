use app_core::access::Principal;
use app_platform::documents::{self, Change};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::LazyLock,
};

pub(super) const CELL_PITCH: f64 = 0.1;
pub(super) const DOOR_CLEARANCE: f64 = 0.8;
const EPS: f64 = 1e-4;
const GRID_EPS: f64 = 1e-6;
const GATE_MESS_HALL: u16 = 140;
const ROOM_GALLEY: u8 = 11;
const ROOM_MESS_HALL: u8 = 12;

#[path = "floor.rs"]
pub(super) mod floor;

const ERR_OWNER: &str = "Only the project owner can change the arrangement.";
const ERR_FORMAT: &str = "The arrangement is written wrongly.";
const ERR_ROOM: &str = "The compartment is unknown or not built.";
const ERR_ITEM: &str = "The item is unknown, repeated or unavailable.";
const ERR_GATED: &str = "This item is replaced by an installed compartment.";
const ERR_BOUNDS: &str = "The item goes beyond the compartment or stands on an obstacle.";
const ERR_DOOR: &str = "The item blocks the way at a door.";
const ERR_CREW_CAPTAIN: &str = "The crew cannot change furniture the captain placed.";
const ERR_CREW_BY: &str = "A crew record must be signed by the one who did it.";
const ERR_CREW_HIDE: &str = "The crew cannot remove furniture from a compartment.";
pub(super) const ERR_COLLISION: &str = "The items overlap each other.";

#[derive(Deserialize)]
struct FurnitureCatalog {
    entries: Vec<Furnishing>,
}

#[derive(Deserialize)]
struct Furnishing {
    code: u16,
    key: String,
    room: u8,
    gate: u16,
    pivot: [f64; 2],
    bounds: [f64; 4],
}

#[derive(Deserialize)]
struct SpaceRoom {
    id: u8,
    x: f64,
    y: f64,
    w: f64,
    d: f64,
    ports: Vec<[f64; 2]>,
}

struct DeckGrid {
    w: usize,
    h: usize,
    open: Vec<bool>,
}

impl DeckGrid {
    fn is_open(&self, i: usize, j: usize) -> bool {
        i < self.w && j < self.h && self.open[j * self.w + i]
    }
}

struct WorldData {
    furnishings: Vec<Furnishing>,
    by_code: HashMap<u16, usize>,
    rooms: HashMap<u8, SpaceRoom>,
    decks: HashMap<String, DeckGrid>,
}

static WORLD: LazyLock<WorldData> = LazyLock::new(|| {
    let catalog: FurnitureCatalog =
        serde_json::from_str(include_str!("../contract/furniture.json"))
            .expect("decor furniture.json");
    let space: Vec<SpaceRoom> =
        serde_json::from_str(include_str!("../contract/space.json")).expect("decor space.json");
    let raw_decks: HashMap<String, (usize, usize, String)> =
        serde_json::from_str(include_str!("../contract/deck.json")).expect("decor deck.json");

    let mut by_code = HashMap::with_capacity(catalog.entries.len());
    for (idx, item) in catalog.entries.iter().enumerate() {
        by_code.insert(item.code, idx);
    }
    let rooms = space.into_iter().map(|r| (r.id, r)).collect();
    let mut decks = HashMap::with_capacity(raw_decks.len());
    for (key, (w, h, b64)) in raw_decks {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("decor deck.json base64");
        let mut open = vec![false; w * h];
        for span in bytes.chunks_exact(3) {
            let row = usize::from(span[0]);
            let start = usize::from(span[1]);
            let end = usize::from(span[2]);
            if row < h {
                let hi = end.min(w);
                for col in start..hi {
                    open[row * w + col] = true;
                }
            }
        }
        decks.insert(key, DeckGrid { w, h, open });
    }
    WorldData {
        furnishings: catalog.entries,
        by_code,
        rooms,
        decks,
    }
});

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Placement {
    code: u16,
    room: u8,
    x: f64,
    y: f64,
    turn: u8,
    #[serde(default, skip_serializing_if = "is_false")]
    hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Layout {
    rooms: Vec<u8>,
    items: Vec<Placement>,
}

pub(super) fn item_count() -> usize {
    WORLD.furnishings.len()
}

fn deck_variant(room_id: u8, rooms: &BTreeSet<u8>) -> u8 {
    let galley = if room_id == 1 && rooms.contains(&ROOM_GALLEY) {
        1
    } else {
        0
    };
    let mess = if (room_id == 1 || room_id == 10) && rooms.contains(&ROOM_MESS_HALL) {
        2
    } else {
        0
    };
    galley + mess
}

fn is_home_pose(item: &Furnishing, p: &Placement) -> bool {
    !p.hidden
        && p.room == item.room
        && p.turn == 0
        && (p.x - item.pivot[0]).abs() <= EPS
        && (p.y - item.pivot[1]).abs() <= EPS
}

fn same_pose(a: &Placement, b: &Placement) -> bool {
    a.code == b.code
        && a.room == b.room
        && a.turn == b.turn
        && a.hidden == b.hidden
        && (a.x - b.x).abs() <= EPS
        && (a.y - b.y).abs() <= EPS
}

fn footprint(item: &Furnishing, x: f64, y: f64, turn: u8) -> [f64; 4] {
    let lx0 = item.bounds[0] - item.pivot[0];
    let ly0 = item.bounds[1] - item.pivot[1];
    let lx1 = item.bounds[2] - item.pivot[0];
    let ly1 = item.bounds[3] - item.pivot[1];
    match turn & 3 {
        0 => [x + lx0, y + ly0, x + lx1, y + ly1],
        1 => [x - ly1, y + lx0, x - ly0, y + lx1],
        2 => [x - lx1, y - ly1, x - lx0, y - ly0],
        _ => [x + ly0, y - lx1, x + ly1, y - lx0],
    }
}

fn boxes_overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[2] - EPS && a[2] > b[0] + EPS && a[1] < b[3] - EPS && a[3] > b[1] + EPS
}

fn check_room_and_deck(
    room: &SpaceRoom,
    rooms: &BTreeSet<u8>,
    box_xy: [f64; 4],
) -> Result<(), &'static str> {
    let [x0, y0, x1, y1] = box_xy;
    let rx0 = room.x - room.w * 0.5;
    let rx1 = room.x + room.w * 0.5;
    let ry0 = room.y - room.d * 0.5;
    let ry1 = room.y + room.d * 0.5;
    if x0 < rx0 - EPS || x1 > rx1 + EPS || y0 < ry0 - EPS || y1 > ry1 + EPS {
        return Err(ERR_BOUNDS);
    }

    for [px, py] in &room.ports {
        let dx = (x0 - *px).max(0.0).max(*px - x1);
        let dy = (y0 - *py).max(0.0).max(*py - y1);
        if dx.hypot(dy) < DOOR_CLEARANCE - EPS {
            return Err(ERR_DOOR);
        }
    }

    let key = format!("{}.{}", room.id, deck_variant(room.id, rooms));
    let deck = WORLD.decks.get(&key).ok_or(ERR_BOUNDS)?;
    let hw = (deck.w as f64 - 1.0) * 0.5;
    let hh = (deck.h as f64 - 1.0) * 0.5;
    let fx0 = (x0 - room.x) / CELL_PITCH + hw;
    let fx1 = (x1 - room.x) / CELL_PITCH + hw;
    let fy0 = (room.y - y1) / CELL_PITCH + hh;
    let fy1 = (room.y - y0) / CELL_PITCH + hh;
    if fx0 < -0.5 - GRID_EPS
        || fx1 > deck.w as f64 - 0.5 + GRID_EPS
        || fy0 < -0.5 - GRID_EPS
        || fy1 > deck.h as f64 - 0.5 + GRID_EPS
    {
        return Err(ERR_BOUNDS);
    }

    let i0 = (fx0 - GRID_EPS).ceil();
    let i1 = (fx1 + GRID_EPS).floor();
    let j0 = (fy0 - GRID_EPS).ceil();
    let j1 = (fy1 + GRID_EPS).floor();
    if i0 < 0.0 || j0 < 0.0 || i0 > i1 || j0 > j1 {
        return Err(ERR_BOUNDS);
    }
    let i0 = i0 as usize;
    let i1 = i1 as usize;
    let j0 = j0 as usize;
    let j1 = j1 as usize;
    if i1 >= deck.w || j1 >= deck.h {
        return Err(ERR_BOUNDS);
    }
    for j in j0..=j1 {
        for i in i0..=i1 {
            if !deck.is_open(i, j) {
                return Err(ERR_BOUNDS);
            }
        }
    }
    Ok(())
}

pub(super) fn save(user: &Principal, old: &Value, value: Value) -> Result<Change, &'static str> {
    let actor = documents::crew_actor(user);
    if !user.owner && actor.is_none() {
        return Err(ERR_OWNER);
    }
    let old_layout: Option<Layout> = serde_json::from_value(old.clone()).ok();
    let next: Layout = serde_json::from_value(value).map_err(|_| ERR_FORMAT)?;
    if next.rooms.is_empty() {
        return Err(ERR_ROOM);
    }

    let mut rooms_set = BTreeSet::new();
    for &id in &next.rooms {
        if !WORLD.rooms.contains_key(&id) || !rooms_set.insert(id) {
            return Err(ERR_ROOM);
        }
    }

    let has_mess_hall = rooms_set.contains(&ROOM_MESS_HALL);
    let mut overrides: BTreeMap<u16, Placement> = BTreeMap::new();

    for item in next.items {
        if !item.x.is_finite() || !item.y.is_finite() || item.turn > 3 {
            return Err(ERR_FORMAT);
        }
        let Some(&idx) = WORLD.by_code.get(&item.code) else {
            return Err(ERR_ITEM);
        };
        let furn = &WORLD.furnishings[idx];
        if !rooms_set.contains(&furn.room) {
            return Err(ERR_ITEM);
        }
        if !rooms_set.contains(&item.room) {
            return Err(ERR_ROOM);
        }
        if overrides.contains_key(&item.code) {
            return Err(ERR_ITEM);
        }
        if furn.gate == GATE_MESS_HALL && has_mess_hall {
            if !item.hidden {
                return Err(ERR_GATED);
            }
            // Dormant legacy hidden override keeps source geometry until reset.
            overrides.insert(
                item.code,
                Placement {
                    code: furn.code,
                    room: furn.room,
                    x: furn.pivot[0],
                    y: furn.pivot[1],
                    turn: 0,
                    hidden: true,
                    by: None,
                },
            );
            continue;
        }
        if item.hidden {
            overrides.insert(
                item.code,
                Placement {
                    code: furn.code,
                    room: furn.room,
                    x: furn.pivot[0],
                    y: furn.pivot[1],
                    turn: 0,
                    hidden: true,
                    by: None,
                },
            );
            continue;
        }
        if !is_home_pose(furn, &item) {
            let room = WORLD.rooms.get(&item.room).ok_or(ERR_ROOM)?;
            let box_xy = footprint(furn, item.x, item.y, item.turn);
            check_room_and_deck(room, &rooms_set, box_xy)?;
            overrides.insert(item.code, item);
        }
    }

    let mut active_by_room: HashMap<u8, Vec<[f64; 4]>> = HashMap::new();
    for furn in &WORLD.furnishings {
        if !rooms_set.contains(&furn.room) {
            continue;
        }
        if furn.gate == GATE_MESS_HALL && has_mess_hall {
            continue;
        }
        match overrides.get(&furn.code) {
            Some(ov) if ov.hidden => continue,
            Some(ov) => {
                let box_xy = footprint(furn, ov.x, ov.y, ov.turn);
                active_by_room.entry(ov.room).or_default().push(box_xy);
            }
            None => {
                let box_xy = footprint(furn, furn.pivot[0], furn.pivot[1], 0);
                active_by_room.entry(furn.room).or_default().push(box_xy);
            }
        }
    }

    for boxes in active_by_room.values() {
        for i in 0..boxes.len() {
            for j in (i + 1)..boxes.len() {
                if boxes_overlap(boxes[i], boxes[j]) {
                    return Err(ERR_COLLISION);
                }
            }
        }
    }

    let old_items: HashMap<u16, &Placement> = old_layout
        .iter()
        .flat_map(|l| l.items.iter())
        .map(|p| (p.code, p))
        .collect();
    if let Some(member) = actor.filter(|_| !user.owner) {
        // The set of built compartments is checked by `documents::apply` through
        // `expected_modules`; a missing old value means every group is at home.
        let codes: BTreeSet<u16> = old_items.keys().chain(overrides.keys()).copied().collect();
        for code in codes {
            let before = old_items.get(&code).copied();
            let after = overrides.get(&code);
            if before == after {
                continue;
            }
            if before.is_some_and(|p| p.by.is_none()) {
                return Err(ERR_CREW_CAPTAIN);
            }
            if let Some(p) = after {
                if p.hidden {
                    return Err(ERR_CREW_HIDE);
                }
                if p.by.as_deref() != Some(member) {
                    return Err(ERR_CREW_BY);
                }
            }
        }
    } else {
        // The captain owns every record they touched: an unchanged pose keeps
        // the crew signature, a changed one becomes the captain's.
        for (code, p) in overrides.iter_mut() {
            p.by = old_items
                .get(code)
                .filter(|before| same_pose(before, p))
                .and_then(|before| before.by.clone());
        }
    }

    let canonical = Layout {
        rooms: rooms_set.iter().copied().collect(),
        items: overrides.into_values().collect(),
    };
    let mut change = Change::set(serde_json::to_value(canonical).map_err(|_| ERR_FORMAT)?);
    change.expected_modules = Some(rooms_set);
    Ok(change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn user(owner: bool) -> Principal {
        Principal {
            id: "captain".into(),
            name: "Captain".into(),
            email: "".into(),
            owner,
        }
    }

    #[test]
    fn owner_can_move_rotate_transfer_and_strip_home_pose() {
        let valid_move = json!({
            "rooms": [1, 2],
            "items": [
                { "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1 },
                { "code": 7, "room": 1, "x": 2.8, "y": -2.8, "turn": 2 },
                { "code": 2, "room": 1, "x": 4.747, "y": -2.505, "turn": 0 }
            ]
        });
        assert!(save(&user(false), &Value::Null, valid_move.clone()).is_err());

        let change = save(&user(true), &Value::Null, valid_move).unwrap();
        assert_eq!(change.expected_modules, Some(BTreeSet::from([1, 2])));
        let saved: Layout = serde_json::from_value(change.value).unwrap();
        assert_eq!(saved.rooms, vec![1, 2]);
        // code 2 was at home pose so stripped from overrides
        assert_eq!(saved.items.len(), 2);
        assert_eq!(saved.items[0].code, 1);
        assert_eq!(saved.items[0].turn, 1);
        assert_eq!(saved.items[1].code, 7);
        assert_eq!(saved.items[1].room, 1);
    }

    #[test]
    fn rejects_unknown_unpurchased_duplicate_and_malformed_inputs() {
        let cases = [
            json!({ "rooms": [], "items": [] }),
            json!({ "rooms": [1, 1], "items": [] }),
            json!({ "rooms": [1, 99], "items": [] }),
            json!({ "rooms": [1], "items": [{ "code": 99, "room": 1, "x": 1.0, "y": -2.2, "turn": 0 }] }),
            // unpurchased source room (code 7 belongs to room 2)
            json!({ "rooms": [1], "items": [{ "code": 7, "room": 1, "x": 1.0, "y": -2.2, "turn": 0 }] }),
            // unpurchased destination room
            json!({ "rooms": [1], "items": [{ "code": 1, "room": 2, "x": 4.2, "y": -8.0, "turn": 0 }] }),
            // duplicate item code
            json!({ "rooms": [1], "items": [
                { "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 0 },
                { "code": 1, "room": 1, "x": 2.0, "y": -2.2, "turn": 0 }
            ] }),
            // invalid turn
            json!({ "rooms": [1], "items": [{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 4 }] }),
            // malformed unknown field
            json!({ "rooms": [1], "items": [{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 0, "extra": 1 }] }),
            // malformed coordinate type
            json!({ "rooms": [1], "items": [{ "code": 1, "room": 1, "x": "NaN", "y": -2.2, "turn": 0 }] }),
        ];
        for (idx, payload) in cases.into_iter().enumerate() {
            assert!(
                save(&user(true), &Value::Null, payload).is_err(),
                "case {idx} should fail"
            );
        }
    }

    #[test]
    fn rejects_wall_obstacle_door_clearance_and_item_collisions() {
        // Outside room / static wall
        assert_eq!(
            save(
                &user(true),
                &Value::Null,
                json!({ "rooms": [1], "items": [{ "code": 1, "room": 1, "x": 10.0, "y": -2.2, "turn": 0 }] })
            )
            .err(),
            Some(ERR_BOUNDS)
        );
        // Too close to room 1 left door [-1.741, -0.551]
        assert_eq!(
            save(
                &user(true),
                &Value::Null,
                json!({ "rooms": [1], "items": [{ "code": 1, "room": 1, "x": -1.0, "y": -0.7, "turn": 0 }] })
            )
            .err(),
            Some(ERR_DOOR)
        );
        // Two moved items colliding in open area of room 1
        assert_eq!(
            save(
                &user(true),
                &Value::Null,
                json!({ "rooms": [1], "items": [
                    { "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 0 },
                    { "code": 2, "room": 1, "x": 1.2, "y": -2.2, "turn": 0 }
                ] })
            )
            .err(),
            Some(ERR_COLLISION)
        );
    }

    #[test]
    fn hidden_storage_and_gate_140_dormant_overrides_work_as_specified() {
        // Storing item keeps source geometry even if payload passes different coords
        let stored = save(
            &user(true),
            &Value::Null,
            json!({ "rooms": [1, 2], "items": [
                { "code": 1, "room": 2, "x": 4.0, "y": -8.0, "turn": 2, "hidden": true }
            ] }),
        )
        .unwrap();
        let saved: Layout = serde_json::from_value(stored.value).unwrap();
        assert_eq!(
            saved.items[0],
            Placement {
                code: 1,
                room: 1,
                x: 7.109,
                y: -2.298,
                turn: 0,
                hidden: true,
                by: None
            }
        );

        // When room 12 is installed, placing gate=140 item actively is rejected
        assert_eq!(
            save(
                &user(true),
                &Value::Null,
                json!({ "rooms": [1, 12], "items": [
                    { "code": 2, "room": 1, "x": 1.0, "y": -2.2, "turn": 0 }
                ] })
            )
            .err(),
            Some(ERR_GATED)
        );

        // Legacy hidden gate=140 override remains dormant and valid until reset
        let dormant = save(
            &user(true),
            &Value::Null,
            json!({ "rooms": [1, 12], "items": [
                { "code": 2, "room": 1, "x": 4.747, "y": -2.505, "turn": 0, "hidden": true }
            ] }),
        )
        .unwrap();
        let dormant_layout: Layout = serde_json::from_value(dormant.value).unwrap();
        assert_eq!(dormant_layout.items.len(), 1);
        assert!(dormant_layout.items[0].hidden);

        // Reset clears all overrides cleanly
        let reset = save(
            &user(true),
            &Value::Null,
            json!({ "rooms": [1, 12], "items": [] }),
        )
        .unwrap();
        let reset_layout: Layout = serde_json::from_value(reset.value).unwrap();
        assert!(reset_layout.items.is_empty());
    }

    fn crew(id: &str) -> Principal {
        documents::crew_principal(id, "Crew")
    }

    fn layout(items: Value) -> Value {
        json!({ "rooms": [1, 2], "items": items })
    }

    fn saved(change: Change) -> Layout {
        serde_json::from_value(change.value).unwrap()
    }

    #[test]
    fn crew_moves_home_group_with_own_signature() {
        let next =
            layout(json!([{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1, "by": "mia" }]));
        let out = saved(save(&crew("mia"), &layout(json!([])), next).unwrap());
        assert_eq!(out.items.len(), 1);
        assert_eq!(out.items[0].by.as_deref(), Some("mia"));
    }

    #[test]
    fn crew_cannot_touch_captain_records_or_forge_signatures() {
        let old = layout(json!([{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1 }]));
        // moving a captain's group
        let moved =
            layout(json!([{ "code": 1, "room": 1, "x": 1.2, "y": -2.2, "turn": 1, "by": "mia" }]));
        assert_eq!(
            save(&crew("mia"), &old, moved).err(),
            Some(ERR_CREW_CAPTAIN)
        );
        // deleting a captain's group
        assert_eq!(
            save(&crew("mia"), &old, layout(json!([]))).err(),
            Some(ERR_CREW_CAPTAIN)
        );
        // leaving the captain's record unchanged is fine
        assert!(save(&crew("mia"), &old, old.clone()).is_ok());
        // forged or missing signature on a new record
        let forged = layout(
            json!([{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1 }, { "code": 7, "room": 1, "x": 2.8, "y": -2.8, "turn": 2, "by": "ben" }]),
        );
        assert_eq!(save(&crew("mia"), &old, forged).err(), Some(ERR_CREW_BY));
        let unsigned = layout(
            json!([{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1 },
            { "code": 7, "room": 1, "x": 2.8, "y": -2.8, "turn": 2 }]),
        );
        assert_eq!(save(&crew("mia"), &old, unsigned).err(), Some(ERR_CREW_BY));
        // claiming the captain's record by adding a signature
        let claimed =
            layout(json!([{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1, "by": "mia" }]));
        assert_eq!(
            save(&crew("mia"), &old, claimed).err(),
            Some(ERR_CREW_CAPTAIN)
        );
    }

    #[test]
    fn crew_keeps_geometry_rules_and_cannot_hide_or_change_rooms() {
        let empty = layout(json!([]));
        let wall =
            layout(json!([{ "code": 1, "room": 1, "x": 10.0, "y": -2.2, "turn": 0, "by": "mia" }]));
        assert_eq!(save(&crew("mia"), &empty, wall).err(), Some(ERR_BOUNDS));
        let door =
            layout(json!([{ "code": 1, "room": 1, "x": -1.0, "y": -0.7, "turn": 0, "by": "mia" }]));
        assert_eq!(save(&crew("mia"), &empty, door).err(), Some(ERR_DOOR));
        let crash = layout(json!([
            { "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 0, "by": "mia" },
            { "code": 2, "room": 1, "x": 1.2, "y": -2.2, "turn": 0, "by": "mia" }
        ]));
        assert_eq!(save(&crew("mia"), &empty, crash).err(), Some(ERR_COLLISION));
        let hide = layout(
            json!([{ "code": 1, "room": 1, "x": 7.109, "y": -2.298, "turn": 0, "hidden": true, "by": "mia" }]),
        );
        assert_eq!(save(&crew("mia"), &empty, hide).err(), Some(ERR_CREW_HIDE));
    }

    #[test]
    fn crew_can_return_its_own_group_home_and_stranger_is_refused() {
        let old =
            layout(json!([{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1, "by": "mia" }]));
        let out = saved(save(&crew("ben"), &old, old.clone()).unwrap());
        assert_eq!(out.items[0].by.as_deref(), Some("mia"));
        assert!(
            save(&crew("mia"), &old, layout(json!([]))).unwrap().value["items"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(save(&user(false), &old, old.clone()).err(), Some(ERR_OWNER));
    }

    #[test]
    fn owner_keeps_unchanged_signature_and_takes_over_changed_groups() {
        let old = layout(json!([
            { "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1, "by": "mia" },
            { "code": 7, "room": 1, "x": 2.8, "y": -2.8, "turn": 2, "by": "mia" }
        ]));
        let same = save(&user(true), &old, old.clone()).unwrap();
        let out = saved(same);
        assert!(out.items.iter().all(|p| p.by.as_deref() == Some("mia")));
        // unchanged pose sent without signature still keeps it
        let bare = layout(json!([
            { "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1 },
            { "code": 7, "room": 1, "x": 3.0, "y": -2.8, "turn": 2, "by": "mia" }
        ]));
        let out = saved(save(&user(true), &old, bare).unwrap());
        assert_eq!(out.items[0].by.as_deref(), Some("mia"));
        assert_eq!(out.items[1].by, None);
        // reset clears everything
        let out = saved(save(&user(true), &old, layout(json!([]))).unwrap());
        assert!(out.items.is_empty());
    }

    #[test]
    fn crew_moves_home_group_without_or_with_stale_old_rooms() {
        let next =
            layout(json!([{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1, "by": "mia" }]));
        // Clean install: no decor record yet, every group is at home.
        let change = save(&crew("mia"), &Value::Null, next.clone()).unwrap();
        assert_eq!(change.expected_modules, Some(BTreeSet::from([1, 2])));
        assert_eq!(saved(change).items[0].by.as_deref(), Some("mia"));
        // A compartment was built after the captain's last save.
        let stale = json!({ "rooms": [1], "items": [] });
        let change = save(&crew("mia"), &stale, next).unwrap();
        // The shipyard check (`apply`) rejects a room set that differs from what is built.
        assert_eq!(change.expected_modules, Some(BTreeSet::from([1, 2])));
        // Captain's records stay protected even without a matching old room set.
        let captain = json!({ "rooms": [1], "items": [{ "code": 1, "room": 1, "x": 1.0, "y": -2.2, "turn": 1 }] });
        let moved =
            layout(json!([{ "code": 1, "room": 1, "x": 1.2, "y": -2.2, "turn": 1, "by": "mia" }]));
        assert_eq!(
            save(&crew("mia"), &captain, moved).err(),
            Some(ERR_CREW_CAPTAIN)
        );
    }
}
