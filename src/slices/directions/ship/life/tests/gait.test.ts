import { template } from "../ui/web/rig";
import * as T from "three";
import { expect, test, vi } from "vitest";
import { people } from "../ui/web/crew";

vi.mock("#graphics", async (original) => ({
  ...(await original<typeof import("#graphics")>()),
  texture: () => new T.Texture(),
}));

function aisle(portrait: number, gender?: "male" | "female") {
  const team = people(new T.Group(), { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  team.configure(new Set([1]), {
    starter01: true,
    rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 12, d: 4.8 }],
    links: [],
  });
  const roster = new Set(["operator"]);
  const advance = (time: number) =>
    team.advance(time, false, "idle", undefined, roster, { operator: { gender, portrait } });
  advance(0);
  const actor = team.actors.get("operator")!;
  expect(team.command("operator", { type: "move", x: 0.6, z: 2.37 })).toBe(true);
  return { advance, actor };
}

function crossing(gender: "male" | "female", portrait = 1) {
  const { advance, actor } = aisle(portrait, gender);
  const joint = (name: string) => actor.getObjectByName(name)!;
  const left = joint("ankle-1"), right = joint("ankle1");
  const opposite = joint("hand-1");
  const wrist = joint("hand1");
  const elbow = joint("elbow1");
  const pelvis = joint("pelvis");
  let contacts = 0, opposed = 0, lift = 0, roll = 0, bend = 0, travel = 0;
  let lowest = Infinity, highest = -Infinity;
  let transfer = 0, contactsOnOneFoot = 0;
  const chest = joint("spine");
  const direction = new T.Vector3(), forearm = new T.Vector3();
  for (let frame = 1; frame < 540; frame++) {
    advance(frame / 60);
    if (actor.position.x > 5.5 || actor.position.x < 1.5) continue;
    // In single support the opposite hip drops and the ribcage counters
    // its roll. Evaluate actual joint positions, including the planted boot.
    const support = left.position.y < 0.102 ? -1 : right.position.y < 0.102 ? 1 : 0;
    if (support && Math.abs(left.position.y - right.position.y) > 0.064) {
      contactsOnOneFoot++;
      const drop = joint("hip-1").position.y - joint("hip1").position.y;
      if (drop * support < 0 && pelvis.position.z * support > 0 && pelvis.rotation.x * chest.rotation.x < 0)
        transfer++;
    }
    const span = right.position.x - left.position.x;
    const swing = wrist.position.x - opposite.position.x;
    if (Math.abs(span) > 0.44) {
      contacts++;
      if (span * swing < 0) opposed++;
    }
    lowest = Math.min(lowest, pelvis.position.y);
    highest = Math.max(highest, pelvis.position.y);
    lift = Math.max(lift, right.position.y - 0.1);
    roll = Math.max(roll, -right.rotation.z);
    travel = Math.max(travel, Math.abs(swing));
    bend = Math.max(
      bend,
      direction.set(1, 0, 0).applyQuaternion(wrist.quaternion)
        .angleTo(forearm.subVectors(wrist.position, elbow.position)),
    );
  }
  expect(contactsOnOneFoot).toBeGreaterThan(20);
  expect(transfer / contactsOnOneFoot).toBeGreaterThan(0.85);
  const bob = highest - lowest;
  return { contacts, opposed, lift, roll, bend, bob, travel };
}

test("each suit counter-swings the arms at foot contact and the palms follow the forearms", () => {
  const woman = crossing("female");
  const man = crossing("male");
  for (const walk of [woman, man]) {
    expect(walk.contacts).toBeGreaterThan(20);
    expect(walk.opposed / walk.contacts).toBeGreaterThan(0.95);
    expect(walk.lift).toBeGreaterThan(0.08);
    expect(walk.roll).toBeGreaterThan(0.28);
    expect(walk.bend).toBeLessThan(0.38);
    expect(walk.bob).toBeLessThan(0.055);
    expect(walk.travel).toBeGreaterThan(0.25);
  }
  expect(woman.travel).toBeLessThan(man.travel);
});

test("two people with the same suit carry their arms differently on the same route", () => {
  const short = crossing("female", 2);
  const long = crossing("female", 12);
  expect(Math.abs(short.travel - long.travel)).toBeGreaterThan(0.024);
  expect(short.opposed / short.contacts).toBeGreaterThan(0.95);
  expect(long.opposed / long.contacts).toBeGreaterThan(0.95);
});

