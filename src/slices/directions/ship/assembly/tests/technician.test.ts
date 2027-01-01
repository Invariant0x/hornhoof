import * as T from "three";
import { expect, test } from "vitest";
import { palette } from "../ui/web/draw";
import { ridge, weld } from "../ui/web/frame";
import { layout, type Site } from "../ui/web/layout";
import { foreLength, limbs, rig, tool, upperLength, wrist } from "../ui/web/pose";
import { suitGeometry } from "../ui/web/suit";
import { course, technician } from "../ui/web/technician";

const straight: Site = {
  room: { id: 7, x: 0, y: 0, w: 7, d: 4 },
  from: [6.5, 0],
  to: [3.5, 0],
  custom: true,
  progress: 0,
  reduced: false,
};

const bend: Site = {
  room: { id: 17, x: -3.815, y: 7.326, w: 6.5, d: 4.214 },
  from: [0.165, 4.719],
  to: [0.165, 4.719],
  progress: 0,
  reduced: false,
};

test("both wrists follow the handle while the tool tip follows the rail through every corner", () => {
  const pose = rig();
  const plan = layout(bend);
  let maxGap = 0, maxMiss = 0;
  for (const reduced of [false, true]) {
    for (let frame = 0; frame < 985; frame++) {
      const p = frame / 1000;
      const { point, face } = course(plan, p);
      pose.pose(point, face, p, reduced);
      const handle = pose.joints[tool]!;
      for (const { fore, upper, side } of limbs) {
        const elbow = new T.Vector3(0, -upperLength, 0).applyMatrix4(pose.joints[upper]!);
        const actual = new T.Vector3(0, -foreLength, 0).applyMatrix4(pose.joints[fore]!);
        const target = wrist(side).applyMatrix4(handle);
        maxGap = Math.max(maxGap, actual.distanceTo(target),
          elbow.distanceTo(new T.Vector3().setFromMatrixPosition(pose.joints[fore]!)));
      }
      if (p < 0.415 || p > 0.812) continue;
      const tip = new T.Vector3().applyMatrix4(handle).applyMatrix4(pose.root);
      const seam = plan.rim.sample(plan.rim.length * weld(p)).setY(ridge + 0.106);
      maxMiss = Math.max(maxMiss, tip.distanceTo(seam));
    }
  }
  expect(maxGap).toBeLessThan(1e-6);
  expect(maxMiss).toBeLessThan(1e-6);
});

test("the whole articulated suit clears the straight and turning airlocks on both journeys", () => {
  const geometry = suitGeometry();
  const points = geometry.getAttribute("position"), parts = geometry.getAttribute("part");
  const sample = new T.Vector3();
  const pose = rig();
  for (const site of [straight, { ...straight, from: straight.to }, bend]) {
    const plan = layout(site);
    let floor = Infinity, lintel = Infinity, jamb = Infinity;
    for (const p of [0.01, 0.023, 0.034, 0.049, 0.062, 0.898, 0.92, 0.94, 0.95, 0.96, 0.97, 0.98]) {
      const { point, face } = course(plan, p);
      pose.pose(point, face, p, false);
      const matrices = pose.joints.map((joint) => new T.Matrix4().multiplyMatrices(pose.root, joint));
      for (let i = 0; i < points.count; i++) {
        sample.fromBufferAttribute(points, i).applyMatrix4(matrices[parts.getX(i)]!);
        floor = Math.min(floor, sample.y);
        sample.sub(plan.oldPort);
        const n = plan.oldFace;
        if (Math.abs(sample.dot(n) + 0.148) > 0.13) continue;
        const lateral = Math.abs(n.z * sample.x - n.x * sample.z);
        jamb = Math.min(jamb, 0.71 - lateral);
        lintel = Math.min(lintel, 2.03 - sample.y);
      }
    }
    expect(floor).toBeGreaterThan(0.09);
    expect(lintel).toBeGreaterThan(0.08);
    expect(jamb).toBeGreaterThan(0.08);
    expect(Number.isFinite(jamb)).toBe(true);
  }
  geometry.dispose();
});

test("a replay reuses one suit and one depth-tested plume, then releases their GPU resources", () => {
  const root = new T.Group();
  const draw = palette(root);
  const plan = layout(straight);
  const suit = root.getObjectByName("Suit") as T.InstancedMesh<T.BufferGeometry, T.ShaderMaterial>;
  const jets = root.getObjectByName("Maneuvering jets") as T.Mesh<T.BufferGeometry, T.ShaderMaterial>;
  const visible = () => root.children.filter((o) => o.visible);
  const frame = (p: number, reduced = false) => {
    draw.begin();
    technician(draw, plan, p, reduced);
    draw.finish();
    const joints: T.Matrix4[] = suit.material.uniforms.joints!.value;
    return joints.flatMap((m) => m.elements);
  };
  const flight = frame(0.15);
  expect(flight.every(Number.isFinite)).toBe(true);
  expect(visible()).toEqual([suit, jets]);
  expect(jets.material.depthTest).toBe(true);
  expect(jets.material.depthWrite).toBe(false);
  expect(suit.geometry.index!.count / 3).toBeLessThan(36_000);
  frame(0.15, true);
  expect(visible()).toEqual([suit]);
  const welding = frame(0.55);
  expect(jets.visible).toBe(false);
  expect(welding).not.toEqual(flight);
  expect(frame(0.61)).not.toEqual(welding);
  expect(frame(0.15)).toEqual(flight);
  frame(0.986);
  expect(visible()).toEqual([]);
  const resources = [suit.geometry, jets.geometry, suit.material, jets.material];
  let released = 0;
  for (const resource of resources) resource.addEventListener("dispose", () => released++);
  draw.dispose();
  expect(released).toBe(resources.length);
  expect(root.children).toHaveLength(0);
});
