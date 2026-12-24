// Deterministic spatial sampling of asteroids, debris shards, volumetric nebula layers, and planets.

import { buildSector, computeNebulaPhaseAndIntensity, findSector, type SectorDescriptor } from "./sectors";
import {
  clamp,
  hashPair,
  MAX_HERO_ANGULAR_RADIUS,
  NEBULA_STEPS,
  ROCK_KINDS,
  SAFE_CLEARANCE_RADIUS,
  smoothstep,
  splitmix32,
  type AsteroidSample,
  type CosmosSample,
  type DebrisSample,
  type NebulaLayerSample,
  type NebulaSample,
  type PlanetSample,
  type RockKind,
  type Vec3,
} from "./types";

type OpeningSpec = Readonly<{
  id: string;
  atKm: number;
  y: number;
  z: number;
  radius: number;
  kind: RockKind;
  variant: number;
  scale: Vec3;
  rot: Vec3;
  spinVec: Vec3;
}>;

// Sparse, deep hero rocks (spaced ~450-650 km apart) + 3 distant silhouettes (radius / dist <= 0.085).
const OPENING_SPECS: readonly OpeningSpec[] = [
  { id: "op-0", atKm: 950, y: -28, z: -76, radius: 5.4, kind: "basalt", variant: 0, scale: [1.34, 0.78, 0.96], rot: [0.3, 0.9, 0.15], spinVec: [0.022, 0.044, -0.015] },
  { id: "op-1", atKm: 1580, y: -24, z: -68, radius: 5.1, kind: "ochre", variant: 1, scale: [1.28, 0.84, 0.92], rot: [0.7, 1.6, 0.4], spinVec: [-0.036, 0.024, 0.018] },
  { id: "op-2", atKm: 2120, y: -42, z: -92, radius: 6.8, kind: "metallic", variant: 2, scale: [1.4, 0.74, 1.04], rot: [1.2, 0.5, 0.8], spinVec: [0.016, -0.032, 0.028] },
  { id: "op-3", atKm: 2640, y: -16, z: -72, radius: 4.8, kind: "ice-veined", variant: 3, scale: [1.22, 0.8, 1.08], rot: [2.1, 0.6, 0.3], spinVec: [0.038, -0.018, -0.031] },
  { id: "op-4", atKm: 3180, y: -38, z: -84, radius: 6.4, kind: "basalt", variant: 4, scale: [1.36, 0.82, 0.98], rot: [0.5, 2.1, 1.1], spinVec: [-0.019, -0.034, 0.014] },
  { id: "op-5", atKm: 3720, y: -20, z: -88, radius: 5.0, kind: "ochre", variant: 5, scale: [1.3, 0.76, 1.06], rot: [1.4, 1.0, 0.6], spinVec: [0.026, 0.031, -0.021] },
  { id: "op-6", atKm: 4250, y: -44, z: -102, radius: 6.1, kind: "metallic", variant: 6, scale: [1.26, 0.82, 1.0], rot: [0.2, 2.7, 0.9], spinVec: [-0.028, 0.019, 0.025] },
  { id: "op-bg-0", atKm: 1850, y: -12, z: -136, radius: 7.2, kind: "basalt", variant: 5, scale: [1.42, 0.72, 1.05], rot: [0.9, 1.2, 0.5], spinVec: [0.008, 0.016, -0.006] },
  { id: "op-bg-1", atKm: 2880, y: 10, z: -148, radius: 6.6, kind: "ochre", variant: 6, scale: [1.32, 0.76, 0.98], rot: [1.7, 0.4, 1.3], spinVec: [-0.011, 0.009, 0.012] },
  { id: "op-bg-2", atKm: 3360, y: -18, z: 122, radius: 5.8, kind: "ice-veined", variant: 4, scale: [1.25, 0.84, 1.02], rot: [0.4, 2.4, 0.2], spinVec: [0.012, -0.014, 0.009] },
];

function enforceClearance(pos: Vec3, radius: number): [Vec3, number] {
  const [x, y, z] = pos;
  const dist = Math.hypot(x, y, z);
  const minDist = radius + SAFE_CLEARANCE_RADIUS;
  if (dist >= minDist) return [pos, dist - radius];
  const lat = Math.hypot(y, z);
  const targetLat = Math.sqrt(Math.max(0, minDist * minDist - x * x)) + 1.5;
  if (lat < 0.001) {
    const fixed: Vec3 = [x, -targetLat * 0.45, -targetLat * 0.9];
    return [fixed, Math.hypot(...fixed) - radius];
  }
  const scale = targetLat / lat;
  const fixed: Vec3 = [x, y * scale, z * scale];
  return [fixed, Math.hypot(...fixed) - radius];
}

