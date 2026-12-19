import * as T from "three";
import { expect, test, vi } from "vitest";
import { people } from "../ui/web/crew";
import { appearance } from "../ui/web/appearance";
import { shellBand } from "../ui/web/reach";

vi.mock("../ui/web/parts", async (original) => ({
  ...(await original<typeof import("../ui/web/parts")>()),
  texture: () => new T.Texture(),
}));

test("all hundred looks belong to their portrait independently of the current job", () => {
  for (let i = 0; i < 100; i++) {
    const a = appearance("mira", { portrait: i }),
      b = appearance("operator", { portrait: i });
    expect({ ...a, id: b.id }).toEqual(b);
    expect(a.fine).toEqual((Math.floor(i / 5) % 5) % 2 === 0);
    expect(appearance("mira", { portrait: i, gender: a.fine ? "male" : "female" }).fine).toEqual(
      !a.fine,
    );
  }
});

function sampler(actor: T.Group, fine: boolean) {
  const mesh = actor.children.find((o) => o instanceof T.SkinnedMesh) as T.SkinnedMesh;
  const hips = actor.getObjectByName("pelvis")!,
    body = actor.getObjectByName("spine")!;
  const geo = mesh.geometry;
  const pos = geo.getAttribute("position"),
    surface = geo.getAttribute("surface");
  const fingers: number[] = [];
  for (let i = 0; i < pos.count; i++) if (surface.getX(i) === 7) fingers.push(i);
  const temp = new T.Vector3(),
    q = new T.Quaternion();
  const arms = [-1, 1].map((s) => ({
    hand: actor.getObjectByName("hand" + s)!,
    fore: actor.getObjectByName("elbow" + s)!,
    upper: actor.getObjectByName("shoulder" + s)!,
  }));
  const forward = new T.Vector3();
  let depth = 0,
    bend = 0,
    when = 0,
    where = "",
    separation = Infinity;
  function record(now: number) {
    actor.updateMatrixWorld(true);
    for (const { hand, fore, upper } of arms) {
      const elbow = fore.position.distanceTo(upper.position);
      const arm = hand.position.distanceTo(fore.position);
      bend = Math.max(
        bend,
        forward
          .set(1, 0, 0)
          .applyQuaternion(hand.quaternion)
          .angleTo(temp.subVectors(hand.position, fore.position)),
      );
      if (Math.abs(elbow - 0.311) > 0.001 || Math.abs(arm - 0.272) > 0.001)
        throw Error("detached joints " + now);
    }
    separation = Math.min(separation, arms[0]!.hand.position.distanceTo(arms[1]!.hand.position));
    for (let j = 0; j < fingers.length; j += 3) {
      const i = fingers[j]!;
      const p = mesh.applyBoneTransform(i, temp.fromBufferAttribute(pos, i)).sub(hips.position);
      const t = T.MathUtils.smoothstep(p.y, 0.018, 0.298);
      p.applyQuaternion(q.copy(hips.quaternion).slerp(body.quaternion, t).invert());
      if (p.y < -0.119 || p.y > 0.503) continue;
      const section = shellBand(p.y, fine),
        d = Math.hypot((p.x - section.center) / section.x, p.z / section.z);
      const overlap = (1 - d) * Math.min(section.x, section.z);
      if (overlap > depth) {
        depth = overlap;
        when = now;
        where = p
          .toArray()
          .map((v) => v.toFixed(4))
          .join(" ");
        const wrist = arms[pos.getZ(i) > 0 ? 1 : 0]!.hand;
        const relative = mesh
          .applyBoneTransform(i, temp.fromBufferAttribute(pos, i))
          .sub(wrist.position)
          .applyQuaternion(q.copy(wrist.quaternion).invert());
        where +=
          " hand=" +
          relative
            .toArray()
            .map((v) => v.toFixed(3))
            .join("/") +
          " wrist=" +
          wrist.position
            .toArray()
            .map((v) => v.toFixed(3))
            .join("/");
      }
    }
  }
  return { record, result: () => ({ depth, when, where, bend, separation }) };
}

