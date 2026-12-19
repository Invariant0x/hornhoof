import { expect, test } from "vitest";
import type { Watch } from "../ui/web/client";
import { nextPatrolEvent } from "../ui/web/patrol";

test("a patrol is emitted once per new inspection of the duty agent and never for an old one", () => {
  const eligible = new Set(["watcher"]);
  const seen = new Map<string, number>();
  const baseWatch: Watch = {
    hired: true,
    operatorId: "watcher",
    status: "ok",
    timeoutMs: 600_000,
    lastCheck: 1_000_000,
    issues: [],
    history: [],
  };

  // Stale historical check on initial mount does not trigger a patrol
  expect(nextPatrolEvent(baseWatch, eligible, seen, 2_000_000)).toBeUndefined();
  // Same check timestamp does not trigger
  expect(nextPatrolEvent(baseWatch, eligible, seen, 2_030_000)).toBeUndefined();
  // New inspection timestamp emits a unique patrol event
  expect(
    nextPatrolEvent({ ...baseWatch, lastCheck: 2_050_000 }, eligible, seen, 2_055_000),
  ).toEqual({ id: "watcher", at: 2_050_000 });
  // Repeating same timestamp does not re-emit
  expect(
    nextPatrolEvent({ ...baseWatch, lastCheck: 2_050_000 }, eligible, seen, 2_085_000),
  ).toBeUndefined();
  // Unassigned operator never triggers
  expect(
    nextPatrolEvent({ ...baseWatch, operatorId: "mira", lastCheck: 2_090_000 }, eligible, seen, 2_095_000),
  ).toBeUndefined();
});
