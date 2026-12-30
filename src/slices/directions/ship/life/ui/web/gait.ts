import * as T from "three";
import type { Appearance } from "./appearance";
import motion from "./gait.json";

// The data used in this project was obtained from mocap.cs.cmu.edu.
// The database was created with funding from NSF EIA-0196217.
// https://mocap.cs.cmu.edu/ permits commercial products, no resale of data.
// Bruce Hahne's BVH conversion, https://github.com/una-dinosauria/cmu-mocap
// 106_19 (814–992), 104_02 (108–555), 120 Hz excluding the T-pose.
// Average mirrored steps at midstance, retain three harmonics, fit the
// amplitudes to the suit. Values are milliradians and millimetres.
export function gait({ fine, walk }: Appearance, stride: number, side = 1) {
  const clip = fine ? motion.female : motion.male;
  const time = ((stride + (side < 0 ? 1 : 0)) % 2) * clip.arm.length * 0.5;
  const frame = Math.floor(time);
  // Cyclic Hermite interpolation keeps angular velocity continuous at
  // every key, including when the opposite foot starts the next step.
  const read = (track: number[]) => {
    const n = track.length, t = time - frame;
    const a = track[frame]!, b = track[(frame + 1) % n]!;
    const start = (b - track[(frame + n - 1) % n]!) / 2;
    const end = (track[(frame + 2) % n]! - a) / 2;
    const curve = t * (1 - t) * (start * (1 - t) - end * t);
    return (a + (b - a) * t * t * (3 - 2 * t) + curve) * 0.001;
  };
  return {
    arm: read(clip.arm) * walk.swing - walk.elbow * 0.43,
    forearm: read(clip.forearm) * walk.swing + walk.elbow,
    outward: read(clip.outward),
    lateral: read(clip.lateral),
    twist: read(clip.twist) * walk.twist,
    bob: read(clip.bob),
  };
}

// At midstance the hip over the free foot drops. The chest counters
// that roll, and the pelvis turns forward with the advancing thigh.
export function weightShift(look: Appearance, stride: number, walk: number, carrying: boolean) {
  const motion = gait(look, stride);
  const phase = stride * Math.PI;
  const support = Math.cos(phase - 0.14) * walk;
  const sway = look.walk.sway;
  const roll = (look.fine ? 0.061 : 0.046) * support * sway;
  const loading = Math.sin(2 * phase - 0.36) * walk;
  return {
    roll,
    yaw: 0.046 * Math.sin(phase - 0.06) * walk,
    sway: -(look.fine ? 0.027 : 0.023) * sway * support,
    bob: motion.bob * walk,
    lead: 0.008 * loading,
    nod: 0.019 * loading + 0.007 * support,
    lean: (carrying ? 0.03 : 0.019) * walk + 0.013 * loading,
    chest: motion.twist * walk * (carrying ? 0.72 : 1),
  };
}

export type WeightShift = ReturnType<typeof weightShift>;

// Reconstruct the target wrist from this actor's shoulder and segment
// lengths. The same elbow plane guides collision handling beside the torso.
export function armSwing(look: Appearance) {
  const { fine } = look;
  const elbow = new T.Vector3(), wrist = new T.Vector3();
  const angles = new T.Euler(), rotation = new T.Quaternion();
  function link(v: T.Vector3, length: number, forward: number, side: number) {
    const r = Math.cos(side) * length;
    v.set(r * Math.sin(forward), -r * Math.cos(forward), length * Math.sin(side));
  }
  return (limb: { s: number; hand: T.Bone; upper: T.Bone; pole: T.Vector3 }, stride: number, weight: number) => {
    const { s, hand, upper, pole } = limb;
    const key = gait(look, stride, s);
    // The fitted sleeve needs less space between elbow and ribcage.
    const clearance = fine ? 0.78 : 1;
    link(elbow, 0.311, key.arm, s * key.outward * clearance);
    link(wrist, 0.272, key.forearm, s * key.lateral * clearance);
    hand.position.lerp(wrist.add(elbow).add(upper.position), weight);
    pole.lerp(elbow, weight);
    // Fingers follow the forearm with a relaxed inward turn of the palm.
    const pitch = key.forearm - Math.PI / 2 - 0.09;
    rotation.setFromEuler(angles.set(s * (fine ? 1.52 : 1.34), s * 0.08, pitch, "YZX"));
    hand.quaternion.slerp(rotation, weight);
  };
}
