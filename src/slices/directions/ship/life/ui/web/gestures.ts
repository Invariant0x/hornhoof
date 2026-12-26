import { bunkStep, helmSteps } from "./boarding";
import { weightShift } from "./gait";
import type { Actor } from "./crew";
import type { Motion } from "./motion";
import type { Seat } from "./seats";
import { blend, turn, ease, chairPose, bedPose } from "./posture";

const { PI, sin, cos } = Math;
const sides = [-1, 1] as const;

// Heights above the lowest point of the rolled sole, measured in the
// ankle frame of suits.json. The heel and toe curve up before the ends
// of the mesh. Rotating around a bounding box would leave the boot aloft.
function ankleHeight(pitch: number, fine: boolean) {
  const c = cos(pitch), s = sin(pitch);
  if (pitch < 0) {
    return Math.max(
      0.098 * c - (fine ? 0.123 : 0.108) * s,
      (fine ? 0.097 : 0.0962) * c - 0.147 * s,
      0.094 * c - 0.169 * s,
      0.089 * c - 0.19 * s,
    );
  }
  return Math.max(
    0.098 * c - (fine ? 0.123 : 0.101) * s,
    (fine ? 0.0953 : 0.0962) * c - 0.015 * s,
    (fine ? 0.0934 : 0.0929) * c + (fine ? 0.032 : 0.03) * s,
  );
}
function hold(t: number, start: number, end: number, ramp = 0.82) {
  return ease(t, start, start + ramp) * (1 - ease(t, end - ramp, end));
}

