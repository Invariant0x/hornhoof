// Deterministic non-periodic visual zones, palettes, and nebula phase envelope keyed by distanceKm.

import { hashPair, smoothstep, splitmix32, type NebulaPhase } from "./types";

export type NebulaPalette = Readonly<{
  color: string;
  secondaryColor: string;
}>;

export type PlanetPalette = Readonly<{
  colorA: string;
  colorB: string;
  atmosphere: string;
  ringColor: string;
}>;

export type SectorDescriptor = Readonly<{
  index: number;
  startKm: number;
  endKm: number;
  seed: number;
  nebulaStartKm: number;
  nebulaEndKm: number;
  nebulaPeakKm: number;
  nebulaPalette: NebulaPalette;
  beltStartKm: number;
  beltEndKm: number;
  planetKm: number;
  planetPalette: PlanetPalette;
}>;

// Cool scattered light and warm dust edges.
const NEBULA_PALETTES: readonly NebulaPalette[] = [
  { color: "#da9867", secondaryColor: "#78aece" },
  { color: "#ab8081", secondaryColor: "#98bfc8" },
  { color: "#709fa8", secondaryColor: "#d4b294" },
  { color: "#cb9e7b", secondaryColor: "#718fb4" },
];

const PLANET_PALETTES: readonly PlanetPalette[] = [
  { colorA: "#7b624d", colorB: "#3e4e5c", atmosphere: "#d7a570", ringColor: "#c6a582" },
  { colorA: "#586d78", colorB: "#2d3b46", atmosphere: "#8eb8c7", ringColor: "#9eb1b8" },
  { colorA: "#916246", colorB: "#4e3932", atmosphere: "#dfb07e", ringColor: "#c99b73" },
  { colorA: "#6a6e74", colorB: "#343940", atmosphere: "#a9b7c4", ringColor: "#a8aeb5" },
];

const OPENING_END_KM = 12_000;
const SUPER_BLOCK_SECTORS = 16;
const SUPER_BLOCK_SPAN_KM = 128_000; // Average 8,000 km per variable zone.

function superBlockEdges(blockIdx: number): number[] {
  const rng = splitmix32(hashPair(blockIdx + 17, 0x51a7));
  const weights: number[] = [];
  let total = 0;
  for (let i = 0; i < SUPER_BLOCK_SECTORS; i++) {
    const w = 0.65 + rng() * 0.72; // Variable lengths ~5,200..11,000 km.
    weights.push(w);
    total += w;
  }
  const base = OPENING_END_KM + blockIdx * SUPER_BLOCK_SPAN_KM;
  const edges: number[] = [base];
  let acc = 0;
  for (let i = 0; i < SUPER_BLOCK_SECTORS - 1; i++) {
    acc += weights[i]!;
    edges.push(base + Math.round((acc / total) * SUPER_BLOCK_SPAN_KM));
  }
  edges.push(base + SUPER_BLOCK_SPAN_KM);
  return edges;
}

export function buildSector(index: number): SectorDescriptor {
  if (index <= 0) {
    return {
      index: 0,
      startKm: 0,
      endKm: OPENING_END_KM,
      seed: 0x0f86a1,
      beltStartKm: 1_500,
      beltEndKm: 3_400,
      nebulaStartKm: 3_600,
      nebulaEndKm: 11_800,
      nebulaPeakKm: 6_800,
      nebulaPalette: NEBULA_PALETTES[0]!,
      planetKm: 700,
      planetPalette: PLANET_PALETTES[0]!,
    };
  }
  const rel = index - 1;
  const blockIdx = Math.floor(rel / SUPER_BLOCK_SECTORS);
  const slot = rel % SUPER_BLOCK_SECTORS;
  const edges = superBlockEdges(blockIdx);
  const startKm = edges[slot]!;
  const endKm = edges[slot + 1]!;
  const span = endKm - startKm;
  const seed = hashPair(index, 0x3c6ef372);
  const rng = splitmix32(seed);
  const nebPalette = NEBULA_PALETTES[Math.floor(rng() * NEBULA_PALETTES.length)]!;
  const planPalette = PLANET_PALETTES[Math.floor(rng() * PLANET_PALETTES.length)]!;

  const beltStartKm = startKm + Math.round(span * (0.1 + rng() * 0.16));
  const beltEndKm = beltStartKm + Math.round(span * (0.24 + rng() * 0.16));
  const nebulaStartKm = startKm + Math.round(span * (0.42 + rng() * 0.1));
  const nebulaEndKm = startKm + Math.round(span * (0.9 + rng() * 0.08));
  const nebulaPeakKm = Math.round((nebulaStartKm + nebulaEndKm) * 0.5);
  const planetKm = startKm + Math.round(span * (0.08 + rng() * 0.72));

  return {
    index,
    startKm,
    endKm,
    seed,
    beltStartKm,
    beltEndKm,
    nebulaStartKm,
    nebulaEndKm,
    nebulaPeakKm,
    nebulaPalette: nebPalette,
    planetKm,
    planetPalette: planPalette,
  };
}

export function findSector(distanceKm: number): SectorDescriptor {
  const d = Math.max(0, Number.isFinite(distanceKm) ? distanceKm : 0);
  if (d < OPENING_END_KM) return buildSector(0);
  const offset = d - OPENING_END_KM;
  const blockIdx = Math.floor(offset / SUPER_BLOCK_SPAN_KM);
  const edges = superBlockEdges(blockIdx);
  for (let slot = 0; slot < SUPER_BLOCK_SECTORS; slot++) {
    if (d < edges[slot + 1]! || slot === SUPER_BLOCK_SECTORS - 1) {
      return buildSector(1 + blockIdx * SUPER_BLOCK_SECTORS + slot);
    }
  }
  return buildSector(1 + blockIdx * SUPER_BLOCK_SECTORS);
}

export function computeNebulaPhaseAndIntensity(
  d: number,
  sector: SectorDescriptor,
): { phase: NebulaPhase; intensity: number } {
  const { nebulaStartKm: start, nebulaEndKm: end, nebulaPeakKm: peak } = sector;
  if (d < start || d > end || end <= start) return { phase: "none", intensity: 0 };
  const entry = sector.index === 0 ? 4_500 : start + (end - start) * .2;
  const inside = sector.index === 0 ? 4_800 : start + (end - start) * .3;
  const exit = sector.index === 0 ? 9_200 : start + (end - start) * .72;
  if (d < entry) return { phase: "approaching", intensity: .28 * smoothstep(start, entry, d) };
  if (d < inside) return { phase: "entering", intensity: .28 + .24 * smoothstep(entry, inside, d) };
  if (d > exit) return { phase: "exiting", intensity: .52 * (1 - smoothstep(exit, end, d)) };
  // Entry and exit are not equidistant from the peak, especially in sector zero.
  const crest = d < peak ? smoothstep(inside, peak, d) : 1 - smoothstep(peak, exit, d);
  return { phase: "inside", intensity: .52 + .48 * crest };
}
