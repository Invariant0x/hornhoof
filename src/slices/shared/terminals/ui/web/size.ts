import type { Size } from "./session";

/** Most history the server keeps for a console; the viewer never asks for more. */
export const maxScrollback = 10_000;
/** xterm needs room for what is already on screen plus the history above it. */
export const scrollbackFor = (historyLines: number, rows: number) =>
  Math.min(maxScrollback, Math.max(1000, Math.ceil(historyLines) + rows));

/** The window the viewer would like, sent to the server as a resize. What is
 * drawn is only ever the size the server confirms. */
export function wanted(proposed: Size | undefined): Size {
  return proposed && proposed.cols >= 2 && proposed.rows >= 1 ? proposed : { cols: 80, rows: 24 };
}