// A person's rhythm is derived from the unpaused simulation clock. Short
// gestures overlap breathing and weight shifts, but never a travelling gait.
export function idlePose(p: Actor, s: Motion, t: number) {
  const walk = s.walk,
    still = (1 - walk) * s.settled;
  const seed = p.look.seed;
  const phase = (t + (seed % 29)) % 67;
  const idle = s.carry || s.working || s.bed ? 0 : still;
  const wrist = hold(phase, 4, 9) * idle,
    stretch = hold(phase, 21, 25.2) * idle;
  const neck = hold(phase, 36, 39.6) * idle,
    look = hold(phase, 52, 58, 1.52) * idle;
  const flex = sin(t * 0.83);
  const weight = sin(t * 0.427 + (seed % 11)) * still;
  const rest = idle * (1 - Math.max(neck, stretch, wrist));
  const lean = seed & 1 ? 1 : -1;
  const cross = rest * hold((t + (seed % 34)) % 36, 4, 15, 1.5);
  const behind = rest * hold((t + (seed % 34)) % 36, 19, 25.5, 1.4);
  const handAtBelt = rest * (1 - cross) * (1 - behind) * (0.69 + 0.19 * sin(t * 0.62 + (seed % 17)));
  const movement = walk ? weightShift(p.look, s.stride, walk, !!s.carry) : undefined;
  // Vertical travel peaks at midstance and bottoms at heel strike.
  // Both planted soles remain fixed as the pelvis crosses the stance leg.
  // Standing legs carry the body's full height. The supporting knee only
  // flexes when the next heel takes weight. A planted foot limits the lift.
  let hip = 0.926 - 0.004 * weight * weight - walk * 0.005 + (movement?.bob ?? 0);
  if (s.feet)
    for (const foot of s.feet) {
      const fore = foot.x / p.scale - (movement?.lead ?? 0);
      const ankle = ankleHeight(foot.pitch, p.look.fine);
      const limit =
        Math.sqrt(Math.max(0.08, 0.826 ** 2 - fore * fore)) + ankle + (foot.ground + foot.lift) / p.scale;
      hip = Math.min(hip, limit + 0.096 * Math.sign(foot.z) * sin(movement?.roll ?? 0));
    }
  p.stance(hip);
  p.pose(
    t,
    0.043 + (movement?.lean ?? 0) + 0.094 * wrist - 0.075 * stretch + 0.014 * cross - 0.037 * behind,
    0.068 + (movement?.nod ?? 0) + 0.068 * flex * (1 - walk) + 0.437 * wrist - 0.156 * stretch + 0.085 * neck - 0.041 * behind,
    (0.151 * cos(t * 0.647) + 0.104 * sin(t * 1.031)) * (1 - walk) +
      0.653 * look -
      0.295 * wrist +
      0.041 * sin(t * 1.24 + seed % 13) * walk +
      (s.gaze ?? 0),
    (movement?.chest ?? 0) +
      0.038 * sin(t * 0.694) * (1 - walk) +
      0.161 * look -
      0.064 * weight +
      0.046 * cross * lean,
    0,
    (movement?.sway ?? 0) + 0.042 * weight + 0.013 * handAtBelt * lean,
    0,
    movement,
  );
  for (const side of sides) {
    const foot = s.feet?.[side < 0 ? 0 : 1];
    if (foot) {
      // Roll around the contact point of the sole, not the ankle. Pitch
      // raises the heel without moving the toe through the metal floor.
      const h = ankleHeight(foot.pitch, p.look.fine);
      // Integrate the rolling radius through the pitch change.
      const dx = -0.5 * (0.098 + h) * foot.pitch;
      const az = foot.yaw - 0.065 * side;
      p.plant(
        side,
        foot.x / p.scale + dx * cos(az),
        h + (foot.ground + foot.lift) / p.scale,
        foot.z / p.scale - dx * sin(az),
        foot.pitch,
        foot.yaw,
      );
    } else p.plant(side, 0.065 * side, 0.1, side * 0.112);
    const belt = side === lean ? handAtBelt : handAtBelt * 0.115;
    let x = 0.074 + 0.015 * sin(t * 0.88 + side);
    let y = 0.746 + 0.013 * flex;
    let z = side * ((p.look.fine ? 0.207 : 0.229) + 0.013 * weight);
    let pitch = -1.39 + 0.119 * flex;
    let roll = (0.539 + 0.17 * flex) * side;
    x = blend(x, 0.092, belt);
    y = blend(y, 1.011, belt);
    z = blend(z, 0.191 * side, belt);
    pitch = blend(pitch, -0.62, belt);
    roll = blend(roll, 1.158 * side, belt);
    x = blend(x, 0.211 + 0.018 * side, cross);
    y = blend(y, 1.211 + 0.05 * side, cross);
    z = blend(z, -0.103 * side, cross);
    pitch = blend(pitch, 0.176, cross);
    roll = blend(roll, 1.44 * side, cross);
    x = blend(x, -0.184, behind);
    y = blend(y, 1.024 + side * 0.017, behind);
    z = blend(z, 0.043 * side, behind);
    pitch = blend(pitch, -0.557, behind);
    roll = blend(roll, 1.05 * side, behind);
    const check = side < 0 ? wrist : hold(phase, 4.66, 8.4) * still;
    x = blend(x, side < 0 ? 0.383 : 0.362, check);
    y = blend(y, side < 0 ? 1.168 : 1.209 + 0.014 * cos(12 * t), check);
    z = blend(z, side < 0 ? -0.043 : 0.012, check);
    pitch = blend(pitch, 0.16, check);
    roll = blend(roll, side < 0 ? -1.42 : 0.638, check);
    x = blend(x, 0.316, stretch);
    y = blend(y, 1.531 + 0.033 * flex, stretch);
    z = blend(z, 0.087 * side, stretch);
    pitch = blend(pitch, 0.76, stretch);
    if (side > 0) {
      x = blend(x, -0.061, neck);
      y = blend(y, 1.482 + 0.025 * sin(5.2 * t), neck);
      z = blend(z, 0.118, neck);
      pitch = blend(pitch, 1.71, neck);
    }
    const swivel = side * (0.044 + cross * 1.148 + behind * 0.761);
    p.grip(side, x, y, z, pitch, swivel, roll);
  }
}

