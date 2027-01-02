import type { Size } from "./session";

/** The most history the core keeps for a terminal. */
export const maxScrollback = 10_000;

/** The size of the window the viewer has. */
export function wanted(proposed: Size | undefined): Size {
  return proposed && proposed.cols >= 2 && proposed.rows >= 1 ? proposed : { cols: 80, rows: 24 };
}
