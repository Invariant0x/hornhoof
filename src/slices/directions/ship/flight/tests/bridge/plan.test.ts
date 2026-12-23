import { expect, test } from "vitest";
import { order, rooms, resolvePlan, resolveSelection, type Point } from "../../ui/web/bridge/plan";

const full = resolvePlan(26);
const roomById = new Map(rooms.map((room) => [room.id, room]));
const sign = (id: number, point: Point) => [id, ...point].join("/");

test("all 26 sizes keep a route to the cockpit and seal only unpaired ports", () => {
  expect(new Set(order)).toEqual(new Set(Array.from({ length: 26 }, (_, i) => i + 1)));
  expect(new Set(rooms.map((r) => r.name)).size).toBe(26);
  expect(full.closed).toEqual([]);
  const ports = full.links.flatMap(({ a, b, start, end }) => [sign(a, start), sign(b, end)]);
  expect(new Set(ports).size).toBe(ports.length);
  const pairs = full.links.map(({ a, b }) => [Math.min(a, b), Math.max(a, b)].join("/"));
  expect(new Set(pairs).size).toBe(pairs.length);
  const assembled = order.map((_, i) => resolveSelection(order.slice(0, i + 1).reverse()));
  const remaining = [...full.ids];
  while (remaining.length) {
    const plan = resolvePlan(remaining.length);
    expect(plan).toEqual(assembled.pop());
    expect(plan.ids).toEqual(remaining);
    expect(plan.hasGallery).toBe(remaining.some((id) => [13, 17, 24].includes(id)));
    expect(plan.links).toEqual(
      full.links.filter((l) => remaining.includes(l.a) && remaining.includes(l.b)),
    );
    const caps = plan.closed.map(({ id, peer, point }) => [id, peer, ...point]);
    const expected = full.links.flatMap(({ a, b, start, end }) => {
      if (remaining.includes(a) === remaining.includes(b)) return [];
      return remaining.includes(a) ? [[a, b, ...start]] : [[b, a, ...end]];
    });
    expect(caps).toEqual(expected);
    const reached = new Set<number>();
    function walk(id: number) {
      if (reached.has(id)) return;
      reached.add(id);
      for (const { a, b } of plan.links) {
        if (a === id) walk(b);
        if (b === id) walk(a);
      }
    }
    walk(1);
    expect(reached).toEqual(new Set(remaining));
    remaining.pop();
  }
});

test("arbitrary connected wings are valid, a disconnected cluster is not", () => {
  const bypass = resolveSelection([3, 15, 16, 12, 17, 1]);
  expect(bypass.ids).toEqual([1, 17, 3, 12, 15, 16]);
  expect(bypass.closed).toContainEqual({
    id: 3,
    peer: 24,
    point: [-11.035, 2.63],
    side: "east",
    builtIn: false,
  });
  expect(resolveSelection([14, 7, 8, 2, 1]).hasGallery).toBe(false);
  for (const ids of [[], [10], [1, 1], [1, 27], [1, 2.25], [1, 12, 11], [1, 24, 9]]) {
    expect(() => resolveSelection(ids)).toThrow(RangeError);
  }
  for (const n of [0, -1, 1.1, 27, NaN, Infinity]) expect(() => resolvePlan(n)).toThrow(RangeError);
});

// Axis-aligned bounding boxes conservatively cover the bevelled corners.
type Rect = [left: number, bottom: number, right: number, top: number];
function separate(a: Rect, b: Rect) {
  return a[2] <= b[0] + 1e-6 || b[2] <= a[0] + 1e-6 || a[3] <= b[1] + 1e-6 || b[3] <= a[1] + 1e-6;
}
const halfFrame = 0.754; // 1.22 m clear opening and a 0.144 m jamb on each side.
function checkFace(id: number, [px, py]: Point, horizontal: boolean, direction: number) {
  if (id === 1 && horizontal) {
    expect([px, py, direction]).toEqual([-0.819, 2.63, -1]); // Gallery, not the cockpit's main floor.
    return;
  }
  const { x, y, w, d } = roomById.get(id)!;
  const normal = horizontal ? px - x - (direction * w) / 2 : py - y - (direction * d) / 2;
  const margin = horizontal ? d / 2 - Math.abs(py - y) : w / 2 - Math.abs(px - x);
  const bevel = ({ 3: 1.9, 13: 0.85, 24: 0.24 } as Record<number, number>)[id] ?? 0.44;
  expect(Math.abs(normal), `port of ${id} is on the facing wall`).toBeLessThan(0.02);
  expect(margin - bevel, `opening in ${id} clears its corner`).toBeGreaterThan(halfFrame);
}