// Instead of lowering a straight figure through the cushion, enter with
// two small side steps, turn the pelvis, brace, then bend at the knees.
// Both the standing and seated ankle targets are fixed in the deck frame.
function seatSteps(p: Actor, s: Motion, chair: Seat, progress: number, yaw: number) {
  if (chair.starter01 && chair.kind === "pilot") {
    helmSteps(p, s, chair, progress, yaw);
    return;
  }
  const { x, z } = p.base.position;
  // Pivot around the centre of the *feet*, not the cushion. Otherwise the
  // boot nearest the chair swings through its planted counterpart.
  const centre = chair.starter01 ? 0.642 - 0.115 / p.scale : 0.384;
  const seatX = (chair.slide?.x ?? chair.x) + p.scale * centre * cos(chair.angle),
    seatZ = (chair.slide?.z ?? chair.z) - p.scale * centre * sin(chair.angle);
  const halfway = turn(s.yaw, chair.angle, 0.5);
  const near = (seatX - s.x) * sin(halfway) + (seatZ - s.z) * cos(halfway) > 0 ? 1 : -1;
  for (const side of sides) {
    const foot = p.feet[side < 0 ? 0 : 1]!;
    // The destination is the actual ankle target of the current job, so
    // moving from the last footfall into typing or eating needs no snap.
    const phase = progress - (side === near ? 0 : 0.238);
    const first = ease(phase, 0.012, 0.241),
      second = ease(phase, 0.486, 0.715);
    const k = 0.5 * (first + second);
    const lift = 0.048 * (sin(PI * first) + sin(PI * second));
    const facing = turn(s.yaw, chair.angle, k);
    const target = chair.starter01 ? 0 : foot.position.x - centre;
    // Move along the near edge, then take the last step past the stool.
    const clear = chair.starter01 ? 0.103 * sin(PI * k) : 0;
    const reach = blend(0.065 * side, target, k) + clear,
      lateral = blend(0.112 * side, foot.position.z, k) + 0.036 * side * sin(PI * k);
    const u = blend(s.x, seatX, k) + p.scale * (reach * cos(facing) + lateral * sin(facing)) - x;
    const v = blend(s.z, seatZ, k) + p.scale * (-reach * sin(facing) + lateral * cos(facing)) - z;
    const toe = facing - yaw + (foot.rotation.y + 0.065 * side) * k;
    p.plant(
      side,
      (u * cos(yaw) - v * sin(yaw)) / p.scale,
      blend(0.1, foot.position.y, k) + lift / p.scale,
      (u * sin(yaw) + v * cos(yaw)) / p.scale,
      foot.rotation.z * k - 1.42 * lift,
      Math.atan2(sin(toe), cos(toe)),
    );
  }
}

export function sitDown(p: Actor, s: Motion, chair: Seat, t: number, perform: (mix: number) => void) {
  const { x, z, pivot, lower, weight, sit, slide } = chairPose(s, chair, s.settled);
  const yaw = turn(s.yaw, chair.angle, pivot);
  const floor = chair.starter01 ? s.floor : chair.kind === "council" ? 0.111 : chair.kind === "pilot" ? 0.03 : 0.043;
  p.base.rotation.set(0, yaw, 0, "YXZ");
  p.base.position.set(x, blend(s.floor, floor, lower), z);
  if (lower < 1) {
    p.stance(chair.starter01 && chair.kind === "pilot" ? 0.93 : 0.918 - 0.078 * weight - 0.058 * sin(PI * sit));
    p.pose(
      t,
      0.052 + 0.386 * weight,
      0.089 + 0.304 * weight,
      0.081 * sin(t),
      0.083 * weight,
      0,
      0.03 * sin(4 * PI * sit),
    );
    for (const side of sides) {
      p.plant(side, 0.065 * side, 0.1, side * 0.111);
      if (chair.starter01) {
        const brace = ease(sit, 0, 0.32);
        p.grip(side, 0.1 + 0.13 * brace, blend(0.78, 1, brace) / p.scale,
          0.22 * side, -1.3 + 1.24 * brace, 0.08 * side, 0.58 * side);
        continue;
      }
      p.grip(
        side,
        0.089 + (side === 1 ? 0.174 : -0.095) * weight,
        0.774 + (side === 1 ? 0.056 : -0.112) * weight,
        0.235 * side,
        -1.32 + 0.55 * weight,
        0.072 * side,
        0.471 * side,
      );
    }
    p.remember();
  }
  const scoot = chair.slide ? sin(4 * PI * slide) * sin(PI * slide) : 0;
  const hip = chair.starter01 ? chair.y + (chair.hip - chair.y) * p.scale : chair.hip;
  p.stance((hip - p.base.position.y) / p.scale + 0.023 * Math.abs(scoot));
  if (chair.kind === "council") {
    const index = Number(chair.id.slice("council".length)),
      q = t * 0.56 + index * 1.82;
    p.pose(t, 0.083 + 0.043 * sin(q), 0.034 + 0.06 * cos(q), 0.28 * sin(q * 0.8));
    for (const side of sides) {
      p.plant(side, 0.383, 0.126, 0.137 * side);
      const gesture = side === 1 ? Math.max(0, sin(q * 0.6)) ** 4 : 0;
      p.grip(
        side,
        0.413 + 0.063 * gesture,
        1.046 + 0.264 * gesture,
        0.17 * side,
        -0.065,
        0.06 * side,
        0.55 * side,
      );
    }
  } else if ((chair.kind === "bench" || chair.kind === "desk") && !s.working && !s.carry) {
    const bench = chair.kind === "bench";
    const glance = hold(t % 33, 14, 19, 1.47);
    const scan = 0.241 * sin(t * 0.42 + chair.x) + 0.365 * glance;
    p.pose(
      t,
      (bench ? 0.033 : 0.101) + 0.026 * sin(t * 0.83) + 0.046 * glance,
      0.098 + 0.064 * cos(t * 0.61) - 0.083 * glance,
      scan,
      0.047 * sin(t * 0.54) + 0.072 * glance,
      0,
      0.029 * scoot,
    );
    for (const side of sides) {
      p.plant(
        side,
        0.369 + 0.037 * side,
        0.102 + 0.031 * Math.max(0, side * scoot),
        0.128 * side,
        -0.04,
        0.096 * side,
      );
      const hand = side > 0 ? hold(t % 49, 27, 30.7) : 0;
      p.grip(
        side,
        0.277 + 0.014 * side - 0.044 * hand,
        0.748 + 0.018 * sin(0.89 * t + side) + 0.475 * hand,
        0.133 * side,
        -0.386 + 0.943 * hand,
        0.133 * side,
        0.524 * side,
      );
    }
  } else perform(lower);
  if (chair.starter01 && chair.kind === "table") {
    for (const side of sides) p.plant(side, 0.642, 0.1, 0.143 * side);
  }
  if (lower < 1) {
    p.soften(lower, true);
    seatSteps(p, s, chair, sit, yaw);
    p.balance();
  }
}

