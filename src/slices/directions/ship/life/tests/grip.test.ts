import { shellBand } from "../ui/web/reach";
import * as T from "three";
import { expect, test, vi } from "vitest";
import type { LifePerson, LifeSnapshot } from "@contract";
import { people } from "../ui/web/crew";

vi.mock("#graphics", async (original) => ({
  ...(await original<typeof import("#graphics")>()),
  texture: () => new T.Texture(),
}));

function crew() {
  const team = people(new T.Group(), {
    lamp: () => new T.PointLight(),
    glow: () => new T.Sprite(),
  });
  team.configure(new Set([1]), {
    starter01: true,
    rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 12, d: 4.8 }],
    links: [],
  });
  return team;
}

const alone = new Set(["operator"]);
type Dish = "mug" | "plate" | "bowl";
function holding(kind?: "book" | "tablet" | Dish): LifeSnapshot {
  const reading = kind === "book" || kind === "tablet";
  const person: LifePerson = {
    id: "operator",
    name: "Op",
    room: 1,
    activity: reading ? "read" : "wash",
    motive: "",
    traits: {
      patience: 3,
      tidiness: 3,
      sociability: 3,
      chronotype: "even",
      drink: "tea",
      habits: [],
    },
    needs: { energy: 1, nourishment: 1, social: 1, comfort: 1 },
    holding: kind && "copy",
    step: {
      kind: reading ? "use" : kind === "mug" ? "fill" : "wash",
      surface: reading ? undefined : "01-sink",
      item: kind && "copy",
      seat: kind === "tablet" ? "tea" : undefined,
      since: 0,
      until: 999,
      room: 1,
    },
  };
  return {
    revision: 1,
    seconds: 0,
    paused: false,
    initiative: true,
    people: [person],
    items: kind ? [{ id: "copy", kind, state: "in-use", at: { person: person.id }, home: "01-counter" }] : [],
    surfaces: reading ? [] : [
      { id: "01-sink", room: 1, kind: "sink", slots: [[3.52, -0.734, 0.89]], approach: [3.61, -1.5], seats: [] },
    ],
    events: [],
    initiatives: [],
    goods: { tea: 1, cocoa: 1, rations: 1, reserve: 1, order: 1 },
  };
}

function costume(actor: T.Group) {
  return actor.children.find((child) => child instanceof T.SkinnedMesh) as T.SkinnedMesh;
}