test("every external airlock joins facing walls without crossing another floor or airlock", () => {
  const boxes: Rect[] = [];
  for (const { x, y, w, d } of rooms) {
    const rect: Rect = [x - w / 2, y - d / 2, x + w / 2, y + d / 2];
    expect(boxes.every((box) => separate(rect, box))).toBe(true);
    boxes.push(rect);
  }
  // The built-in passage is part of 01 and overlaps 17 at its entrance.
  boxes.push([-0.819, -0.05, 1.325, 6.99]);
  expect(full.links.filter((l) => l.builtIn).map((l) => [l.a, l.b])).toEqual([
    [1, 10],
    [1, 13],
    [1, 17],
  ]);
  for (const { a, b, start, end, builtIn } of full.links) {
    if (builtIn) {
      expect(start).toEqual(end);
      continue;
    }
    const [x, y] = start,
      [u, v] = end;
    const horizontal = x < u && y === v;
    expect(horizontal || (x === u && y < v)).toBe(true);
    checkFace(a, start, horizontal, 1);
    checkFace(b, end, horizontal, -1);
    const span: Rect = horizontal
      ? [x, y - halfFrame, u, y + halfFrame]
      : [x - halfFrame, y, x + halfFrame, v];
    expect(
      boxes.every((box) => separate(box, span)),
      `airlock ${a} → ${b}`,
    ).toBe(true);
    boxes.push(span);
  }
});

import { layout, clearsHull } from "../../ui/web/bridge/hull/profile";
import { isPresent } from "../../ui/web/bridge/assembly";
test("a dedicated galley or mess replaces the starter kit, and removing it restores only its own furniture", () => {
  for (let n = 1; n <= 26; n++) {
    const plan = resolvePlan(n);
    const active = new Set(plan.ids);
    expect(layout(plan).thrusters.length).toBeGreaterThan(0);
    for (const room of [1, 10]) {
      if (!active.has(room)) continue;
      for (const other of room === 1 ? [11, 12] : [12]) {
        expect(isPresent(room, 128 + other, active)).toBe(!active.has(other));
        expect(isPresent(room, other, active)).toBe(active.has(other));
      }
    }
  }
});

import {
  previewDock,
  chooseConnections,
  resolveJoint,
  spans,
  attach,
  fits,
  freePorts,
  normals,
  place,
  portsById,
  restorePlan,
  worldPort,
} from "../../ui/web/bridge/docking";
test("each starter hatch accepts every type in any order, at zero or up to five metres", () => {
  const first = resolvePlan(1);
  const ports = freePorts(first);
  expect(ports.map((p) => p.direction).sort()).toEqual([1, 2, 3]);
  for (const id of order.slice(1)) {
    const choices = fits(first, id);
    expect(choices.length, "room " + id).toBe(3);
    for (const candidate of choices) {
      for (const d of [0, 1, 3, 5]) {
        const preview = place(first, candidate.out, candidate.entry, d);
        expect(preview.issue).toBeUndefined();
        const start = preview.out.point;
        const normal = normals[preview.out.direction]!;
        const end = worldPort(preview.room, preview.entry);
        expect(end.direction).toBe((preview.out.direction + 2) % 4);
        expect(end.point[0]).toBeCloseTo(start[0] + normal[0] * d, 6);
        expect(end.point[1]).toBeCloseTo(start[1] + normal[1] * d, 6);
        const installed = attach(first, preview);
        expect(installed.links).toHaveLength(1);
        expect(freePorts(installed).some((p) => p.key === candidate.out.key)).toBe(false);
      }
    }
  }
});
test("rotation about a chosen port, overlap rejection and persisted non-standard routes", () => {
  const base = resolvePlan(1);
  const side = freePorts(base)[1]!;
  const a = place(base, side, portsById.get(5)![0]!, 2);
  const second = attach(base, a);
  const option = fits(second, 13).find((item) => item.out.id === 5)!;
  const b = place(second, option.out, option.entry, 5);
  const plan = attach(second, b);
  const stored = restorePlan(plan.ids, [a.joint, b.joint]);
  expect(stored.links).toEqual(plan.links);
  expect(stored.rooms).toEqual(plan.rooms);
  expect(() => restorePlan(plan.ids, [a.joint, { ...b.joint, parent: side.key }])).toThrow();
  // Rotate the berths to the rear, then try to push the wide hall
  // through the northern corner of those berths.
  const berth = place(base, freePorts(base)[0]!, portsById.get(10)![1]!, 0);
  const hull = attach(base, berth);
  const north = freePorts(hull).find((p) => p.key === "1.2")!;
  const east = portsById.get(3)!.find((p) => p.direction === 0)!;
  const hit = place(hull, north, east, 0);
  expect(hit.issue).toMatch(/No room/);
  expect(() => attach(hull, hit)).toThrow();
  expect(place(hull, north, east, 4).issue).toBeUndefined();
});

