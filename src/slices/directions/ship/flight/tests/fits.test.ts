import { expect, test } from "vitest";
import { fits, order, previewDock, restorePlan } from "../ui/web";
import { freePorts, type Placement } from "../ui/web/bridge/docking";

// The server docks an order of the crew by its own copy of the editor's `fits`. These hulls hold both to one answer:
// this test says what the editor gives, the yard's `logic/dock.rs` is checked against the file written here.
function hull(joints: readonly Placement["joint"][]) {
  return restorePlan([1, ...joints.map((j) => j.id)], joints);
}
function found(joints: readonly Placement["joint"][]) {
  const plan = hull(joints),
    ports = freePorts(plan);
  const rows = order.flatMap((id) => {
    if (plan.ids.includes(id)) return [];
    const list = fits(plan, id, ports).map((p) => [p.joint.parent, p.joint.entry, p.joint.gap]);
    return list.length ? [[id, list]] : [];
  });
  return { joints, fits: Object.fromEntries(rows) };
}
/** The same room put where the editor would open a second passage for it, when there is such a place. */
function looped(plan: ReturnType<typeof hull>, places: readonly Placement[]) {
  for (const at of places)
    for (let gap = 0; gap <= 5; gap++) {
      const moved = previewDock(plan, at.out, at.entry, gap);
      if (!moved.issue && moved.additional.length) return moved;
    }
}
/** A hull grown room by room, each put at one of its places. */
function grow(rooms: readonly number[], turn: number) {
  const joints: Placement["joint"][] = [];
  rooms.forEach((id, i) => {
    const plan = hull(joints);
    const places = fits(plan, id);
    const at = places[(i * turn) % Math.max(1, places.length)];
    if (at) joints.push((looped(plan, places) ?? at).joint);
  });
  return joints;
}

test("the editor's places for compartments are the ones the server is held to", async () => {
  const cases = [found([])];
  for (const [rooms, turn] of [
    [order.slice(1), 0],
    [order.slice(1), 1],
    [order.slice(1).reverse(), 3],
  ] as const) {
    const joints = grow(rooms, turn);
    for (const size of [2, 5, 9, 14, 20]) cases.push(found(joints.slice(0, size)));
  }
  expect(cases.some((c) => c.joints.some((j) => j.connections?.length))).toBe(true);
  await expect("[\n" + cases.map((c) => JSON.stringify(c)).join(",\n") + "\n]\n").toMatchFileSnapshot("../../shipyard/contract/fits.json");
});
