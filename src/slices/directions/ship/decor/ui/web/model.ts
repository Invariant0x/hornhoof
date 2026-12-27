import type { CrewPlacement, Furnishing, FurnitureLayout, FurniturePlacement } from "@contract";
import deckData from "../../contract/deck.json";
import furnitureData from "../../contract/furniture.json";
import spaceData from "../../contract/space.json";

export const CELL_PITCH = 0.1;
export const DOOR_CLEARANCE = 0.8;
export const EPS = 1e-4;
const GRID_EPS = 1e-6;
const GATE_MESS_HALL = 140;
const ROOM_GALLEY = 11;
const ROOM_MESS_HALL = 12;

export type SpaceRoom = {
  id: number;
  x: number;
  y: number;
  w: number;
  d: number;
  ports: [number, number][];
};

export type DecodedDeck = {
  w: number;
  h: number;
  open: Uint8Array;
};

export type ValidationReason =
  | "ok"
  | "invalid"
  | "unpurchased"
  | "gated"
  | "bounds"
  | "obstacle"
  | "door"
  | "collision";

export const furnishings: Furnishing[] = (furnitureData.entries as unknown as Furnishing[]).map((entry) => ({
  code: entry.code,
  key: entry.key,
  room: entry.room,
  gate: entry.gate,
  pivot: [entry.pivot[0], entry.pivot[1]],
  bounds: [entry.bounds[0], entry.bounds[1], entry.bounds[2], entry.bounds[3]],
  seats: [...entry.seats],
}));

const furnishingByCode = new Map<number, Furnishing>(furnishings.map((item) => [item.code, item]));
const spaceRooms: SpaceRoom[] = (spaceData as unknown as SpaceRoom[]).map((room) => ({
  id: room.id,
  x: room.x,
  y: room.y,
  w: room.w,
  d: room.d,
  ports: room.ports.map(([px, py]) => [px, py]),
}));
const roomById = new Map<number, SpaceRoom>(spaceRooms.map((room) => [room.id, room]));
const rawDecks = deckData as unknown as Record<string, [number, number, string]>;
const deckCache = new Map<string, DecodedDeck>();

export function spaceById(id: number): SpaceRoom | undefined {
  return roomById.get(id);
}

export function furnishingById(code: number): Furnishing | undefined {
  return furnishingByCode.get(code);
}

export function deckVariant(roomId: number, rooms: readonly number[]): number {
  const installed11 = rooms.includes(ROOM_GALLEY);
  const installed12 = rooms.includes(ROOM_MESS_HALL);
  return (roomId === 1 && installed11 ? 1 : 0) + ((roomId === 1 || roomId === 10) && installed12 ? 2 : 0);
}

function decodeBase64(encoded: string): Uint8Array {
  if (typeof atob === "function") {
    const bin = atob(encoded);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }
  const B = (globalThis as { Buffer?: { from: (s: string, enc: string) => Uint8Array } }).Buffer;
  if (B) return new Uint8Array(B.from(encoded, "base64"));
  return new Uint8Array(0);
}

export function decodeDeck(roomId: number, rooms: readonly number[]): DecodedDeck | null {
  const key = `${roomId}.${deckVariant(roomId, rooms)}`;
  const cached = deckCache.get(key);
  if (cached) return cached;
  const entry = rawDecks[key];
  if (!entry) return null;
  const [w, h, b64] = entry;
  const open = new Uint8Array(w * h);
  const bytes = decodeBase64(b64);
  for (let k = 0; k + 2 < bytes.length; k += 3) {
    const row = bytes[k]!;
    const start = bytes[k + 1]!;
    const end = Math.min(w, bytes[k + 2]!);
    if (row < h) {
      const base = row * w;
      for (let col = start; col < end; col++) open[base + col] = 1;
    }
  }
  const decoded: DecodedDeck = { w, h, open };
  deckCache.set(key, decoded);
  return decoded;
}

export function isGated(item: Furnishing, rooms: readonly number[]): boolean {
  return item.gate === GATE_MESS_HALL && rooms.includes(ROOM_MESS_HALL);
}

export function homePlacement(item: Furnishing): FurniturePlacement {
  return { code: item.code, room: item.room, x: item.pivot[0], y: item.pivot[1], turn: 0 };
}

export function storedPlacement(item: Furnishing): FurniturePlacement {
  return { code: item.code, room: item.room, x: item.pivot[0], y: item.pivot[1], turn: 0, hidden: true };
}

