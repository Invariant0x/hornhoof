import { Furniture } from "./furnishings";
import { overlapsRoll, starterClear } from "./starter01";
import { matIds, mats } from "./seats";
import masks from "./floor.json";
import type { Point, Room } from "./placement";

const step = 0.1;
export type Step = Point & { cell: number };

// One flood per occupied room connects its traversable cells to the nearest
// authored aisle. Door links remain the only possible way to change rooms.
export class Floor {
  private x: number;
  private z: number;
  private w: number;
  private h: number;
  private next: Int32Array;
  private entry: string[] = [];
  constructor(
    room: Room,
    active: ReadonlySet<number>,
    nodes: (Point & { id: string })[],
    occupied = 0,
    furniture = new Furniture(active),
    starter01 = false,
  ) {
    const variant =
      (room.id === 1 && active.has(11) ? 1 : 0) +
      ((room.id === 1 || room.id === 10) && active.has(12) ? 2 : 0);
    const key = (room.id + "." + variant) as keyof typeof masks;
    const [width, height, encoded] = masks[key] ?? [0, 0, ""];
    this.w = starter01 ? 121 : Number(width);
    this.h = starter01 ? 49 : Number(height);
    const origin = room.source ?? room;
    this.x = origin.x - ((this.w - 1) * step) / 2;
    this.z = -origin.y - ((this.h - 1) * step) / 2;
    const count = this.w * this.h;
    const data = starter01 ? "" : atob(String(encoded));
    const next = (this.next = new Int32Array(count).fill(-2));
    for (let i = 0; i < data.length; i += 3) {
      const row = data.charCodeAt(i) * this.w;
      next.fill(-1, row + data.charCodeAt(i + 1), row + data.charCodeAt(i + 2));
    }
    if (starter01) {
      for (let i = 0; i < count; i++) {
        const p = this.point(i);
        if (starterClear(p.x, p.z)) next[i] = -1;
      }
    } else furniture.stamp(room.id, this.x, this.z, step, this.w, next);
    for (const [index, id] of matIds.entries()) {
      if (!(occupied & (1 << index))) continue;
      const bed = mats[id];
      for (let cell = 0; cell < count; cell++) {
        const { x, z } = this.point(cell);
        const blocked = starter01
          ? overlapsRoll(bed, { x, z })
          : Math.abs(x - bed.x) < 1.145 && Math.abs(z - bed.z) < 0.513;
        if (blocked) next[cell] = -2;
      }
    }
    const queue = new Int32Array(count);
    let write = 0;
    for (const node of nodes) {
      const cell = this.index(node.x, node.z);
      if (next[cell] !== -1) continue;
      next[cell] = cell;
      this.entry[cell] = node.id;
      queue[write++] = cell;
    }
    this.expand(next, queue, write);
  }
  private expand(next: Int32Array, queue: Int32Array, write: number, goal?: number) {
    for (let read = 0; read < write && (goal === undefined || next[goal] === -1); read++) {
      const parent = queue[read]!;
      for (let a = -1; a <= 1; a++)
        for (let b = -this.w; b <= this.w; b += this.w) {
          if (a && Math.floor((parent + a) / this.w) !== Math.floor(parent / this.w)) continue;
          const cell = parent + a + b;
          if (next[cell] !== -1 || next[parent + a] === -2 || next[parent + b] === -2) continue;
          next[cell] = parent;
          queue[write++] = cell;
        }
    }
  }
  private index(x: number, z: number) {
    const i = Math.round((x - this.x) / step),
      j = Math.round((z - this.z) / step);
    return i < 0 || j < 0 || i >= this.w || j >= this.h ? -1 : i + j * this.w;
  }
  private point(cell: number): Step {
    return {
      cell,
      x: this.x + step * (cell % this.w),
      z: this.z + step * Math.floor(cell / this.w),
    };
  }
  clear(a: Point, b: Point, links = this.next) {
    const samples = Math.ceil(Math.hypot(a.x - b.x, a.z - b.z) / 0.032) || 1;
    for (let k = 0; k <= samples; k++) {
      const t = k / samples,
        cell = this.index(a.x + (b.x - a.x) * t, a.z + (b.z - a.z) * t);
      if (cell < 0 || links[cell] === -2 || (links === this.next && links[cell] === -1))
        return false;
    }
    return true;
  }
  // Local bypass around a crew member occupying an otherwise clear aisle.
  // Endpoints may be just over a threshold, so start at the nearest free
  // cell and keep the exact doorway positions in the final path.
  bypass(a: Point, b: Point, blocked: readonly Point[], radius: number) {
    const count = this.next.length;
    const links = new Int32Array(count).fill(-2);
    let start = -1,
      end = -1,
      da = 0.38 ** 2,
      db = da;
    for (let i = 0; i < count; i++) {
      if (this.next[i] === -2) continue;
      const { x, z } = this.point(i);
      if (blocked.some((c) => (c.x - x) ** 2 + (c.z - z) ** 2 < radius ** 2)) continue;
      links[i] = -1;
      const d0 = (x - a.x) ** 2 + (z - a.z) ** 2,
        d1 = (x - b.x) ** 2 + (z - b.z) ** 2;
      if (d0 < da) {
        start = i;
        da = d0;
      }
      if (d1 < db) {
        end = i;
        db = d1;
      }
    }
    if (start < 0 || end < 0) return;
    const queue = new Int32Array(count);
    queue[0] = start;
    links[start] = start;
    this.expand(links, queue, 1, end);
    if (links[end] === -1) return;
    return this.unwind(end, links);
  }
  private unwind(cell: number, links: Int32Array) {
    const raw = [this.point(cell)];
    while (links[cell] !== cell) {
      cell = links[cell]!;
      raw.push(this.point(cell));
    }
    let i = raw.length - 1;
    const path = [raw[i]!];
    while (i > 0) {
      let j = 0;
      while (j < i - 1 && !this.clear(raw[i]!, raw[j]!, links)) j++;
      path.push(raw[j]!);
      i = j;
    }
    return path;
  }
  route(goal: Point, allowed?: (p: Point) => boolean) {
    let distance = Infinity;
    let cell = -1;
    for (let i = 0; i < this.next.length; i++) {
      if (this.next[i]! < 0) continue;
      const x = this.x + step * (i % this.w),
        z = this.z + step * Math.floor(i / this.w);
      const sq = (goal.x - x) ** 2 + (goal.z - z) ** 2;
      if (sq >= distance || (allowed && !allowed({ x, z }))) continue;
      distance = sq;
      cell = i;
    }
    if (cell < 0) return;
    const path = this.unwind(cell, this.next);
    const origin = this.entry[path[0]!.cell]!;
    if (path.length > 1) path.shift();
    return { origin, path };
  }
}
