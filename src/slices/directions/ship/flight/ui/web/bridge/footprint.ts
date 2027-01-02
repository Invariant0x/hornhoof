import type { Point, Room } from "./plan";

export const normals: Point[] = [
  [1, 0],
  [0, 1],
  [-1, 0],
  [0, -1],
];
export const precise = (m: number) => Math.round(m * 10000) / 10000;

export type Rect = [number, number, number, number];
export const bounds = (r: Room): Rect => [r.x - r.w / 2, r.y - r.d / 2, r.x + r.w / 2, r.y + r.d / 2];
export const intersects = (a: Rect, b: Rect, threshold = 0.025) =>
  Math.min(a[2], b[2]) - Math.max(a[0], b[0]) > threshold &&
  Math.min(a[3], b[3]) - Math.max(a[1], b[1]) > threshold;
export function corridorBox(start: Point, end: Point, normal: Point, half: number): Rect {
  const rx = half * Math.abs(normal[1]),
    ry = half * Math.abs(normal[0]);
  return [
    Math.min(start[0], end[0]) - rx,
    Math.min(start[1], end[1]) - ry,
    Math.max(start[0], end[0]) + rx,
    Math.max(start[1], end[1]) + ry,
  ];
}
