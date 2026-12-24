import * as T from "three";
import type { Figure } from "./crew";
import type { V } from "#graphics";

const { PI, cos, sin } = Math;
const tau = PI * 2;
const shade = (tone: number, v: number) => new T.Color(tone).multiplyScalar(v).getHex();
const axis = [-1, 1] as const;
const sqrtProfile = (y: number) => Math.sqrt(Math.max(0, 1 - (Math.max(0, y - 0.039) / 0.098) ** 2));

// The portrait catalogue selects physical pieces. None of these depend on
// assignment, occupation, user name or the name of the ship.
export function portraitDetails(f: Figure) {
  const { accessory, glasses, earrings, locs, seed, hair, goggles } = f.look;
  if (accessory) {
    const knit = accessory === "knit";
    const cap = accessory === "cap";
    const turban = accessory === "turban";
    const fabric = knit ? 0x4b4744 : cap ? 0x593c2c : turban ? 0x283348 : 0x323342;
    f.material(0);
    f.patch(
      72,
      22,
      (u, v) => {
        const a = u * tau,
          c = cos(a),
          s = sin(a);
        const start = 0.054 - 0.086 * (1 - c) * 0.55 - (turban ? 0.015 * Math.pow(c, 8) : 0);
        const y = start + (0.137 - start) * sin((v * PI) / 2);
        const crease = knit ? 0.0016 * sin(64 * a) : 0.0027 * cos(v * PI * 11 + 2.5 * s);
        const r =
          (0.089 + crease + (turban ? 0.009 : 0)) *
          sqrtProfile(y);
        return [r * 1.19 * c - 0.003, y, r * s, fabric, 0.91 + crease * 83];
      },
      true,
    );
    // Turned seam on the lower edge; follow the same cut as the crown.
    const binding: V[] = [];
    for (let i = 0; i <= 48; i++) {
      const a = i * tau / 48;
      const y = 0.054 - 0.0473 * (1 - cos(a)) - (turban ? 0.015 * cos(a) ** 8 : 0);
      const r = (turban ? 0.098 : 0.089) * sqrtProfile(y);
      binding.push([r * 1.19 * cos(a) - 0.003, y + 0.001, r * sin(a)]);
    }
    f.cord(shade(fabric, 0.63), knit ? 0.006 : 0.0036, binding, 6);
    if (cap) {
      f.patch(
        22,
        7,
        (u, v) => {
          const a = (u - 0.5) * 1.61;
          return [
            -0.091 - 0.064 * v + 0.031 * a * a,
            0.028 - 0.022 * a * a - 0.017 * v,
            0.081 * a,
            0x563f36,
            0.86 + 0.22 * v,
          ];
        },
        false,
        true,
      );
      f.cord(
        0x906e4b,
        0.002,
        [
          [-0.076, 0.069, -0.058],
          [-0.094, 0.076, 0],
          [-0.076, 0.069, 0.058],
        ],
        5,
      );
    }
  }
  if (locs) {
    f.material(3);
    const count = 19;
    for (let i = 0; i < count; i++) {
      const a = 1.07 + ((tau - 2.14) * i) / (count - 1);
      const phase = i * 0.73;
      const strand: V[] = [];
      const length = 0.171 + 0.041 * sin(i * 14);
      for (let k = 0; k <= 16; k++) {
        const t = k / 16;
        const swing = 0.006 * cos(8 * t + phase);
        strand.push([
          0.096 * cos(a) + 0.012 * t + 0.017 * sin(3 * t + phase) + swing,
          0.071 - length * t,
          (0.077 + 0.019 * sin(t * PI)) * sin(a) + 0.005 * cos(t * 19 + phase),
        ]);
      }
      f.cord(shade(hair, 0.84 + 0.33 * sin(i * 12)), 0.009, strand, 6);
      if (i % 4 === 0) {
        f.material(4);
        f.cord(0xb08548, 0.0105, [strand[8]!, strand[9]!], 9);
        f.material(3);
      }
    }
  }
  const metallic = seed % 3 ? 0x493b2b : 0x22272b;
  if (glasses || goggles) {
    const pilot = goggles;
    const round = seed % 3 === 0;
    const radius = pilot ? 0.029 : 0.0235;
    const y = pilot ? 0.073 : -0.003;
    const x = pilot ? 0.098 : 0.117;
    f.material(4);
    for (const side of axis) {
      const rim: V[] = [];
      for (let i = 0; i <= 36; i++) {
        const a = (tau * i) / 36;
        const z = (0.0325 + radius * cos(a)) * side;
        const rise = sin(a);
        rim.push([
          x - (0.013 * (cos(a) + 1)) / 2,
          y + (round ? 0.022 : 0.0165) * Math.sign(rise) * Math.pow(Math.abs(rise), round ? 1 : 0.697),
          z,
        ]);
      }
      f.cord(metallic, pilot ? 0.0057 : 0.0016, rim, 7);
      f.cord(
        metallic,
        pilot ? 0.005 : 0.0015,
        [
          [x - 0.013, y, 0.056 * side],
          [0.083, y + 0.004, 0.069 * side],
          [0.028, 0.006, 0.078 * side],
          [-0.012, -0.005, 0.08 * side],
        ],
        6,
      );
      if (pilot) f.oval(0x25353a, x - 0.01, y, side * 0.0325, 0.006, 0.019, 0.027, 16);
    }
    f.cord(
      metallic,
      pilot ? 0.004 : 0.0015,
      [
        [x, y + 0.002, -0.011],
        [x + 0.002, y + 0.005, 0],
        [x, y + 0.002, 0.011],
      ],
      7,
    );
  }
  if (earrings)
    for (const side of axis) {
      const gold = seed % 5 ? 0xc49654 : 0xa2c4d4;
      const y = -0.043;
      f.material(4);
      const hoop: V[] = [];
      const radius = seed % 2 ? 0.009 : 0.005;
      for (let i = 0; i <= 20; i++) {
        const t = (i / 20) * tau;
        hoop.push([
          0.003 + radius * sin(t),
          y - radius + radius * cos(t),
          side * (0.08 + 0.005 * sin(t)),
        ]);
      }
      f.cord(gold, 0.00162, hoop, 6);
      f.oval(gold, 0.003, y, 0.08 * side, 0.0028, 0.0033, 0.0028);
      if (seed % 4 === 0) f.oval(0x43827f, 0.003, y - 0.023, 0.08 * side, 0.0043, 0.007, 0.004, 8);
    }
}
