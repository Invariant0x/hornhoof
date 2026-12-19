import type { Figure } from "./crew";
import type { Bone } from "three";
import { Color } from "three";

function tint(hex: number, amount: number) {
  return new Color(hex).multiplyScalar(amount).getHex();
}

// Detachable layers over the weighted flight suit. Collars are attached to
// the spine, belts to the pelvis and cuffs to the corresponding forearm.
export function finishSuit(f: Figure, body: Bone, hips: Bone, limbs: { s: number; fore: Bone }[]) {
  const { fine, set, cloth, seed } = f.look;
  const lining = tint(cloth, 0.32);
  const leather = [0x574439, 0x5b3824, 0x43382c, 0x59372d][set]!;
  const metal = [0xc39e67, 0xb9996e, 0xad976a, 0xb49c80][set]!;
  const width = fine ? 0.169 : 0.158;
  f.resume(body);
  f.material(0);
  // Measured from the neck at 566 mm above the hip. Roll the inner lip
  // inwards so nodding and looking over a shoulder never expose the seam.
  const top = fine ? 0.569 : 0.565;
  const inner = fine ? 0.047 : 0.053;
  f.loft(
    lining,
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
      [top + 0.003, 0.06, 0.067, 0.025],
      [top + 0.004, 0.053, inner + 0.005, 0.025, 0, 0.64],
      [top, 0.044, inner - 0.003, 0.025, 0, 0.32],
      [top - 0.017, 0.037, 0.038, 0.022, 0, 0.18],
    ],
    40,
  );
  f.loft(
    set === 1 || set === 3 ? leather : metal,
    [
      [top - 0.014, 0.074, 0.075, 0.019],
      [top - 0.011, 0.071, 0.074, 0.02],
      [top - 0.008, 0.068, 0.073, 0.022],
    ],
    40,
  );
  const seals: Bone[] = [];
  for (const l of limbs) {
    f.resume(l.fore);
    const r = fine ? 0.035 : 0.037;
    f.loft(
      lining,
      [
        [-0.278, r * 0.74, r * 0.88],
        [-0.276, r * 0.88, r * 0.96],
        [-0.272, r, r],
        [-0.244, r + 0.011, r + 0.008],
        [-0.222, r + 0.01, r + 0.009],
        [-0.212, r + 0.002, r + 0.004],
      ],
      24,
    );
    f.loft(
      set === 0 ? metal : leather,
      [
        [-0.246, r + 0.012, r + 0.01],
        [-0.239, r + 0.013, r + 0.01],
      ],
      24,
    );
    if (l.s === -1) {
      f.material(4);
      f.oval(metal, 0.002, -0.242, -r - 0.011, 0.024, 0.022, 0.006, 12);
      f.oval(0x142530, 0.002, -0.242, -r - 0.015, 0.019, 0.017, 0.005, 12);
      f.material(5);
      f.cord(
        0x8ddadc,
        0.0014,
        [
          [0, -0.231, -r - 0.02],
          [0.003, -0.243, -r - 0.021],
          [0.012, -0.246, -r - 0.02],
        ],
        5,
      );
    }
    // The elastic inner cuff follows the soft midpoint between the wrist
    // and sleeve, hiding their seam through pronation and flexion.
    seals.push(f.bone("liner" + l.s));
    f.loft(
      tint(cloth, 0.52),
      [
        [-0.017, r * 0.81, r * 0.912],
        [-0.014, r * 0.89, r * 0.968],
        [-0.008, r * 0.914, r * 0.948],
        [0.008, r * 0.917, r * 0.94],
        [0.016, r * 0.842, r * 0.847],
        [0.024, r * 0.721, r * 0.74],
      ],
      20,
    );
  }
  f.resume(hips);
  f.loft(
    set === 0 ? lining : leather,
    [
      [0.051, 0.127, width + 0.008, 0.009, 0, 0.58],
      [0.054, 0.13, width + 0.011, 0.009],
      [0.085, 0.127, width + 0.009, 0.009],
      [0.096, 0.122, width + 0.006, 0.01],
      [0.098, 0.118, width + 0.004, 0.01],
    ],
    38,
  );
  f.material(4);
  f.loft(
    metal,
    [
      [0.057, 0.01, 0.031, 0.139],
      [0.06, 0.012, 0.033, 0.14],
      [0.092, 0.012, 0.033, 0.14],
      [0.095, 0.01, 0.031, 0.139],
    ],
    14,
  );
  f.loft(
    0x28343d,
    [
      [0.062, 0.012, 0.024, 0.145],
      [0.088, 0.012, 0.025, 0.145],
    ],
    12,
  );
  f.loft(
    metal,
    [
      [0.072, 0.012, 0.013, 0.147],
      [0.077, 0.012, 0.013, 0.147],
    ],
    8,
  );
  for (const sign of [-1, 1]) {
    f.material(0);
    f.loft(
      lining,
      [
        [0.04, 0.014, 0.01, 0.119, 0.102 * sign],
        [0.099, 0.012, 0.01, 0.113, 0.098 * sign],
      ],
      8,
    );
    if (set === 0 || (sign === 1 && seed % 2 === 0)) continue;
    const side = width * sign;
    f.loft(
      leather,
      [
        [0.008, 0.038, 0.021, -0.012, side],
        [0.018, 0.058, 0.03, -0.011, side],
        [0.112, 0.057, 0.029, -0.012, side],
        [0.115, 0.041, 0.017, -0.009, side],
      ],
      12,
    );
    f.loft(
      tint(leather, 1.32),
      [
        [0.066, 0.058, 0.032, -0.012, side],
        [0.103, 0.063, 0.034, -0.012, side],
        [0.114, 0.048, 0.022, -0.011, side],
      ],
      12,
    );
    f.material(4);
    f.oval(metal, 0.018, 0.075, side + 0.029 * sign, 0.006, 0.006, 0.003);
  }
  return seals;
}
