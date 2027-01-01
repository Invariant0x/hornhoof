import itemCatalog from "../../contract/items.json";
import keel from "../../contract/keel.json";
import { tr } from "./labels";
import type { Ship } from "./order";

export { itemCatalog };
export type ItemKind = keyof typeof itemCatalog;
export type Item = Readonly<{ id: number; kind: ItemKind; room: number; x: number; y: number; turn: number }>;
export type ItemRoom = Readonly<{
  id: number; x: number; y: number; w: number; d: number; turn?: number; closed?: readonly number[];
}>;

const names = { cup: "Чашка", locker: "Шкаф", bed: "Кровать", table: "Стол", seat: "Кресло", cryo: "Криокапсула" };
export const itemName = (kind: ItemKind) => tr(names[kind]);

// All poses use the installed plan's axes, including in rooms that were turned at the hatch.
function half(item: Item) {
  const { w, d } = itemCatalog[item.kind];
  return item.turn % 2 ? [d / 2, w / 2] as const : [w / 2, d / 2] as const;
}

const epsilon = 1e-7;
function on(table: Item, cup: Item) {
  if (table.kind !== "table" || cup.kind !== "cup" || table.room !== cup.room) return false;
  const [w, d] = half(table);
  const [u, v] = half(cup);
  return Math.abs(table.x - cup.x) + u <= w + epsilon && Math.abs(table.y - cup.y) + v <= d + epsilon;
}

function floorIssue(room: ItemRoom, item: Item) {
  const [w, d] = half(item);
  const x = item.x - room.x, y = item.y - room.y;
  const dx = room.w / 2 - w, dy = room.d / 2 - d;
  // Distances are in plan directions (+x, +y, -x, -y). Sealed walls use local indices.
  const gaps = [dx - x, dy - y, dx + x, dy + y];
  if (Math.min(...gaps) < keel.wallTrim - epsilon) return tr("Предмет выступает за стену.");
  const blocked = gaps.some((gap, direction) => {
    const wall = (direction + 4 - (room.turn ?? 0)) % 4;
    const across = direction % 2 ? Math.abs(x) - w : Math.abs(y) - d;
    return !room.closed?.includes(wall) && gap < keel.doorDepth - epsilon && across < keel.doorHalf - epsilon;
  });
  if (blocked) return tr("Оставьте проход к шлюзу.");
}

function overlaps(a: Item, b: Item) {
  if (a.id === b.id || a.room !== b.room || (a.kind === "cup") !== (b.kind === "cup")) return false;
  const [w, d] = half(a);
  const [u, v] = half(b);
  return Math.abs(a.x - b.x) < w + u - epsilon && Math.abs(a.y - b.y) < d + v - epsilon;
}

function validPose(owned: readonly Item[], item: Item) {
  const original = owned[item.id - 1];
  return Number.isInteger(item.id) && (original ? original.kind === item.kind : item.id === owned.length + 1) &&
    Object.hasOwn(itemCatalog, item.kind) && Number.isFinite(item.x) && Number.isFinite(item.y) &&
    Number.isInteger(item.turn) && item.turn >= 0 && item.turn <= 3;
}

export function itemIssue(owned: readonly Item[], item: Item, rooms: readonly ItemRoom[]): string | undefined {
  const room = rooms.find((r) => r.id === item.room);
  if (!room || room.id < 2 || room.id > 26) return tr("Выберите построенный отсек.");
  if (!validPose(owned, item)) return tr("Проверьте положение предмета.");
  if (item.kind === "cup" && !owned.some((table) => on(table, item))) return tr("Поставьте чашку на стол.");
  if (owned.some((other) => overlaps(item, other))) return tr("Здесь уже стоит другой предмет.");
  return item.kind === "cup" ? undefined : floorIssue(room, item);
}

function carry(cup: Item, from: Item, to: Item): Item {
  let x = cup.x - from.x;
  let y = cup.y - from.y;
  const turn = (to.turn - from.turn + 4) % 4;
  for (let n = 0; n < turn; n++) [x, y] = [-y, x];
  return { ...cup, room: to.room, x: to.x + x, y: to.y + y, turn: (cup.turn + turn) % 4 };
}

export function placeItem(ship: Ship, item: Item, rooms: readonly ItemRoom[]): Ship {
  const owned = ship.items ?? [];
  if (ship.job || !ship.ids.includes(item.room) || itemIssue(owned, item, rooms)) return ship;
  const original = owned[item.id - 1];
  if (!original) {
    const price = itemCatalog[item.kind].price;
    if (!Number.isFinite(ship.credits) || ship.credits < price) return ship;
    return { ...ship, credits: ship.credits - price, items: [...owned, item] };
  }
  const items = owned.map((other) => {
    if (other.id === item.id) return item;
    return on(original, other) ? carry(other, original, item) : other;
  });
  return { ...ship, items };
}

function firstCup(owned: readonly Item[], room: number, tryAt: (x: number, y: number) => Item | undefined) {
  for (const table of owned) {
    if (table.kind !== "table" || table.room !== room) continue;
    const [w, d] = half(table);
    const centre = tryAt(table.x, table.y);
    if (centre) return centre;
    for (let y = -d + 0.05; y <= d; y += 0.15) {
      for (let x = -w + 0.05; x <= w; x += 0.15) {
        const cup = tryAt(table.x + x, table.y + y);
        if (cup) return cup;
      }
    }
  }
}

/** Find an initial position. The hand may then move it anywhere within the room. */
export function firstItem(owned: readonly Item[], kind: ItemKind, room: ItemRoom, id = owned.length + 1): Item | undefined {
  const original = owned[id - 1];
  if (original?.room === room.id) return original;
  const attempt = (x: number, y: number, turn = 0) => {
    const item = { id, kind, room: room.id, x, y, turn };
    return itemIssue(owned, item, [room]) ? undefined : item;
  };
  if (kind === "cup") return firstCup(owned, room.id, attempt);
  for (const turn of [0, 1]) {
    const { w, d } = itemCatalog[kind];
    const dx = (room.w - (turn ? d : w)) / 2 - keel.wallTrim;
    const dy = (room.d - (turn ? w : d)) / 2 - keel.wallTrim;
    for (let y = -dy; y <= dy + epsilon; y += 0.25) {
      for (let x = -dx; x <= dx + epsilon; x += 0.25) {
        const item = attempt(room.x + x, room.y + y, turn);
        if (item) return item;
      }
    }
  }
  return undefined;
}
