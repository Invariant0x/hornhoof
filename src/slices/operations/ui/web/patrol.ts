import type { Watch } from "./client";

/** A new inspection by the duty agent is reported once; an old one found on first opening is not. */
const FRESH_INSPECTION_WINDOW_MS = 35_000;

export type PatrolEvent = {
  id: string;
  at: number;
};

export function nextPatrolEvent(
  watch: Watch,
  eligible: ReadonlySet<string>,
  seenByOperator: Map<string, number>,
  nowMs: number,
): PatrolEvent | undefined {
  if (!watch.hired || !watch.operatorId || !eligible.has(watch.operatorId)) return undefined;
  const at = watch.lastCheck;
  if (at === undefined || !Number.isFinite(at) || at <= 0) {
    if (!seenByOperator.has(watch.operatorId)) seenByOperator.set(watch.operatorId, 0);
    return undefined;
  }
  const previous = seenByOperator.get(watch.operatorId);
  if (previous === undefined) {
    seenByOperator.set(watch.operatorId, at);
    if (nowMs - at >= 0 && nowMs - at <= FRESH_INSPECTION_WINDOW_MS) {
      return { id: watch.operatorId, at };
    }
    return undefined;
  }
  if (at > previous) {
    seenByOperator.set(watch.operatorId, at);
    return { id: watch.operatorId, at };
  }
  return undefined;
}
