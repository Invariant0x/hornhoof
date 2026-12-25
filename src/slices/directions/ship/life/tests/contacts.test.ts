import * as T from "three";
import { expect, test, vi } from "vitest";
import { starterBunk, starterSeats, starterStops } from "../ui/web/starter01";
import { crew, go, own, person, place, thing, world } from "./world";
import { appearance } from "../ui/web/appearance";
import { shellBand } from "../ui/web/reach";
import { Routes } from "../ui/web/routes";

vi.mock("#graphics", async (original) => ({
  ...(await original<typeof import("#graphics")>()),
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

test("skin, fingers, elbow and wrist stay coherent between walking, sleeping, sitting and working keys", () => {
  const stool = starterSeats.find((s) => s.id === "tea")!,
    at = starterStops.tea;
  const places = [
    place("stool", "seat", stool.x, stool.z, stool.y, { approach: own(at.x, at.z), facing: stool.angle }),
    place("bunk", "bed", starterBunk.x, starterBunk.z, starterBunk.y, {
      approach: own(starterStops.starterBunk.x, starterStops.starterBunk.z),
    }),
  ];
  const ids = ["mira", "tech", "diner", "cook"],
    roster = new Set(ids);
  const cast = { mira: { portrait: 1 }, tech: { portrait: 31 }, diner: { portrait: 54 }, cook: { portrait: 8 } };
  const team = crew();
  const snapshot = world(
    [
      person("mira", 6.6, 2.37, { facing: Math.PI, step: go(1.25, 1.765, 6) }),
      person("tech", 3, 1.6, { work: { id: "1", title: "Task" } }),
      person("diner", at.x, at.z, { pose: "sit", place: "stool", step: { kind: "pose", since: 8, until: 14 } }),
      person("cook", starterStops.starterBunk.x, starterStops.starterBunk.z, { pose: "lie", place: "bunk" }),
    ],
    { places },
  );
  const tick = (t: number) => team.advance(t, roster, cast, snapshot);
  tick(0);
  const samples = ids.map((id, i) => sampler(team.actors.get(id)!, i % 2 === 0));
  for (let i = 1; i <= 400; i++) {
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
  const layout = { rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 }], links: [] };
  const stool = new Routes(new Set([1]), layout).seats.get("tea")!,
    at = stool.approach!;
  const snapshot = world(
    [person("mira", at.x, at.z, { pose: "sit", place: "stool", holding: "cup" })],
    {
      places: [place("stool", "seat", stool.x, stool.z, stool.y, { approach: own(at.x, at.z), facing: stool.angle })],
      things: [thing("cup", "mug", { person: "mira" })],
    },
  );
  const team = crew(layout);
  const clearance = (p: T.Vector3) => Math.hypot(p.x - 5.074, p.z - 2.472);
  for (const portrait of [14, 44]) {
    const advance = (t: number) => team.advance(t, roster, { mira: { portrait } }, snapshot);
    const stamp = portrait * 60;
    advance(stamp);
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
