import { Euler, Matrix4, Vector3 } from "three";
import { ease } from "./phase";

// Each rigid part is modelled in metres from its own pivot. The two gloves
// belong to the cross handle. Solving back from the wrists keeps both hands
// in contact even as the tool rolls and the chest banks independently.
export const body = 0, helmet = 1, tool = 2;
export const limbs = [
  { side: -1, upper: 3, fore: 4, thigh: 5, shin: 6, boot: 7 },
  { side: 1, upper: 8, fore: 9, thigh: 10, shin: 11, boot: 12 },
] as const;
export const cableStart = 13, cableRings = 25;
export const jointCount = cableStart + cableRings;
export const reach = 0.647;
export const upperLength = 0.346, foreLength = 0.321;
export const thighLength = 0.37, shinLength = 0.353;
export const wrist = (side: number) => new Vector3(side * 0.143, 0.36, -0.065);
export const jetAngle = 0.47;
export const jetPivot = (side: number) => new Vector3(side * 0.22, -0.168, -0.263);
export const jetLength = 0.082;

function rotate(m: Matrix4, point: Vector3, x: number, y = 0, z = 0) {
  m.makeRotationFromEuler(new Euler(x, y, z, "YXZ")).setPosition(point);
}

function arm(m: Matrix4, from: Vector3, to: Vector3) {
  const y = new Vector3().subVectors(from, to).normalize();
  const z = new Vector3(0, -y.z, y.y).normalize();
  m.makeBasis(new Vector3().crossVectors(y, z), y, z).setPosition(from);
}

// Parallel-transport the hose section along a cubic running below the elbow.
// Its local +Y axis follows the hose from the pack to the socket on the tool.
function cable(joints: Matrix4[], drift: number) {
  const a = new Vector3(0.256, -0.106, -0.214).applyMatrix4(joints[body]!);
  const b = new Vector3(0.548, -0.216, -0.212).applyMatrix4(joints[body]!);
  const c = new Vector3(0.386, -0.057 + drift, -0.051).applyMatrix4(joints[tool]!);
  const d = new Vector3(0.059, 0.189, -0.007).applyMatrix4(joints[tool]!);
  const x = new Vector3(0, 0, 1);
  const y = new Vector3(), z = new Vector3(), point = new Vector3();
  const ab = b.clone().sub(a), bc = c.clone().sub(b), cd = d.clone().sub(c);
  for (let i = 0; i < cableRings; i++) {
    const t = i / (cableRings - 1), u = 1 - t;
    point.copy(a).multiplyScalar(u ** 3).addScaledVector(b, 3 * u * u * t)
      .addScaledVector(c, 3 * u * t * t).addScaledVector(d, t ** 3);
    y.copy(ab).multiplyScalar(u * u).addScaledVector(bc, 2 * u * t).addScaledVector(cd, t * t).normalize();
    z.crossVectors(x, y).normalize();
    x.crossVectors(y, z);
    joints[cableStart + i]!.makeBasis(x, y, z).setPosition(point);
  }
}

export function rig() {
  const joints = Array.from({ length: jointCount }, () => new Matrix4());
  const root = new Matrix4();
  const center = new Vector3();
  const thrust = new Vector3();

  function pose(point: Vector3, face: Vector3, p: number, reduced: boolean) {
    const flight = 1 - ease(p, 0.242, 0.399) + ease(p, 0.816, 0.908);
    const drift = reduced ? 0 : Math.sin(p * 37);
    const swing = reduced ? 0 : Math.sin(p * 23 + 0.7);
    const trim = reduced ? 0 : Math.sin(p * 127);
    const lean = 0.435 - 0.16 * flight + 0.028 * drift;
    const yaw = Math.atan2(face.x, face.z);
    const origin = new Vector3(0, 0.636 + drift * 0.016, -reach + swing * 0.017);
    center.copy(origin).applyMatrix4(root.makeRotationY(yaw)).add(point);
    root.setPosition(center);
    const torso = joints[body]!;
    rotate(torso, new Vector3(), lean, 0.055 * swing, -0.075 * swing);
    const head = joints[helmet]!;
    const nod = 0.205 - 0.282 * flight + 0.042 * swing;
    rotate(head, new Vector3(0, 0.444, 0.044).applyMatrix4(torso), lean + nod, -0.075 * drift, -0.045 * swing);
    const torch = joints[tool]!;
    const tip = new Vector3(0.034 * swing * flight, 0.106 * flight, -0.107 * flight).sub(origin);
    rotate(torch, tip, -0.586 - 0.212 * flight + drift * 0.048 + trim * 0.024,
      swing * 0.08, drift * 0.059 + trim * 0.06);

    for (const { side, upper, fore, thigh, shin, boot } of limbs) {
      const shoulder = new Vector3(side * 0.242, 0.152, 0.02).applyMatrix4(torso);
      const hand = wrist(side).applyMatrix4(torch);
      const line = hand.clone().sub(shoulder);
      const span = line.length();
      line.divideScalar(span);
      const pole = new Vector3(side * 0.67, -0.33, -1);
      pole.addScaledVector(line, -line.dot(pole)).normalize();
      const along = (span ** 2 + upperLength ** 2 - foreLength ** 2) / (2 * span);
      const bend = Math.sqrt(Math.max(0, upperLength ** 2 - along ** 2));
      const elbow = shoulder.clone().addScaledVector(line, along).addScaledVector(pole, bend);
      arm(joints[upper]!, shoulder, elbow);
      arm(joints[fore]!, elbow, hand);

      // Asymmetric flexion lets one knee tuck while the other leg trails.
      // Every pivot is derived from the previous segment's actual endpoint.
      const hip = new Vector3(side * 0.106, -0.217, -0.004).applyMatrix4(torso);
      const tuck = side * (0.255 + 0.069 * swing);
      rotate(joints[thigh]!, hip, -0.295 + flight * 0.226 + tuck, side * 0.08, side * 0.126);
      const knee = new Vector3(0, -thighLength, 0).applyMatrix4(joints[thigh]!);
      const angle = 0.894 + flight * 0.186 - 0.53 * tuck + drift * 0.083;
      rotate(joints[shin]!, knee, angle, -side * 0.073, side * 0.072);
      const ankle = new Vector3(0, -shinLength, 0).applyMatrix4(joints[shin]!);
      rotate(joints[boot]!, ankle, angle - 0.339, side * 0.106, side * 0.072);
    }
    cable(joints, 0.028 * drift);
    thrust.set(reduced ? 0 : flight, reduced ? 0 : p * 76, drift);
    return center;
  }

  return { pose, center, root, joints, thrust };
}