test("a second door locks exactly on centre, can be declined and reopens only when saved", () => {
  const base = resolvePlan(1);
  const bow = { id: 26, parent: "1.0", entry: "26.31", gap: 3 };
  const hull = attach(base, resolveJoint(base, bow));
  const out = freePorts(hull).find((p) => p.key === "26.32")!;
  const entry = portsById.get(7)!.find((p) => p.key === "7.29")!;
  const pose = previewDock(hull, out, entry, 2);
  expect(pose.joint.gap).toBeCloseTo(2.035, 5);
  expect(pose.joint.connections).toEqual([{ parent: "1.2", entry: "7.21" }]);
  const link = pose.additional[0]!;
  expect(link.start[0]).toBeCloseTo(link.end[0], 6);
  const closed = chooseConnections(pose, new Set(["1.2"]));
  expect(restorePlan([1, 26, 7], [bow, closed.joint]).links).toHaveLength(2);
  const complete = restorePlan([1, 26, 7], [bow, pose.joint]);
  expect(complete.links).toHaveLength(3);
  expect(freePorts(complete).some((p) => p.key === "7.21" || p.key === "1.2")).toBe(false);
  expect(previewDock(hull, out, entry, 3).additional).toHaveLength(0);
  expect(() => resolveJoint(hull, { ...pose.joint, gap: 4 })).toThrow("Extra passage unavailable");
});
test("stern socket 1.0 stays dockable after 10 is fitted to 1.2, with the same keys", () => {
  const base = resolvePlan(1);
  const hull = attach(base, resolveJoint(base, { id: 10, parent: "1.2", entry: "10.0", gap: 0 }));
  const out = freePorts(hull).find((p) => p.key === "1.0")!;
  expect(out).toBeDefined();
  const ok = order
    .slice(1)
    .filter((id) => id !== 10)
    .some((id) => portsById.get(id)!.some((e) => !place(hull, out, e, 2).issue));
  expect(ok).toBe(true);
  expect(freePorts(base).some((p) => p.key === "1.0")).toBe(true);
});

test("a room around a corner also displaces obstructed plasma jets", () => {
  const joints = [
    { id: 2, parent: "1.1", entry: "2.27", gap: 0 },
    { id: 3, parent: "2.11", entry: "3.17", gap: 3 },
  ];
  const plan = restorePlan([1, 2, 3], joints);
  const h = layout(plan);
  expect(h.blocked.has(1)).toBe(true);
  expect(h.thrusters.length).toBeGreaterThan(0);
  expect(h.thrusters.every((t) => clearsHull(t, spans(plan)))).toBe(true);
  for (let count = 1; count <= 26; count++) {
    const current = resolvePlan(count);
    expect(layout(current).thrusters.every((t) => clearsHull(t, spans(current)))).toBe(true);
  }
});