export function restInBed(p: Actor, s: Motion, t: number) {
  if (!s.bed) return;
  const k = s.settled;
  const { x, z, lie, tuck, descent, anchor, mat, upper } = bedPose(s, s.bed, k);
  const rack = s.bed.rack;
  const seated = turn(s.yaw, -PI / 2, ease(k, 0, 0.27));
  const yaw = rack ? turn(seated, PI, ease(k, 0.505, 0.84)) : turn(s.yaw, PI, ease(k, 0, 0.328));
  const tilt = lie * PI * 0.5,
    level = 0.918;
  const hip = blend(s.floor + level * p.scale, anchor.y + 0.121, descent);
  const offset = level * p.scale * sin(tilt);
  p.base.position.set(x + offset * cos(yaw), hip - level * p.scale * cos(tilt), z - offset * sin(yaw));
  p.base.rotation.set(0, yaw, tilt, "YXZ");
  p.stance(level);
  const breathe = sin(1.117 * t + anchor.x);
  const roll = sin(t * 0.172 + anchor.z) * lie;
  p.pose(
    t,
    0.043 - (mat || rack ? 0.054 : 0.096) * lie + 0.23 * tuck + 0.012 * breathe,
    0.061 + 0.21 * tuck,
    0.284 * lie + 0.027 * breathe + 0.101 * roll,
    0.037 * lie + 0.017 * roll,
  );
  p.lids.scale.y = Math.max(0.02, p.lids.scale.y * (1 - ease(k, 0.75, 0.912)));
  const near = s.z > anchor.z ? 1 : -1;
  for (const side of sides) {
    // Bring the near knee up first. Until each boot leaves the deck keep
    // the sole at deck height. The higher berth also needs a climbing step.
    const chest = side !== near;
    if (rack) bunkStep(p, s, side, x, z, yaw, tilt, hip, level);
    else {
      const phase = k - (chest ? 0.081 : 0);
      const draw = ease(phase, upper ? 0.134 : mat ? 0.369 : 0.312, upper ? 0.661 : 0.769);
      const lift = sin(draw * PI) * (upper ? 0.143 : 0.071);
      const ankle = blend(s.floor + 0.1 * p.scale, hip + 0.024 * p.scale, draw) + lift;
      const h = Math.max(-0.818, (ankle - hip) / p.scale);
      const pivot = ease(k - (chest ? 0.145 : 0), 0.014, 0.154);
      const reach = blend(0.065 * side, 0.778, draw) + (0.296 + 0.037 * side) * tuck;
      const forward = Math.min(reach, Math.sqrt(Math.max(0.005, 0.829 ** 2 - h * h)));
      const angle = turn(s.yaw, PI, pivot) - yaw;
      const lateral = side * (0.112 + 0.051 * tuck);
      const fore = forward * cos(angle) + lateral * sin(angle);
      p.plant(
        side,
        fore * cos(tilt) + h * sin(tilt),
        level - fore * sin(tilt) + h * cos(tilt) + 0.038 * sin(PI * pivot),
        lateral * cos(angle) - forward * sin(angle),
        -0.429 * lie - 0.217 * sin(draw * PI),
        angle + 0.153 * side * lie,
      );
    }
    // Fold the far hand toward the navel before rolling back. In the
    // horizontal pose local +X points to the ceiling and -Y towards the feet.
    const rest = rack ? ease(k, 0.49, 0.87) : ease(k, 0.346, 0.77);
    const support = mat ? 0.1 : 0.067;
    // Reach back to the edge of the mattress and push with the near
    // hand. Its position is measured from the bunk while the torso tips.
    const brace = mat || chest ? 0 : ease(k, upper ? 0.131 : 0.232, 0.358) * (1 - ease(k, 0.454, 0.691));
    const reachBack = rack ? -0.068 : upper ? -0.087 : 0.063;
    const rim = (anchor.y + (upper ? -0.035 : rack ? 0.074 : 0.038) - hip) / p.scale;
    const palmX = reachBack * cos(tilt) + rim * sin(tilt);
    const palmY = level - reachBack * sin(tilt) + rim * cos(tilt);
    p.grip(
      side,
      blend(
        blend(0.091, chest ? 0.17 : -0.048, rest) +
          (chest ? support * (1 - rest) : -0.136) * tuck,
        palmX,
        brace,
      ),
      blend(
        blend(0.771, chest ? 1.055 : 0.818, rest) + (chest ? 0.037 : 0.061) * tuck + 0.012 * roll,
        palmY,
        brace,
      ),
      side *
        blend(
          blend(0.238, chest ? 0.008 : 0.248, rest) + (chest ? 0 : 0.114) * tuck,
          rack ? 0.258 : (Math.abs(z - anchor.z) - 0.421) / p.scale,
          brace,
        ),
      blend(blend(-1.315, chest ? -0.176 : -1.525, rest), -0.388 - tilt, brace),
      side * (chest ? 1.582 : 0.129) * (chest ? ease(k, 0.305, 0.677) : rest),
      side * blend(0.644, chest ? 1.365 : 0.938, rest),
    );
  }
  p.contact.visible = k < 0.2;
}