export function isHomePose(item: Furnishing, p: FurniturePlacement): boolean {
  return (
    !p.hidden &&
    p.room === item.room &&
    p.turn === 0 &&
    Math.abs(p.x - item.pivot[0]) <= EPS &&
    Math.abs(p.y - item.pivot[1]) <= EPS
  );
}

/** Crew member who placed this item, if it was not the captain. */
export function placedBy(p: FurniturePlacement | undefined | null): string | undefined {
  const by = (p as CrewPlacement | undefined | null)?.by;
  return typeof by === "string" && by ? by : undefined;
}

function samePose(a: FurniturePlacement, b: FurniturePlacement): boolean {
  return (
    a.code === b.code &&
    a.room === b.room &&
    a.turn === b.turn &&
    Boolean(a.hidden) === Boolean(b.hidden) &&
    Math.abs(a.x - b.x) <= EPS &&
    Math.abs(a.y - b.y) <= EPS
  );
}

export function placement(layout: FurnitureLayout | undefined | null, item: Furnishing): FurniturePlacement {
  if (layout && isGated(item, layout.rooms)) {
    return storedPlacement(item);
  }
  const override = layout?.items?.find((entry) => entry.code === item.code);
  if (!override) return homePlacement(item);
  const by = placedBy(override);
  if (override.hidden) return { ...storedPlacement(item), ...(by ? { by } : {}) };
  return {
    code: item.code,
    room: override.room,
    x: override.x,
    y: override.y,
    turn: ((Math.trunc(override.turn) % 4) + 4) % 4,
    ...(by ? { by } : {}),
  };
}

export function footprint(item: Furnishing, x: number, y: number, turn: number): [number, number, number, number] {
  const lx0 = item.bounds[0] - item.pivot[0];
  const ly0 = item.bounds[1] - item.pivot[1];
  const lx1 = item.bounds[2] - item.pivot[0];
  const ly1 = item.bounds[3] - item.pivot[1];
  switch (turn & 3) {
    case 0:
      return [x + lx0, y + ly0, x + lx1, y + ly1];
    case 1:
      return [x - ly1, y + lx0, x - ly0, y + lx1];
    case 2:
      return [x - lx1, y - ly1, x - lx0, y - ly0];
    default:
      return [x + ly0, y - lx1, x + ly1, y - lx0];
  }
}

export function boxesOverlap(
  a: readonly [number, number, number, number],
  b: readonly [number, number, number, number],
): boolean {
  return a[0] < b[2] - EPS && a[2] > b[0] + EPS && a[1] < b[3] - EPS && a[3] > b[1] + EPS;
}

export function snap(value: number): number {
  return Math.round(Math.round(value / CELL_PITCH) * CELL_PITCH * 10000) / 10000;
}

export function roundCoord(value: number): number {
  return Math.round(value * 10000) / 10000;
}

export function sortedUniqueRooms(rooms: readonly number[]): number[] {
  const set = new Set<number>();
  for (const id of rooms) {
    if (Number.isInteger(id) && roomById.has(id)) set.add(id);
  }
  return Array.from(set).sort((a, b) => a - b);
}

export function ownedFurnishings(rooms: readonly number[]): Furnishing[] {
  const set = new Set(rooms);
  return furnishings.filter((item) => set.has(item.room) && !isGated(item, rooms));
}

function checkRoomAndDeck(
  room: SpaceRoom,
  rooms: readonly number[],
  box: readonly [number, number, number, number],
): ValidationReason {
  const [x0, y0, x1, y1] = box;
  const rx0 = room.x - room.w * 0.5;
  const rx1 = room.x + room.w * 0.5;
  const ry0 = room.y - room.d * 0.5;
  const ry1 = room.y + room.d * 0.5;
  if (x0 < rx0 - EPS || x1 > rx1 + EPS || y0 < ry0 - EPS || y1 > ry1 + EPS) {
    return "bounds";
  }

  for (const [px, py] of room.ports) {
    const dx = Math.max(x0 - px, 0, px - x1);
    const dy = Math.max(y0 - py, 0, py - y1);
    if (Math.hypot(dx, dy) < DOOR_CLEARANCE - EPS) {
      return "door";
    }
  }

  const deck = decodeDeck(room.id, rooms);
  if (!deck) return "bounds";
  const hw = (deck.w - 1) * 0.5;
  const hh = (deck.h - 1) * 0.5;
  const fx0 = (x0 - room.x) / CELL_PITCH + hw;
  const fx1 = (x1 - room.x) / CELL_PITCH + hw;
  const fy0 = (room.y - y1) / CELL_PITCH + hh;
  const fy1 = (room.y - y0) / CELL_PITCH + hh;
  if (
    fx0 < -0.5 - GRID_EPS ||
    fx1 > deck.w - 0.5 + GRID_EPS ||
    fy0 < -0.5 - GRID_EPS ||
    fy1 > deck.h - 0.5 + GRID_EPS
  ) {
    return "bounds";
  }

  const i0 = Math.ceil(fx0 - GRID_EPS);
  const i1 = Math.floor(fx1 + GRID_EPS);
  const j0 = Math.ceil(fy0 - GRID_EPS);
  const j1 = Math.floor(fy1 + GRID_EPS);
  if (i0 < 0 || j0 < 0 || i0 > i1 || j0 > j1 || i1 >= deck.w || j1 >= deck.h) {
    return "bounds";
  }
  for (let j = j0; j <= j1; j++) {
    const base = j * deck.w;
    for (let i = i0; i <= i1; i++) {
      if (deck.open[base + i] === 0) return "obstacle";
    }
  }
  return "ok";
}

