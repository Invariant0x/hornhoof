// Sculpted indexed asteroid geometry with cleavage planes, sharp craters, baked AO and edge mask.

import * as T from "three";

type PlaneSpec = Readonly<{ n: T.Vector3; dist: number }>;
type CraterSpec = Readonly<{ dir: T.Vector3; rad: number; depth: number }>;

function hash3(x: number, y: number, z: number, seed: number): number {
  const n = Math.sin(x * 127.1 + y * 311.7 + z * 74.7 + seed * 19.19) * 43758.5453;
  return n - Math.floor(n);
}

function noise3(x: number, y: number, z: number, seed: number): number {
  const ix = Math.floor(x), iy = Math.floor(y), iz = Math.floor(z);
  const fx = x - ix, fy = y - iy, fz = z - iz;
  const ux = fx * fx * (3 - 2 * fx);
  const uy = fy * fy * (3 - 2 * fy);
  const uz = fz * fz * (3 - 2 * fz);
  const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
  const c000 = hash3(ix, iy, iz, seed);
  const c100 = hash3(ix + 1, iy, iz, seed);
  const c010 = hash3(ix, iy + 1, iz, seed);
  const c110 = hash3(ix + 1, iy + 1, iz, seed);
  const c001 = hash3(ix, iy, iz + 1, seed);
  const c101 = hash3(ix + 1, iy, iz + 1, seed);
  const c011 = hash3(ix, iy + 1, iz + 1, seed);
  const c111 = hash3(ix + 1, iy + 1, iz + 1, seed);
  return lerp(
    lerp(lerp(c000, c100, ux), lerp(c010, c110, ux), uy),
    lerp(lerp(c001, c101, ux), lerp(c011, c111, ux), uy),
    uz,
  );
}

function fbm3(x: number, y: number, z: number, seed: number): number {
  let value = 0, amp = 0.52, freq = 1;
  for (let i = 0; i < 4; i++) {
    value += amp * (noise3(x * freq, y * freq, z * freq, seed + i * 7.3) * 2 - 1);
    freq *= 2.04;
    amp *= 0.48;
  }
  return value;
}

function weldGeometry(geo: T.BufferGeometry): T.BufferGeometry {
  const pos = geo.getAttribute("position") as T.BufferAttribute;
  const map = new Map<string, number>();
  const uniquePos: number[] = [];
  const indices: number[] = [];
  for (let i = 0; i < pos.count; i++) {
    const x = pos.getX(i), y = pos.getY(i), z = pos.getZ(i);
    const key = `${Math.round(x * 10000)},${Math.round(y * 10000)},${Math.round(z * 10000)}`;
    let idx = map.get(key);
    if (idx === undefined) {
      idx = uniquePos.length / 3;
      map.set(key, idx);
      uniquePos.push(x, y, z);
    }
    indices.push(idx);
  }
  const indexed = new T.BufferGeometry();
  indexed.setAttribute("position", new T.Float32BufferAttribute(uniquePos, 3));
  indexed.setIndex(indices);
  geo.dispose();
  return indexed;
}

function randomUnit(index: number, variant: number, saltA: number, saltB: number, seed: number): T.Vector3 {
  const theta = hash3(index, variant, saltA, seed) * Math.PI * 2;
  const u = hash3(index, variant, saltB, seed) * 2 - 1;
  const s = Math.sqrt(Math.max(0, 1 - u * u));
  return new T.Vector3(Math.cos(theta) * s, u, Math.sin(theta) * s).normalize();
}

function makeCleavagePlanes(variant: number, seed: number): PlaneSpec[] {
  const count = 9 + (variant % 4);
  return Array.from({ length: count }, (_, p) => ({
    n: randomUnit(p, variant, 2.1, 5.3, seed),
    dist: 0.62 + hash3(p, variant, 7.9, seed) * 0.24,
  }));
}

function makeCraters(variant: number, seed: number): CraterSpec[] {
  return Array.from({ length: 6 }, (_, c) => ({
    dir: randomUnit(c, variant, 11.3, 14.7, seed),
    rad: 0.18 + hash3(c, variant, 18.9, seed) * 0.22,
    depth: 0.09 + hash3(c, variant, 21.2, seed) * 0.09,
  }));
}

