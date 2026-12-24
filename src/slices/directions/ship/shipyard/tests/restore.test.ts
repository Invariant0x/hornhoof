import { expect, test } from "vitest";
import { budget, keptLocally, restoreShip, type HullPorts } from "../ui/web/restore";
import { buildTime, preview, type Joint, type Ship } from "../ui/web/order";

const joint: Joint = { id: 2, parent: "a", entry: "b", gap: 0 };
const hull: HullPorts<{ ids: readonly number[] }> = {
  restorePlan: (ids) => ({ ids }),
  resolveJoint: (_plan, j) => ({ joint: j, room: { id: j.id } }),
  firstFit: (_plan, id) => ({ joint, room: { id } }),
};

test("what is not a ship is not restored", () => {
  expect(restoreShip(undefined, hull)).toBeUndefined();
  expect(restoreShip({} as Ship, hull)).toBeUndefined();
});

test("a ship without an order is restored as stored", () => {
  expect(restoreShip({ ids: [1, 2], credits: 5, joints: [joint] }, hull)).toMatchObject({ ids: [1, 2], joints: [joint] });
});

test("a stored order is not charged again and keeps its paid credits", () => {
  const cached: Ship = { ids: [1], credits: 7, job: { id: 2, elapsed: 0, duration: buildTime, joint } };
  const ship = restoreShip(cached, hull)!;
  expect(ship.credits).toBe(7);
  expect(ship.job?.id).toBe(2);
});

test("an order that no longer fits is dropped", () => {
  const cached: Ship = { ids: [1], credits: 7, job: { id: 3, elapsed: 0, joint } };
  expect(restoreShip(cached, hull)!.job).toBeUndefined();
  expect(restoreShip({ ids: [1], credits: 7, job: { id: 2, elapsed: -1 } }, hull)!.job).toBeUndefined();
});

test("a plan that cannot be restored is not a stored ship", () => {
  const broken: HullPorts<{ ids: readonly number[] }> = { ...hull, restorePlan: () => { throw new Error("old"); } };
  expect(restoreShip({ ids: [1], credits: 0 }, broken)).toBeUndefined();
});

test("a sample is kept in the browser only while it builds or has joints", () => {
  expect(keptLocally(false, preview([1]))).toBe(true);
  expect(keptLocally(true, preview([1]))).toBe(false);
  expect(keptLocally(true, { ...preview([1]), joints: [joint] })).toBe(true);
});

test("a project's budget is its own; a sample is rich; a browser earns what it has not spent", () => {
  expect(budget({ credits: 3, milestones: 2 }, false, preview([1]), 100)).toEqual({ balance: 3, milestones: 2 });
  expect(budget(undefined, true, { ...preview([1]), credits: 9 }, 0).balance).toBe(9);
  expect(budget(undefined, false, preview([1]), 0)).toEqual({ balance: 0, milestones: 0 });
});

test("a ship with more rooms than joints plus one is a sample", async () => {
  const { isSampleShip } = await import("../ui/web/restore");
  expect(isSampleShip(preview([1, 2, 3]))).toBe(true);
  expect(isSampleShip({ ...preview([1, 2]), joints: [joint] })).toBe(false);
});
