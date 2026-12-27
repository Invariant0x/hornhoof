import { expect, test, vi } from "vitest";
import { announcer, type StateHandler, type View } from "../ui/web/session";

const screen = { cols: 80, rows: 24, historyLines: 0, kind: "plan" as const, busy: false };
const live: View = { phase: "live", screen: { ...screen, model: "gpt-5", effort: "high" } };

test("F66: onState fires on a change of state, model or effort, never on a frame without one", () => {
  const calls: unknown[][] = [];
  const tell = announcer(() => (...a) => calls.push(a));
  tell({ phase: "opening" });
  tell(live);
  tell(live);
  tell({ ...live, screen: { ...screen, model: "gpt-5", effort: "high", busy: true } });
  expect(calls).toEqual([["live", { model: "gpt-5", effort: "high" }]]);
  tell({ ...live, screen: { ...screen, model: "gpt-5.1", effort: "high" } });
  expect(calls.length).toBe(2);
  // The link dropping and coming back is not a change of the lane.
  tell({ phase: "reconnecting", screen: live.screen, attempt: 1 });
  tell(live);
  expect(calls.length).toBe(3);
});

test("F66: owner-action to live is one call of live", () => {
  const calls: unknown[][] = [];
  const tell = announcer(() => (...a) => calls.push(a));
  tell({ phase: "owner-action", screen });
  tell({ phase: "owner-action", screen });
  tell({ phase: "live", screen });
  tell({ phase: "live", screen });
  expect(calls.map((c) => c[0])).toEqual(["owner-action", "live"]);
});

test("F66: a new handler is used at once and starts nothing", () => {
  const first = vi.fn();
  const second = vi.fn();
  let current: StateHandler = first;
  const tell = announcer(() => current);
  tell({ phase: "starting", screen });
  current = second;
  tell(live);
  expect(first).toHaveBeenCalledTimes(1);
  expect(second).toHaveBeenCalledTimes(1);
});
