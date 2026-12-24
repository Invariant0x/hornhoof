import { inside, type Point } from "../../core/geometry";

/** The adapter of the engine for the web client: the geometry, one function. */
export const insideField = (bounds: number, point: Point): boolean => inside(bounds, point);
