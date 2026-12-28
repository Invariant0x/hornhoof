import { shellBand } from "../ui/web/reach";
import * as T from "three";
import { expect, test, vi } from "vitest";
import { costume, crew, go, person, thing, world } from "./world";

vi.mock("#graphics", async (original) => ({
  ...(await original<typeof import("#graphics")>()),
  texture: () => new T.Texture(),
}));

const alone = new Set(["operator"]);
function holding(kind?: "book" | "tablet" | "mug", work = false) {
  const more = {
    holding: kind && "copy",
    work: work ? { id: "1", title: "Task" } : undefined,
  };
  return world([person("operator", 4, 2.37, more)], {
    things: kind ? [thing("copy", kind, { person: "operator" })] : [],
  });
}

test("both hands support the real book, slate and work display without entering the screen", () => {
  for (const portrait of [0, 43]) {
    for (const kind of ["book", "tablet", "work"] as const) {
      const team = crew();
      const work = kind === "work";
      const snapshot = holding(work ? undefined : (kind as "book" | "tablet"), work);
      const tick = (t: number) => team.advance(t, alone, { operator: { portrait } }, snapshot);
      tick(0);
      const actor = team.actors.get("operator")!;
      const mesh = costume(actor);
      const pos = mesh.geometry.getAttribute("position");
      const surfaces = mesh.geometry.getAttribute("surface");
      const hands = [];
      for (let i = 0; i < pos.count; i++) if (surfaces.getX(i) === 7) hands.push(i);
      const v = new T.Vector3(),
        inverse = new T.Matrix4();
      for (let frame = 0; frame < 20; frame++) {
        tick(30 + frame / 8);
        const item = work ? actor.getObjectByName("work-slate")! : team.items().group("copy")!;
        expect(item.visible).toBe(true);
        actor.updateMatrixWorld(true);
        item.updateWorldMatrix(true, true);
        inverse.copy(item.matrixWorld).invert().multiply(mesh.matrixWorld);
        const [width, depth] = work ? [0.22, 0.361] : kind === "book" ? [0.15, 0.21] : [0.17, 0.24];
        const support = [-Infinity, -Infinity];
        for (const i of hands) {
          mesh.applyBoneTransform(i, v.fromBufferAttribute(pos, i)).applyMatrix4(inverse);
          if (Math.abs(v.x) > width / 2 || Math.abs(v.z) > depth / 2) continue;
          const side = pos.getZ(i) < 0 ? 0 : 1;
          support[side] = Math.max(support[side]!, v.y + (work ? 0.0125 : 0));
        }
        for (const y of support) {
          expect(y, kind).toBeLessThan(0.001);
          expect(y, kind).toBeGreaterThan(-0.006);
        }
      }
    }
  }
});

test("the host's empty roster stays empty and an account switch reuses the actor and uniform", () => {
  const team = crew();
  const snapshot = holding();
  team.advance(0, new Set(), {}, snapshot);
  expect(team.actors.size).toBe(0);
  expect(team.report()).toEqual([]);
  const advance = (t: number, providerMark?: string) =>
    team.advance(t, alone, { operator: { portrait: 8, providerMark } }, snapshot);
  advance(1);
  const actor = team.actors.get("operator")!;
  const mesh = costume(actor);
  const tag = mesh.geometry.getAttribute("surface");
  const uv = mesh.geometry.getAttribute("uv");
  const jacket = Array.from({ length: tag.count }, (_, i) => i).find((i) => tag.getX(i) === 6)!;
  const base = uv.getY(jacket);
  advance(2, "data:image/svg+xml,%3Csvg/%3E");
  expect(uv.getY(jacket)).toBe(base + 64);
  advance(3, "data:image/svg+xml,%3Csvg%20/%3E");
  expect(uv.getY(jacket)).toBe(base + 128);
  advance(4);
  expect(uv.getY(jacket)).toBe(base);
  expect(team.actors.get("operator")).toBe(actor);
  expect(costume(actor)).toBe(mesh);
  team.advance(5, new Set(), {}, snapshot);
  expect(team.actors.size).toBe(0);
});

