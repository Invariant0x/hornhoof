import type { DockRoom } from './map-people';
import type { Point } from './ui/wires';

/* The map and its workspace use the same hub, department bounds and right-angle connections. */
export const W = 1200, H = 900, CX = W / 2, CY = 420, HUB = 120;
/* A card grows by its turn strip while any department works in the turn, to what the card of the most words needs and to the
   stack of people docked beside one card, so every card of the map stays the same size and each docked chip's line runs
   straight into the side of its card. */
export const DEPT_W = 280, DEPT_H = 160;
/* Up to two rows sit at the four corners, further out when the cards grow taller; more rows stack evenly around the hub, this
   far apart. Cards never come closer than ROW_GAP, and a person between two cards of a column keeps clear of the people
   docked beside them. */
export const CORNER = 220;
const ROW = 220, ROW_GAP = 32;
/* The tallest row that stands over the hub's corner: a single row taller than this, as a large division is, starts where
   such a row starts and grows down past the hub, so the hub stays beside its top. */
const TALL = 2 * CORNER - ROW_GAP;
/* Room between the people and the top row, and above whatever comes below the hub or the lowest row. */
export const GAP = 28;
/* Where a department trace turns: 84 out from the hub's middle, under the hub, and the inner side of each column. */
const BEND = 84, INNER = 210;
/* The glow around the hub, and the hint of an empty map under it. */
export const HALO = 260, START_H = 120;

export type DeptSpot = { x: number; y: number; w: number; h: number; path: Point[] };
export const NO_ROOM: DockRoom = { stack: 0, gutter: 0 };

/* How far above or below the hub each row's middle sits, a row as tall as its tallest block. Up to two rows sit at the corners,
   further out when they grow taller, but a single row taller than TALL grows down; more rows stack around the hub, at least
   ROW apart. */
function rowOffsets(heights: readonly number[], room = NO_ROOM): number[] {
  const apart = (a: number, b: number) => Math.max((a + b) / 2 + ROW_GAP, room.stack + room.gutter);
  if (heights.length === 1 && heights[0]! > TALL) return [heights[0]! / 2 - CORNER - TALL / 2];
  if (heights.length <= 2) {
    const corner = Math.max(CORNER, apart(heights[0] ?? 0, heights.at(-1) ?? 0) / 2);
    return [-corner, corner].slice(0, heights.length);
  }
  const mids = [0];
  for (let r = 1; r < heights.length; r++) mids.push(mids[r - 1]! + Math.max(ROW, apart(heights[r - 1]!, heights[r]!)));
  return mids.map(m => m - (mids[0]! + mids.at(-1)!) / 2);
}

/* How tall the cards of the map are: taller for the turn strip while any department works in the turn, and as tall as the
   words of one need, as measured on the screen. */


/* A block of the columns: a department's card, or a division with the people beside it. entry: how far down it the way from
   the hub comes in; the middle when none. */
export type ColumnBlock = { w: number; h: number; entry?: number };

/* Blocks fill the left and right columns in turn, top row first, the two of a row level at the top of the row. A way from
   the hub level with the hub runs straight out; the others run out under the hub, turn up or down beside it and come into
   the near side of their block, all at right angles. */
export function blockLayout(blocks: readonly ColumnBlock[], room = NO_ROOM): DeptSpot[] {
  const rows = Array.from({ length: Math.ceil(blocks.length / 2) }, (_, r) => Math.max(...blocks.slice(2 * r, 2 * r + 2).map(b => b.h)));
  const offsets = rowOffsets(rows, room);
  return blocks.map((b, i) => {
    const side = i % 2 ? 1 : -1, row = Math.floor(i / 2);
    const y = CY + offsets[row]! - rows[row]! / 2;
    const edgeX = CX + side * INNER;
    const at = y + (b.entry ?? b.h / 2);
    return {
      x: side < 0 ? edgeX - b.w : edgeX,
      y,
      w: b.w,
      h: b.h,
      path: at !== CY ? [[CX, CY], [CX + side * BEND, CY], [CX + side * BEND, at], [edgeX, at]] : [[CX, CY], [edgeX, CY]],
    };
  });
}

/* Departments of the map, each a card. */
export const deptLayout = (n: number, h = DEPT_H, room = NO_ROOM): DeptSpot[] => blockLayout(Array.from({ length: n }, () => ({ w: DEPT_W, h })), room);
