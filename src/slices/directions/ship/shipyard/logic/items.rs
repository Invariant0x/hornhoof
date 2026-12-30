//! Paid objects on a fitted floor. The initial placement and a later move go through the same
//! checks; the ledger is only charged when a single new ID is appended.
use super::{INVALID, ItemRoom, Ship};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::LazyLock};

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Item {
    pub(in super::super) id: u32,
    kind: String,
    pub(in super::super) room: u8,
    x: f64,
    y: f64,
    turn: u8,
}

#[derive(Serialize, Deserialize)]
struct Size {
    w: f64,
    d: f64,
    price: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Floor {
    wall_trim: f64,
    door_half: f64,
    door_depth: f64,
}

const EPS: f64 = 1e-7;
const MISPLACED: &str = "Check the furniture placement and leave the hatches clear.";
static CATALOG: LazyLock<HashMap<String, Size>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../contract/items.json")).expect("item catalog")
});
static FLOOR: LazyLock<Floor> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../contract/keel.json")).expect("floor limits")
});

impl ItemRoom<'_> {
    fn clear(&self, item: &Item, [w, d]: [f64; 2]) -> bool {
        let x = item.x - self.center[0];
        let y = item.y - self.center[1];
        let dx = self.size[0] / 2. - w;
        let dy = self.size[1] / 2. - d;
        // Inspect both sides of each axis, even when an object spans two opposing approaches.
        let gaps = [dx - x, dy - y, dx + x, dy + y];
        let across = [y.abs() - d, x.abs() - w];
        gaps.into_iter().enumerate().all(|(direction, gap)| {
            let wall = (direction as u8 + 4 - self.turn) % 4;
            gap >= FLOOR.wall_trim - EPS
                && (self.closed.contains(&wall)
                    || gap >= FLOOR.door_depth - EPS
                    || across[direction % 2] >= FLOOR.door_half - EPS)
        })
    }
}

impl Item {
    fn size(&self) -> Result<&'static Size, &'static str> {
        CATALOG.get(&self.kind).ok_or(INVALID)
    }

    fn half(&self) -> Result<[f64; 2], &'static str> {
        let size = self.size()?;
        Ok(if self.turn % 2 == 1 {
            [size.d / 2., size.w / 2.]
        } else {
            [size.w / 2., size.d / 2.]
        })
    }

    fn on(&self, table: &Self) -> Result<bool, &'static str> {
        if self.kind != "cup" || table.kind != "table" || self.room != table.room {
            return Ok(false);
        }
        let [w, d] = table.half()?;
        let [u, v] = self.half()?;
        Ok((self.x - table.x).abs() + u <= w + EPS && (self.y - table.y).abs() + v <= d + EPS)
    }

    fn carried(&self, from: &Self, to: &Self) -> Self {
        let mut cup = self.clone();
        let turn = (to.turn + 4 - from.turn) % 4;
        let mut x = cup.x - from.x;
        let mut y = cup.y - from.y;
        for _ in 0..turn {
            (x, y) = (-y, x);
        }
        cup.x = to.x + x;
        cup.y = to.y + y;
        cup.room = to.room;
        cup.turn = (cup.turn + turn) % 4;
        cup
    }

    fn matches(&self, pose: &Self) -> bool {
        self.id == pose.id
            && self.kind == pose.kind
            && self.room == pose.room
            && self.turn == pose.turn
            && (self.x - pose.x).abs() <= EPS
            && (self.y - pose.y).abs() <= EPS
    }

    fn fits(&self, room: ItemRoom<'_>, objects: &[Self]) -> Result<(), &'static str> {
        let [w, d] = self.half()?;
        let mut supported = self.kind != "cup";
        for other in objects {
            if self.id == other.id || self.room != other.room {
                continue;
            }
            if (self.kind == "cup") != (other.kind == "cup") {
                supported |= self.on(other)?;
                continue;
            }
            let [u, v] = other.half()?;
            if (self.x - other.x).abs() < w + u - EPS && (self.y - other.y).abs() < d + v - EPS {
                return Err(MISPLACED);
            }
        }
        if !supported || (self.kind != "cup" && !room.clear(self, [w, d])) {
            return Err(MISPLACED);
        }
        Ok(())
    }
}

impl Ship {
    pub(in super::super) fn stock(&self, materials: u32, rooms: Vec<Value>) -> Value {
        json!({
            "materials":materials,"building":self.job.is_some(),"nextId":self.items.len()+1,
            "rooms":rooms,"items":self.items,"catalog":*CATALOG,"rules":*FLOOR
        })
    }

    pub(in super::super) fn check_items<'a>(
        &self,
        floor: impl Fn(u8) -> Option<ItemRoom<'a>>,
    ) -> Result<(), &'static str> {
        for (i, item) in self.items.iter().enumerate() {
            if item.id as usize != i + 1 || item.turn > 3 || !self.ids.contains(&item.room) {
                return Err(INVALID);
            }
            item.fits(floor(item.room).ok_or(MISPLACED)?, &self.items)?;
        }
        Ok(())
    }

    /// Only one object moves in a command, along with any cups on that very table.
    fn placed(&self, item: &Item) -> Result<(Vec<Item>, u32), &'static str> {
        if self.job.is_some() || !self.spine(false) || item.turn > 3 {
            return Err(INVALID);
        }
        let mut contents = self.items.clone();
        let index = (item.id as usize).checked_sub(1).ok_or(INVALID)?;
        if index == contents.len() {
            contents.push(item.clone());
            return Ok((contents, item.size()?.price));
        }
        let original = self.items.get(index).ok_or(INVALID)?;
        if original.kind != item.kind || original.turn > 3 {
            return Err(INVALID);
        }
        for other in &mut contents {
            if other.on(original)? {
                *other = other.carried(original, item);
            }
        }
        contents[index] = item.clone();
        Ok((contents, 0))
    }

    pub(in super::super) fn with_item(
        mut self,
        item: &Item,
        relocate: bool,
    ) -> Result<Option<Value>, &'static str> {
        let (contents, _) = self.placed(item)?;
        if contents == self.items {
            return Ok(None);
        }
        // A competing buyer may just have claimed this id. Never reinterpret
        // the original purchase as a move when the ledger retries the command.
        if relocate != (item.id as usize <= self.items.len()) {
            return Err("The inventory changed. Check available items again.");
        }
        self.items = contents;
        serde_json::to_value(self).map(Some).map_err(|_| INVALID)
    }

    /// The browser sends the resulting record. Replay the proposed change and accept only that result.
    pub(in super::super) fn item_charge(&self, old: &Self) -> Result<u32, &'static str> {
        if self.job.is_some() {
            return Err(INVALID);
        }
        let item = if self.items.len() == old.items.len() + 1 {
            self.items.last()
        } else {
            old.items
                .iter()
                .zip(&self.items)
                .filter(|(a, b)| a != b)
                .map(|(_, b)| b)
                .min_by_key(|b| b.kind == "cup")
        }
        .ok_or(INVALID)?;
        let (contents, price) = old.placed(item)?;
        if contents.len() != self.items.len()
            || !contents.iter().zip(&self.items).all(|(a, b)| a.matches(b))
        {
            return Err(INVALID);
        }
        Ok(price)
    }
}
