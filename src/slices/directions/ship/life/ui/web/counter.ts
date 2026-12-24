import type { Actor } from "./crew";
import type { Motion } from "./motion";
import { clamp, ease } from "./posture";

type Chore = NonNullable<Motion["chore"]>;
const { sin, cos } = Math;
export const rinsing = (chore: Chore) => chore.kind === "wash" || chore.kind === "fill";

// A wash stroke has a push, a short scrub and a lift to drain. The dispenser
// instead needs an upright cup, held steady once it reaches the spout.
function stroke(chore: Chore, t: number) {
  const filling = chore.kind === "fill";
  const lift = ease(cos(t * 1.73), 0.19, 0.95);
  const beat = 4.85 * t + 0.48 * sin(t * 1.56);
  const scrub = (1 - 0.85 * lift) * sin(beat);
  const across = (1 - 0.88 * lift) * cos(beat);
  const depth = Math.min(chore.reach ?? 0.73, filling ? 0.855 : 0.735);
  return {
    x: depth + (filling ? -0.055 * lift : 0.047 * scrub - 0.107 * lift),
    y: (chore.rim ?? chore.top) + (filling ? 0.092 + 0.038 * lift : 0.103 + 0.022 * across + 0.071 * lift),
    z: filling ? 0.011 * sin(1.8 * t) : 0.052 * across + 0.023 * sin(t * 2.09),
    wipe: filling ? 0 : scrub,
    pitch: filling ? 0 : 0.086 * scrub - 0.43 * lift,
    lean: (filling ? 0.54 : 0.511 + 0.042 * scrub) - 0.109 * lift,
    lift,
  };
}

// Solve the body and a single target before gripping the real vessel. On
// departure the target comes back to the chest before the feet start out.
export function atCounter(p: Actor) {
  let last = -Infinity, amount = 0;
  let surface: Chore | undefined;
  return (s: Motion, clock: number) => {
    const dt = clock - last;
    last = clock;
    const active = s.chore && rinsing(s.chore) ? s.chore : undefined;
    if (active) surface = active;
    if (s.feet || (s.chore && !active) || !s.site) amount = 0;
    else if (dt < 0 || dt > 0.7) amount = Number(!!active);
    else amount = clamp(amount + dt * (active ? 1.91 : -3.15));
    if (!surface || !amount) return;
    const weight = ease(amount);
    const t = clock + (p.look.seed % 37);
    const target = stroke(surface, t);
    if (weight < 1) p.remember();
    p.stance(0.907 + 0.009 * target.lift);
    p.pose(
      t,
      target.lean,
      0.634 - 0.103 * target.lift + 0.034 * sin(t * 2.11),
      -target.z * 1.36,
      -target.z * 1.15,
      0,
      0.018 * sin(t * 1.79),
      -0.039,
    );
    const x = target.x / p.scale, y = (target.y - p.base.position.y) / p.scale;
    for (const side of [-1, 1] as const) {
      p.plant(side, 0.065 * side, 0.1, 0.112 * side);
      if (!s.carry) {
        // The leading palm circles ahead of the other on a separate track.
        const lead = sin(t * 3.83 + side * 1.32);
        p.grip(
          side,
          x - 0.045 + 0.036 * lead,
          y + 0.017 * lead,
          target.z + side * 0.093,
          -0.397 + 0.13 * lead,
          side * 0.118,
          side * (0.54 + 0.34 * lead),
        );
      }
    }
    if (weight < 1) p.soften(weight);
    return { x, y, z: target.z, pitch: target.pitch, wipe: target.wipe * weight, weight };
  };
}