test("skin, fingers, elbow and wrist stay coherent between walking, food, sleeping, sitting and working keys", () => {
  const scene = new T.Group(),
    team = people(scene, { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  const room = { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 };
  team.configure(new Set([1, 10]), {
    rooms: [room, { id: 10, x: -5.2805, y: -2.47, w: 7.079, d: 5.31 }],
    links: [{ a: 1, b: 10, start: [-1.741, -0.551], end: [-1.741, -0.551], builtIn: true }],
  });
  const ids = ["mira", "tech", "diner", "cook"],
    roster = new Set(ids);
  const cast = {
    mira: { portrait: 1 },
    tech: { portrait: 31 },
    diner: { portrait: 54 },
    cook: { portrait: 8 },
  };
  const tick = (t: number) => team.advance(t, false, t >= 23 ? "work" : "idle", undefined, roster, cast);
  tick(0);
  const samples = ids.map((id, i) => sampler(team.actors.get(id)!, i % 2 === 0));
  team.command("mira", { type: "move", x: 1.25, z: 1.765 });
  for (let i = 1; i <= 740; i++) {
    if (i === 170) team.command("mira", { type: "sit", seat: "break" });
    if (i === 420) team.command("mira", { type: "resume" });
    const t = i / 20;
    tick(t);
    for (const sample of samples) sample.record(t);
  }
  for (const [i, sample] of samples.entries()) {
    const result = sample.result();
    expect.soft(result.depth, `${ids[i]} at ${result.when}s ${result.where}`).toBeLessThan(0.001);
    expect(result.bend).toBeLessThan(0.9801);
    expect(result.separation).toBeGreaterThan(0.092);
  }
}, 18000);

test("both tea grips clear the fixed enamel cup, its handle and the pilot table over a complete sip", () => {
  const roster = new Set(["mira"]);
  const side = new T.Vector3(),
    cup = new T.Vector3(),
    elbow = new T.Vector3();
  const scene = new T.Group(),
    team = people(scene, { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  team.configure(new Set([1]), {
    rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 }],
    links: [],
  });
  const clearance = (p: T.Vector3) => Math.hypot(p.x - 5.074, p.z - 2.472);
  for (const portrait of [14, 44]) {
    const advance = (t: number) =>
      team.advance(t, false, "idle", undefined, roster, { mira: { portrait } });
    const stamp = portrait * 60;
    advance(stamp);
    expect(team.command("mira", { type: "sit", seat: "tea" })).toBe(true);
    advance(stamp + 15);
    const actor = team.actors.get("mira")!,
      mug = actor.getObjectByName("cup")!;
    const arms = [1, -1].map((s) => actor.getObjectByName("elbow" + s)!);
    let low = Infinity,
      high = 0,
      minCup = Infinity,
      minHandle = Infinity,
      minElbow = Infinity;
    for (let frame = 0; frame <= 450; frame++) {
      advance(stamp + 15 + frame / 24);
      actor.updateMatrixWorld(true);
      mug.getWorldPosition(cup);
      low = Math.min(low, cup.y);
      high = Math.max(high, cup.y);
      minCup = Math.min(minCup, clearance(cup));
      side.set(0.012, 0.008, 0.11).applyMatrix4(mug.matrixWorld);
      minHandle = Math.min(minHandle, clearance(side));
      for (const arm of arms) {
        arm.getWorldPosition(elbow);
        if (elbow.y < 1.003) minElbow = Math.min(minElbow, elbow.x - 5.374);
      }
    }
    expect(high - low).toBeGreaterThan(0.055);
    expect(minCup).toBeGreaterThan(0.206);
    expect(minHandle).toBeGreaterThan(0.142);
    expect(minElbow).toBeGreaterThan(0.04);
  }
});
