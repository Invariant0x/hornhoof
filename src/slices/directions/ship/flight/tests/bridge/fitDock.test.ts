import { expect, test } from "vitest";
import { firstFit } from "../../ui/web/bridge/fitDock";
import { initialOptions } from "../../ui/web/bridge/yard";
import rules from "../../../shipyard/contract/keel.json";
import { neighboursOf, resolveJoint, resolvePlan, restorePlan } from "../../ui/web";
import { buildOptions } from "../../ui/web/bridge/yard";
import { fitDock } from "../../ui/web/bridge/fitDock";
import { freePorts } from "../../ui/web/bridge/docking";

const starter = resolvePlan(1);
const joint = { id: 10, entry: "10.3", parent: "0.p", station: 50, gap: 0, w: 6, d: 4.5 };
const draft = resolveJoint(starter, joint);
const fitted = restorePlan([1, 10], [joint]);

test("a fitted order has one real room, one centred hatch and the fixed sleeve before its chosen gap", () => {
  const placed = fitDock(starter, draft, { gap: 1.25 });
  expect(placed.issue).toBeUndefined();
  expect(placed.link).toMatchObject({ a: 0, b: 10, outlet: "0.p", inlet: "10.3", normal: [0, 1], gap: 1.25 });
  expect(placed.link.start[0]).toBeCloseTo(4.2045 - 50);
  expect(placed.link.start[1]).toBeCloseTo(-2.37 + 1.37);
  expect(placed.link.end[1]).toBeCloseTo(-2.37 + 1.37 + 0.72 + 1.25);
  expect(placed.room.y - placed.room.d / 2).toBeCloseTo(placed.link.end[1]);
  expect(placed.room).toMatchObject({ w: 6, d: 4.5, turn: 0 });
  expect(fitted.ids).toEqual([1, 10]);
  expect(neighboursOf(fitted)).toEqual({ 1: [], 10: [] });
  expect(freePorts(fitted)).toEqual([]);
});

test("a projected point follows either side continuously, clamps the gap and never confirms an invalid fit", () => {
  const port = fitDock(starter, draft, { point: [4.2045 - 37.8125, -2.37] });
  expect(port.joint).toMatchObject({ parent: "0.p", station: 37.8125, gap: 0 });
  const starboard = fitDock(starter, port, { point: [4.2045 - 45.1234, -40] });
  expect(starboard.joint).toMatchObject({ parent: "30.s", station: 45.1234, gap: 5, entry: "10.1" });
  expect(starboard.room.turn).toBe(0);
  expect(starboard.link.normal).toEqual([0, -1]);
  expect(fitDock(starter, starboard, { point: [NaN, 0] })).toBe(starboard);
  for (const station of [rules.start, rules.stern]) {
    const outside = fitDock(starter, starboard, { station });
    expect(outside.issue).toBeTruthy();
    expect(() => restorePlan([1, 10], [outside.joint])).toThrow();
  }
});

test("the same 30 by 9 hall is available in both local orientations and every unbuilt speciality", () => {
  for (const size of [{ w: 30, d: 9 }, { w: 9, d: 30 }]) {
    const { options, compatible } = buildOptions(starter, [], size);
    expect(compatible).toHaveLength(25);
    for (const [id, list] of options) {
      const preview = list[0]!;
      expect(preview.room).toMatchObject({ id, w: 30, d: 9 });
      expect(preview.joint).toMatchObject({ id, ...size });
      expect(preview.issue).toBeUndefined();
      const turned = fitDock(starter, preview, { rotate: true });
      expect(turned.issue).toBeTruthy();
      const again = fitDock(starter, turned, { rotate: true });
      expect(again.issue).toBeUndefined();
      expect(again.room.turn).toBe((preview.room.turn! + 2) % 4);
    }
  }
  const wide = fitDock(starter, draft, { w: 30 });
  const hall = fitDock(starter, fitDock(starter, wide, { d: 9 }), { station: 48 });
  expect(hall.issue).toBeUndefined();
  expect(fitDock(starter, hall, { gap: 1 }).issue).toBeUndefined();
  expect(fitDock(starter, hall, { gap: 5 }).issue).toBeTruthy();
  // A wider hall has to dock on the outside of a side passage.
  const outside = buildOptions(starter, [], { w: 30, d: 30 }).options.get(3)![0]!;
  expect(["29.p", "30.s"]).toContain(outside.joint.parent);
  expect(outside.issue).toBeUndefined();
  expect(buildOptions(starter, [], { w: rules.maxSide + 1, d: 30 }).compatible).toEqual([]);
});

