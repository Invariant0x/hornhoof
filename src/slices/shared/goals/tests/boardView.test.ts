import { expect, test } from "vitest";
import { boardProposalKey, boardShown, goalOf, type Purpose } from "../ui/web";

const purpose = {
  title: "T",
  tasks: [{ id: "t" }],
  subgoals: [{ id: "s" }],
  board: { v: 2, label: "L", glyph: "overview", blocks: [{ id: "b" }] },
} as unknown as Purpose;

test("before confirmation the board and goal are empty", () => {
  expect(boardShown(purpose, false).blocks).toHaveLength(0);
  expect(boardShown(purpose, true).label).toBe("L");
  expect(goalOf(purpose, false, ["m"])).toEqual({ title: "", tasks: [], members: ["m"], subgoals: [] });
  expect(goalOf(purpose, true, ["m"]).title).toBe("T");
});

test("a board proposal depends on the officer's account only when it can show the mission display", () => {
  const account = { id: "a", profileId: "p", machineId: "m" };
  expect(boardProposalKey(true, account, ["mission-display"])).toBe('["a","p","m"]');
  expect(boardProposalKey(false, account, ["mission-display"])).toBe("");
  expect(boardProposalKey(true, undefined, ["mission-display"])).toBe("");
  expect(boardProposalKey(true, account, ["other"])).toBe("");
  expect(boardProposalKey(true, account, undefined)).toBe("");
});

test("the overview shows only with blocks and activity", async () => {
  const { overviewShown } = await import("../ui/web");
  const board = { v: 2, label: "", glyph: "overview", blocks: [{ id: "b" }] } as never;
  expect(overviewShown(board, true)).toBe(true);
  expect(overviewShown(board, false)).toBe(false);
  expect(overviewShown({ v: 2, label: "", glyph: "overview", blocks: [] } as never, true)).toBe(false);
});

test("a new ship's goal record is named, empty and not yet onboarded", async () => {
  const { initialGoal } = await import("../ui/web");
  const goal = initialGoal("Keel");
  expect(goal).toMatchObject({ name: "Keel", title: "", onboarded: false });
  expect(goal.board.blocks).toHaveLength(0);
});

test("the start state: title, started and confirmed come from the project, else from this browser", async () => {
  const { hasStarted, isConfirmed, startTitle } = await import("../ui/web");
  expect(startTitle(true, { title: "T" }, () => "mem")).toBe("T");
  expect(startTitle(true, undefined, () => "mem")).toBe("");
  expect(startTitle(false, { title: "T" }, () => "mem")).toBe("mem");
  expect(hasStarted({ onboarded: true }, true, false, false)).toBe(true);
  expect(hasStarted({ confirmed: true }, true, false, false)).toBe(true);
  expect(hasStarted(undefined, true, true, true)).toBe(false);
  expect(hasStarted(undefined, false, true, false)).toBe(true);
  expect(hasStarted(undefined, false, false, true)).toBe(true);
  expect(hasStarted(undefined, false, false, false)).toBe(false);
  expect(isConfirmed({ confirmed: true })).toBe(true);
  expect(isConfirmed(undefined)).toBe(false);
});

test("the title shows only for a confirmed, non-empty purpose", async () => {
  const { confirmedTitle } = await import("../ui/web");
  expect(confirmedTitle({ title: "T" } as never, true)).toBe("T");
  expect(confirmedTitle({ title: "T" } as never, false)).toBeUndefined();
  expect(confirmedTitle({ title: "" } as never, true)).toBeUndefined();
});
