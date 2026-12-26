import type { Figure } from "./crew";
import type { Bone } from "three";
import { Color } from "three";

function tint(hex: number, amount: number) {
  return new Color(hex).multiplyScalar(amount).getHex();
}

function tierTrim(tier: number) {
  if (tier <= 1) return 0x6c7580;
  if (tier === 2) return 0xc6d0d8;
  if (tier === 3) return 0xd4a95e;
  return 0xf2cf7a;
}

function shoulderY(fine: boolean, az: number) {
  if (fine) {
    const t = Math.max(0, Math.min(1, (az - 0.082) / (0.134 - 0.082)));
    return 0.526 - 0.013 * Math.min(1, t * 1.4);
  }
  const t = Math.max(0, Math.min(1, (az - 0.082) / (0.144 - 0.082)));
  return 0.544 - 0.027 * t;
}

function addCollar(f: Figure, body: Bone, fine: boolean, lining: number, tier: number) {
  const inner = fine ? 0.047 : 0.053;
  const top = fine ? 0.569 : 0.565;
  const trim = tierTrim(tier);
  const baseColor = tier >= 4 ? 0x16202b : lining;
  f.resume(body);
  f.material(0);
  f.loft(
    baseColor,
    [
      [0.482, 0.065, 0.108, -0.017, 0, 0.49],
      [0.496, 0.082, 0.101, -0.012],
      [0.511, 0.088, 0.099, -0.005],
      [0.523, 0.089, 0.093, 0],
      [0.532, 0.086, 0.088, 0.007],
      [0.541, 0.081, 0.082, 0.012],
      [top - 0.02, 0.078, 0.078, 0.016],
      [top - 0.014, 0.073, 0.074, 0.019],
      [top - 0.008, 0.067, 0.072, 0.022],
      [top, 0.063, 0.069, 0.024],
      [top + (tier >= 4 ? 0.007 : 0.003), 0.06, 0.067, 0.025],
      [top + (tier >= 4 ? 0.008 : 0.004), 0.053, inner + 0.005, 0.025, 0, 0.64],
      [top, 0.044, inner - 0.003, 0.025, 0, 0.32],
      [top - 0.017, 0.037, 0.038, 0.022, 0, 0.18],
    ],
    40,
  );
  f.material(tier >= 2 ? 4 : 0);
  f.loft(
    trim,
    [
      [top - 0.015, 0.074, 0.075, 0.019],
      [top - 0.012, 0.072, 0.074, 0.02],
      [top - 0.009, 0.069, 0.073, 0.022],
    ],
    40,
  );
  if (tier >= 4) {
    f.loft(
      trim,
      [
        [top - 0.001, 0.064, 0.07, 0.024],
        [top + 0.003, 0.062, 0.068, 0.025],
        [top + 0.005, 0.061, 0.067, 0.025],
      ],
      40,
    );
  }
}

function addShoulderEpaulettes(f: Figure, body: Bone, fine: boolean, level: number, tier: number) {
  if (tier < 3) return;
  const cx = fine ? -0.015 : 0;
  const z0 = 0.082;
  const z1 = fine ? 0.134 : 0.144;
  const hw = tier >= 4 ? 0.024 : 0.019;
  const trim = tierTrim(tier);
  const surf = (dx: number, az: number, lift = 0) =>
    shoulderY(fine, az) - 0.006 * (dx / 0.022) ** 2 + lift;
  f.resume(body);
  for (const sign of [-1, 1]) {
    f.material(0);
    f.patch(
      4,
      6,
      (u, v) => {
        const dx = (u * 2 - 1) * hw;
        const az = z0 + v * (z1 - z0);
        const rim = u === 0 || u === 1 || v === 0 || v === 1;
        return [cx + dx, surf(dx, az, rim ? -0.005 : 0.0022), sign * az, 0x16202b, 1];
      },
      false,
      sign < 0,
    );
    f.material(4);
    if (tier === 3) {
      const bars = Math.max(1, level - 5);
      for (let i = 0; i < bars; i++) {
        const az = z0 + 0.014 + i * 0.012;
        f.cord(trim, 0.0022, [
          [cx - hw + 0.004, surf(-hw + 0.004, az, 0.0032), sign * az],
          [cx, surf(0, az, 0.0032), sign * az],
          [cx + hw - 0.004, surf(hw - 0.004, az, 0.0032), sign * az],
        ], 6);
      }
    } else {
      const p = (dx: number, az: number): [number, number, number] => [cx + dx, surf(dx, az, 0.003), sign * az];
      f.cord(trim, 0.0024, [p(-hw, z0), p(0, z0), p(hw, z0), p(hw, (z0 + z1) / 2), p(hw, z1), p(0, z1), p(-hw, z1), p(-hw, (z0 + z1) / 2), p(-hw, z0)], 6);
      f.material(5);
      const zm = (z0 + z1) * 0.52;
      f.oval(0xf5cf7a, cx, surf(0, zm, 0.004), sign * zm, 0.006, 0.004, 0.006, 8);
    }
  }
}

