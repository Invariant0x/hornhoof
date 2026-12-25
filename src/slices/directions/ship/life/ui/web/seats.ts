import { pilotPlaces, cabinPlaces, messPlaces, type Service } from "./tables";
import type { Point, Room } from "./placement";
import { starterMats } from "./starter01";

export type SeatLocation = Point & { id: string; y: number; occupiedBy?: string };
export type Seat = SeatLocation & {
  room: number;
  angle: number;
  hip: number;
  starter01?: boolean;
  kind: "pilot" | "council" | "table" | "desk" | "bench";
  approach?: Point;
  slide?: Point;
  keyboard?: number;
  service?: Service;
  relocated?: boolean;
};
export const mats = {
  spare: { x: -0.184, y: 0.127, z: 3.82 },
  spareMid: { x: -0.184, y: 0.127, z: 3.095 },
  spareTop: { x: -0.184, y: 0.127, z: 2.365 },
  spareBow: { x: 5.7, y: 0.127, z: 3.724 },
  ...starterMats,
} as const;
export const matIds = Object.keys(mats) as (keyof typeof mats)[];
const { PI, cos, sin } = Math;
const councilStations = [0, 2, 5, 6, 8, 10, 3, 9, 11];

// These are cushion centres in the original mesh, not the standing spots
// approached by the navigation graph. Seat IDs stay stable when a room moves.
export function furniture(room: Room, active: ReadonlySet<number>) {
  const center = room.source ?? room;
  const seats: Seat[] = [];
  function seat(
    id: string,
    x: number,
    z: number,
    angle: number,
    kind: Seat["kind"],
    y: number,
    hip: number,
    approach?: Point,
  ) {
    const entry: Seat = { id, room: room.id, x, y, z, angle, kind, hip, approach };
    seats.push(entry);
    return entry;
  }
  const east = center.x,
    south = -center.y;
  function stool(u: number, v: number, a: number, side = 0) {
    const x = east + u,
      z = south - v,
      angle = PI / 2 + a;
    const approach = side
      ? { x: x + side * 0.622 * cos(a), z: z - side * 0.622 * sin(a) }
      : { x: x + 0.685 * sin(a), z: z + 0.685 * cos(a) };
    return seat("stool-" + room.id + "-" + seats.length, x, z, angle, "desk", 0.585, 0.65, approach);
  }
  function desk(u: number, v: number, a = 0, side = 1) {
    const reach = room.id === 6 ? 0.557 : 0.758;
    // Distance from the cushion centre to the middle row of the keyboard.
    stool(u + reach * sin(a), v - reach * cos(a), a, side).keyboard = reach - 0.138;
  }
  function bench(u: number, v: number, width: number, a = 0) {
    const n = Math.max(2, Math.round(width / 0.647));
    for (let j = 0; j < n; j++) {
      const along = ((j - (n - 1) / 2) * width) / n;
      const x = east + u + along * cos(a) + 0.108 * sin(a);
      const z = south - v - along * sin(a) + 0.108 * cos(a);
      const angle = a - PI / 2;
      const approach = { x: x + 0.68 * cos(angle), z: z - 0.68 * sin(angle) };
      const id = "bench-" + room.id + "-" + seats.length;
      if (room.id === 12) {
        // The long table leaves no standing aisle in front of the bench.
        // Enter from an open end and slide along the cushion behind the table.
        const sign = j < n / 2 ? -1 : 1;
        const entry = seat(id, x, z, angle, "bench", 0.592, 0.655, {
          x: east + sign * 2.58,
          z: south - 0.798,
        });
        entry.slide = { x: east + sign * 2.352, z };
      } else seat(id, x, z, angle, "bench", 0.592, 0.655, approach);
    }
  }
  switch (room.id) {
    case 1:
      seat("helm", 7.12, 2.298, 0, "pilot", 0.581, 0.716, { x: 7.01, z: 3.115 });
      if (!active.has(12)) seats.push(...pilotPlaces);
      break;
    case 2:
      desk(0.621, 1.774, -0.085, -1);
      desk(2.157, 1.774, 0.101, -1);
      bench(1.713, -1.721, 2.57, PI);
      break;
    case 3:
      for (const [index, station] of councilStations.entries()) {
        const a = PI / 4 + (station * PI) / 6;
        const x = east + 2.456 * cos(a),
          z = south - 2.456 * sin(a);
        const approach = { x: x - 0.615 * sin(a), z: z - 0.615 * cos(a) };
        seat("council" + index, x, z, a + PI, "council", 0.758, 0.784, approach);
      }
      break;
    case 4:
      desk(1.916, 1.777, 0, 0);
      stool(1.006, -1.719, PI / 2);
      break;
    case 5:
      for (let j = -1; j <= 1; j++) desk(j * 1.907, 1.765, j * 0.106, j === 1 ? -1 : 1);
      break;
    case 6:
      desk(1.656, 1.906, 0, -1);
      stool(-2.13, -1.991, 0, -1);
      break;
    case 7:
      desk(-1.916, 1.759);
      break;
    case 8:
      desk(-1.929, 1.793, 0, 0);
      bench(-1.774, -1.797, 2.525, PI);
      break;
    case 10:
      if (!active.has(12)) seats.push(...cabinPlaces);
      break;
    case 11:
      stool(-2.536, -1.388, 0);
      break;
    case 12:
      seats.push(...messPlaces(center));
      bench(0.095, 1.86, 4.669);
      break;
    case 14:
      desk(-1.853, -1.76, PI, 0);
      break;
    case 15:
      stool(-1.125, -1.402, 0);
      break;
    case 19:
      stool(-1.471, 0.673, 0, 1);
      break;
    case 23:
      desk(2.249, 1.764, 0, 0);
      break;
    case 26:
      bench(-0.036, 2.049, 1.786);
      bench(0.832, 0, 1.232, PI / 2);
      bench(0.485, -2.459, 2.097, PI);
      break;
  }
  return seats;
}