test("both hands support the real book, slate and work display without entering the screen", () => {
  for (const portrait of [0, 43]) {
    for (const kind of ["book", "tablet", "work"] as const) {
      const team = crew();
      const work = kind === "work";
      const roster = work ? new Set(["first", "operator", "third"]) : alone;
      const snapshot = work ? undefined : holding(kind);
      const tick = (t: number) =>
        team.advance(
          t,
          false,
          work ? "work" : "idle",
          work ? roster : undefined,
          roster,
          { operator: { portrait } },
          snapshot,
        );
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
  team.advance(0, false, "offline", undefined, new Set(), { captain: { name: "Captain" } });
  expect(team.actors.size).toBe(0);
  expect(team.report()).toEqual([]);
  const advance = (t: number, providerMark?: string) =>
    team.advance(t, false, "idle", undefined, alone, { operator: { portrait: 8, providerMark } });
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
  team.advance(5, false, "offline", undefined, new Set());
  expect(team.actors.size).toBe(0);
});

test("a standing adult carries weight over the boots and the leading hand follows the opposite foot", () => {
  const team = crew();
  const step = (time: number) =>
    team.advance(time, false, "idle", undefined, alone, { operator: { portrait: 43 } });
  step(0);
  expect(team.command("operator", { type: "move", x: 4.2, z: 2.37 })).toBe(true);
  step(20);
  const actor = team.actors.get("operator")!;
  const joint = (name: string) => actor.getObjectByName(name)!.position;
  expect(joint("pelvis").y).toBeGreaterThan(0.92);
  expect(joint("head").y).toBeGreaterThan(1.6);
  expect(team.command("operator", { type: "move", x: -0.55, z: 2.32 })).toBe(true);
  let samples = 0,
    opposite = 0;
  for (let frame = 0; frame <= 100; frame++) {
    step(20.5 + frame / 30);
    const legs = joint("ankle1").x - joint("ankle-1").x;
    const hands = joint("hand1").x - joint("hand-1").x;
    if (Math.abs(legs) < 0.24) continue;
    samples++;
    if (legs * hands < 0) opposite++;
  }
  expect(samples).toBeGreaterThan(20);
  expect(opposite / samples).toBeGreaterThan(0.85);
});

// Clearance from the base, sloping wall and rim in the actual item's frame.
// A positive value is an air gap. A negative value puts skin inside the dish.
function clearance(kind: Dish, point: T.Vector3) {
  const r = Math.hypot(point.x, point.z), y = point.y;
  if (kind === "bowl") return Math.max(r - 0.09, -y, (0.032 / 0.045) * (r - 0.04) - y, y - 0.056);
  if (kind === "plate") return Math.max(r - 0.11, -y, 0.4 * (r - 0.07) - y, y - 0.02);
  return Math.max(r - 0.046, -y, y - 0.09);
}

test.each([28, 43])("both hands work above the rim and keep the dish over the basin, portrait %i", (portrait) => {
  const team = crew();
  for (const [index, kind] of (["bowl", "mug", "plate", undefined] as const).entries()) {
    const snapshot = holding(kind);
    const tick = (time: number) =>
      team.advance(index * 30 + time, false, "idle", undefined, alone, { operator: { portrait } }, snapshot);
    tick(0);
    tick(20);
    const actor = team.actors.get("operator")!;
    const mesh = costume(actor);
    const pos = mesh.geometry.getAttribute("position");
    const surfaces = mesh.geometry.getAttribute("surface");
    const skin = [];
    for (let i = 0; i < pos.count; i++) if (surfaces.getX(i) === 7) skin.push(i);
    const wrists = [-1, 1].map((s) => actor.getObjectByName("hand" + s)!);
    const feet = [-1, 1].map((s) => actor.getObjectByName("ankle" + s)!);
    const anchors = feet.map((foot) => foot.getWorldPosition(new T.Vector3()));
    const ranges = [new T.Box3(), new T.Box3()];
    const dish = team.items().group("copy");
    const point = new T.Vector3(), inverse = new T.Matrix4();
    let rim = Infinity, slip = 0, separation = Infinity;
    for (let frame = 0; frame <= 27; frame++) {
      tick(20 + frame / 6);
      actor.updateMatrixWorld(true);
      if (kind) {
        expect(dish?.visible).toBe(true);
        dish!.updateWorldMatrix(true, false);
        inverse.copy(dish!.matrixWorld).invert();
        expect(dish!.position.z).toBeLessThan(0.98);
        expect(dish!.position.z).toBeGreaterThan(0.69);
      }
      const gap = [Infinity, Infinity];
      for (const i of skin) {
        mesh.applyBoneTransform(i, point.fromBufferAttribute(pos, i)).applyMatrix4(mesh.matrixWorld);
        rim = Math.min(rim, point.y);
        if (!kind) continue;
        const side = pos.getZ(i) < 0 ? 0 : 1;
        gap[side] = Math.min(gap[side]!, clearance(kind, point.applyMatrix4(inverse)));
      }
      if (kind) {
        expect(Math.min(...gap), kind).toBeGreaterThan(-0.003);
        expect(Math.max(...gap), kind).toBeLessThan(0.008);
      }
      for (const [i, wrist] of wrists.entries()) {
        ranges[i]!.expandByPoint(wrist.getWorldPosition(point));
        slip = Math.max(slip, feet[i]!.getWorldPosition(point).distanceTo(anchors[i]!));
      }
      separation = Math.min(separation, wrists[0]!.position.distanceTo(wrists[1]!.position));
    }
    expect(slip).toBeLessThan(0.001);
    expect(separation).toBeGreaterThan(0.115);
    expect(rim).toBeGreaterThan(0.907);
    for (const range of ranges)
      expect(range.getSize(point).length()).toBeGreaterThan(kind === "mug" ? 0.05 : 0.18);
    const last = wrists[0]!.position.clone();
    tick(24.5);
    expect(wrists[0]!.position.distanceTo(last)).toBeLessThan(1e-6);
  }
});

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
        const distance = clearance("mug", local.copy(point).applyMatrix4(inverse));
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
  const person = snapshot.people[0]!;
  person.activity = "rest";
  person.step = undefined;
  const tick = (time: number) =>
    team.advance(time, false, "idle", undefined, alone, { operator: { portrait } }, snapshot);
  tick(0);
  expect(team.command("operator", { type: "move", x: 0.6, z: 2.37 })).toBe(true);
  const actor = team.actors.get("operator")!;
  const sample = carriedMug(actor, team.items().group("copy")!, portrait === 35);
  for (let i = 1; i <= 120; i++) {
    tick(4 + i / 20);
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