// The poses today's rig has no scene of its own for. Rough, with the feet on the deck.
export function sitFloor(p: Actor, t: number) {
  p.stance(0.2);
  p.pose(t, -0.04 + 0.01 * sin(t * 0.9), 0.08, 0.2 * sin(t * 0.4));
  for (const side of sides) {
    p.plant(side, 0.62, 0.1, side * 0.15);
    p.grip(side, 0.24, 0.34, side * 0.23, -1.0, side * 0.1, side * 0.6);
  }
}
export function lieFloor(p: Actor, t: number) {
  const level = 0.918;
  // Tip the whole figure back about the hips, as in a berth, down to the deck.
  p.base.rotation.z = PI / 2;
  p.base.position.x += level * p.scale;
  p.base.position.y = 0.13 - 0.02 * p.scale;
  p.stance(level);
  p.pose(t, -0.01 + 0.012 * sin(1.1 * t), 0.06, 0.1 * sin(t * 0.17));
  for (const side of sides) {
    p.plant(side, 0.065 * side, 0.1, side * 0.13);
    p.grip(side, 0.09, 0.77, side * 0.24, -1.3, side * 0.13, side * 0.6);
  }
  p.lids.scale.y = 0.02;
  p.contact.visible = false;
}
export function crouch(p: Actor, t: number) {
  p.stance(0.52);
  p.pose(t, 0.42 + 0.02 * sin(t), 0.2, 0.15 * sin(t * 0.6));
  for (const side of sides) {
    p.plant(side, 0.09 + 0.07 * side, 0.1, side * 0.14);
    p.grip(side, 0.37, 0.56, side * 0.15, -0.5, side * 0.12, side * 0.7);
  }
}
export function lean(p: Actor, t: number) {
  p.stance(0.9);
  p.pose(t, -0.13 + 0.008 * sin(t * 1.3), 0.14, 0.25 * sin(t * 0.3));
  for (const side of sides) {
    p.plant(side, 0.12 + 0.05 * side, 0.1, side * 0.11);
    p.grip(side, 0.2 + 0.02 * side, 1.17 + 0.03 * side, -0.09 * side, 0.18, side * 1.1, side * 1.4);
  }
}
