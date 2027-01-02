import { expect, test } from "vitest";
import rules from "../../../shipyard/contract/keel.json";
import { neighboursOf, resolveJoint, resolvePlan, restorePlan } from "../../ui/web";
import { buildOptions } from "../../ui/web/bridge/yard";
import { fitDock } from "../../ui/web/bridge/fitDock";
import { freePorts } from "../../ui/web/bridge/docking";
import { roomHatches } from "../../ui/web/bridge/keel";
import { passageWalls, wallLabel } from "../../ui/web/bridge/passages";

const starter = resolvePlan(1);
const start = { id: 10, entry: "10.3", parent: "0.p", station: 42.25, gap: 0, w: 6, d: 4.5 };
const draft = resolveJoint(starter, start);
const x0 = rules.home[0]!, y0 = rules.home[1]!;

// The same six outlets as the shipyard receipt. Keep concrete IDs in this
// contract test to check suffix polarity even if the array order changes.
const sides = [
  ["0.p", 0, 1], ["0.s", 0, -1],
  ["29.p", 29, 1], ["29.s", 29, -1],
  ["30.p", 30, 1], ["30.s", 30, -1],
] as const;

test.each(sides)("the selector and a projected deck point choose the same %s wall", (parent, run, side) => {
  const y = y0 + rules.passages.find((lane) => lane.id === run)!.offset;
  const chosen = fitDock(starter, draft, { parent });
  expect(chosen.issue).toBeUndefined();
  expect(chosen.link).toMatchObject({ a: run, normal: [0, side], outlet: parent, inlet: side > 0 ? "10.3" : "10.1" });
  expect(chosen.joint.station).toBe(start.station);
  expect(chosen.link.start[1]).toBeCloseTo(y + side * rules.face);
  expect(chosen.link.end[1]).toBeCloseTo(y + side * (rules.face + rules.sleeve));
  const dragged = fitDock(starter, draft, { point: [x0 - start.station, y + side * rules.face] });
  expect(dragged.joint).toEqual(chosen.joint);

  const moved = fitDock(starter, dragged, { point: [x0 - 37.1234, chosen.room.y + side * 1.25] });
  expect(moved.joint).toMatchObject({ parent, station: 37.1234, gap: 1.25 });
  const turn = fitDock(starter, moved, { rotate: true });
  expect(turn.room).toMatchObject({ w: start.d, d: start.w, turn: 1 });
  const resized = fitDock(starter, turn, { edge: 0, point: [turn.room.x + turn.room.w / 2 + 1, turn.room.y] });
  expect(resized.joint).toMatchObject({ parent, station: 36.6234, d: start.d + 1, gap: 1.25 });
  const gap = fitDock(starter, resized, { edge: side > 0 ? 3 : 1,
    point: [resized.room.x, y + side * (rules.face + rules.sleeve + 4.5)] });
  expect(gap.joint).toMatchObject({ parent, gap: 4.5 });
  expect(gap.issue).toBeUndefined();
  const plan = restorePlan([1, 10], [gap.joint]);
  expect(plan.links).toEqual([gap.link]);
  expect(plan.ids).toEqual([1, 10]);
  expect(neighboursOf(plan)).toEqual({ 1: [], 10: [] });
  expect(freePorts(plan)).toEqual([]);
});

test("six distinct labels and a full deck of neighbouring rooms do not create paid infrastructure", () => {
  expect(new Set(passageWalls.map(wallLabel)).size).toBe(6);
  const joints = sides.map(([parent, , sign], i) => ({
    ...start, parent, id: i + 10, entry: (i + 10) + (sign > 0 ? ".3" : ".1"),
  }));
  const ids = [1, ...joints.map(j => j.id)];
  const plan = restorePlan(ids, joints);
  expect(plan.ids).toEqual(ids);
  expect(plan.links.map(l => l.outlet)).toEqual(sides.map(([key]) => key));
  expect(Object.values(neighboursOf(plan)).flat()).toEqual([]);
  expect(buildOptions(plan, [], { w: 6, d: 4.5 }).compatible).toHaveLength(19);
});

