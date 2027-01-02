import { expect, test } from "vitest";
import {
  confirmedTitle,
  hasStarted,
  initialGoal,
  isConfirmed,
  overviewShown,
  startTitle,
} from "../ui/web";

test("with a goal a press of the display opens the overview", () => {
  expect(overviewShown({ title: "Launch" })).toBe(true);
  expect(overviewShown({ title: "" })).toBe(false);
});

test("a new ship's goal record is named, without a purpose and not yet onboarded", () => {
  const goal = initialGoal("Keel");
  expect(goal).toMatchObject({ name: "Keel", title: "", onboarded: false });
});

test("the start state: title, started and confirmed come from the project, else from this browser", () => {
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

test("the title shows only for a confirmed, non-empty purpose", () => {
  expect(confirmedTitle({ title: "T" } as never, true)).toBe("T");
  expect(confirmedTitle({ title: "T" } as never, false)).toBeUndefined();
  expect(confirmedTitle({ title: "" } as never, true)).toBeUndefined();
});