function addSleeveStripes(f: Figure, r: number, level: number, tier: number) {
  if (tier < 2) return;
  const trim = tierTrim(tier);
  f.material(4);
  if (tier === 2) {
    const count = Math.max(1, level - 2);
    for (let i = 0; i < count; i++) {
      const y = -0.228 + i * 0.011;
      f.loft(trim, [[y, r + 0.0118, r + 0.0108], [y + 0.004, r + 0.0118, r + 0.0108]], 24);
    }
  } else if (tier === 3) {
    f.loft(trim, [[-0.232, r + 0.0124, r + 0.0112], [-0.221, r + 0.0124, r + 0.0112]], 24);
    const count = Math.max(1, level - 5);
    for (let i = 0; i < count; i++) {
      const y = -0.211 + i * 0.01;
      f.loft(trim, [[y, r + 0.0118, r + 0.0108], [y + 0.004, r + 0.0118, r + 0.0108]], 24);
    }
  } else {
    f.loft(trim, [[-0.249, r + 0.013, r + 0.0115], [-0.241, r + 0.013, r + 0.0115]], 24);
    f.loft(trim, [[-0.231, r + 0.0136, r + 0.012], [-0.216, r + 0.0136, r + 0.012]], 24);
    f.loft(trim, [[-0.207, r + 0.013, r + 0.0115], [-0.199, r + 0.013, r + 0.0115]], 24);
  }
}

// Collar and flush shoulder boards follow the spine, cuffs and stripes the forearms.
export function finishSuit(f: Figure, body: Bone, limbs: { s: number; fore: Bone }[]) {
  const { fine, cloth, level, tier, cuffRolled } = f.look;
  const lining = tint(cloth, 0.32);
  const trim = tierTrim(tier);
  addCollar(f, body, fine, lining, tier);
  addShoulderEpaulettes(f, body, fine, level, tier);
  const seals: Bone[] = [];
  for (const l of limbs) {
    f.resume(l.fore);
    const r = fine ? 0.032 : 0.037;
    const cuffTop = cuffRolled ? -0.226 : -0.212;
    f.loft(cuffRolled ? tint(cloth, 1.38) : lining, [[-0.278, r * 0.74, r * 0.88], [-0.276, r * 0.88, r * 0.96], [-0.272, r, r], [-0.244, r + 0.011, r + 0.008], [cuffTop - 0.008, r + 0.01, r + 0.009], [cuffTop, r + 0.002, r + 0.004]], 24);
    f.material(tier >= 2 ? 4 : 0);
    f.loft(tier >= 2 ? trim : lining, [[-0.246, r + 0.012, r + 0.01], [-0.239, r + 0.013, r + 0.01]], 24);
    addSleeveStripes(f, r, level, tier);
    if (l.s === -1) {
      f.material(tier >= 2 ? 4 : 0);
      f.oval(trim, 0.002, -0.242, -r - 0.011, 0.024, 0.022, 0.006, 12);
      f.oval(0x142530, 0.002, -0.242, -r - 0.015, 0.019, 0.017, 0.005, 12);
      f.material(5);
      const glow = tier >= 4 ? 0xf5cf7a : tier === 3 ? 0x9ff0ea : 0x6ba6ad;
      f.cord(glow, tier >= 4 ? 0.0019 : 0.0014, [[0, -0.231, -r - 0.02], [0.003, -0.243, -r - 0.021], [0.012, -0.246, -r - 0.02]], 5);
    }
    seals.push(f.bone("liner" + l.s));
    f.loft(tint(cloth, 0.52), [[-0.017, r * 0.81, r * 0.912], [-0.014, r * 0.89, r * 0.968], [-0.008, r * 0.914, r * 0.948], [0.008, r * 0.917, r * 0.94], [0.016, r * 0.842, r * 0.847], [0.024, r * 0.721, r * 0.74]], 20);
  }
  return seals;
}