function carveCraters(dir: T.Vector3, craters: readonly CraterSpec[]) {
  let dDisp = 0, dOcc = 0, ed = 0;
  for (const crater of craters) {
    const ang = dir.distanceTo(crater.dir) / crater.rad;
    if (ang >= 1.25) continue;
    if (ang < 0.82) {
      const bowl = 1 - Math.pow(ang / 0.82, 2.2);
      dDisp -= bowl * crater.depth;
      dOcc -= bowl * 0.46;
    } else {
      const rim = Math.sin(((ang - 0.82) / 0.43) * Math.PI);
      dDisp += rim * crater.depth * 0.42;
      dOcc += rim * 0.14;
      ed = Math.max(ed, rim * 0.85);
    }
  }
  return { dDisp, dOcc, ed };
}

function applyCleavagePlanes(pt: T.Vector3, planes: readonly PlaneSpec[]) {
  let dOcc = 0, ed = 0;
  for (const plane of planes) {
    const dPlane = pt.dot(plane.n);
    if (dPlane > plane.dist) {
      const cut = dPlane - plane.dist;
      pt.addScaledVector(plane.n, -cut * 0.94);
      if (cut < 0.095) ed = Math.max(ed, 1.0 - cut / 0.095);
      else dOcc -= Math.min(0.1, cut * 0.2);
    } else if (plane.dist - dPlane < 0.055) {
      ed = Math.max(ed, (1.0 - (plane.dist - dPlane) / 0.055) * 0.65);
    }
  }
  return { dOcc, ed };
}

export function buildAsteroidGeometry(variant: number): T.BufferGeometry {
  const geo = weldGeometry(new T.IcosahedronGeometry(1, 4));
  const pos = geo.getAttribute("position") as T.BufferAttribute;
  const ao = new Float32Array(pos.count);
  const edge = new Float32Array(pos.count);
  const seed = variant * 17.3 + 4.9;
  const planes = makeCleavagePlanes(variant, seed);
  const craters = makeCraters(variant, seed);
  const axisX = 0.88 + hash3(variant, 2, 0, seed) * 0.42;
  const axisY = 0.62 + hash3(variant, 5, 0, seed) * 0.28;
  const axisZ = 0.76 + hash3(variant, 9, 0, seed) * 0.36;
  const dir = new T.Vector3();
  const pt = new T.Vector3();

  for (let i = 0; i < pos.count; i++) {
    dir.fromBufferAttribute(pos, i).normalize();
    const broad = fbm3(dir.x * 1.65, dir.y * 1.65, dir.z * 1.65, seed);
    const ridgeRaw = 1 - Math.abs(noise3(dir.x * 3.8, dir.y * 3.8, dir.z * 3.8, seed + 29) * 2 - 1);
    const ridge = (ridgeRaw * ridgeRaw - 0.35) * 0.15;
    const crater = carveCraters(dir, craters);
    pt.copy(dir).multiplyScalar(1.0 + broad * 0.2 + ridge + crater.dDisp);
    const cleave = applyCleavagePlanes(pt, planes);
    pt.addScaledVector(dir, (noise3(pt.x * 7.2, pt.y * 7.2, pt.z * 7.2, seed + 53) - 0.5) * 0.032);
    pos.setXYZ(i, pt.x * axisX, pt.y * axisY, pt.z * axisZ);
    ao[i] = Math.max(0.22, Math.min(1.0, 0.8 + broad * 0.22 + ridge * 0.6 + crater.dOcc + cleave.dOcc));
    edge[i] = Math.max(0.0, Math.min(1.0, Math.max(Math.max(0, ridgeRaw - 0.66) * 1.9, crater.ed, cleave.ed)));
  }
  geo.setAttribute("ao", new T.BufferAttribute(ao, 1));
  geo.setAttribute("edge", new T.BufferAttribute(edge, 1));
  geo.computeVertexNormals();
  return geo;
}