function computeAvoidance(d: number, sector: SectorDescriptor): Vec3 {
  const beltCenter = (sector.beltStartKm + sector.beltEndKm) * 0.5;
  const beltHalf = Math.max(400, (sector.beltEndKm - sector.beltStartKm) * 0.5);
  const rel = (d - beltCenter) / beltHalf;
  if (Math.abs(rel) > 1.8) return [0, 0, 0];
  const env = 1 - smoothstep(0.6, 1.8, Math.abs(rel));
  const dir = sector.index % 2 === 0 ? 1 : -1;
  return [
    0,
    Math.sin(rel * Math.PI * 0.85) * 3.1 * env * dir,
    Math.cos(rel * Math.PI * 0.5) * 4.4 * env * dir,
  ];
}

function sampleOpeningAsteroids(d: number, avoidance: Vec3): AsteroidSample[] {
  const out: AsteroidSample[] = [];
  for (const s of OPENING_SPECS) {
    const x = (s.atKm - d) * 0.088;
    if (x < -118 || x > 152) continue;
    const opacity = smoothstep(-118, -86, x) * (1 - smoothstep(116, 152, x));
    if (opacity <= 0.01) continue;
    const [pos, clearance] = enforceClearance([x, s.y + avoidance[1], s.z + avoidance[2]], s.radius);
    const t = d * 0.00055;
    out.push({
      id: s.id,
      kind: s.kind,
      meshVariant: s.variant,
      position: pos,
      radius: s.radius,
      scale: s.scale,
      rotation: [s.rot[0] + t * s.spinVec[0], s.rot[1] + t * s.spinVec[1], s.rot[2] + t * s.spinVec[2]],
      spin: s.spinVec[1],
      spinVec: s.spinVec,
      opacity,
      clearance,
    });
  }
  return out;
}

function sampleSectorAsteroids(d: number, sector: SectorDescriptor, avoidance: Vec3): AsteroidSample[] {
  if (sector.index === 0) return sampleOpeningAsteroids(d, avoidance);
  const rng = splitmix32(hashPair(sector.seed, 0xa57e));
  const out: AsteroidSample[] = [];
  const span = Math.max(1000, sector.endKm - sector.startKm);
  for (let i = 0; i < 8; i++) {
    const baseKm = i < 6
      ? sector.beltStartKm + ((i + 0.35) / 6) * (sector.beltEndKm - sector.beltStartKm) + (rng() - 0.5) * 260
      : sector.startKm + (0.08 + rng() * 0.84) * span;
    const x = (baseKm - d) * 0.072;
    const isBg = i >= 6;
    const kind = ROCK_KINDS[(i + Math.floor(rng() * 4)) % ROCK_KINDS.length]!;
    const variant = Math.floor(rng() * 7);
    const side = i % 2 === 0 ? -1 : 1;
    const y = isBg ? -30 + rng() * 42 : -46 + rng() * 34;
    const z = isBg
      ? (side < 0 ? -148 + rng() * 28 : 114 + rng() * 30)
      : (side < 0 ? -108 + rng() * 34 : 74 + rng() * 32);
    const maxR = Math.min(isBg ? 7.2 : 6.6, Math.max(66, Math.hypot(y, z)) * (MAX_HERO_ANGULAR_RADIUS - 0.004));
    const radius = Math.min(maxR, 3.6 + rng() * (isBg ? 3.4 : 2.8));
    const scale: Vec3 = [1.14 + rng() * 0.36, 0.68 + rng() * 0.24, 0.84 + rng() * 0.28];
    const rot: Vec3 = [rng() * Math.PI * 2, rng() * Math.PI * 2, rng() * Math.PI * 2];
    const axisSpeed = () => (rng() * 0.032 + 0.012) * (rng() < 0.5 ? -1 : 1);
    const spinVec: Vec3 = [axisSpeed(), axisSpeed(), axisSpeed()];
    if (x < -120 || x > 152) continue;
    const opacity = smoothstep(-120, -86, x) * (1 - smoothstep(118, 152, x));
    if (opacity <= 0.01) continue;
    const [pos, clearance] = enforceClearance([x, y + avoidance[1], z + avoidance[2]], radius);
    const t = d * 0.0005;
    out.push({
      id: `s${sector.index}-a${i}`,
      kind,
      meshVariant: variant,
      position: pos,
      radius,
      scale,
      rotation: [rot[0] + t * spinVec[0], rot[1] + t * spinVec[1], rot[2] + t * spinVec[2]],
      spin: spinVec[1],
      spinVec,
      opacity,
      clearance,
    });
  }
  return out;
}