// Clearance from the mug in its own frame: positive is an air gap, negative puts skin inside.
function clearance(point: T.Vector3) {
  const r = Math.hypot(point.x, point.z);
  return Math.max(r - 0.046, -point.y, point.y - 0.09);
}

function carriedMug(actor: T.Group, mug: T.Group, fine: boolean) {
  const mesh = costume(actor);
  const pos = mesh.geometry.getAttribute("position");
  const material = mesh.geometry.getAttribute("surface");
  const arms: number[] = [];
  const joint = fine ? 0.462 : 0.482;
  for (let i = 0; i < pos.count; i++) {
    if (material.getX(i) === 7 || (material.getX(i) === 6 && Math.abs(pos.getZ(i)) > joint - 0.015))
      arms.push(i);
  }
  const hip = actor.getObjectByName("pelvis")!, body = actor.getObjectByName("spine")!;
  const elbows = [-1, 1].map((s) => actor.getObjectByName("elbow" + s)!);
  const wrist = actor.getObjectByName("hand1")!;
  const point = new T.Vector3(), local = new T.Vector3(), bone = new T.Quaternion(), inverse = new T.Matrix4();
  let gap = -Infinity, depth = 0, mugDepth = 0, narrowest = 1, widest = 0, bend = 0, samples = 0;
  function measure() {
    samples++;
    actor.updateMatrixWorld(true);
    mug.updateWorldMatrix(true, false);
    inverse.copy(mug.matrixWorld).invert().multiply(mesh.matrixWorld);
    const contact = [Infinity, Infinity];
    for (const i of arms) {
      const side = pos.getZ(i) < 0 ? 0 : 1;
      mesh.applyBoneTransform(i, point.fromBufferAttribute(pos, i));
      if (Math.abs(Math.abs(pos.getZ(i)) - joint) < 0.011) {
        const radius = point.distanceTo(elbows[side]!.position);
        narrowest = Math.min(narrowest, radius);
        widest = Math.max(widest, radius);
      }
      if (material.getX(i) === 7) {
        const distance = clearance(local.copy(point).applyMatrix4(inverse));
        contact[side] = Math.min(contact[side]!, distance);
      }
      point.sub(hip.position);
      const k = T.MathUtils.smoothstep(point.y, 0.018, 0.298);
      point.applyQuaternion(bone.copy(hip.quaternion).slerp(body.quaternion, k).invert());
      const section = shellBand(point.y, fine);
      const d = Math.hypot((point.x - section.center) / section.x, point.z / section.z);
      depth = Math.max(depth, (1 - d) * Math.min(section.x, section.z));
    }
    bend = Math.max(bend, point.set(1, 0, 0).applyQuaternion(wrist.quaternion)
      .angleTo(local.subVectors(wrist.position, elbows[1]!.position)));
    gap = Math.max(gap, ...contact);
    mugDepth = Math.max(mugDepth, -Math.min(...contact));
  }
  return { measure, summary: () => ({ gap, depth, mugDepth, narrowest, widest, bend, samples }) };
}

test.each([35, 43])("fingers wrap the carried mug and bent sleeves clear the torso, portrait %i", (portrait) => {
  const team = crew();
  const snapshot = holding("mug");
  snapshot.people[0]!.facing = Math.PI;
  snapshot.people[0]!.at = [6.6, -2.37];
  snapshot.people[0]!.step = go(0.6, 2.37, 6.2);
  const tick = (time: number) => team.advance(time, alone, { operator: { portrait } }, snapshot);
  tick(0);
  const actor = team.actors.get("operator")!;
  const sample = carriedMug(actor, team.items().group("copy")!, portrait === 35);
  for (let i = 1; i <= 120; i++) {
    tick(i / 20);
    if (actor.position.x > 5.5) continue;
    sample.measure();
  }
  const result = sample.summary();
  expect(result.samples).toBeGreaterThan(80);
  expect(result.mugDepth).toBeLessThan(0.001);
  expect(result.gap).toBeLessThan(0.003);
  expect(result.depth).toBeLessThan(0.001);
  expect(result.bend).toBeLessThan(0.7);
  expect(result.narrowest).toBeGreaterThan(0.032);
  expect(result.widest).toBeLessThan(0.064);
});
