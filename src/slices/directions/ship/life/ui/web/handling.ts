import * as T from "three";
import type { LifeItemKind } from "@contract";
import { atCounter } from "./counter";
import type { Actor } from "./crew";
import type { Motion } from "./motion";
import type { Seat } from "./seats";

export type Grip = "support" | "handle" | "rim" | "cup";
export type Load = {
  grips: [Grip, Grip];
  origin: T.Vector3;
  spin: T.Quaternion;
};

// Box sizes of the real objects, not the larger slate used as a work tool.
// Keep the support plane on the underside even on a shorter actor.
export const readerSize = {
  book: { length: 0.15, width: 0.21, height: 0.028 },
  tablet: { length: 0.17, width: 0.24, height: 0.012 },
  work: { length: 0.22, width: 0.361, height: 0.025 },
};

export function handling(p: Actor, slate: T.Mesh) {
  const counter = atCounter(p);
  const load: Load = {
    grips: ["support", "support"],
    origin: new T.Vector3(),
    spin: new T.Quaternion(),
  };
  const point = new T.Vector3();
  const up = new T.Vector3(0, 0, 1);
  function grip(side: -1 | 1, x: number, y: number, z: number, pitch: number, kind: Grip, turn = 0) {
    load.grips[side < 0 ? 0 : 1] = kind;
    // Rotate both the target and wrist around the cup. The fingers remain
    // tangent to the porcelain while the palm follows the inward forearm.
    point.set(x, y, z);
    if (turn) point.applyAxisAngle(T.Object3D.DEFAULT_UP, turn);
    point.applyQuaternion(load.spin).add(load.origin);
    const roll = side * (kind === "support" ? Math.PI : kind === "rim" ? 2.22 : 1.53);
    p.grip(side, point.x, point.y, point.z, pitch, turn, roll);
  }
  // Support the bottom with the left palm. The other hand cups the
  // sloping outer wall and works along the rim as the dish tips to drain.
  function dish(bowl: boolean, pitch: number, wipe: number) {
    const depth = p.look.fine ? 0 : bowl ? -0.006 : -0.009;
    grip(-1, -0.003, depth, -(bowl ? 0.042 : 0.055) / p.scale, pitch, "support");
    grip(
      1,
      0.011 * wipe,
      (bowl ? 0.03 : 0.01) / p.scale,
      (bowl ? 0.091 : 0.112) / p.scale,
      pitch - 0.02 * wipe,
      "rim",
    );
  }
  function prepare(s: Motion, time: number, chair?: Seat): Load | undefined {
    const target = counter(s, time);
    const kind = s.carry;
    if (!kind && !slate.visible) return;
    if (kind) slate.visible = false;
    // Seated meals and drinks already have contact poses for the spoon and rim.
    if (p.bowl.scale.x > 0.3 || p.tea.scale.x > 0.3) return;
    const reader = kind === "book" || kind === "tablet" || !kind;
    const stride = s.walk * Math.sin(Math.PI * s.stride);
    // Bent elbows absorb part of the vertical motion to keep the drink level.
    const level = T.MathUtils.lerp(p.hips.position.y, 0.905, s.carry === "mug" ? 0.46 * s.walk : 0);
    const angle = reader ? (chair ? 0.47 : 0.32) - 0.105 * s.walk : 0;
    const cup = kind === "mug";
    const phase = time * 1.61 + (p.look.seed % 53);
    const sway = reader ? 0.016 : cup ? 0.011 : 0.005;
    const above = chair ? 0.378 : reader ? 0.264 : cup ? 0.245 : 0.196;
    // Keep the load stable relative to the chest as the feet alternate.
    const y = Math.max(
      level + above + sway * Math.cos(phase),
      chair?.service ? (chair.service.top + 0.128 - p.base.position.y) / p.scale : 0,
    );
    const x = (cup ? 0.42 - 0.012 * s.walk : 0.397 - 0.035 * s.walk) + sway * Math.sin(phase);
    load.origin.set(x, y, 0.012 * stride + (cup ? p.hips.position.z * 0.42 : 0));
    const pitch = target ? target.pitch * target.weight : 0;
    if (target) {
      load.origin.x = T.MathUtils.lerp(x, target.x, target.weight);
      load.origin.y = T.MathUtils.lerp(y, target.y, target.weight);
      load.origin.z = T.MathUtils.lerp(load.origin.z, target.z, target.weight);
    }
    load.spin.setFromAxisAngle(up, angle + pitch);
    if (reader) {
      const size = readerSize[kind ?? "work"];
      const scale = kind ? 1 / p.scale : slate.scale.x;
      const edge = size.width * scale * 0.5;
      const palm = Math.max(0.068, edge - 0.034);
      if (!kind) {
        slate.position
          .set(0, size.height * scale * 0.5, 0)
          .applyQuaternion(load.spin)
          .add(load.origin);
        slate.quaternion.copy(load.spin);
      }
      const depth = p.look.fine ? (kind ? 0.006 : 0.01) : 0.017;
      grip(-1, 0, -depth, -palm, angle, "support");
      grip(1, -0.005, -depth, palm, angle, "support");
    } else if (kind === "mug" || kind === "flask") {
      const radius = (kind === "mug" ? 0.046 : 0.04) / p.scale;
      for (const s of [-1, 1] as const)
        grip(
          s,
          cup ? (p.look.fine ? 0.004 : -0.006) : -0.007,
          (cup ? 0.043 + 0.005 * s : 0.094) / p.scale,
          s * (radius + (cup ? 0.004 : 0.026)),
          (cup ? 0.097 : 0.06) + pitch,
          cup ? "cup" : "handle",
          cup ? s * (p.look.fine ? 0.188 : 0.107) * (1 - (target?.weight ?? 0)) : 0,
        );
    } else if (kind === "bowl" || kind === "plate") {
      dish(kind === "bowl", pitch, target?.wipe ?? 0);
    } else {
      const span = supportWidth(kind) / p.scale;
      const depth = p.look.fine ? 0.012 : 0.017;
      grip(-1, -0.004, -depth, -span, pitch, "support");
      grip(1, -0.004, -depth, span, pitch, "support");
    }
    return load;
  }
  return prepare;
}

function supportWidth(kind: LifeItemKind) {
  if (kind === "blanket") return 0.108;
  if (kind === "kettle") return 0.081;
  return 0.067;
}

// Joint angles in the hand's frame, in radians. The metacarpals and
// phalange lengths differ between the two binds. Fit the four fingers
// to the 46 mm enamel rim and oppose the thumb on the near side.
const cupPose = {
  thumb: [[-0.28, -0.36, -0.84], [-0.58, -0.84, -0.84]],
  index: [[0.12, 0.29, 0.8], [0.12, 0.41, 0.87]],
  middle: [[0.16, 0.47, 0.87], [0.2, 0.65, 0.94]],
  ring: [[0.2, 0.41, 0.73], [0.2, 0.59, 0.87]],
  pinky: [[0.12, 0.29, 0.66], [0.16, 0.35, 0.73]],
} as const;

export function cupAngle(label: string, fine: boolean) {
  const [digit, segment] = label.split("_");
  return cupPose[digit as keyof typeof cupPose][fine ? 0 : 1][Number(segment) - 1]!;
}
