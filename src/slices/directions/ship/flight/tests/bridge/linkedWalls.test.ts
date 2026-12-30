import { expect, test } from "vitest";
import { neighboursOf, resolveJoint, resolvePlan, restorePlan } from "../../ui/web";
import { fitDock } from "../../ui/web/bridge/fitDock";
import { fixedHatches, roomHatches } from "../../ui/web/bridge/keel";
import { endLabel, endPorts, projectedPorts } from "../../ui/web/bridge/passages";
import { cameraOrders } from "../../ui/web/bridge/shipOrders";
import { startingCamera, type Yard } from "../../ui/web/bridge/orbit";
import rules from "../../../shipyard/contract/keel.json";

const plan = resolvePlan(1);
const base = { id: 3, parent: "29.s", entry: "3.1", station: 14, gap: 0, w: 6, d: 11.82 };
const centre = { parent: "0.p", entry: "3.3" };
const bow = { parent: "31.2", entry: "3.0" };
const triple = { ...base, connections: [centre, bow] };

test("the three entrances in the yard receipt use one fitted room, correct sleeves and one worker preview", () => {
  const p = resolveJoint(plan, triple);
  expect(p.room.x).toBeCloseTo(-9.7955);
  expect(p.room.y).toBeCloseTo(5.63);
  const links = [p.link, ...p.additional];
  expect(links.map((l) => l.outlet)).toEqual(["29.s", "0.p", "31.2"]);
  expect(links.map((l) => l.inlet)).toEqual(["3.1", "3.3", "3.0"]);
  expect(links.map((l) => l.normal)).toEqual([[0, -1], [0, 1], [-1, 0]]);
  for (const l of links) {
    const gap = l.a === 31 ? .51 : 0;
    expect(l.gap).toBeCloseTo(gap);
    expect(Math.hypot(l.start[0] - l.end[0], l.start[1] - l.end[1])).toBeCloseTo(gap + rules.sleeve);
  }
  const restored = restorePlan([1, 3], [triple]);
  expect(restored.links).toEqual(links);
  expect(roomHatches(restored).map((port) => port.key)).toEqual(["3.2"]);
  expect(restorePlan([1, 3], [base]).links).toEqual([p.link]);
  expect(restorePlan([1, 3], [{ ...base, connections: [] }]).links).toEqual([p.link]);
  const pilot = startingCamera();
  pilot.yard = { plan, placement: p } as Yard;
  const orders = cameraOrders({ clientWidth: 900, clientHeight: 600 } as HTMLElement, pilot, new Map());
  expect(orders().at(-1)?.placement).toMatchObject({
    room: { id: 3 }, link: { a: 29, b: 3 }, valid: true,
    additional: [{ a: 0, b: 3, gap: expect.closeTo(0) }, { a: 31, b: 3, gap: expect.closeTo(.51) }],
  });
});

test("a drag meets the centre or crossing sleeve and a tap can close and restore each door independently", () => {
  const start = resolveJoint(plan, { ...base, d: 4.5 });
  const long = fitDock(plan, start, { edge: 3, point: [start.room.x, -1.1] });
  expect(long.joint).toEqual({ ...base, connections: [centre] });
  const joined = fitDock(plan, long, { toggleHatch: 0 });
  expect(joined.joint).toEqual(triple);
  const closed = fitDock(plan, joined, { toggleHatch: 3 });
  expect(closed.joint).toEqual({ ...base, connections: [bow], closed: [3] });
  expect(fitDock(plan, closed, { toggleHatch: 3 }).joint).toEqual(triple);
  const across = fitDock(plan, long, { edge: 0, point: [-5.4, long.room.y] });
  expect(across.joint).toMatchObject({ w: 6.51, station: 13.745, connections: [centre, bow] });
  expect(across.additional[1]?.gap).toBeCloseTo(0);
  expect(across.room.x - across.room.w / 2).toBeCloseTo(long.room.x - long.room.w / 2);
  const moved = fitDock(plan, joined, { station: 44 });
  expect(moved.joint).toEqual({ ...base, station: 44, connections: [centre] });
  expect(fitDock(plan, moved, { d: 4.5 }).joint).not.toHaveProperty("connections");
});

