import { armSwing } from "./gait";
import { unpack as raw } from "./packed";
import { reachGuard } from "./reach";
import { finishSuit } from "./outfit";
// The animation bake supplies bind-relative world rotations. Rebuild joint
// positions from the target rest lengths; floor, chairs and props stay in IK.
import * as T from "three";
import suits from "./suits.json";
import keys from "./motions.json";
import type { Figure } from "./crew";
import type { Motion } from "./motion";
import { cupAngle, type Load } from "./handling";
import { ease, sleeping } from "./posture";
import type { Seat } from "./seats";

type Clip = keyof typeof keys.clips;
const V = () => new T.Vector3(),
  Q = () => new T.Quaternion();
const { names, parents, clips } = keys;
export interface SuitData {
  names: readonly string[];
  rest: T.Vector3[];
  p: Int16Array;
  j: Uint8Array;
  w: Uint8Array;
  t: Uint16Array;
}
const qdata = new Map<string, Int16Array>();
const templates = new Map<boolean, SuitData>();
export function template(fine: boolean) {
  const saved = templates.get(fine);
  if (saved) return saved;
  const blob = fine ? suits.Female : suits.Male;
  const suit = {
    names: [...names, ...blob.guides],
    rest: blob.rest.map((v) => V().fromArray(v)),
    p: new Int16Array(raw(blob.p).buffer),
    j: raw(blob.j),
    w: raw(blob.w),
    t: new Uint16Array(raw(blob.t).buffer),
  };
  templates.set(fine, suit);
  return suit;
}
type Limb = {
  s: number;
  upper: T.Bone;
  fore: T.Bone;
  hand: T.Bone;
  thigh: T.Bone;
  shin: T.Bone;
  foot: T.Bone;
};
const axisX = new T.Vector3(1, 0, 0),
  axisY = new T.Vector3(0, 1, 0);
