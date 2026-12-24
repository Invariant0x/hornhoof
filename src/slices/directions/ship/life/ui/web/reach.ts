import * as T from "three";
import { ease, blend } from "./posture";
// In metres, sampled from each fitted suit. The palm, metacarpal heads,
// thumb and fingertips are swept through these inflated sections before IK.
export function shellBand(h: number, fine: boolean) {
  const hip = 1 - ease(h, 0.035, 0.193);
  const chest = ease(h, 0.214, 0.338) * (1 - ease(h, 0.412, 0.53));
  const top = ease(h, 0.439, 0.52);
  const seat = fine ? 0.195 : 0.181;
  const z = blend(fine ? 0.13 : 0.151, seat, hip) + chest * (fine ? 0.035 : 0.03) + 0.022 * top;
  const x = blend(fine ? 0.102 : 0.112, 0.131, hip) + chest * (fine ? 0.021 : 0.027);
  const center = (fine ? 0.025 : 0.015) * (1 - hip) - 0.016 * top;
  return { x, z, center };
}
const v = () => new T.Vector3(),
  q = () => new T.Quaternion();
const samples = [
  [-0.019, -0.021, 0, 0.038],
  [0, 0, 0, 0.032],
  [0.042, 0.003, 0, 0.039],
  [0.077, 0, 0, 0.047],
  [0.071, -0.013, -0.042, 0.024],
  [0.048, -0.04, -0.045, 0.027],
  [0.058, -0.035, -0.063, 0.019],
  [0.076, -0.061, -0.029, 0.018],
  [0.114, -0.016, 0, 0.045],
  [0.14, -0.019, -0.017, 0.029],
  [0.141, -0.017, 0.016, 0.029],
  [0.163, 0.001, 0, 0.029],
  [0.133, 0.012, 0.031, 0.027],
  [0.115, 0.012, -0.036, 0.025],
  [0.089, -0.01, -0.049, 0.02],
] as const;

type Arm = {
  s: number;
  upper: T.Bone;
  fore: T.Bone;
  hand: T.Bone;
  elbow: T.Vector3;
  pole: T.Vector3;
  chain: T.Vector3;
};

