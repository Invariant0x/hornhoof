import type { V } from "#graphics";

// Positions are in deck coordinates. Yaw 0 faces +X and -π/2 faces +Z.
// A seated character's hip height is measured from the deck under their feet.
export const stations = {
  mira: { x: 7.12, y: 0.03, z: 2.3, yaw: 0, height: 1.69, hip: 0.65 },
  tech: { x: 2.306, y: 0.04, z: 2.81, yaw: 0.16, height: 1.76, hip: 0.39 },
  diner: { x: -3.311, y: 0.043, z: 2.196, yaw: 0, height: 1.65, hip: 0.891 },
  cook: { x: 4.935, y: 0.043, z: 1.427, yaw: Math.PI / 2, height: 1.72, hip: 0.913 },
  botanist: { x: 4.22, y: 0.03, z: -4.62, yaw: -Math.PI / 2, height: 1.69, hip: 0.91 },
  engineer: { x: -2.625, y: 0.03, z: -6.99, yaw: Math.PI, height: 1.74, hip: 0.899 },
};
export const kettle: V = [5.209, 1.389, 0.785];
export const pot: V = [2.713, 1.366, -14.936];
export const hatch: V = [3.29, 0.144, 2.68];

export type Role = keyof typeof stations;