test("the room-to-room hatch follows a rotated parent and survives loading without an extra station", () => {
  const parent = fitDock(starter, draft, { rotate: true });
  const base = restorePlan([1, 10], [parent.joint]);
  const second = buildOptions(base, [], { w: 5.5, d: 4.2 }).options.get(3)![0]!;
  const docked = fitDock(base, second, { parent: "10.1" });
  expect(docked.link).toMatchObject({ a: 10, b: 3, normal: [-1, 0], inlet: "3.0", outlet: "10.1" });
  expect(docked.joint).not.toHaveProperty("station");
  expect(docked.link.start[0]).toBeCloseTo(parent.room.x - parent.room.w / 2);
  expect(docked.room.x + docked.room.w / 2).toBeCloseTo(docked.link.start[0] - 0.72);
  const dragged = fitDock(base, second, { point: [docked.room.x, docked.room.y] });
  expect(dragged.joint).toEqual(docked.joint);
  const restored = restorePlan([1, 10, 3], [parent.joint, dragged.joint]);
  expect(restored.rooms.find((r) => r.id === 3)).toEqual(docked.room);
  expect(neighboursOf(restored)).toEqual({ 1: [], 10: [3], 3: [10] });
  expect(() => resolveJoint(base, { ...docked.joint, station: 50 })).toThrow();
  expect(() => resolveJoint(restored, { ...docked.joint, id: 4, entry: "4.0" })).toThrow();
});

test("a hatch through an occupied wall or passage is rejected, the other side is independent", () => {
  const next = { ...joint, id: 2, entry: "2.3" };
  expect(resolveJoint(fitted, next).issue).toBeTruthy();
  const separate = fitDock(fitted, resolveJoint(fitted, next), { parent: "0.s" });
  expect(separate.issue).toBeUndefined();
  expect(resolveJoint(fitted, { ...next, station: 56.36 }).issue).toBeUndefined();
  expect(resolveJoint(fitted, { ...next, station: 56.359 }).issue).toBeTruthy();
  expect(() => resolveJoint(fitted, { ...next, parent: "10.3", station: undefined })).toThrow();
  expect(() => resolveJoint(fitted, { id: 2, parent: "1.2", entry: "2.1", gap: 0 })).toThrow();
  expect(() => resolveJoint(resolvePlan(2), next)).toThrow();
});

test("an order cannot forge a direct 01 link, unknown wall, dimensions, station, gap or additional entrance", () => {
  for (const invalid of [
    { parent: "1.0", station: undefined }, { parent: "0.0" }, { entry: "10.4" }, { entry: "11.1" },
    { w: undefined }, { w: 3.69 }, { d: 70.01 }, { d: Infinity }, { w: NaN },
    { station: undefined }, { station: 0 }, { station: Infinity },
    { gap: -1 }, { gap: 5.01 }, { gap: 0.12345 }, { gap: NaN },
    { connections: [{ parent: "0.p", entry: "10.2" }] },
  ]) expect(() => resolveJoint(starter, { ...joint, ...invalid })).toThrow();
});

test("wall grips resize against a fixed far edge on the passage and keep the attached inlet centred", () => {
  const { room } = draft;
  const right = fitDock(starter, draft, { point: [room.x + 5, room.y], edge: 0 });
  expect(right.joint).toMatchObject({ w: 8, d: 4.5, station: 49 });
  expect(right.room.x - right.room.w / 2).toBeCloseTo(room.x - room.w / 2);
  expect(right.link.end[0]).toBeCloseTo(right.room.x);
  const left = fitDock(starter, right, { point: [room.x - 5, room.y], edge: 2 });
  expect(left.joint).toMatchObject({ w: 10, d: 4.5, station: 50 });
  expect(left.room.x + left.room.w / 2).toBeCloseTo(room.x + 5);
  const outer = fitDock(starter, left, { point: [room.x, left.link.end[1] + 6.125], edge: 1 });
  expect(outer.joint.d).toBe(6.125);
  expect(outer.link.end).toEqual(left.link.end);
  const inner = fitDock(starter, outer, { point: [room.x, left.link.end[1] + 2], edge: 3 });
  expect(inner.joint).toMatchObject({ gap: 2, w: 10, d: 6.125 });
  expect(fitDock(starter, inner, { point: [0, 100], edge: 3 }).joint.gap).toBe(5);
  expect(fitDock(starter, inner, { point: [0, -100], edge: 3 }).joint.gap).toBe(0);
  expect(fitDock(starter, inner, { point: [0, -100], edge: 1 }).joint.d).toBe(3.7);
  expect(fitDock(starter, inner, { point: [0, 100], edge: 1 }).issue).toBeTruthy();
  expect(fitDock(starter, inner, { point: [0, 100], edge: 4 })).toBe(inner);
});

test("a rotated room resizes in local axes and a neighbouring room cannot shift its parent's hatch", () => {
  const turn = fitDock(starter, draft, { rotate: true });
  const sized = fitDock(starter, turn, { point: [turn.room.x + 3, turn.room.y], edge: 0 });
  expect(sized.joint).toMatchObject({ w: 6, d: 5.25 });
  const neighbour = resolveJoint(fitted, { id: 3, w: 5, d: 4.5, parent: "10.2", entry: "3.0", gap: 0 });
  const wider = fitDock(fitted, neighbour, { point: [neighbour.room.x, neighbour.room.y + 3], edge: 1 });
  expect(wider.room).toMatchObject({ y: neighbour.room.y, d: 6 });
  expect(wider.link.start).toEqual(neighbour.link.start);
  expect(wider.link.end).toEqual(neighbour.link.end);
  expect(wider.joint).not.toHaveProperty("station");
});

