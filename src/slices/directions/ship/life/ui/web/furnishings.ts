import type { FurnitureMove } from "@contract";
import footprints from "./footprints.json";
import { Placement, original, type Point } from "./placement";
import type { Seat } from "./seats";

const sample = 0.05;
type Stencil = {
  room: number;
  gate: number;
  x: number;
  z: number;
  w: number;
  h: number;
  blocked: Uint8Array;
};
type Piece = { mask: Stencil; pose: Placement };
function unpack() {
  const stencils = new Map<number, Stencil>();
  for (const [id, { room, gate, x, z, w, h, rows }] of Object.entries(footprints)) {
    const data = atob(rows),
      blocked = new Uint8Array(w * h);
    for (let i = 0; i < data.length; i += 3) {
      const r = data.charCodeAt(i) * w;
      blocked.fill(1, r + data.charCodeAt(i + 1), r + data.charCodeAt(i + 2));
    }
    stencils.set(Number(id), { room, gate, x, z, w, h, blocked });
  }
  return stencils;
}
const stencils = unpack();
function pose(move: FurnitureMove) {
  const [x, y] = move.source.pivot;
  return new Placement({
    id: move.room,
    x: move.x,
    y: move.y,
    w: 0,
    d: 0,
    turn: move.turn,
    source: { x, y, w: 0, d: 0 },
  });
}
function collision(piece: Piece, x: number, z: number) {
  if (piece.pose.moved) ({ x, z } = piece.pose.local(x, z));
  const m = piece.mask;
  const i = Math.round((x - m.x) / sample),
    j = Math.round((z - m.z) / sample);
  return i >= 0 && i < m.w && j >= 0 && j < m.h && m.blocked[i + m.w * j] !== 0;
}

// Furniture is expressed in source-room coordinates. Its pose is applied
// before the target room's docking frame. Unchanged objects retain their
// exact original navigation masks, including open gaps under a table edge.
export class Furniture {
  private readonly pieces = new Map<number, Piece[]>();
  private readonly changed = new Map<string, FurnitureMove>();
  private readonly relocated = new Map<number, Piece[]>();
  private readonly moves: ReadonlyMap<number, FurnitureMove>;
  constructor(active: ReadonlySet<number>, moves: readonly FurnitureMove[] = []) {
    const items = new Map(moves.map((m) => [m.code, m]));
    this.moves = items;
    for (const [code, mask] of stencils) {
      const move = items.get(code);
      if (mask.gate > 128 && active.has(mask.gate - 128)) continue;
      if (mask.gate > 0 && mask.gate < 128 && !active.has(mask.gate)) continue;
      if (move) for (const seat of move.source.seats) this.changed.set(seat, move);
      const room = move?.room ?? mask.room;
      if (move?.hidden || !active.has(room)) continue;
      const piece = { mask, pose: move ? pose(move) : original };
      const entries = this.pieces.get(room) ?? [];
      entries.push(piece);
      this.pieces.set(room, entries);
      if (move) {
        const changes = this.relocated.get(room) ?? [];
        changes.push(piece);
        this.relocated.set(room, changes);
      }
    }
  }
  // Carry a point authored in the source room of free-standing furniture
  // `code` (Blender XY → x, -y) to its current room and pose. Undefined when
  // the piece has been hidden. Without a move the point is returned as is.
  carry(code: number | undefined, room: number, p: Point) {
    const move = code === undefined ? undefined : this.moves.get(code);
    if (!move) return { room, x: p.x, z: p.z, angle: 0 };
    if (move.hidden) return;
    const frame = pose(move);
    return { room: move.room, ...frame.deck(p.x, p.z), angle: frame.angle };
  }
  hasNewPositions(room: number) {
    return this.relocated.has(room);
  }
  affected(seat: string) {
    return this.changed.has(seat);
  }
  place(seat: Seat): Seat | undefined {
    const move = this.changed.get(seat.id);
    if (!move) return seat;
    if (move.hidden) return;
    const frame = pose(move);
    const transform = (p: Point) => frame.deck(p.x, p.z);
    return {
      ...seat,
      ...transform(seat),
      room: move.room,
      angle: seat.angle + frame.angle,
      approach: seat.approach && transform(seat.approach),
      slide: seat.slide && transform(seat.slide),
      service: seat.service && { ...seat.service, center: transform(seat.service.center) },
      relocated: true,
    };
  }
  stamp(room: number, x: number, z: number, step: number, w: number, cells: Int32Array) {
    const pieces = this.pieces.get(room);
    if (!pieces?.length) return;
    for (let i = 0; i < cells.length; i++) {
      if (cells[i] === -2) continue;
      const u = x + (i % w) * step,
        v = z + Math.floor(i / w) * step;
      for (const item of pieces) {
        // Original stamps share the floor's sample indices even in archived
        // layouts whose bounds use a differently rounded cabin centre.
        const hit =
          item.pose === original
            ? item.mask.blocked[2 * ((i % w) + Math.floor(i / w) * item.mask.w)]
            : collision(item, u, v);
        if (!hit) continue;
        cells[i] = -2;
        break;
      }
    }
  }
  obstructs(room: number, a: Point, b: Point) {
    const changes = this.relocated.get(room);
    if (!changes) return false;
    const n = Math.max(1, Math.ceil(Math.hypot(a.x - b.x, a.z - b.z) / 0.03));
    for (let i = 0; i <= n; i++) {
      const u = a.x + ((b.x - a.x) * i) / n,
        v = a.z + ((b.z - a.z) * i) / n;
      for (const item of changes) if (collision(item, u, v)) return true;
    }
    return false;
  }
}
