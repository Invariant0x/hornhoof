import * as T from "three";
import type { Layout } from "./layout";

// Soft contact shadows and warm work-light pools, in deck metres. Stamp
// only the rectangles touched by a beam once when construction begins.
export function deckLight() {
  const n = 256;
  const bits = new Uint8Array(4 * n * n);
  const map = new T.DataTexture(bits, n, n);
  map.magFilter = map.minFilter = T.LinearFilter;
  let active: Layout | undefined;

  function bake(plan: Layout) {
    if (active === plan) return;
    active = plan;
    bits.fill(0);
    const dx = plan.width / n,
      dz = plan.length / n;
    function line(
      ax: number,
      az: number,
      bx: number,
      bz: number,
      radius: number,
      power: number,
      lane: number,
    ) {
      const start = (x: number, s: number) => Math.max(0, Math.floor((x - 1.95 * radius) / s + n / 2));
      const end = (x: number, s: number) => Math.min(n, Math.ceil((x + 1.95 * radius) / s + n / 2));
      const x0 = start(Math.min(ax, bx), dx),
        x1 = end(Math.max(ax, bx), dx);
      const z0 = start(Math.min(az, bz), dz),
        z1 = end(Math.max(az, bz), dz);
      const x = bx - ax,
        z = bz - az;
      const inv = 1 / Math.max(0.000001, x * x + z * z);
      for (let row = z0; row < z1; row++) {
        for (let col = x0; col < x1; col++) {
          const u = (col + 0.5 - n / 2) * dx - ax,
            v = (row + 0.5 - n / 2) * dz - az;
          const t = Math.max(0, Math.min(1, (u * x + v * z) * inv));
          const d2 = (u - t * x) ** 2 + (v - t * z) ** 2;
          const i = 4 * (row * n + col) + lane;
          bits[i] = Math.max(bits[i]!, 255 * power * Math.exp(-d2 / (radius * radius)));
        }
      }
    }

    // Subtle central spine seam contact shadow across the floor leaves.
    if (plan.floor.length > 1) {
      const near = plan.floor[0]!,
        far = plan.floor[plan.floor.length - 1]!;
      line(
        (near.a.x + near.b.x) / 2,
        (near.a.z + near.b.z) / 2,
        (far.a.x + far.b.x) / 2,
        (far.a.z + far.b.z) / 2,
        0.14,
        0.34,
        0,
      );
    }

    // Warm threshold illumination and jamb contact shadows at each doorway.
    for (const door of plan.doors) {
      const tx = -door.normal.z,
        tz = door.normal.x;
      for (const s of [-0.75, 0.75]) {
        const jx = door.join.x + tx * s,
          jz = door.join.z + tz * s;
        line(jx, jz, jx, jz, 0.34, 0.92, 0);
      }
      const inX = door.join.x - door.normal.x * 0.35,
        inZ = door.join.z - door.normal.z * 0.35;
      line(inX, inZ, inX - door.normal.x * 0.45, inZ - door.normal.z * 0.45, 0.48, 0.42, 1);
    }

    for (const [i, { a, b, outward }] of plan.girders.entries()) {
      line(a.x, a.z, b.x, b.z, 0.28, 0.98, 0);
      line(a.x, a.z, a.x, a.z, 0.38, 1, 0);
      line(b.x, b.z, b.x, b.z, 0.38, 1, 0);
      const x = (a.x + b.x) / 2 - outward.x * 0.303;
      const z = (a.z + b.z) / 2 - outward.z * 0.303;
      line(x, z, x, z, 0.46, 0.86, 1);
      line(x, z, x - outward.x * 0.72, z - outward.z * 0.72, 0.35, 0.34, 1);
      const vx = 1.36,
        vz = -0.89;
      line(a.x, a.z, a.x + vx, a.z + vz, 0.106, 0.765, 2);
      line(a.x + vx, a.z + vz, b.x + vx, b.z + vz, 0.149, 0.677, 2);
      const low = i % 2 ? a : b,
        high = i % 2 ? b : a;
      line(low.x, low.z, high.x + vx, high.z + vz, 0.093, 0.539, 2);
    }
    map.needsUpdate = true;
  }
  return { bake, map };
}