export function validatePlacement(layout: FurnitureLayout, candidate: FurniturePlacement): ValidationReason {
  if (
    !Number.isFinite(candidate.x) ||
    !Number.isFinite(candidate.y) ||
    !Number.isInteger(candidate.turn) ||
    candidate.turn < 0 ||
    candidate.turn > 3
  ) {
    return "invalid";
  }
  const item = furnishingByCode.get(candidate.code);
  if (!item) return "invalid";
  const rooms = layout.rooms;
  if (!rooms.includes(item.room) || !rooms.includes(candidate.room)) {
    return "unpurchased";
  }
  if (isGated(item, rooms)) {
    return candidate.hidden ? "ok" : "gated";
  }
  if (candidate.hidden) return "ok";

  const box = footprint(item, candidate.x, candidate.y, candidate.turn);
  if (!isHomePose(item, candidate)) {
    const room = roomById.get(candidate.room);
    if (!room) return "invalid";
    const deckStatus = checkRoomAndDeck(room, rooms, box);
    if (deckStatus !== "ok") return deckStatus;
  }

  for (const other of ownedFurnishings(rooms)) {
    if (other.code === item.code) continue;
    const p = placement(layout, other);
    if (p.hidden || p.room !== candidate.room) continue;
    if (boxesOverlap(box, footprint(other, p.x, p.y, p.turn))) {
      return "collision";
    }
  }
  return "ok";
}

export function validateLayout(layout: FurnitureLayout): ValidationReason {
  if (!layout.rooms.length) return "unpurchased";
  const roomSet = new Set<number>();
  for (const id of layout.rooms) {
    if (!Number.isInteger(id) || !roomById.has(id) || roomSet.has(id)) return "invalid";
    roomSet.add(id);
  }
  const seen = new Set<number>();
  const overrides = new Map<number, FurniturePlacement>();
  for (const entry of layout.items) {
    if (
      !Number.isFinite(entry.x) ||
      !Number.isFinite(entry.y) ||
      !Number.isInteger(entry.turn) ||
      entry.turn < 0 ||
      entry.turn > 3
    ) {
      return "invalid";
    }
    const item = furnishingByCode.get(entry.code);
    if (!item || seen.has(entry.code)) return "invalid";
    if (!roomSet.has(item.room) || !roomSet.has(entry.room)) return "unpurchased";
    seen.add(entry.code);
    if (isGated(item, layout.rooms)) {
      if (!entry.hidden) return "gated";
      overrides.set(entry.code, storedPlacement(item));
      continue;
    }
    if (entry.hidden) {
      overrides.set(entry.code, storedPlacement(item));
      continue;
    }
    if (!isHomePose(item, entry)) {
      const room = roomById.get(entry.room);
      if (!room) return "invalid";
      const status = checkRoomAndDeck(room, layout.rooms, footprint(item, entry.x, entry.y, entry.turn));
      if (status !== "ok") return status;
      overrides.set(entry.code, entry);
    }
  }

  const byRoom = new Map<number, [number, number, number, number][]>();
  for (const item of furnishings) {
    if (!roomSet.has(item.room) || isGated(item, layout.rooms)) continue;
    const ov = overrides.get(item.code);
    if (ov?.hidden) continue;
    const active = ov ?? homePlacement(item);
    const list = byRoom.get(active.room) ?? [];
    list.push(footprint(item, active.x, active.y, active.turn));
    byRoom.set(active.room, list);
  }
  for (const boxes of byRoom.values()) {
    for (let i = 0; i < boxes.length; i++) {
      for (let j = i + 1; j < boxes.length; j++) {
        if (boxesOverlap(boxes[i]!, boxes[j]!)) return "collision";
      }
    }
  }
  return "ok";
}