test("the fitted sleeves taper from the upper arm and keep the wrist and palm rig intact", () => {
  const { rest, names, p } = template(true);
  function depth(z: number) {
    let low = Infinity, high = -Infinity;
    for (let i = 0; i < p.length; i += 3) {
      if (Math.abs(p[i + 2]! / 31000 - z) > 0.022) continue;
      low = Math.min(low, p[i + 1]!);
      high = Math.max(high, p[i + 1]!);
    }
    return (high - low) / 31000;
  }
  for (const side of ["l", "r"]) {
    const joint = (bone: string) => rest[names.indexOf(bone + "_" + side)]!;
    const shoulder = joint("upperarm"), elbow = joint("lowerarm"), wrist = joint("hand");
    expect(shoulder.distanceTo(elbow)).toBeCloseTo(0.311, 4);
    expect(elbow.distanceTo(wrist)).toBeCloseTo(0.272, 4);
    const arm = depth((shoulder.z + elbow.z) / 2);
    const forearm = depth(0.8 * elbow.z + 0.2 * wrist.z);
    expect(arm).toBeGreaterThan(0.085);
    expect(forearm).toBeLessThan(arm);
    expect(forearm).toBeGreaterThan(depth(wrist.z));
    expect(joint("middle_03").distanceTo(wrist)).toBeGreaterThan(0.12);
  }
});

test.each([true, false])("trouser panels stay on their own side from the seat to the knee (fine %s)", (fine) => {
  const { names, p, j, rest } = template(fine);
  for (const suffix of ["l", "r"]) {
    const thigh = names.indexOf("thigh_" + suffix);
    const hip = Math.abs(rest[thigh]!.z);
    let inside = Infinity, outside = 0;
    for (let i = 0; i < p.length / 3; i++) {
      if (j[4 * i] !== thigh) continue;
      const y = p[3 * i + 1]! / 31000;
      if (y >= -0.05 || y < -0.26) continue;
      const side = (suffix === "l" ? -1 : 1) * p[3 * i + 2]! / 31000;
      inside = Math.min(inside, side);
      outside = Math.max(outside, side);
    }
    // Retain thigh volume without encroaching on the opposite leg or wrist.
    expect(inside).toBeGreaterThan(0.002);
    expect(inside).toBeLessThan(0.02);
    expect(outside - hip).toBeGreaterThan(0.06);
    expect(outside - hip).toBeLessThan(0.085);
  }
});

test.each([1, 43])("a rolling boot keeps its sole on deck for portrait %i", (portrait) => {
  const { advance, actor } = aisle(portrait);
  const mesh = actor.children.find((o) => o instanceof T.SkinnedMesh) as T.SkinnedMesh;
  const pos = mesh.geometry.getAttribute("position");
  const sole = [];
  for (let i = 0; i < pos.count; i++) if (pos.getY(i) < -0.914) sole.push(i);
  const point = new T.Vector3(), last = new T.Vector3();
  let prior = -1, floor = Infinity, gap = -Infinity, slip = 0, frames = 0;
  for (let i = 1; i <= 540; i++) {
    advance(i / 60);
    if (actor.position.x > 5.5 || actor.position.x < 1.5) continue;
    actor.updateMatrixWorld(true);
    let lowest = Infinity, contact = -1;
    for (const index of sole) {
      mesh.applyBoneTransform(index, point.fromBufferAttribute(pos, index)).applyMatrix4(mesh.matrixWorld);
      // Once the trailing foot leaves the ground its elevation changes.
      // Measure horizontal motion of the actual contact point during roll.
      if (index === prior && point.y < 0.002)
        slip = Math.max(slip, Math.hypot(point.x - last.x, point.z - last.z));
      if (point.y < lowest) {
        lowest = point.y;
        contact = index;
      }
    }
    prior = contact;
    mesh.applyBoneTransform(contact, last.fromBufferAttribute(pos, contact)).applyMatrix4(mesh.matrixWorld);
    floor = Math.min(floor, lowest);
    gap = Math.max(gap, lowest);
    frames++;
  }
  expect(frames).toBeGreaterThan(180);
  expect(slip).toBeLessThan(0.001);
  expect(gap).toBeLessThan(0.001);
  expect(floor).toBeGreaterThan(-0.001);
});

test.each([true, false])("the boot shaft tucks inside the trouser hem (fine %s)", (fine) => {
  const { p, names, rest } = template(fine);
  for (const side of ["l", "r"]) {
    const shin = rest[names.indexOf("calf_" + side)]!.z;
    let radius = 0;
    for (let i = 0; i < p.length; i += 3) {
      if (Math.abs(p[i + 1]! / 31000 + 0.62) > 0.02 || p[i + 2]! * shin <= 0) continue;
      radius = Math.max(radius, Math.hypot(p[i]! / 31000, p[i + 2]! / 31000 - shin));
    }
    expect(radius).toBeGreaterThan(0.04);
    expect(radius).toBeLessThan(0.064);
  }
});
