import * as T from "three";
import { expect, test } from "vitest";
import type { Furnishing, FurnitureMove } from "@contract";
import inventory from "../../ui/web/assets/models/furniture.json";
import { partition } from "../../ui/web/bridge/assembly";
import { attach, fits, freePorts, relocate, restorePlan, rotated, spans } from "../../ui/web/bridge/docking";
import { furnishings, pose } from "../../ui/web/bridge/furnishings";
import { clearsHull, layout } from "../../ui/web/bridge/hull/profile";
import { install } from "../../ui/web/bridge/installation";
import type { Plan } from "../../ui/web/bridge/plan";
import { surface } from "../../ui/web/bridge/surface";

const atPort = (entry: string) =>
  restorePlan([1, 10], [{ id: 10, parent: "1.2", entry, gap: 0 }]);

test("either end of the side berth leaves a real aft socket and the drive follows the new stern", () => {
  for (const end of ["10.0", "10.1"]) {
    const pair = atPort(end);
    const available = freePorts(pair).filter((p) => p.id === 1);
    expect(available.map((p) => p.key)).toEqual(["1.0", "1.1"]);
    expect(install(pair, [])(1, 138)).toBe(true);
    const aft = fits(pair, 4).find((p) => p.out.key === "1.0")!;
    expect(aft).toBeDefined();
    const complete = attach(pair, aft);
    const texture = new T.Texture();
    const material = surface(new T.Matrix4(), texture, texture, texture, texture);
    expect(install(complete, [material])(1, 138)).toBe(false);
    const berth = complete.rooms.find((r) => r.id === 10)!;
    // Points on the actual outer returns that used to enter the walkable
    // rectangle when a side attachment and the aft passage met.
    const corner: [number, number] = end === "10.0" ? [-3.3638, 0.074] : [-1.576, 0.0601];
    const [u, v] = rotated([corner[0] - berth.x, corner[1] - berth.y], (4 - berth.turn!) % 4);
    const cuts = material.uniforms.doors!.value as T.Vector4[];
    const covers = (x: number, y: number) =>
      cuts.slice(40, 44).some((rect) => Math.abs(x - rect.x) < rect.z && Math.abs(y + rect.y) < rect.w);
    expect(covers(berth.source!.x + u, berth.source!.y + v)).toBe(true);
    expect(covers(berth.source!.x, berth.source!.y)).toBe(false);
    material.dispose();
    texture.dispose();
    const drive = layout(complete);
    expect(drive.extension).toBe(true);
    expect(drive.thrusters).toHaveLength(2);
    for (const t of drive.thrusters) {
      expect(t.x).toBeLessThan(aft.room.x - aft.room.w / 2);
      expect(clearsHull(t, spans(complete))).toBe(true);
    }
  }
});

test("the pivot moves to the recipient exactly once, and storage hides only that group", () => {
  const original = atPort("10.1");
  const room = original.rooms.find((r) => r.id === 10)!;
  const source = inventory.entries.find((e) => e.code === 2)! as Furnishing;
  const move: FurnitureMove = { code: 2, room: 10, x: -5.06, y: -3.34, turn: 3, source };
  const [, turn, dx, dz] = pose(move);
  const [x, y] = rotated(source.pivot, turn);
  const [a, b] = relocate(room, [x + dx, y - dz]);
  const [u, v] = relocate(room, [move.x, move.y]);
  expect(a).toBeCloseTo(u);
  expect(b).toBeCloseTo(v);
  const parts = furnishings(new T.Group());
  const g = new T.BufferGeometry();
  const colors = new Uint8Array([2, 255].flatMap((code) => Array(3).fill([1, 140, 1, code]).flat()));
  g.setAttribute("color", new T.BufferAttribute(colors, 4, true));
  g.setIndex([0, 1, 2, 3, 4, 5]);
  const select = partition(g);
  function show(plan: Plan) {
    parts.mount(plan);
    select(parts.visible(plan, install(plan, [])));
    return Array.from(g.index!.array.slice(0, g.drawRange.count));
  }
  expect(show({ ...original, furniture: [move] })).toEqual([0, 1, 2, 3, 4, 5]);
  expect(show({ ...original, furniture: [{ ...move, hidden: true }] })).toEqual([3, 4, 5]);
  expect(show(original)).toEqual([0, 1, 2, 3, 4, 5]);
  parts.dispose();
  g.dispose();
});
