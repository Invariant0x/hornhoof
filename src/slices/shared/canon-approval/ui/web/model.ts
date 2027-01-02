import type { Diff, Overview } from "./client";

/** The button works only when the identifier is typed by hand exactly, and the chain of the history holds. */
export function mayApprove(typed: string, diff: Diff | undefined, overview: Overview | undefined, busy: boolean): boolean {
  return !busy && !!diff && !!overview && overview.integrity.ok && typed === diff.release_id;
}

export const shown = (value: unknown): string => (typeof value === "string" ? value : JSON.stringify(value));
