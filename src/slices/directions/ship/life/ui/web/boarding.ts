import type { Seat } from "./seats";
import type { Actor } from "./crew";
import type { Motion } from "./motion";
import { blend, ease, turn } from "./posture";
import { starterBunk } from "./starter01";

const { sin, cos, PI } = Math;

// First step back to the deployed berth, facing the aisle. Keep the
// boot planted while the pelvis lowers. Lift the heel over the rail
// before rotating across the mattress. Rising follows the reverse path.
export function bunkStep(
  p: Actor, s: Motion, side: number, x: number, z: number,
  yaw: number, tilt: number, hip: number, level: number,
) {
  const k = s.settled;
  const first = 0.112 * cos(s.yaw) < 0.065 * sin(s.yaw) ? 1 : -1;
  const step = ease(k - (side === first ? 0 : 0.132), 0, 0.14);
  const facing = turn(s.yaw, -PI / 2, step);
  const lead = 0.065 * side * p.scale;
  const lateral = 0.112 * side * p.scale;
  const footX = blend(s.x + lead * cos(s.yaw) + lateral * sin(s.yaw), starterBunk.x - lateral, step);
  const footZ = blend(s.z - lead * sin(s.yaw) + lateral * cos(s.yaw), starterBunk.z + 0.685, step);
  const u = (footX - x) / p.scale, v = (footZ - z) / p.scale;
  const draw = ease(k - (side < 0 ? 0.057 : 0), 0.47, 0.84);
  const sweep = ease(draw, 0.13, 0.97);
  const lift = 0.052 * sin(PI * step) + 0.098 * sin(PI * draw);
  const deck = (s.floor - hip) / p.scale + 0.1;
  const h = blend(deck, 0.024, ease(draw, 0, 0.63)) + lift;
  const across = blend(u * sin(yaw) + v * cos(yaw), 0.112 * side, sweep);
  const reach = blend(u * cos(yaw) - v * sin(yaw), 0.778, sweep);
  const fore = Math.min(reach, Math.sqrt(Math.max(0.004, 0.829 ** 2 - h * h - (across - side * 0.096) ** 2)));
  const toe = turn(facing, yaw + 0.153 * side, sweep) - yaw;
  p.plant(
    side,
    fore * cos(tilt) + h * sin(tilt),
    level - fore * sin(tilt) + h * cos(tilt),
    across,
    -0.429 * sin(tilt) - 0.173 * sin(PI * draw),
    Math.atan2(sin(toe), cos(toe)),
  );
}

// Two side steps through the narrow gap between the throttle and console.
// The final anchors are the seated pilot's feet, fixed as the hips lower.
export function helmSteps(p: Actor, s: Motion, seat: Seat, k: number, yaw: number) {
  for (const side of [-1, 1] as const) {
    const foot = p.feet[side < 0 ? 0 : 1]!;
    const first = side > 0 ? ease(k, 0.01, 0.205) : ease(k, 0.205, 0.365);
    const second = side > 0 ? ease(k, 0.365, 0.505) : ease(k, 0.505, 0.665);
    const lead = 0.065 * side * p.scale;
    const lateral = 0.112 * side * p.scale;
    const fromX = s.x + lead * cos(s.yaw) + lateral * sin(s.yaw);
    const fromZ = s.z - lead * sin(s.yaw) + lateral * cos(s.yaw);
    const midX = seat.x + 0.433;
    const midZ = seat.z - 0.522 + side * 0.164;
    const lift = 0.046 * (sin(PI * first) + sin(PI * second));
    // When leaving aft, swing the leading toe around the other boot.
    const arc = side > 0 ? 0.192 * Math.max(0, -cos(s.yaw)) * sin(PI * first) : 0;
    const x = blend(blend(fromX, midX, first), seat.x + foot.position.x * p.scale, second) + arc;
    const z = blend(blend(fromZ, midZ, first), seat.z + foot.position.z * p.scale, second) - 0.93 * arc;
    const u = (x - p.base.position.x) / p.scale;
    const v = (z - p.base.position.z) / p.scale;
    p.plant(
      side,
      u * cos(yaw) - v * sin(yaw),
      0.1 + lift,
      u * sin(yaw) + v * cos(yaw),
      0,
      turn(s.yaw, seat.angle, first) - yaw,
    );
  }
}