export function reachGuard(arms: Arm[], body: T.Bone, hips: T.Bone, fine: boolean) {
  const left = arms[0]!,
    right = arms[1]!;
  const point = v(),
    local = v(),
    dir = v(),
    correction = v(),
    orientation = q(),
    axis = q();
  const forward = v(),
    lower = v(),
    candidate = v(),
    best = v(),
    along = v(),
    normal = v();
  const lengthA = 0.311,
    lengthB = 0.272;
  const past = arms.map(() => ({ wrist: v(), rotation: q(), elbow: v() }));
  let lastTime = -Infinity;
  function obstacle(p: T.Vector3, r: number, side: number, forceSide = false) {
    local.subVectors(p, hips.position);
    if (local.y < -0.2 || local.y > 0.67) return false;
    const t = ease(local.y, 0.018, 0.298);
    orientation.copy(hips.quaternion).slerp(body.quaternion, t);
    local.applyQuaternion(axis.copy(orientation).invert());
    if (local.y < -0.183 || local.y > 0.549) return false;
    const section = shellBand(local.y, fine);
    const rx = section.x + r + 0.005,
      rz = section.z + r + 0.005;
    const u = (local.x - section.center) / rx,
      w = local.z / rz;
    const d = u * u + w * w;
    if (d >= 1) return false;
    const lateral = forceSide || (side * w >= 0.38 && Math.abs(w) > Math.abs(u) * 0.84);
    if (lateral) {
      const depth = Math.min(0.055, rz * (Math.sqrt(Math.max(0, 1 - u * u)) - w * side) + 0.001);
      correction.set(0, 0, side * depth);
    } else {
      const sign = local.x < -0.037 ? -1 : 1;
      const depth = Math.min(0.053, rx * (Math.sqrt(Math.max(0, 1 - w * w)) - u * sign) + 0.001);
      correction.set(sign * depth, 0, 0);
    }
    correction.applyQuaternion(orientation);
    return true;
  }
  // The tabletop runs away from the seated player along local +X.
  // Sweep the elbow pad and three forearm sections past the rounded edge.
  // These checks also apply during a sip and while returning the spoon.
  let edge = Infinity,
    tableTop = 0;
  function elbowLoss(elbow: T.Vector3, hand: T.Vector3, side: number) {
    const sleeve = fine ? 0.052 : 0.058;
    let loss = obstacle(elbow, sleeve, side, true) ? correction.length() : 0;
    // The elbow and palm can both clear the chest while the sleeve
    // crosses its side. Test the swept forearm on the same IK circle.
    for (let i = 0; i <= 3; i++) {
      const q = i * 0.25;
      if (i && obstacle(point.lerpVectors(elbow, hand, q), sleeve - 0.013 * q, side))
        loss += correction.length();
      if (!Number.isFinite(edge)) continue;
      const x = blend(elbow.x, hand.x, q),
        y = blend(elbow.y, hand.y, q);
      const pad = 0.063 - 0.014 * q;
      const u = Math.max(0, edge - x),
        v = Math.max(0, y - tableTop);
      if (u * u + v * v < pad * pad)
        loss +=
          pad - Math.sqrt(u * u + v * v) + Math.min(Math.max(0, x - edge), Math.max(0, tableTop - y));
    }
    return loss;
  }
  function armSolve(a: Arm) {
    const { upper, hand, elbow, chain, pole, s } = a;
    chain.subVectors(hand.position, upper.position);
    const d = T.MathUtils.clamp(chain.length(), 0.161, 0.5809);
    chain.normalize();
    hand.position.copy(upper.position).addScaledVector(chain, d);
    pole.addScaledVector(chain, -pole.dot(chain));
    if (pole.lengthSq() < 0.00004)
      pole.set(-0.54, -0.63, s * 0.27).addScaledVector(chain, -pole.dot(chain));
    pole.normalize();
    const planeDist = (lengthA ** 2 - lengthB ** 2 + d * d) / (2 * d);
    const radius = Math.sqrt(Math.max(0, lengthA ** 2 - planeDist ** 2));
    along.copy(upper.position).addScaledVector(chain, planeDist);
    elbow.copy(along).addScaledVector(pole, radius);
    if (elbowLoss(elbow, hand.position, s) > 0) {
      normal.crossVectors(chain, pole).normalize();
      let score = Infinity;
      best.copy(elbow);
      // Choose the closest free point on the anatomical elbow circle.
      for (let j = 1; j <= 11; j++) {
        for (const sign of [-1, 1]) {
          const angle = 0.153 * j * sign;
          candidate
            .copy(along)
            .addScaledVector(pole, radius * Math.cos(angle))
            .addScaledVector(normal, radius * Math.sin(angle));
          const loss = elbowLoss(candidate, hand.position, s) + j * 0.001;
          if (loss < score) {
            score = loss;
            best.copy(candidate);
          }
        }
        if (score === j * 0.001) break;
      }
      elbow.copy(best);
    }
  }
  function wrist(a: Arm) {
    forward.set(1, 0, 0).applyQuaternion(a.hand.quaternion);
    lower.subVectors(a.hand.position, a.elbow).normalize();
    const angle = forward.angleTo(lower);
    if (angle <= 0.97) return;
    axis.setFromUnitVectors(forward, lower);
    orientation.identity().slerp(axis, 1 - 0.97 / angle);
    a.hand.quaternion.premultiply(orientation);
  }
  function palms(a: Arm) {
    let moved = false;
    for (const [x, y, z, r] of samples) {
      point
        .set(x, y, z * a.s)
        .applyQuaternion(a.hand.quaternion)
        .add(a.hand.position);
      if (obstacle(point, r, a.s)) {
        a.hand.position.add(correction);
        moved = true;
      }
    }
    return moved;
  }
  function separate() {
    const d = dir.subVectors(left.hand.position, right.hand.position).length();
    if (d > 0.126) return false;
    if (d < 0.008) dir.set(0, 1, 0);
    dir.normalize();
    left.hand.position.addScaledVector(dir, (0.127 - d) / 2);
    right.hand.position.addScaledVector(dir, -(0.127 - d) / 2);
    return true;
  }
  return (clock: number, edgeAt = Infinity, height = 0, carrying = false) => {
    edge = edgeAt;
    tableTop = height;
    const dt = clock - lastTime;
    if (dt === 0) {
      for (const [i, a] of arms.entries()) {
        a.hand.position.copy(past[i]!.wrist);
        a.hand.quaternion.copy(past[i]!.rotation);
        a.elbow.copy(past[i]!.elbow);
      }
      return;
    }
    // Never lag a newly acquired object's fingers behind its rigid surface.
    const smooth = !carrying && dt > 0 && dt < 0.23;
    lastTime = clock;
    for (const [i, a] of arms.entries()) {
      const saved = past[i]!;
      if (smooth) {
        const reach = saved.wrist.distanceTo(a.hand.position);
        const weight = reach < 0.028 ? 1 : Math.min(1, (dt * 1.88) / reach);
        a.hand.position.lerp(saved.wrist, 1 - weight);
        const angle = a.hand.quaternion.angleTo(saved.rotation);
        a.hand.quaternion.slerp(saved.rotation, 1 - Math.min(1, (dt * 7.9) / (angle + 0.00001)));
        const keep = 1 - ease(dt, 0, 0.097);
        a.pole.lerp(point.subVectors(saved.elbow, a.upper.position), keep * 0.615);
      }
    }
    for (let j = 0; j < 5; j++) {
      let adjust = separate();
      for (const arm of arms) {
        armSolve(arm);
        wrist(arm);
        if (palms(arm)) adjust = true;
      }
      if (!adjust) break;
    }
    for (const [i, a] of arms.entries()) {
      armSolve(a);
      wrist(a);
      const previous = past[i]!;
      previous.wrist.copy(a.hand.position);
      previous.rotation.copy(a.hand.quaternion);
      previous.elbow.copy(a.elbow);
    }
  };
}