export function canonicalizeLayout(
  roomsInput: readonly number[],
  initial?: FurnitureLayout,
): FurnitureLayout {
  const rooms = sortedUniqueRooms(roomsInput);
  const roomSet = new Set(rooms);
  const map = new Map<number, FurniturePlacement>();
  for (const raw of initial?.items ?? []) {
    const item = furnishingByCode.get(raw.code);
    if (!item || !roomSet.has(item.room) || !roomSet.has(raw.room)) continue;
    if (!Number.isFinite(raw.x) || !Number.isFinite(raw.y)) continue;
    if (!Number.isInteger(raw.turn) || raw.turn < 0 || raw.turn > 3) continue;
    const by = placedBy(raw);
    const signed = by ? { by } : {};
    if (isGated(item, rooms)) {
      if (raw.hidden) map.set(item.code, { ...storedPlacement(item), ...signed });
      continue;
    }
    if (raw.hidden) {
      map.set(item.code, { ...storedPlacement(item), ...signed });
      continue;
    }
    const clean: FurniturePlacement = {
      code: item.code,
      room: raw.room,
      x: roundCoord(raw.x),
      y: roundCoord(raw.y),
      turn: raw.turn,
      ...signed,
    };
    if (!isHomePose(item, clean)) map.set(item.code, clean);
  }
  const items = Array.from(map.values()).sort((a, b) => a.code - b.code);
  return { rooms, items };
}

function replaceOverride(layout: FurnitureLayout, nextItem: FurniturePlacement | null, code: number): FurnitureLayout {
  const items = layout.items.filter((entry) => entry.code !== code);
  if (nextItem) items.push(nextItem);
  items.sort((a, b) => a.code - b.code);
  return { rooms: [...layout.rooms], items };
}

export function applyPlacement(
  layout: FurnitureLayout,
  candidate: FurniturePlacement,
): { layout: FurnitureLayout; reason: ValidationReason } {
  const item = furnishingByCode.get(candidate.code);
  if (!item) return { layout, reason: "invalid" };
  const clean: FurniturePlacement = candidate.hidden
    ? storedPlacement(item)
    : {
        code: item.code,
        room: candidate.room,
        x: roundCoord(candidate.x),
        y: roundCoord(candidate.y),
        turn: ((Math.trunc(candidate.turn) % 4) + 4) % 4,
      };
  const reason = validatePlacement(layout, clean);
  if (reason !== "ok") return { layout, reason };
  // A pose edited by the captain stops being the crew's; an untouched one stays signed.
  const previous = layout.items.find((entry) => entry.code === item.code);
  const by = placedBy(previous);
  if (by && previous && samePose(previous, clean)) (clean as CrewPlacement).by = by;
  if (!clean.hidden && isHomePose(item, clean)) {
    return { layout: replaceOverride(layout, null, item.code), reason: "ok" };
  }
  return { layout: replaceOverride(layout, clean, item.code), reason: "ok" };
}

export function storeItem(layout: FurnitureLayout, code: number): FurnitureLayout {
  const item = furnishingByCode.get(code);
  if (!item || !layout.rooms.includes(item.room) || isGated(item, layout.rooms)) return layout;
  return replaceOverride(layout, storedPlacement(item), code);
}