test("only unused hatches can close, rotate with their wall and remain unavailable to later orders", () => {
  const sealed = fitDock(starter, draft, { toggleHatch: 0 });
  expect(sealed.room.closed).toEqual([0]);
  expect(fitDock(starter, sealed, { toggleHatch: 3 })).toBe(sealed);
  expect(fitDock(starter, sealed, { toggleHatch: 0 }).joint).not.toHaveProperty("closed");
  const rotated = fitDock(starter, sealed, { rotate: true });
  expect(rotated.joint.closed).toEqual([0]);
  const moved = fitDock(starter, rotated, { point: [-35, 2] });
  expect(moved.joint.closed).toEqual([0]);
  const save = restorePlan([1, 10], [moved.joint]);
  const adjacent = { id: 3, w: 4, d: 4, parent: "10.0", entry: "3.3", gap: 0 };
  expect(() => resolveJoint(save, adjacent)).toThrow();
  const opened = fitDock(starter, moved, { toggleHatch: 1 });
  expect(opened.room.closed).toBeUndefined();
  expect(() => resolveJoint(restorePlan([1, 10], [opened.joint]), adjacent)).not.toThrow();
  const switched = fitDock(starter, rotated, { parent: "0.s" });
  expect(switched.joint.entry).toBe("10.0");
  expect(switched.joint.closed).toBeUndefined();
  for (const closed of [[3], [1, 1], [0, 1, 2, 3], [-1], [0.5], [4], [NaN]])
    expect(() => restorePlan([1, 10], [{ ...joint, closed }])).toThrow();
});

test("old central passages retain their rooms, including one near the former stern", () => {
  const plan = restorePlan([1, 10, 12, 3], [
    { id: 10, parent: "0.p", entry: "10.3", station: 48, gap: 0, w: 56, d: 4.5, closed: [0, 1, 2] },
    { id: 12, parent: "0.s", entry: "12.1", station: 48, gap: 0, w: 56, d: 4.5, closed: [0, 2, 3] },
    { id: 3, parent: "0.p", entry: "3.3", station: 78.21, gap: 0, w: 3.7, d: 3.7 },
  ]);
  expect(plan.rooms.find((room) => room.id === 3)?.x).toBeCloseTo(4.2045 - 78.21);
  expect(initialOptions(plan, [], { w: 6, d: 4.5 }).compatible).toContain(4);
});

// Fill both inner spans and both outboard sides except for one slot at midship.
function packed(gap: number) {
  let next = 2;
  const joints = ["0.p", "0.s", "29.p", "30.s"].flatMap((parent) => {
    const inner = parent.startsWith("0.");
    const start = inner ? rules.crossings[0]!.station + rules.lane : rules.start;
    const end = inner ? rules.crossings[1]!.station - rules.lane : rules.stern;
    const w = (end - start - gap) / 2;
    return [start + w / 2, end - w / 2].map((station) => {
      const id = next++, port = parent.endsWith("p");
      return { id, parent, entry: id + (port ? ".3" : ".1"), station, gap: 0, w, d: 10,
        closed: port ? [0, 1, 2] : [0, 2, 3] };
    });
  });
  const ends = ["29.0", "29.2", "30.0", "30.2"].map((parent, i) => {
    const id = 11 + i, bow = parent.endsWith(".0");
    return { id, parent, entry: id + (bow ? ".2" : ".0"), gap: 0, w: 6, d: 4.5,
      closed: bow ? [0, 1, 3] : [1, 2, 3] };
  });
  const all = [...joints, ...ends];
  return restorePlan([1, ...all.map((j) => j.id)], all);
}

test("initial fitting uses the smallest legal square only when the standard room cannot fit", () => {
  const preferred = { w: 6, d: 4.5 };
  const plan = packed(4.8);
  expect(firstFit(plan, 10, preferred)).toBeUndefined();
  expect(buildOptions(plan, [], preferred).compatible).toEqual([]);
  const minimum = { w: rules.minSide, d: rules.minSide };
  expect(firstFit(plan, 10, minimum)).toBeDefined();
  const { options, compatible } = initialOptions(plan, [], preferred);
  expect(compatible).toContain(10);
  expect(options.get(10)?.[0]?.joint).toMatchObject({ id: 10, ...minimum });
  expect(compatible).toHaveLength(13);
  expect(initialOptions(starter, [], preferred).options.get(10)?.[0]?.joint).toMatchObject(preferred);
  expect(initialOptions(packed(4), [], preferred).compatible).toEqual([]);
});