test("closing the primary of a three-door hall promotes an attached run without moving the room", () => {
  const before = resolveJoint(plan, triple);
  const after = fitDock(plan, before, { toggleHatch: 1 });
  expect(after.joint).toEqual({ ...base, ...centre, closed: [1], connections: [bow] });
  expect(after.room).toMatchObject({ w: 6, d: 11.82, turn: 0, closed: [1] });
  expect(after.room.x).toBeCloseTo(before.room.x, 10);
  expect(after.room.y).toBeCloseTo(before.room.y, 10);
  expect(after.additional[0]?.gap).toBeCloseTo(.51);
  expect(restorePlan([1, 3], [after.joint]).links.map((l) => l.outlet)).toEqual(["0.p", "31.2"]);
  expect(fitDock(plan, after, { toggleHatch: 3 })).toBe(after);
  const reopened = fitDock(plan, after, { toggleHatch: 1 });
  expect(reopened.joint.connections).toEqual([{ parent: "29.s", entry: "3.1" }, bow]);
  expect(reopened.joint.closed).toBeUndefined();
  const shorter = resolveJoint(plan, { ...triple, d: 10 });
  const dragged = fitDock(plan, shorter, { point: [shorter.room.x, shorter.link.end[1] - .5], edge: 1 });
  expect(dragged.joint).toMatchObject({ parent: "29.s", gap: .5, connections: [centre, bow] });
  expect(fitDock(plan, dragged, { toggleHatch: 1 }).joint).toMatchObject({ ...centre, gap: 1.32 });
});

test("a half-step station never leaves a tiny gap or overlap at the crossbar", () => {
  for (const w of [6.0001, 6.0002, 6.001]) {
    const start = resolveJoint(plan, { ...base, w });
    const stretched = fitDock(plan, start, { edge: 0, point: [-5.4, start.room.y] });
    expect(stretched.issue).toBeUndefined();
    expect(stretched.additional[0]?.outlet).toBe("31.2");
    expect(stretched.additional[0]?.gap).toBeCloseTo(0, 8);
  }
});

test("a fourth door can use a free aligned room hatch, including local wall numbers after rotation", () => {
  const left = { ...base, station: 20.72, id: 10, entry: "10.1" };
  const before = restorePlan([1, 10], [left]);
  const fourth = fitDock(before, resolveJoint(before, triple), { toggleHatch: 2 });
  expect(fourth.additional.map((l) => l.outlet)).toEqual(["0.p", "31.2", "10.0"]);
  const after = restorePlan([1, 10, 3], [left, fourth.joint]);
  expect(neighboursOf(after)).toEqual({ 1: [], 10: [3], 3: [10] });
  expect(() => restorePlan([1, 10, 3], [{ ...left, closed: [0] }, fourth.joint])).toThrow();
  const turned = resolveJoint(plan, { ...base, w: base.d, d: base.w, entry: "3.0" });
  const tap = fitDock(plan, turned, { toggleHatch: 3 });
  expect(tap.joint.connections).toEqual([{ parent: "0.p", entry: "3.2" }]);
  expect(fitDock(plan, tap, { toggleHatch: 3 }).joint.closed).toEqual([2]);
  expect(fitDock(plan, tap, { rotate: true }).additional).toEqual([]);
});

