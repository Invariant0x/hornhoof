import { mats, type Seat } from "./seats";
import type { Point } from "./placement";
import { starterBunk } from "./starter01";

export const bunks = {
  ...mats,
  starterBunk,
  rightBed: { x: -4.346, y: 1.631, z: 0.543 },
  leftBed: { x: -6.713, y: 1.631, z: 0.543 },
  rightLower: { x: -4.346, y: 0.747, z: 0.543 },
  leftLower: { x: -6.713, y: 0.747, z: 0.543 },
  rightSouth: { x: -4.346, y: 0.747, z: 4.483 },
  leftSouth: { x: -6.713, y: 0.747, z: 4.483 },
  cabinWest: { x: -28.36, y: 0.747, z: -14.93 },
  cabinEast: { x: -25.28, y: 0.747, z: -14.93 },
} as const;

export const clamp = (t: number) => Math.min(1, Math.max(0, t));
export const blend = (a: number, b: number, t: number) => a + (b - a) * t;
export function ease(t: number, lo = 0, hi = 1) {
  const x = clamp((t - lo) / (hi - lo));
  return x * x * (3 - 2 * x);
}
export const turn = (a: number, b: number, t: number) =>
  a + t * Math.atan2(Math.sin(b - a), Math.cos(b - a));
/** A berth or a mat: where the head end of the mattress is, and how one gets onto it. */
export type Bed = { id: string; x: number; y: number; z: number; mat: boolean; upper: boolean; rack: boolean };
export const beds: readonly Bed[] = Object.entries(bunks).map(([id, at]) => ({
  id,
  ...at,
  mat: id.startsWith("spare"),
  upper: at.y > 1,
  rack: id === "starterBunk",
}));

// The rig and the traffic planner follow the same hip paths. In particular
// the position of someone in a chair is not their approach point in the aisle.
export function chairPose(from: Point, seat: Seat, phase: number) {
  const sit = seat.slide ? ease(phase, 0, 0.45) : phase;
  const slide = seat.slide ? ease(phase, 0.41, 1) : 0;
  const entry = seat.slide ?? seat;
  if (seat.starter01 && seat.kind === "pilot") {
    const pivot = ease(sit, 0, 0.22);
    const lower = ease(sit, 0.625, 0.97);
    // Face the windows, pass sideways between the throttle and dash, then sit.
    const entryX = blend(from.x, seat.x + 0.503, ease(sit, 0.08, 0.31));
    const x = blend(entryX, seat.x, ease(sit, 0.60, 0.93));
    const z = blend(from.z, seat.z, ease(sit, 0.25, 0.64));
    return { x, z, sit, slide, pivot, lower, weight: Math.sin(Math.PI * lower) };
  }
  const pivot = ease(sit, 0.035, seat.starter01 ? 0.39 : 0.69);
  const shift = seat.starter01 ? ease(sit, 0.16, 0.82) : ease(sit, 0.018, 0.896);
  const lower = ease(sit, seat.starter01 ? 0.38 : 0.264, 0.96);
  const weight = Math.sin(Math.PI * lower);
  // Sit back at the low desk before sliding the toes under its drawer.
  const forward = seat.starter01
    ? -0.115 * shift - 0.036 * weight
    : 0.093 * weight + (seat.kind === "pilot" ? 0.093 * lower : 0);
  const x = blend(blend(from.x, entry.x, shift), seat.x, slide) + forward * Math.cos(seat.angle);
  const z = blend(blend(from.z, entry.z, shift), seat.z, slide) - forward * Math.sin(seat.angle);
  return { x, z, sit, slide, pivot, lower, weight };
}

export function bedPose(from: Point, anchor: Bed, phase: number) {
  const { mat, upper } = anchor;
  if (anchor.rack) {
    // The rack is 86 cm wide. Sit inside its rounded edge, then move
    // to the centre as the boots clear the lip and the head tips back.
    const board = ease(phase, 0.07, 0.42);
    const descent = ease(phase, 0.205, 0.425);
    const tuck = ease(phase, 0.14, 0.38) * (1 - ease(phase, 0.58, 0.86));
    const slide = ease(phase, 0.51, 0.86);
    const lie = ease(phase, 0.605, 0.96);
    const x = blend(from.x, anchor.x, board) - 0.047 * lie;
    const z = blend(blend(from.z, anchor.z + 0.295, board), anchor.z, slide);
    return { x, z, board, lie, tuck, slide, descent, mat, upper, anchor };
  }
  // Approach the edge before bending at the hips. Withdraw the legs and
  // slide sideways once the head can clear the frame of a lower berth.
  const board = ease(phase, 0, mat ? 0.5 : 0.42);
  const lie = ease(phase, mat ? 0.365 : 0.274, 0.89);
  const tuck = ease(phase, 0.11, 0.45) * (1 - ease(phase, 0.64, 1));
  const slide = ease(phase, mat ? 0.125 : 0.713, 1);
  const x = blend(from.x, anchor.x, board) - 0.047 * lie;
  const distance = from.z - anchor.z;
  const edge = anchor.z + Math.sign(distance) * Math.min(0.759, Math.abs(distance));
  const z = blend(blend(from.z, edge, board), anchor.z, slide);
  const descent = ease(phase, mat ? 0.18 : upper ? 0.132 : 0.046, mat ? 0.86 : upper ? 0.723 : 0.416);
  return { x, z, board, lie, tuck, slide, descent, mat, upper, anchor };
}
