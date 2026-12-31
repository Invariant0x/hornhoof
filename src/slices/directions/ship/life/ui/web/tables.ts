import type { Bounds, Point } from "./placement";
import type { Seat } from "./seats";

// All offsets belong to a table and are expressed in its X/Z plane.
// The room frame later carries the tabletop, chairs, walking endpoints
// and held items together. The visible props in the GLB stay untouched.
type Table = Point & { width: number; depth: number; top: number; turn?: number };
type Position = [number, number];
export type Service = { center: Point; edge: number; top: number; setback: number; tray?: number };
const { PI, sin, cos } = Math;
function place(
  table: Table,
  room: number,
  id: string,
  cushion: Position,
  angle: number,
  approach: Position,
  seatHeight: number,
  hip: number,
): Seat & { approach: Point; service: Service } {
  const turn = table.turn ?? 0;
  const point = ([dx, dz]: Position) => ({
    x: table.x + dx * cos(turn) + dz * sin(turn),
    z: table.z - dx * sin(turn) + dz * cos(turn),
  });
  const edge =
    Math.abs(cos(angle)) > 0.5
      ? Math.abs(cushion[0]) - table.width * 0.5
      : Math.abs(cushion[1]) - table.depth * 0.5;
  // The arm must clear the edge even when the place setting is close.
  // Allow the pelvis to sit towards the back of the cushion. Feet and
  // selection remain attached to the original centre of the actual seat.
  const setback = table.top < 0.8 || edge > 0.5 ? 0 : Math.min(0.18, Math.max(0.066, 0.282 - edge));
  const service: Service = { edge, center: point([0, 0]), top: table.top, setback };
  // A clear space on the north side of table 10 accepts a full bowl.
  // At other seats the steward keeps a smaller bowl in the free hand.
  if (edge > 0.5) service.tray = edge + 0.123;
  return {
    id,
    room,
    ...point(cushion),
    y: seatHeight,
    hip,
    angle: angle + turn,
    kind: "table",
    approach: point(approach),
    service,
  };
}

// cabin_detail.py / mess and core.py / dining in authoring coordinates.
// The flask, spoon and three cups in 01 are baked into the surface.
const galley: Table = { x: 4.747, z: 2.505, width: 1.254, depth: 0.782, top: 0.943 };
const quarters: Table = { x: -5.063, z: 3.31, width: 1.916, depth: 1.226, top: 0.9465 };
export const pilotPlaces = [
  place(galley, 1, "tea", [0.779, -0.114], PI, [1.393, -0.11], 0.552, 0.61),
  place(galley, 1, "break", [-0.111, 0.651], PI / 2, [0.603, 0.625], 0.552, 0.61),
];
export const cabinPlaces = [
  place(quarters, 10, "cup", [0.017, -1.193], -PI / 2, [0.017, -1.744], 0.528, 0.61),
  place(quarters, 10, "cupSouth", [-0.875, 0.848], PI / 2, [-1.498, 0.86], 0.528, 0.61),
  place(quarters, 10, "cupEast", [1.03, 0.16], PI, [1.622, 0.16], 0.528, 0.61),
  place(quarters, 10, "cupWest", [-1.224, -0.274], 0, [-1.844, -0.274], 0.528, 0.61),
];
// rooms.py / two small mess tables. Keep local offsets relative to the
// original room rather than the transformed world-space dimensions.
export function messPlaces(origin: Bounds) {
  return [-1, 1].flatMap((sign, i) => {
    const table = {
      x: origin.x + sign * 1.827,
      z: -origin.y + 1.464,
      width: 1.014,
      depth: 0.811,
      top: 0.739,
    };
    const side = i ? -0.785 : -0.841;
    const far = i ? 0.841 : 0.785;
    return [
      place(table, 12, "mess" + i * 2, [side, i ? 0.039 : 0.041], 0, [side, -0.688], 0.585, 0.649),
      place(table, 12, "mess" + (i * 2 + 1), [far, i ? 0.041 : 0.039], PI, [far, -0.688], 0.585, 0.649),
    ];
  });
}
