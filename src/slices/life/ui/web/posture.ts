import { mats, type Seat } from "./seats";
import type { Point } from "./placement";

export const bunks = {
  ...mats,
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
export const sleeping = (site: string): site is keyof typeof bunks => Object.hasOwn(bunks, site);

// The rig and the traffic planner follow the same hip paths. In particular
// the position of someone in a chair is not their approach point in the aisle.
export function chairPose(from: Point, seat: Seat, phase: number) {
  const sit = seat.slide ? ease(phase, 0, 0.45) : phase;
  const slide = seat.slide ? ease(phase, 0.41, 1) : 0;
  const entry = seat.slide ?? seat;
  const pivot = ease(sit, 0.035, 0.69);
  const shift = ease(sit, 0.018, 0.896);
  const lower = ease(sit, 0.264, 0.96);
  const weight = Math.sin(Math.PI * lower);
  const forward = 0.093 * weight + (seat.kind === "pilot" ? 0.093 * lower : 0);
  const x = blend(blend(from.x, entry.x, shift), seat.x, slide) + forward * Math.cos(seat.angle);
  const z = blend(blend(from.z, entry.z, shift), seat.z, slide) - forward * Math.sin(seat.angle);
  return { x, z, sit, slide, pivot, lower, weight };
}

export function bedPose(from: Point, site: keyof typeof bunks, phase: number) {
  const anchor = bunks[site];
  const mat = site.startsWith("spare"),
    upper = anchor.y > 1;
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
