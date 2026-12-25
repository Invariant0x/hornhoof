import type { Seat } from "./seats";

// Measured from stack/art/keel/starter. Along the keel is +X in the flight
// scene. Positive transverse coordinates point to starboard (+Z in Three).
const origin = { x: 4.2045, z: 2.37 };
function deck(side: number, along: number) {
  return { x: origin.x + along, z: origin.z + side };
}

// The continuous central aisle joins both side hatches, the stern and the
// port side of the pilot chair. Endpoints are standing positions, not seats.
export const starterStops = {
  helm: deck(-0.83, 3.8),
  front: deck(-0.8, 2.7),
  bridge: deck(0, 2.53),
  lookout: deck(0.64, 2.68),
  wash: deck(-0.79, 2.01),
  archive: deck(0.61, 1.72),
  forward: deck(0, 1.69),
  hub: deck(0, 0),
  corner: deck(-1.42, 0.24),
  port2: deck(1.6, 0),
  bay: deck(0, -0.9),
  tea: deck(-0.7, -0.97),
  mid: deck(0, -1.9),
  suit: deck(0.69, -1.8),
  vest: deck(0.59, -2.66),
  testBench: deck(-0.6, -2.74),
  bunkTurn: deck(0, -3.04),
  east: deck(0, -3.85),
  starterBunk: deck(-0.53, -4.21),
  spare01Aft: deck(-0.05, -4.25),
  spare01Mid: deck(-0.02, -2.2),
  spare01Bow: deck(-0.05, 2.145),
  cargo: deck(0.59, -4.15),
  aft: deck(0, -4.7),
  idle: deck(-0.51, -5.02),
};
export const starterPaths: (keyof typeof starterStops)[][] = [
  ["helm", "front", "bridge", "forward", "hub", "bay", "mid", "bunkTurn", "east", "aft", "idle"],
  ["front", "wash", "forward", "archive", "lookout", "bridge"],
  ["corner", "hub", "port2"],
  ["bay", "tea"],
  ["mid", "suit", "vest", "bunkTurn", "testBench"],
  ["starterBunk", "east", "cargo", "aft"],
  ["east", "spare01Aft"],
  ["mid", "spare01Mid"],
  ["forward", "spare01Bow"],
];
export const starterBunk = { ...deck(-1.547, -4.22), y: 0.646 };
// The three rolls share the starboard strip. At their widest the blankets
// stop 2 cm short of the archive and 13 cm short of the cross-passage.
export const starterMats = {
  spare01Aft: { ...deck(0.663, -4.25), y: 0.067 },
  spare01Bow: { ...deck(0.663, 2.145), y: 0.067 },
  spare01Mid: { ...deck(0.754, -2.2), y: 0.067 },
};
export const starterSeats: Seat[] = [
  {
    id: "helm",
    kind: "pilot",
    room: 1,
    ...deck(0, 3.62),
    y: 0.456,
    angle: 0,
    hip: 0.56,
    starter01: true,
    approach: starterStops.helm,
  },
  {
    id: "tea",
    kind: "table",
    room: 1,
    ...deck(-0.887, -1.816),
    y: 0.471,
    angle: Math.PI / 2,
    hip: 0.584,
    starter01: true,
    approach: starterStops.tea,
    service: { center: deck(-1.392, -1.858), top: 0.74, edge: 0.285, tray: 0.447, setback: 0 },
  },
];

// Footprints include projecting handles and the deployed bunk. Leave room
// for shoulders on turns and keep the original cabin's raised floor mask out.
const equipment: [number, number, number, number][] = [
  [-2.1, -1.05, -5.35, -3.05], // berth
  [-2.1, -1.05, -3.05, -1.37], // locker and desk
  [-1.07, -0.71, -2.0, -1.63], // stool
  [1.06, 2.08, -5.35, -3.58], // cargo and emergency shelf
  [1.15, 2.06, -3.36, -1.48], // suit rack
  [-2.08, -1.24, 1.37, 3.5], // wash station
  [1.05, 2.04, 1.37, 3.5], // archive
  [-0.43, 0.43, 3.12, 4.06], // helm, including armrests
];

export function starterClear(x: number, z: number) {
  const side = z - origin.z,
    along = x - origin.x;
  if (Math.abs(side) > 1.74 || along < -5.3 || along > 3.85) return false;
  return !equipment.some(([lo, hi, start, end]) => {
    const dx = Math.max(lo - side, side - hi, 0),
      dy = Math.max(start - along, along - end, 0);
    return dx * dx + dy * dy < 0.33 ** 2;
  });
}