test("the crossings exclude overlapping rooms only on their inner sides at either end", () => {
  for (const station of [rules.start + rules.minSide / 2, rules.stern - rules.minSide / 2]) {
    for (const [parent, , sign] of sides) {
      const joint = { ...start, station, parent, w: rules.minSide, entry: sign > 0 ? "10.3" : "10.1" };
      const outside = parent === "29.p" || parent === "30.s";
      expect(!resolveJoint(starter, joint).issue).toBe(outside);
      if (outside) {
        // The room can overhang the end of its run. The hatch still has
        // to leave the original clearance at both ends of the wall.
        const past = station < start.station ? rules.start + rules.crossing - .01 : rules.stern - rules.crossing + .01;
        expect(resolveJoint(starter, { ...joint, station: past + (past < start.station ? .02 : -.02) }).issue).toBeUndefined();
        expect(resolveJoint(starter, { ...joint, station: past }).issue).toBeTruthy();
      }
    }
  }
  for (const parent of ["31.p", "32.s", "33.0", "34.p", "28.s", "29.1", "30.0", "29.x"]) {
    expect(() => resolveJoint(starter, { ...start, parent })).toThrow();
  }
  expect(() => resolveJoint(starter, { ...start, parent: "29.s", station: undefined })).toThrow();
});

test("the outer wall can take a maximum-sized hall and the inner wall must keep the next lane free", () => {
  const large = { w: rules.maxSide, d: rules.maxSide };
  const shape = buildOptions(starter, [], large).options.get(3)![0]!;
  expect(shape.issue).toBeUndefined();
  expect(["29.p", "30.s"]).toContain(shape.joint.parent);
  expect(fitDock(starter, shape, { parent: "0.p" }).issue).toBeTruthy();
  const width = rules.passages[1]!.offset - rules.face - rules.sleeve - rules.lane;
  expect(fitDock(starter, draft, { d: width }).issue).toBeUndefined();
  expect(fitDock(starter, draft, { d: width + rules.touch + .001 }).issue).toBeTruthy();
});

test("a closed wall on an outboard parent rejects a later child, other walls work without a station", () => {
  const parent = fitDock(starter, draft, { parent: "29.p" });
  const closed = fitDock(starter, parent, { toggleHatch: 2 });
  const plan = restorePlan([1, 10], [closed.joint]);
  expect(roomHatches(plan).map(port => port.key)).toEqual(["10.0", "10.1"]);
  const next = { id: 12, parent: "10.0", entry: "12.2", w: 6, d: 4.5, gap: 0 };
  const child = resolveJoint(plan, next);
  expect(child.issue).toBeUndefined();
  expect(() => resolveJoint(plan, { ...next, parent: "10.2" })).toThrow();
  const both = restorePlan([1, 10, 12], [closed.joint, next]);
  expect(neighboursOf(both)).toEqual({ 1: [], 10: [12], 12: [10] });
});

test("sliding at full gap keeps the inlet and sealed wall until crossing the limit or choosing another wall", () => {
  for (const [parent, other] of [["0.p", "29.s"], ["0.s", "30.p"], ["29.s", "0.p"], ["30.p", "0.s"]] as const) {
    const side = parent.endsWith("p") ? 1 : -1;
    const placed = resolveJoint(starter, { ...start, parent, gap: 5, entry: side > 0 ? "10.3" : "10.1",
      closed: [side > 0 ? 1 : 3] });
    const x = x0 - 48, y = placed.room.y;
    const moved = fitDock(starter, placed, { point: [x, y] });
    expect(moved.joint).toEqual({ ...placed.joint, station: 48 });
    const reached = fitDock(starter, moved, { point: [x, y + side * .01] });
    expect(reached.joint.parent).toBe(other);
    const chosen = fitDock(starter, moved, { parent: other });
    expect(chosen.joint.parent).toBe(other);
    const atWall = fitDock(starter, moved, { point: chosen.link.start });
    expect(atWall.joint).toMatchObject({ parent: other, gap: 0 });
    expect(atWall.joint.closed).toBeUndefined();
  }
});

test("only rounded interior floor span limits a long chain, including the far passage or opposite floor", () => {
  const chain = Array.from({ length: 13 }, (_, i) => ({
    id: i + 2, w: 6, d: 70, gap: 0, entry: (i + 2) + ".3",
    ...(i ? { parent: (i + 1) + ".1" } : { parent: "29.p", station: 50 }),
  }));
  const plan = restorePlan([1, ...chain.map(j => j.id)], chain);
  for (const end of [
    { parent: "14.1", entry: "15.3", d: 46.25 },
    { parent: "30.s", entry: "15.1", station: 50, d: 45.78 },
  ]) {
    const joint = { ...end, id: 15, w: 6, gap: 0 };
    expect(resolveJoint(plan, joint).issue).toBeUndefined();
    expect(resolveJoint(plan, { ...joint, d: joint.d + .00004 }).issue).toBeUndefined();
    expect(resolveJoint(plan, { ...joint, d: joint.d + .00006 }).issue).toBeTruthy();
  }
});