function sampleDebris(d: number): DebrisSample[] {
  const out: DebrisSample[] = [];
  const span = 148;
  for (let i = 0; i < 7; i++) {
    const rng = splitmix32(hashPair(i + 19, 0xd3b1));
    const xRaw = ((rng() * span - d * 0.22) % span + span) % span;
    const x = xRaw - span * 0.48;
    const side = i % 3 === 0 ? 1 : -1;
    const y = side < 0 ? -32 + rng() * 20 : 12 + rng() * 18;
    const z = side < 0 ? -52 + rng() * 24 : 26 + rng() * 22;
    const radius = 0.22 + rng() * 0.3;
    const scale: Vec3 = [1.35 + rng() * 0.45, 0.36 + rng() * 0.2, 0.65 + rng() * 0.32];
    const [pos] = enforceClearance([x, y, z], radius);
    const finalPos: Vec3 = Math.hypot(pos[0], pos[1], pos[2]) < 24 ? [pos[0], pos[1] - 12, pos[2] - 22] : pos;
    const opacity = smoothstep(-68, -48, x) * (1 - smoothstep(54, 72, x)) * (0.55 + rng() * 0.4);
    const spinSpeed = () => (0.0012 + rng() * 0.0028) * (rng() < 0.5 ? -1 : 1);
    const spinVec: Vec3 = [spinSpeed(), spinSpeed(), spinSpeed()];
    out.push({
      id: `deb-${i}`,
      meshVariant: i % 7,
      kind: ROCK_KINDS[i % ROCK_KINDS.length]!,
      position: finalPos,
      radius,
      scale,
      rotation: [rng() * 6 + d * spinVec[0], rng() * 6 + d * spinVec[1], rng() * 6 + d * spinVec[2]],
      spinVec,
      opacity,
    });
  }
  return out;
}

function sampleNebula(d: number, sector: SectorDescriptor, avoidance: Vec3): NebulaSample {
  const { phase, intensity } = computeNebulaPhaseAndIntensity(d, sector);
  if (phase === "none" && intensity <= 0) {
    return {
      phase: "none",
      intensity: 0,
      color: sector.nebulaPalette.color,
      secondaryColor: sector.nebulaPalette.secondaryColor,
      center: [220, -16, -64],
      radius: 68,
      layers: [],
    };
  }
  // Samples belong to a single formation. Only travel moves the field, never
  // the camera angle or a change in the route label (approach, inside, exit).
  const progress = clamp((d - sector.nebulaStartKm) / (sector.nebulaEndKm - sector.nebulaStartKm), 0, 1);
  const rng = splitmix32(hashPair(sector.seed, 0x9eb0));
  const center: Vec3 = [106 - 242 * progress, -20 + avoidance[1] * .45, -42 + avoidance[2] * .45];
  const radius = 174 + 36 * rng();
  const rotation = rng() * Math.PI * 2;
  const twist = (rng() - .5) * 1.2;
  const layers: NebulaLayerSample[] = [];
  for (let i = 0; i < NEBULA_STEPS; i++) {
    const depth = (i + .5) / NEBULA_STEPS;
    const bend = depth - .5;
    layers.push({
      id: `s${sector.index}-n${i}`,
      position: [center[0], center[1] + 23 * bend, center[2] + 15 * Math.sin(4 * bend + rotation)],
      size: radius,
      rotation: rotation + bend * twist,
      opacity: intensity * (.84 + .16 * Math.cos(bend * Math.PI)),
      depthWeight: .06 + depth * 1.44,
      tintMix: .22 + .54 * depth,
    });
  }
  return { phase, intensity, center, radius, layers, ...sector.nebulaPalette };
}

function samplePlanets(d: number, sector: SectorDescriptor): PlanetSample[] {
  const rng = splitmix32(hashPair(sector.seed, 0x91a7));
  const xBase = sector.index === 0 ? 118 : 112 + (rng() - 0.5) * 24;
  const x = xBase + (sector.planetKm - d) * 0.0085;
  if (d < 1_650 || x < -190 || x > 220) return [];
  return [{
    id: `s${sector.index}-planet`,
    position: [x, sector.index === 0 ? -46 : -52 + rng() * 24, sector.index === 0 ? -206 : -232 + rng() * 34],
    radius: sector.index === 0 ? 8.2 : 10 + rng() * 6,
    colorA: sector.planetPalette.colorA,
    colorB: sector.planetPalette.colorB,
    atmosphere: sector.planetPalette.atmosphere,
    hasRing: sector.index !== 0 && rng() < 0.46,
    ringColor: sector.planetPalette.ringColor,
    ringTilt: sector.index === 0 ? [1.24, -0.32] : [1.0 + rng() * 0.42, (rng() - 0.5) * 0.65],
    phaseAngle: 0.45 + rng() * 0.4,
    opacity: smoothstep(1_650, 4_800, d) * smoothstep(-190, -145, x) * (1 - smoothstep(185, 220, x)),
  }];
}

export function sampleCosmos(distanceKm: number): CosmosSample {
  const d = Math.max(0, Number.isFinite(distanceKm) ? distanceKm : 0);
  const sector = findSector(d);
  const avoidance = computeAvoidance(d, sector);
  return {
    distanceKm: d,
    asteroids: [
      ...sampleSectorAsteroids(d, sector, avoidance),
      ...sampleSectorAsteroids(d, buildSector(sector.index + 1), avoidance),
    ].slice(0, 16),
    debris: sampleDebris(d),
    nebula: sampleNebula(d, sector, avoidance),
    planets: samplePlanets(d, sector).slice(0, 3),
    avoidance,
  };
}
