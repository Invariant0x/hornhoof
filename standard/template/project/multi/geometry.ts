export interface Point {
  x: number;
  y: number;
}

/** Pure geometry: is the point inside a square field of the given size. No object, no id, no game rule. */
export function inside(bounds: number, point: Point): boolean {
  return point.x >= 0 && point.y >= 0 && point.x < bounds && point.y < bounds;
}
