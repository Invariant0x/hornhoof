// Shared constants, types, and pure PRNG/math helpers for the deterministic visual cosmos model.

export const KM_PER_SECOND = 103;
export const SAFE_CLEARANCE_RADIUS = 24;
export const MAX_HERO_ANGULAR_RADIUS = 0.085;

export type Vec3 = readonly [number, number, number];
export type RockKind = "basalt" | "metallic" | "ochre" | "ice-veined";
export type NebulaPhase = "none" | "approaching" | "entering" | "inside" | "exiting";

export const ROCK_KINDS: readonly RockKind[] = ["basalt", "metallic", "ochre", "ice-veined"];

export type AsteroidSample = Readonly<{
  id: string;
  kind: RockKind;
  meshVariant: number;
  position: Vec3;
  radius: number;
  scale: Vec3;
  rotation: Vec3;
  spin: number;
  spinVec: Vec3;
  opacity: number;
  clearance: number;
}>;

export type DebrisSample = Readonly<{
  id: string;
  meshVariant: number;
  kind: RockKind;
  position: Vec3;
  radius: number;
  scale: Vec3;
  rotation: Vec3;
  spinVec: Vec3;
  opacity: number;
}>;

export const NEBULA_STEPS = 16;
export type NebulaLayerSample = Readonly<{
  id: string;
  position: Vec3;
  size: number;
  rotation: number;
  opacity: number;
  depthWeight: number;
  tintMix: number;
}>;

export type NebulaSample = Readonly<{
  phase: NebulaPhase;
  intensity: number;
  color: string;
  secondaryColor: string;
  center: Vec3;
  radius: number;
  layers: readonly NebulaLayerSample[];
}>;

export type PlanetSample = Readonly<{
  id: string;
  position: Vec3;
  radius: number;
  colorA: string;
  colorB: string;
  atmosphere: string;
  hasRing: boolean;
  ringColor: string;
  ringTilt: readonly [number, number];
  phaseAngle: number;
  opacity: number;
}>;

export type CosmosSample = Readonly<{
  distanceKm: number;
  asteroids: readonly AsteroidSample[];
  debris: readonly DebrisSample[];
  nebula: NebulaSample;
  planets: readonly PlanetSample[];
  avoidance: Vec3;
}>;

export function splitmix32(seed: number): () => number {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x9e3779b9) >>> 0;
    let z = s;
    z = Math.imul(z ^ (z >>> 16), 0x85ebca6b) >>> 0;
    z = Math.imul(z ^ (z >>> 13), 0xc2b2ae35) >>> 0;
    return ((z ^ (z >>> 16)) >>> 0) / 4294967296;
  };
}

export function hashPair(a: number, b: number): number {
  let h = (Math.imul(a | 0, 0x27d4eb2d) ^ Math.imul(b | 0, 0x165667b1)) >>> 0;
  h = Math.imul(h ^ (h >>> 15), 0x85ebca6b) >>> 0;
  return (h ^ (h >>> 13)) >>> 0;
}

export function clamp(n: number, min: number, max: number): number {
  return n < min ? min : n > max ? max : n;
}

export function smoothstep(edge0: number, edge1: number, x: number): number {
  if (edge1 <= edge0) return x >= edge1 ? 1 : 0;
  const t = clamp((x - edge0) / (edge1 - edge0), 0, 1);
  return t * t * (3 - 2 * t);
}

function hexToRgb(hex: string): [number, number, number] {
  const clean = hex.replace("#", "");
  return [
    parseInt(clean.slice(0, 2), 16),
    parseInt(clean.slice(2, 4), 16),
    parseInt(clean.slice(4, 6), 16),
  ];
}

export function mixHex(a: string, b: string, t: number): string {
  const k = clamp(t, 0, 1);
  const [ar, ag, ab] = hexToRgb(a);
  const [br, bg, bb] = hexToRgb(b);
  const r = Math.round(ar + (br - ar) * k);
  const g = Math.round(ag + (bg - ag) * k);
  const bl = Math.round(ab + (bb - ab) * k);
  return `#${r.toString(16).padStart(2, "0")}${g.toString(16).padStart(2, "0")}${bl.toString(16).padStart(2, "0")}`;
}