test("rejects forged, repeated, obstructed, too long, sealed and non-facing entrances", () => {
  for (const invalid of [
    { closed: [0] }, { closed: [3] }, { d: 11.83 }, { d: 6.81 }, { station: 28 },
    { connections: [bow, bow] }, { connections: [centre, { parent: "31.2", entry: "3.3" }] },
    { connections: [{ parent: "31.0", entry: "3.0" }] }, { connections: [{ parent: "29.s", entry: "3.1" }] },
    { connections: [{ parent: "1.2", entry: "3.3" }] }, { connections: [{ parent: "31.2", entry: "4.0" }] },
  ]) expect(() => restorePlan([1, 3], [{ ...triple, ...invalid }])).toThrow();
  const obstacle = { id: 10, parent: "0.p", entry: "10.3", station: 50, gap: 0, w: 4, d: 3.7 };
  const full = restorePlan([1, 10], [obstacle]);
  const above = { ...base, d: 7, station: 50 };
  expect(resolveJoint(full, above).issue).toBeUndefined();
  expect(() => resolveJoint(full, { ...above, connections: [centre] })).toThrow();
});

test("both faces of each side run can reach the appropriate forward and aft crossings", () => {
  for (const { id, station, to } of rules.crossings) {
    const forward = station < 50, port = to === 29;
    const parent = port ? "29.s" : "30.p";
    const side = { ...base, parent, entry: port ? "3.1" : "3.3", station: station + (forward ? 5.6 : -5.6) };
    const cross = { parent: id + (forward ? ".2" : ".0"), entry: forward ? "3.0" : "3.2" };
    const p = fitDock(plan, resolveJoint(plan, side), { toggleHatch: forward ? 0 : 2 });
    expect(p.joint.connections).toEqual([cross]);
    expect(p.additional[0]?.gap).toBeCloseTo(.51);
    expect(restorePlan([1, 3], [p.joint]).links).toEqual([p.link, ...p.additional]);
  }
});

test("separate hatches can use the same face of a crossing without sharing the same floor", () => {
  const first = { ...base, d: 4.5, connections: [bow] };
  const next = { ...first, id: 10, parent: "0.p", entry: "10.3", connections: [{ parent: "31.2", entry: "10.0" }] };
  const mouths = restorePlan([1, 3, 10], [first, next]).links.filter((l) => l.outlet === "31.2");
  expect(mouths).toHaveLength(2);
  expect(mouths[0]!.start[1] - mouths[1]!.start[1]).toBeGreaterThan(2 * rules.crossing);
});

test("four end ports match the selector, cap and room-centre pointer, each reserved once", () => {
  expect(new Set(endPorts.map(endLabel)).size).toBe(4);
  const start = resolveJoint(plan, { ...base, d: 4.5 });
  for (const port of endPorts) {
    const p = fitDock(plan, start, { parent: port.key });
    expect(p.issue).toBeUndefined();
    expect(p.joint).not.toHaveProperty("station");
    expect(p.joint.entry).toBe(port.direction === 0 ? "3.2" : "3.0");
    expect(fitDock(plan, start, { point: port.point }).joint).toEqual(p.joint);
    expect(fitDock(plan, start, { point: [p.room.x, p.room.y] }).joint).toEqual(p.joint);
    const saved = restorePlan([1, 3], [p.joint]);
    expect(fixedHatches(saved).some((h) => h.key === port.key)).toBe(false);
    expect(() => resolveJoint(saved, { ...p.joint, id: 10, entry: "10.2" })).toThrow();
    expect(() => resolveJoint(plan, { ...p.joint, station: 45 })).toThrow();
    const max = port.direction === 0 ? 11.9655 : 7;
    expect(fitDock(plan, p, { w: max }).issue).toBeUndefined();
    expect(fitDock(plan, p, { w: max + .001 }).issue).toBeTruthy();
    expect(fitDock(plan, p, { d: 30 }).issue).toBeTruthy();
  }
});

test("a cross passage is available only where the complete sill fits", () => {
  const offered = (offset: number) =>
    projectedPorts(rules.home[0]!, rules.home[1]! + offset).some(port => port.key === "31.0");
  expect(offered(13.08)).toBe(false);
  expect(offered(13.01)).toBe(true);
});