export function findValidSpot(
  layout: FurnitureLayout,
  item: Furnishing,
  targetRoomId: number,
  preferredTurn = 0,
): FurniturePlacement | null {
  if (!layout.rooms.includes(targetRoomId) || !layout.rooms.includes(item.room) || isGated(item, layout.rooms)) {
    return null;
  }
  const room = roomById.get(targetRoomId);
  if (!room) return null;

  const baseTurn = ((preferredTurn % 4) + 4) % 4;
  if (targetRoomId === item.room && baseTurn === 0) {
    const home = homePlacement(item);
    if (validatePlacement(layout, home) === "ok") return home;
  }

  const deck = decodeDeck(targetRoomId, layout.rooms);
  if (!deck) return null;

  const turns = [baseTurn, (baseTurn + 1) & 3, (baseTurn + 2) & 3, (baseTurn + 3) & 3];
  const hw = (deck.w - 1) * 0.5;
  const hh = (deck.h - 1) * 0.5;
  const doorComfort = DOOR_CLEARANCE + 0.6;

  for (const turn of turns) {
    let best: FurniturePlacement | null = null;
    let bestScore = Infinity;
    for (let j = 0; j < deck.h; j++) {
      const cy = roundCoord(room.y - (j - hh) * CELL_PITCH);
      const rowBase = j * deck.w;
      for (let i = 0; i < deck.w; i++) {
        if (deck.open[rowBase + i] === 0) continue;
        const cx = roundCoord(room.x + (i - hw) * CELL_PITCH);
        const centerDist = (cx - room.x) ** 2 + (cy - room.y) ** 2;
        if (centerDist >= bestScore) continue;
        const box = footprint(item, cx, cy, turn);
        let doorPenalty = 0;
        for (const [px, py] of room.ports) {
          const dx = Math.max(box[0] - px, 0, px - box[2]);
          const dy = Math.max(box[1] - py, 0, py - box[3]);
          const d = Math.hypot(dx, dy);
          if (d < doorComfort) {
            const gap = doorComfort - d;
            doorPenalty += (gap * 6) ** 2;
          }
        }
        const score = centerDist + doorPenalty;
        if (score >= bestScore) continue;
        const candidate: FurniturePlacement = { code: item.code, room: targetRoomId, x: cx, y: cy, turn };
        if (validatePlacement(layout, candidate) === "ok") {
          best = candidate;
          bestScore = score;
        }
      }
    }
    if (best) return best;
  }
  return null;
}

export function nudgeItem(
  layout: FurnitureLayout,
  code: number,
  dx: number,
  dy: number,
): { layout: FurnitureLayout; reason: ValidationReason } {
  const item = furnishingByCode.get(code);
  if (!item) return { layout, reason: "invalid" };
  const current = placement(layout, item);
  if (current.hidden) return { layout, reason: "invalid" };
  return applyPlacement(layout, {
    ...current,
    x: roundCoord(current.x + dx),
    y: roundCoord(current.y + dy),
  });
}

export function rotateItem(
  layout: FurnitureLayout,
  code: number,
  delta = 1,
): { layout: FurnitureLayout; reason: ValidationReason } {
  const item = furnishingByCode.get(code);
  if (!item) return { layout, reason: "invalid" };
  const current = placement(layout, item);
  if (current.hidden) return { layout, reason: "invalid" };
  return applyPlacement(layout, {
    ...current,
    turn: (((current.turn + delta) % 4) + 4) % 4,
  });
}

export function resetLayout(rooms: readonly number[]): FurnitureLayout {
  return { rooms: sortedUniqueRooms(rooms), items: [] };
}

export function layoutsEqual(a: FurnitureLayout, b: FurnitureLayout): boolean {
  if (a.rooms.length !== b.rooms.length || a.items.length !== b.items.length) return false;
  for (let i = 0; i < a.rooms.length; i++) if (a.rooms[i] !== b.rooms[i]) return false;
  for (let i = 0; i < a.items.length; i++) {
    const x = a.items[i]!;
    const y = b.items[i]!;
    if (
      x.code !== y.code ||
      x.room !== y.room ||
      x.turn !== y.turn ||
      Boolean(x.hidden) !== Boolean(y.hidden) ||
      Math.abs(x.x - y.x) > EPS ||
      Math.abs(x.y - y.y) > EPS
    ) {
      return false;
    }
  }
  return true;
}

/** The furniture that is away from its home pose (or hidden) in the layout of these rooms, in code order. */
export function furnitureMoves(
  roomIds: readonly number[],
  layout: FurnitureLayout | undefined,
): (FurniturePlacement & { source: Furnishing })[] | undefined {
  const canonical = canonicalizeLayout(roomIds, layout);
  const moves = furnishings.flatMap<FurniturePlacement & { source: Furnishing }>((source) => {
    if (!canonical.rooms.includes(source.room) || isGated(source, canonical.rooms)) return [];
    const pose = placement(canonical, source);
    return pose.hidden || !isHomePose(source, pose) ? [{ ...pose, source }] : [];
  });
  return moves.length ? moves.sort((a, b) => a.code - b.code) : undefined;
}

/** Whether the owner may save this layout now: not paused, nothing being built, and the layout is valid. */
export function maySaveLayout(owner: boolean, paused: boolean, building: boolean, layout: FurnitureLayout): boolean {
  return owner && !paused && !building && validateLayout(layout) === "ok";
}

/** Whether two stored layouts are the same (the project re-sends its layout on every change). */
export function sameLayout(a: FurnitureLayout | undefined, b: FurnitureLayout | undefined): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
