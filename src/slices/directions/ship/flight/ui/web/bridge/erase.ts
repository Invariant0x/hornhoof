import * as T from "three";
import list from "./erase.json";

/**
 * Cylinder that wipes baked-in props the crew life now draws as real items.
 * Coordinates are source Blender XY metres (absolute) and heights above deck;
 * the model is cut in its own frame, so moved furniture carries the cut along.
 * `z0` is the surface the prop stands on: faces that start there and look up (a
 * coaster) stay, everything above it goes. `shadow` is the radius of the contact
 * shadow baked into the atlas under the prop; unbake.ts paints it out.
 */
export type Eraser = {
  room: number;
  x: number;
  y: number;
  r: number;
  z0: number;
  z1: number;
  shadow?: number;
  /** Not applied: the model gives no way to clean up after it. */
  pending?: string;
};

export const erasers: readonly Eraser[] = list;
export const liveErasers = (zones: readonly Eraser[] = erasers) =>
  zones.filter((zone) => !zone.pending);
/** Below the cylinder the margin is tiny: the surface a prop stands on must never be eaten. */
const FLOOR_MARGIN = 0.004;
/** Faces this close above a zone's floor are its base. */
const BASE_BAND = 0.002;
/** Everything of a triangle must stay this close to the cylinder, so tables and walls survive. */
export const ERASE_MARGIN = 0.02;

/** Blender (x, y, z) is three (x, z, -y). */
export const planOf = (p: T.Vector3, zone: { x: number; y: number }) => ({
  dx: p.x - zone.x,
  dy: -p.z - zone.y,
});

/**
 * Drops triangles whose centre is inside an eraser of their owner room and whose
 * vertices all fit in the eraser grown by the margin. Returns how many were dropped.
 */
export function eraseProps(
  geometry: T.BufferGeometry,
  matrix: T.Matrix4,
  all: readonly Eraser[] = erasers,
  margin = ERASE_MARGIN,
): number {
  const zones = liveErasers(all);
  const index = geometry.getIndex();
  const position = geometry.getAttribute("position");
  const color = geometry.getAttribute("color");
  if (!index || !position || !color || !zones.length) return 0;
  const rooms = new Set(zones.map((zone) => zone.room));
  const src = index.array;
  const keep = new (src.constructor as { new (n: number): typeof src })(
    src.length,
  );
  const corner = [new T.Vector3(), new T.Vector3(), new T.Vector3()];
  const mid = new T.Vector3();
  const edge = new T.Vector3(),
    other = new T.Vector3();
  let kept = 0;
  const inside = (p: T.Vector3, zone: Eraser, grow: number) => {
    const { dx, dy } = planOf(p, zone);
    return (
      dx * dx + dy * dy <= (zone.r + grow) ** 2 &&
      p.y >= zone.z0 - Math.min(grow, FLOOR_MARGIN) &&
      p.y <= zone.z1 + grow
    );
  };
  for (let n = 0; n < src.length; n += 3) {
    const owner = Math.round(255 * color.getX(src[n]!));
    let drop = false;
    if (rooms.has(owner)) {
      for (let k = 0; k < 3; k++)
        corner[k]!.fromBufferAttribute(position, src[n + k]!).applyMatrix4(
          matrix,
        );
      mid.copy(corner[0]!).add(corner[1]!).add(corner[2]!).divideScalar(3);
      const zone = zones.find(
        (z) =>
          z.room === owner &&
          inside(mid, z, 0) &&
          corner.every((p) => inside(p, z, margin)),
      );
      if (zone) {
        drop = true;
        if (corner.every((p) => p.y <= zone.z0 + BASE_BAND)) {
          edge.subVectors(corner[1]!, corner[0]!);
          other.subVectors(corner[2]!, corner[0]!);
          // A coaster or pad under the prop is part of the furniture: it stays.
          if (edge.cross(other).normalize().y > 0.5) drop = false;
        }
      }
    }
    if (drop) continue;
    keep[kept++] = src[n]!;
    keep[kept++] = src[n + 1]!;
    keep[kept++] = src[n + 2]!;
  }
  const removed = (src.length - kept) / 3;
  if (removed) geometry.setIndex(new T.BufferAttribute(keep.slice(0, kept), 1));
  return removed;
}
