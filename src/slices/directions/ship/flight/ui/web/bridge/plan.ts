import { tr } from "./labels";
import type { FurnitureMove } from "@contract";
import source from "../../../../shipyard/contract/plan.json";

// Metres in Blender's XY plane. The renderer owns the conversion to scene coordinates.
export type Point = [x: number, y: number];
export type Room = Readonly<{
  id: number;
  name: string;
  x: number;
  y: number;
  w: number;
  d: number;
  core?: boolean;
  turn?: number;
  closed?: readonly number[];
  source?: { x: number; y: number; w: number; d: number };
}>;
export type Link = Readonly<{
  a: number;
  b: number;
  start: Point;
  end: Point;
  builtIn?: boolean;
  custom?: boolean;
  gap?: number;
  normal?: Point;
  outlet?: string;
  inlet?: string;
}>;
export type Closed = {
  id: number;
  peer: number;
  point: Point;
  side: "west" | "east" | "north" | "south";
  builtIn: boolean;
};
export type Plan = {
  furniture?: readonly FurnitureMove[];
  ids: number[];
  links: Link[];
  closed: Closed[];
  hasGallery: boolean;
  rooms: readonly Room[];
  base: readonly number[];
};

export const rooms: readonly Room[] = source.rooms.map((room) => ({
  ...room,
  get name() {
    return tr(room.name);
  },
}));
export const order: readonly number[] = source.order;
function socket(coords: number[]): Point {
  if (coords.length !== 2 || !coords.every(Number.isFinite)) {
    throw new TypeError(tr("У порта должны быть две координаты"));
  }
  return coords as Point;
}
export const sockets: readonly Link[] = source.links.map(({ start, end, ...link }) => ({
  ...link,
  start: socket(start),
  end: socket(end),
}));
/** The doors of the rooms whose own walls set them: the pilot's cabin and the three built into it. */
export const ownPorts: Readonly<Record<string, readonly { direction: number; point: number[]; peer?: number }[]>> =
  source.ports;
const known = new Set(rooms.map(({ id }) => id));

// The three embedded gallery doors have zero span. Ordinary sockets always face
// east → west or north → south and each pair describes a single shared airlock.
function cap(link: Link, atStart: boolean): Closed {
  const { a, b, start, end, builtIn = false } = link;
  let side: Closed["side"];
  if (builtIn) {
    side = b === 10 ? "west" : b === 13 ? "east" : "north";
  } else if (start[0] < end[0]) {
    side = atStart ? "east" : "west";
  } else {
    side = atStart ? "north" : "south";
  }
  return {
    id: atStart ? a : b,
    peer: atStart ? b : a,
    point: atStart ? start : end,
    side,
    builtIn,
  };
}

export function resolveSelection(ids: readonly number[]): Plan {
  const selected = new Set(ids);
  if (selected.size !== ids.length) throw new RangeError(tr("Отсек выбран дважды"));
  for (const id of selected) {
    if (!known.has(id)) throw new RangeError(tr("Неизвестный отсек ") + id);
  }
  if (!selected.has(1)) throw new RangeError(tr("Нужна пилотная кабина 01"));

  const links: Link[] = [];
  const closed: Closed[] = [];
  for (const link of sockets) {
    const a = selected.has(link.a);
    const b = selected.has(link.b);
    if (a && b) links.push(link);
    else if (a || b) closed.push(cap(link, a));
  }

  // Traversal is undirected. An alternative route is valid even if a room's
  // original neighbour was removed or appears later in the assembly order.
  const reachable = new Set([1]);
  for (const id of reachable) {
    for (const { a, b } of links) {
      if (a === id) reachable.add(b);
      else if (b === id) reachable.add(a);
    }
  }
  if (reachable.size !== selected.size) {
    const isolated = ids.filter((id) => !reachable.has(id));
    throw new RangeError(tr("Нет прохода от пилотной кабины к отсекам ") + isolated.join(", "));
  }

  return {
    rooms,
    base: order.filter((id) => selected.has(id)),
    ids: order.filter((id) => selected.has(id)),
    links,
    closed,
    // Without the gallery its three logical caps are replaced by one hull panel.
    hasGallery: selected.has(13) || selected.has(17) || selected.has(24),
  };
}

export function resolvePlan(count: number): Plan {
  if (!Number.isInteger(count) || count < 1 || count > order.length) {
    throw new RangeError(tr("Ожидается целое число отсеков от 1 до ") + order.length);
  }
  return resolveSelection(order.slice(0, count));
}

/** For each room of the plan, the rooms it is linked to. */
export function neighboursOf(plan: { ids: readonly number[]; links: readonly { a: number; b: number }[] }) {
  // Only paid compartments and the cabin belong to the catalogue.
  const built = new Set(plan.ids);
  const links = plan.links.filter((l) => built.has(l.a) && built.has(l.b));
  return Object.fromEntries(
    plan.ids.map((id) => [id, links.flatMap((l) => (l.a === id ? [l.b] : l.b === id ? [l.a] : []))]),
  );
}
