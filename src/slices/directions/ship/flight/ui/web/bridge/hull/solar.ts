import * as T from "three";
import { hinge, type Equipment } from "./profile";
import {
  Sections,
  solarMaterial,
  night,
  slate,
  plate,
  brass,
  copper,
  iron,
  ochre,
  neon,
  luminous,
  cell,
} from "./metal";

// Local +Y points away from the ship in the shipyard. A chain of alternating
// hinge rotations keeps every joint connected even while folding.
export function collectors(h: Equipment, map: T.Texture) {
  const material = solarMaterial(map);
  const frame = new T.Group();
  const { panelPitch: p, panelWidth: w, unit: u, panelCount: count } = h;
  const t = Math.min(0.068 * u, p * 0.039);
  const leaf = new Sections();
  const x0 = w * 0.5;
  // Split cells and collector rails remain visible from the back of a bank.
  for (const side of [-1, 1]) {
    for (let j = 0; j < 2; j++) {
      const a = side * (t * 1.24);
      const b = side * (x0 - 0.064 * u);
      const c = p * j * 0.5 + 0.05 * u,
        d = p * (j + 1) * 0.5 - 0.05 * u;
      leaf.face(
        [
          [a, c, 0],
          [b, c, 0],
          [b, d, 0],
          [a, d, 0],
        ],
        0x15386f,
        cell,
      );
      leaf.box((a + b) / 2, c, -t * 0.386, Math.abs(b - a), 0.038 * u, t * 0.658, copper);
    }
    leaf.box(side * (x0 - 0.029 * u), p * 0.5, 0, 0.116 * u, p - 0.08 * u, t * 1.29, iron, 0.013 * u);
    leaf.box(side * (x0 - 0.043 * u), p * 0.5, t * 0.66, 0.043 * u, p - 0.13 * u, 0.022 * u, brass);
    leaf.box(side * 0.27 * w, p * 0.503, 0, 0.036 * u, p - 0.071 * u, t * 0.544, slate);
    leaf.tube(
      [side * (x0 - 0.066 * u), 0.105 * u, 0],
      [side * (x0 - 0.066 * u), p - 0.102 * u, 0],
      t * 0.498,
      plate,
      8,
    );
  }
  leaf.box(0, p * 0.5, 0, 0.132 * u, p, t * 1.69, night, 0.022 * u);
  leaf.box(0, p * 0.5, t * 0.876, 0.045 * u, p - 0.102 * u, t * 0.286, brass);
  for (const z of [0.044 * u, p - 0.044 * u])
    leaf.box(0, z, 0, w + 0.058 * u, 0.088 * u, t * 1.61, slate, 0.012 * u);
  leaf.box(0, p * 0.5, 0, w, 0.054 * u, t * 0.92, brass);
  for (const s of [-1, 1]) {
    leaf.tube([s * 0.271 * w, 0, 0], [s * 0.392 * w, 0, 0], 0.078 * u, ochre);
    leaf.tube([s * 0.014 * w, 0, 0], [s * 0.072 * w, 0, 0], 0.094 * u, plate);
    leaf.box(s * 0.455 * w, p - 0.071 * u, 0.039 * u, 0.062 * w, 0.047 * u, 0.034 * u, neon, 0, luminous);
  }
  const arm = new Sections();
  const l = h.boom;
  for (const s of [-1, 1]) {
    arm.tube([s * 0.204 * u, -0.631 * u, 0], [s * 0.204 * u, l, 0], 0.112 * u, plate, 12);
    arm.tube([s * 0.204 * u, -0.525 * u, 0], [s * 0.204 * u, 0.441 * l, 0], 0.164 * u, iron, 12);
    arm.beam([s * 0.378 * u, l * 0.28, 0], [s * 0.235 * w, l - 0.179 * u, 0], 0.106 * u, 0.116 * u, brass);
    arm.beam([s * 0.28 * u, l, 0], [s * 0.41 * w, l - 0.126 * u, 0], 0.131 * u, 0.119 * u, iron);
  }
  arm.box(0, 0.051 * u, 0, 1.047 * u, 1.023 * u, 0.652 * u, iron, 0.12 * u);
  arm.box(0, -0.059 * u, 0.346 * u, 0.614 * u, 0.616 * u, 0.117 * u, plate, 0.021 * u);
  arm.box(0, l - 0.111 * u, 0, 0.879 * u, 0.348 * u, 0.477 * u, brass, 0.054 * u);
  const panels = new T.InstancedMesh(leaf.finish(), material, count * 2);
  const stalks = new T.InstancedMesh(arm.finish(), material, 2);
  panels.frustumCulled = stalks.frustumCulled = false;
  frame.add(panels, stalks);
  const base = new T.Matrix4(),
    m = new T.Matrix4(),
    fold = new T.Matrix4();
  let old = -1;
  function advance(time: number, progress: number) {
    material.uniforms.time!.value = time;
    frame.visible = h.mounts.length > 0 && progress > 0.002;
    if (!frame.visible) return;
    if (old === progress) return;
    old = progress;
    const angle = hinge(progress);
    const stretch = 1 - 0.343 * (1 - progress);
    for (let side = 0; side < 2; side++) {
      const { x, y, z, sign } = h.mounts[side]!;
      base.makeRotationX(sign * Math.PI * 0.5);
      m.makeScale(1, 1, stretch).premultiply(base);
      m.setPosition(x, z, -y);
      stalks.setMatrixAt(side, m);
      let height = z + sign * l * stretch,
        off = -y;
      for (let k = 0; k < count; k++) {
        const a = k % 2 === 0 ? angle : -angle;
        fold.makeRotationX(a);
        m.multiplyMatrices(base, fold).setPosition(x, height, off);
        panels.setMatrixAt(k + side * count, m);
        off += sign * p * Math.sin(a);
        height += sign * p * Math.cos(a);
      }
    }
    stalks.instanceMatrix.needsUpdate = panels.instanceMatrix.needsUpdate = true;
  }
  return {
    frame,
    h,
    advance,
    remove() {
      frame.removeFromParent();
      for (const m of [panels, stalks]) {
        m.geometry.dispose();
        m.dispose();
      }
      material.dispose();
    },
  };
}