const gain = 1 / 32766;
function read(q: T.Quaternion, data: Int16Array, i: number) {
  return q
    .set(data[i]! * gain, data[i + 1]! * gain, data[i + 2]! * gain, data[i + 3]! * gain)
    .normalize();
}
export function skinSuit(f: Figure, body: T.Bone, hips: T.Bone, limbs: Limb[], scale: number) {
  const { fine, skin: complexion, seed } = f.look;
  const data = template(fine);
  const rest = data.rest;
  const wrist = Math.abs(rest[names.indexOf("hand_l")]!.z);
  const jacket = f.look.cloth;
  const seals = finishSuit(f, body, limbs);
  const pants = new T.Color(jacket).lerp(new T.Color(0x203246), 0.62).multiplyScalar(0.62).getHex();
  const bones = f.suit(data, (x, y, z) => {
    const side = Math.abs(z);
    if (side > wrist - 0.036) return [complexion, 7, 1];
    return [side > wrist - 0.065 ? 0x252a33 : y < -0.61 ? 0x45352d : y < 0.093 ? pants : jacket, 6, 1];
  });
  const rotations = names.map(Q),
    positions = names.map(V),
    temp = V();
  const sampleA = Q(),
    sampleB = Q(),
    zero = Q();
  function keyframe(clip: Clip, t: number, weight = 1) {
    if (weight <= 0) return;
    const a = clips[clip];
    let array = qdata.get(clip);
    if (!array) {
      array = new Int16Array(raw(a.r).buffer);
      qdata.set(clip, array);
    }
    const time = T.MathUtils.clamp(t, 0, 1) * a.frames;
    const first = Math.min(a.frames - 1, Math.floor(time));
    for (let j = 0; j < names.length; j++) {
      const i = 4 * (first * names.length + j);
      read(sampleA, array, i).slerp(read(sampleB, array, i + 4 * names.length), time - first);
      if (weight === 1) rotations[j]!.copy(sampleA);
      else rotations[j]!.slerp(sampleA, weight);
    }
  }
  function positionsFromKeys() {
    for (let i = 1; i < names.length; i++) {
      const p = parents[i]!;
      positions[i]!.subVectors(rest[i]!, rest[p]!).applyQuaternion(rotations[p]!).add(positions[p]!);
    }
  }
  function skin(i: number, q: T.Quaternion, v: T.Vector3, scale?: T.Vector3) {
    const bone = bones[i]!;
    bone.quaternion.copy(q);
    if (scale) bone.scale.copy(scale);
    bone.position.copy(v).sub(temp.copy(rest[i]!).multiply(bone.scale).applyQuaternion(q));
  }
  const hip = names.indexOf("pelvis");
  const chest = names
    .map((name, i) => ({ name, i }))
    .filter(({ name }) => /^(spine|clavicle|neck|Head)/.test(name));
  const sideInfo = limbs.map((l) => {
    const s = l.s;
    const id = (str: string) => names.indexOf(str + (s < 0 ? "_l" : "_r"));
    const hand = id("hand");
    return {
      ...l,
      trim: seals[l.s < 0 ? 0 : 1]!,
      shoulderId: id("upperarm"),
      elbowId: id("lowerarm"),
      bend: data.names.indexOf(s < 0 ? "bend_l" : "bend_r"),
      twist: data.names.indexOf(s < 0 ? "twist_l" : "twist_r"),
      handId: hand,
      thighId: id("thigh"),
      kneeId: id("calf"),
      ankleId: id("foot"),
      toe: id("ball"),
      flipArm: Q().setFromAxisAngle(axisX, (s * Math.PI) / 2),
      flipHand: Q().setFromAxisAngle(axisY, (s * Math.PI) / 2),
      unflipHand: Q().setFromAxisAngle(axisY, (-s * Math.PI) / 2),
      digits: names.slice(hand + 1, hand + 16).map((label, j) => ({
        i: hand + j + 1,
        cup: cupAngle(label, fine),
      })),
      chain: V(),
      pole: V(),
      elbow: V(),
      orientation: Q(),
      correction: Q(),
    };
  });
  const center = V(),
    tmp = V(),
    q = Q();
  const swingArm = armSwing(f.look);
  const protect = reachGuard(sideInfo, body, hips, fine);
  const relax = Q(),
    restPose = Q(),
    swing = new T.Euler(0, 0, 0, "YZX");
  const cuffTurn = Q().setFromAxisAngle(new T.Vector3(0, 0, 1), Math.PI * 0.5);
  const rotUp = V(),
    rotFront = V(),
    rotAcross = V(),
    axes = new T.Matrix4();
  function segment(b: T.Bone, start: T.Vector3, end: T.Vector3, len: number) {
    rotUp.subVectors(start, end);
    b.scale.y = rotUp.length() / len;
    rotUp.normalize();
    rotFront.set(rotUp.y, -rotUp.x, 0).normalize();
    rotAcross.crossVectors(rotFront, rotUp);
    b.quaternion.setFromRotationMatrix(axes.makeBasis(rotFront, rotUp, rotAcross));
    b.position.copy(start);
  }
  return (state: Motion, clock: number, talking: boolean, seat?: Seat, load?: Load) => {
    const t = clock + (seed % 113);
    const cycle = (key: Clip) => (t / clips[key].duration) % 1;
    const inBed = sleeping(state.site);
    const mix = state.settled;
    const foldTime = (t + (seed % 12)) % 38;
    const folded = mix * ease(foldTime, 5, 6.35) * (1 - ease(foldTime, 12.6, 13.75));
    keyframe("stand", cycle("stand"));
    let reach = 0;
    let finger = 0.42;
    if (inBed) {
      keyframe("riseBed", 1 - mix);
    } else if (seat) {
      keyframe(
        state.destination && state.destination !== state.site ? "rise" : "sit",
        state.destination && state.destination !== state.site ? 1 - mix : mix,
      );
      const end = ease(mix, 0.68, 1);
      if (seat.kind === "table") keyframe(state.meal ? "pickup" : "drink", cycle("drink"), end);
      else
        keyframe(
          seat.kind === "pilot" ? "helm" : seat.kind === "council" ? "discuss" : "chair",
          cycle("chair"),
          end,
        );
      reach = seat.starter01 ? 0 : 4 * mix * (1 - mix) * 0.76;
      if (!state.onDuty && seat.kind === "bench") reach += end * 0.85;
      finger = seat.kind === "table" ? 0.64 : 0.28;
    } else if (state.chore) {
      // Surface IK already placed the wrists. Only inherit finger articulation.
      finger = 0.33;
    } else if (state.working || state.assigned || state.finishing) {
      if (state.site === "tech") keyframe("fix", cycle("fix"));
      else if (state.site === "garden") keyframe("water", cycle("water"));
      else keyframe("pickup", cycle("pickup"));
      finger = 0.62;
    } else {
      keyframe("speak", cycle("speak"), talking || state.meeting ? 0.81 : 0);
      keyframe("fold", cycle("fold"), folded);
      reach = 1;
      finger = 0.141 + 0.547 * folded;
    }
    if (state.walk > 0) {
      keyframe(seed % 3 ? "walk" : "formal", (state.stride * 0.5) % 1, state.walk);
      reach = T.MathUtils.lerp(reach, 1, state.walk);
      finger = T.MathUtils.lerp(finger, 0.237, state.walk);
    }
    if (load) reach = 0;
    const idle = !load && !state.chore && !seat && !inBed && !state.working && !state.assigned && !state.finishing;
    const soft = idle ? 1 - folded : 0;
    positionsFromKeys();
    skin(hip, hips.quaternion, hips.position);
    for (const { i } of chest) {
      const amount = ease(rest[i]!.y, 0, 0.318);
      q.copy(hips.quaternion).slerp(body.quaternion, amount);
      center.copy(rest[i]!).multiply(body.scale).applyQuaternion(q).add(hips.position);
      skin(i, q, center, body.scale);
    }
    for (const l of sideInfo) {
      const { s, upper, fore, hand, pole, orientation } = l;
      const handPose = rotations[l.handId]!;
      if (reach > 0) {
        center.copy(positions[l.handId]!).add(hips.position);
        orientation.copy(handPose).multiply(l.unflipHand);
        hand.quaternion.slerp(orientation, reach);
        hand.position.lerp(center, reach);
      }

      // Use the source clip's timing. Place the support arm just below
      // the opposite forearm so the palms rest on the outside of the folds.
      const cradle = idle ? folded : 0;
      const relaxArm = idle && !talking && !state.meeting
        ? 1 - cradle
        : !load && (inBed || seat) ? 1 - ease(mix, 0, 0.19) : 0;
      if (relaxArm > 0) {
        // Keep the wrist close to the thigh and the palm facing inwards.
        const weight = relaxArm * 0.91;
        center.set(
          0.061 + 0.014 * Math.sin(0.47 * t + s),
          -0.081 + 0.006 * s,
          (fine ? 0.218 : 0.229) * s,
        ).add(hips.position);
        hand.position.lerp(center, weight);
        restPose.setFromEuler(
          swing.set(s * (fine ? 1.51 : 1.31), s * 0.072, -1.34 + 0.059 * Math.sin(0.534 * t + s), "YZX"),
        );
        hand.quaternion.slerp(restPose, weight);
      }
      if (cradle > 0) {
        const raised = s > 0;
        const weight = ease(cradle, 0, 0.89);
        restPose.setFromEuler(
          swing.set(raised ? 1.51 : -2.68, raised ? 1.779 : -1.752, raised ? 0.173 : 0.009, "YZX"),
        );
        center.set(raised ? 0.219 : 0.209, raised ? 0.267 : 0.13, raised ? -0.083 : 0.072);
        center.x += 0.073 * Math.sin(Math.PI * weight);
        center.applyQuaternion(body.quaternion).add(hips.position);
        restPose.premultiply(body.quaternion);
        hand.quaternion.slerp(restPose, weight);
        hand.position.lerp(center, weight);
      }
      pole
        .subVectors(fore.position, upper.position)
        .lerp(tmp.subVectors(positions[l.elbowId]!, positions[l.shoulderId]!), reach);
      if (relaxArm > 0) pole.lerp(tmp.set(-0.28, -0.15, 0.036 * s), 0.86 * relaxArm);
      if (cradle > 0) pole.lerp(tmp.set(0.102, -0.306, 0.18 * s), cradle);
      if (state.walk > 0 && !load) swingArm(l, state.stride, state.walk);
      if (seat?.service && seat.service.tray === undefined)
        pole.lerp(tmp.set(-0.34, -0.41, 0.104 * s), ease(mix, 0.52, 0.94));
    }
    if (seat?.service && mix > 0.48) {
      const service = seat.service;
      const distance = service.edge + 0.27 * (1 - ease(mix, 0.48, 0.88));
      protect(clock, distance / scale, (service.top - (seat.starter01 ? state.floor : 0.043)) / scale, !!load);
    } else protect(clock, Infinity, 0, !!load);
    for (const l of sideInfo) {
      const { s, upper, fore, hand, elbow, orientation } = l;
      const handPose = rotations[l.handId]!;
      segment(upper, upper.position, elbow, 0.311);
      segment(fore, elbow, hand.position, 0.272);
      q.copy(upper.quaternion).multiply(l.flipArm);
      if (reach > 0.001) {
        const turn = tmp.set(0, 0, s).applyQuaternion(rotations[l.shoulderId]!);
        const next = center.subVectors(elbow, upper.position).normalize();
        orientation.setFromUnitVectors(turn, next).multiply(rotations[l.shoulderId]!);
        q.slerp(orientation, reach);
      }
      skin(l.shoulderId, q, upper.position);
      // Parallel-transport the upper sleeve down the arm. Preserve the
      // outer elbow with its own half-angle guide. Only the lower sleeve
      // takes up the rotation from carrying a cup or turning a palm.
      const humerus = rotFront.subVectors(elbow, upper.position).normalize();
      const ulna = rotUp.subVectors(hand.position, elbow).normalize();
      const lower = orientation.setFromUnitVectors(humerus, ulna).multiply(q);
      skin(l.bend, restPose.copy(q).slerp(lower, 0.5), elbow);
      skin(l.elbowId, lower, elbow);
      const palm = rotFront.set(1, 0, 0).applyQuaternion(hand.quaternion);
      q.setFromUnitVectors(palm, ulna).multiply(hand.quaternion).multiply(l.flipHand);
      lower.slerp(q, 0.81);
      skin(l.twist, lower, elbow);
      fore.quaternion.copy(lower).multiply(q.copy(l.flipArm).invert());
      l.trim.position.copy(hand.position);
      l.trim.quaternion
        .copy(fore.quaternion)
        .slerp(orientation.copy(hand.quaternion).multiply(cuffTurn), 0.64);
      l.correction.copy(handPose).invert();
      handPose.copy(hand.quaternion).multiply(l.flipHand);
      positions[l.handId]!.copy(hand.position);
      skin(l.handId, handPose, hand.position);
      // Let the thumb settle beside the index during free swing. Preserve
      // the curled support shape whenever the hand is needed for a task.
      for (const { i, cup } of l.digits) {
        const bend = names[i]!.startsWith("pinky")
          ? finger * 0.64
          : names[i]!.startsWith("thumb")
            ? Math.max(finger, 0.39)
            : finger;
        const relative = rotations[i]!.premultiply(l.correction).slerp(zero, 1 - bend);
        // The four fingers fold toward the palm in the bind frame,
        // with progressively more flexion from index to little finger.
        const label = names[i]!;
        const segment = label.includes("_01_") ? 0.26 : label.includes("_02_") ? 0.72 : 1;
        if (label.startsWith("thumb")) {
          relax
            .setFromAxisAngle(axisY, -s * (0.19 + 0.087 * finger))
            .multiply(orientation.setFromAxisAngle(axisX, (0.154 - 0.51 * soft) * s));
        } else {
          const stagger = label.startsWith("pinky")
            ? 0.225
            : label.startsWith("ring")
              ? 0.137
              : label.startsWith("middle")
                ? 0.065
                : 0;
          const curl =
            seat?.kind === "table"
              ? state.meal
                ? 0.938
                : 1.17
              : seat?.keyboard || seat?.kind === "pilot"
                ? 0.34
                : 0.874 + finger * 0.38;
          const loosen = soft * (label.startsWith("index") ? 0.36 : label.startsWith("middle") ? 0.22 : 0.13);
          relax.setFromAxisAngle(axisX, s * (curl + stagger - loosen) * segment);
        }
        if (load) {
          const grip = load.grips[s < 0 ? 0 : 1];
          const curl = grip === "support" ? 0.128 : grip === "rim" ? 0.44 : 0.84;
          const flex = label.startsWith("thumb") ? (grip === "handle" ? -0.41 : -0.54) : curl * segment;
          relative.setFromAxisAngle(axisX, s * (grip === "cup" ? cup : flex));
        } else relative.slerp(relax, seat?.kind === "table" ? 0.895 : 0.805);
        relative.premultiply(handPose);
        const p = parents[i]!;
        const point = positions[i]!.subVectors(rest[i]!, rest[p]!)
          .applyQuaternion(rotations[p]!)
          .add(positions[p]!);
        skin(i, relative, point);
      }
      skin(l.thighId, l.thigh.quaternion, l.thigh.position, l.thigh.scale);
      skin(l.kneeId, l.shin.quaternion, l.shin.position, l.shin.scale);
      skin(l.ankleId, l.foot.quaternion, l.foot.position);
      skin(
        l.toe,
        l.foot.quaternion,
        tmp
          .subVectors(rest[l.toe]!, rest[l.ankleId]!)
          .applyQuaternion(l.foot.quaternion)
          .add(l.foot.position),
      );
    }
  };
}
