import { inside } from "#engine";

export interface Placed {
  id: string;
  x: number;
  y: number;
}

/** The rule of the slice: an object is placed once, and only inside the field. The engine gives only the geometry. */
export function placeObject(objects: Placed[], next: Placed, bounds = 100): Placed[] {
  return inside(bounds, next) && !objects.some((object) => object.id === next.id) ? [...objects, next] : objects;
}
