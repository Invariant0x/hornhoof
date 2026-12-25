//! A compartment as somebody standing in it knows it: its pieces by name, the floor left free and what is in the way
//! of a move. Read from the same layout and sizes the rule checks.

use super::{
    CELL_PITCH, DOOR_CLEARANCE, GATE_MESS_HALL, Layout, Placement, ROOM_MESS_HALL, WORLD,
    boxes_overlap, deck_variant, footprint,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The smallest free rectangle worth naming, in cells of the deck grid.
const SPOT: usize = 6;

/// A ship of the pilot's cabin alone is drawn as one whole: its furniture is part of it and does not move.
pub(in super::super) fn fixed(built: &BTreeSet<u8>) -> bool {
    built.len() == 1
}

/// Every piece aboard where it stands now, with whether the captain put it there.
fn standing(layout: &Value, built: &BTreeSet<u8>) -> Vec<(usize, Placement, bool)> {
    let items = serde_json::from_value::<Layout>(layout.clone())
        .map(|l| l.items)
        .unwrap_or_default();
    WORLD
        .furnishings
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            !fixed(built)
                && built.contains(&f.room)
                && !(f.gate == GATE_MESS_HALL && built.contains(&ROOM_MESS_HALL))
        })
        .filter_map(|(index, f)| {
            let moved = items.iter().find(|p| p.code == f.code);
            let pose = moved.cloned().unwrap_or(Placement {
                code: f.code,
                room: f.room,
                x: f.pivot[0],
                y: f.pivot[1],
                turn: 0,
                hidden: false,
                by: None,
            });
            let captain = moved.is_some_and(|p| p.by.is_none());
            (!pose.hidden).then_some((index, pose, captain))
        })
        .collect()
}

fn taken(index: usize, pose: &Placement) -> [f64; 4] {
    footprint(&WORLD.furnishings[index], pose.x, pose.y, pose.turn)
}

/// The name of the piece that stands where this one was to go.
pub(in super::super) fn in_the_way(
    layout: &Value,
    built: &BTreeSet<u8>,
    code: u16,
    room: u8,
    (x, y, turn): (f64, f64, u8),
) -> Option<String> {
    let piece = &WORLD.furnishings[*WORLD.by_code.get(&code)?];
    let wanted = footprint(piece, x, y, turn);
    standing(layout, built)
        .into_iter()
        .find(|(index, pose, _)| {
            pose.code != code && pose.room == room && boxes_overlap(wanted, taken(*index, pose))
        })
        .map(|(index, _, _)| name(&WORLD.furnishings[index].key))
}

/// What people aboard call a piece: the catalogue names it only by its code name, such as `desk-02-1`.
fn name(key: &str) -> String {
    match key.split('-').collect::<Vec<_>>()[..] {
        ["pilot", what] => format!("pilot's {what}"),
        ["berth", "table"] => "table by the berths".into(),
        ["desk", room, n] => format!("desk {n} of compartment {}", room.trim_start_matches('0')),
        _ => key.replace('-', " "),
    }
}

/// The pieces and the free floor of a built compartment.
pub(in super::super) fn pieces(layout: &Value, built: &BTreeSet<u8>, id: u8) -> Option<Value> {
    let room = WORLD.rooms.get(&id).filter(|_| built.contains(&id))?;
    let here: Vec<_> = standing(layout, built)
        .into_iter()
        .filter(|(_, pose, _)| pose.room == id)
        .collect();
    let pieces: Vec<Value> = here
        .iter()
        .map(|(index, pose, captain)| {
            let [x0, y0, x1, y1] = taken(*index, pose);
            json!({
                "code": pose.code, "name": name(&WORLD.furnishings[*index].key), "x": pose.x, "y": pose.y,
                "turn": pose.turn, "size": [cm(x1 - x0), cm(y1 - y0)], "captain": captain
            })
        })
        .collect();
    let boxes: Vec<[f64; 4]> = here.iter().map(|(i, pose, _)| taken(*i, pose)).collect();
    let deck = WORLD
        .decks
        .get(&format!("{id}.{}", deck_variant(id, built)))?;
    let (hw, hh) = ((deck.w as f64 - 1.0) / 2.0, (deck.h as f64 - 1.0) / 2.0);
    let east = |i: usize| room.x + (i as f64 - hw) * CELL_PITCH;
    let north = |j: usize| room.y - (j as f64 - hh) * CELL_PITCH;
    let mut open: Vec<bool> = (0..deck.w * deck.h)
        .map(|cell| {
            let (i, j) = (cell % deck.w, cell / deck.w);
            let (x, y) = (east(i), north(j));
            deck.is_open(i, j)
                && (x - room.x).abs() <= room.w / 2.0
                && (y - room.y).abs() <= room.d / 2.0
                && !room
                    .ports
                    .iter()
                    .any(|[px, py]| (x - px).hypot(y - py) < DOOR_CLEARANCE + CELL_PITCH)
                && !boxes.iter().any(|b| {
                    x >= b[0] - CELL_PITCH
                        && x <= b[2] + CELL_PITCH
                        && y >= b[1] - CELL_PITCH
                        && y <= b[3] + CELL_PITCH
                })
        })
        .collect();
    let mut free = vec![];
    while let Some((i0, j0, i1, j1)) = largest(&open, deck.w) {
        for j in j0..=j1 {
            open[j * deck.w + i0..=j * deck.w + i1].fill(false);
        }
        free.push(json!([
            cm(east(i0)),
            cm(north(j1)),
            cm(east(i1)),
            cm(north(j0))
        ]));
    }
    Some(json!({
        "room": id,
        "floor": [cm(room.x - room.w / 2.0), cm(room.y - room.d / 2.0), cm(room.x + room.w / 2.0), cm(room.y + room.d / 2.0)],
        "pieces": pieces,
        "free": free
    }))
}

fn cm(metres: f64) -> f64 {
    (metres * 100.0).round() / 100.0
}

/// The largest rectangle of open cells, no side shorter than [`SPOT`]: a histogram of open cells above each row.
fn largest(open: &[bool], w: usize) -> Option<(usize, usize, usize, usize)> {
    let mut height = vec![0usize; w];
    let mut best = None;
    let mut area = 0;
    for (j, row) in open.chunks(w).enumerate() {
        for (i, free) in row.iter().enumerate() {
            height[i] = if *free { height[i] + 1 } else { 0 };
        }
        for i0 in 0..w {
            let mut low = usize::MAX;
            for (i1, &up) in height.iter().enumerate().skip(i0) {
                low = low.min(up);
                let wide = i1 - i0 + 1;
                if low >= SPOT && wide >= SPOT && wide * low > area {
                    area = wide * low;
                    best = Some((i0, j + 1 - low, i1, j));
                }
            }
        }
    }
    best
}

#[cfg(test)]
#[path = "../tests/floor_tests.rs"]
mod tests;
