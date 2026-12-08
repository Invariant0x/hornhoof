/* Painted ground, liquid, path and plant art of a pack (TerrainArtSpec and PlantKindSpec.art), loaded once per pack
   and kept as decoded pixels for the chunk baker and the plant layer. A file that fails to load leaves its slot on
   the procedural look; a pack without art loads nothing. Needs a browser (fetch and createImageBitmap). */

import { packTillsPlots } from './art';
import { worldArtFiles } from './art-files';
import type { PlantPassport, TerrainArtSpec, WorldPackManifest } from './manifest';
import { parsePlantPassport } from './plant-passport';

/* Straight (not premultiplied) RGBA pixels. */
export type ArtPixels = Readonly<{ data: Uint8ClampedArray; width: number; height: number }>;

export type PlantArtImage = Readonly<{
  pixels: ArtPixels;
  canvas: HTMLCanvasElement;
  /* One wind weight per pixel in [0, 255], or null when the picture has no weight map. */
  weights: Uint8ClampedArray | null;
  passport: PlantPassport;
}>;

export type LoadedTerrainArt = Readonly<{
  ground: ReadonlyMap<string, ArtPixels>;
  texelsPerTile: number;
  /* 'first|second' material ids. */
  edges: ReadonlyMap<string, ArtPixels>;
  defaultEdge: ArtPixels | null;
  shoreEdge: ArtPixels | null;
  liquid: Readonly<{ bed: ArtPixels; ripples: ArtPixels; surface: ArtPixels | null; baseColor: string }> | null;
  pathStrip: ArtPixels | null;
  /* The city's street strips by tier (terrainArt.roads), baked into the ground (street-field.ts); a tier without one
     keeps its street tiles drawn by the city. */
  roads?: Readonly<Partial<Record<'trail' | 'dirt' | 'brick' | 'stone', ArtPixels>>>;
  /* Plant kind id -> its loaded variants, in the order the pack lists them. */
  plants: ReadonlyMap<string, readonly PlantArtImage[]>;
}>;

const loaded = new WeakMap<WorldPackManifest, LoadedTerrainArt>();
const loading = new WeakMap<WorldPackManifest, Promise<LoadedTerrainArt | null>>();

/* The art of a pack once it has loaded, else null. */
export function terrainArtFor(pack: WorldPackManifest): LoadedTerrainArt | null {
  return loaded.get(pack) ?? null;
}

/* Hands art to the engine without loading it, or takes it away with null: for tests and tools that decode pictures
   their own way. */
export function registerTerrainArt(pack: WorldPackManifest, art: LoadedTerrainArt | null): void {
  if (art) loaded.set(pack, art);
  else loaded.delete(pack);
}

function canvasOf(width: number, height: number): HTMLCanvasElement {
  const c = document.createElement('canvas');
  c.width = width;
  c.height = height;
  return c;
}

/* One painted file's bytes: through the pack's art files (kept in the browser by content hash), else the network. */
export type ReadFile = (path: string) => Promise<Blob | null>;

function fileReader(pack: WorldPackManifest, base: string): ReadFile {
  const files = worldArtFiles(pack);
  if (files) return path => files.blob(path);
  return async path => {
    try {
      const res = await fetch(base + path);
      return res.ok ? await res.blob() : null;
    } catch {
      return null;
    }
  };
}

async function loadCanvas(read: ReadFile, path: string): Promise<HTMLCanvasElement | null> {
  try {
    const blob = await read(path);
    if (!blob) return null;
    const bmp = await createImageBitmap(blob, { premultiplyAlpha: 'none', colorSpaceConversion: 'none' });
    const canvas = canvasOf(bmp.width, bmp.height);
    canvas.getContext('2d', { willReadFrequently: true })?.drawImage(bmp, 0, 0);
    bmp.close();
    return canvas;
  } catch {
    return null;
  }
}

function pixelsOf(canvas: HTMLCanvasElement): ArtPixels | null {
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) return null;
  const img = ctx.getImageData(0, 0, canvas.width, canvas.height);
  return { data: img.data, width: canvas.width, height: canvas.height };
}

async function loadJson(read: ReadFile, path: string): Promise<unknown> {
  try {
    const blob = await read(path);
    return blob ? JSON.parse(await blob.text()) : null;
  } catch {
    return null;
  }
}

/* A seamless square texture whose side is a power of two, or null. */
function squareTexture(p: ArtPixels | null): ArtPixels | null {
  if (!p || p.width !== p.height || (p.width & (p.width - 1)) !== 0) return null;
  return p;
}

/* Each file read and decoded once, however many slots name it (#2455: the first painted pack read 17 files twice, #2079). */
function onceByPath<T>(load: (path: string) => Promise<T>): (path: string) => Promise<T> {
  const jobs = new Map<string, Promise<T>>();
  return path => {
    let job = jobs.get(path);
    if (!job) {
      job = load(path);
      jobs.set(path, job);
    }
    return job;
  };
}

type Loaders = Readonly<{
  canvas: (path: string) => Promise<HTMLCanvasElement | null>;
  pixels: (path: string) => Promise<ArtPixels | null>;
  json: (path: string) => Promise<unknown>;
}>;

function loadersOnce(read: ReadFile): Loaders {
  const canvas = onceByPath(path => loadCanvas(read, path));
  const pixels = onceByPath(async path => {
    const c = await canvas(path);
    return c ? pixelsOf(c) : null;
  });
  return { canvas, pixels, json: onceByPath(path => loadJson(read, path)) };
}

async function loadPlant(load: Loaders, image: string, windMask: string | undefined, passport: string | undefined): Promise<PlantArtImage | null> {
  const [canvas, pixels, mask, json] = await Promise.all([
    load.canvas(image),
    load.pixels(image),
    windMask ? load.pixels(windMask) : Promise.resolve(null),
    passport ? load.json(passport) : Promise.resolve(null),
  ]);
  if (!canvas || !pixels) return null;
  const pass = parsePlantPassport(json) ?? {
    rootPoint: [canvas.width / 2, canvas.height - 1] as const,
    crownCenter: [canvas.width / 2, canvas.height / 2] as const,
    crownHub: [canvas.width / 2, canvas.height / 2] as const,
    heightPx: canvas.height,
    crownWidthPx: canvas.width,
  };
  let weights: Uint8ClampedArray | null = null;
  if (mask && mask.width === canvas.width && mask.height === canvas.height) {
    weights = new Uint8ClampedArray(mask.width * mask.height);
    for (let i = 0; i < weights.length; i++) weights[i] = mask.data[i * 4]!;
  }
  return { pixels, canvas, weights, passport: pass };
}

/* Loads every painted file the pack names, at most once per pack; resolves to null when the pack names none or none
   of them loads. */
export function loadTerrainArt(pack: WorldPackManifest): Promise<LoadedTerrainArt | null> {
  const have = loaded.get(pack);
  if (have) return Promise.resolve(have);
  const busy = loading.get(pack);
  if (busy) return busy;
  const job = loadAll(pack);
  loading.set(pack, job);
  return job;
}

type StreetStripPixels = Partial<Record<'trail' | 'dirt' | 'brick' | 'stone', ArtPixels>>;

/* The street strips the pack names, by tier; a strip that fails to load is left out. */
export async function loadRoadStrips(
  spec: Pick<TerrainArtSpec, 'roads'> | undefined,
  load: (path: string) => Promise<ArtPixels | null>,
): Promise<StreetStripPixels> {
  const loadedStrips = await Promise.all(Object.entries(spec?.roads ?? {}).map(async ([tier, file]) => [tier, file ? await load(file) : null] as const));
  const roads: StreetStripPixels = {};
  for (const [tier, px] of loadedStrips) if (px) roads[tier as keyof StreetStripPixels] = px;
  return roads;
}

async function loadAll(pack: WorldPackManifest): Promise<LoadedTerrainArt | null> {
  const base = pack.art?.baseUrl;
  if (!base || typeof fetch !== 'function' || typeof createImageBitmap !== 'function') return null;
  return decodeTerrainArt(pack, fileReader(pack, base));
}

/* The decoded files of a map's slots by id, without those that did not load; `keep` drops a picture the slot cannot use. */
async function slotPixels(
  files: Readonly<Record<string, string>> | undefined,
  load: Loaders,
  keep: (p: ArtPixels | null) => ArtPixels | null = p => p,
): Promise<Map<string, ArtPixels>> {
  const pairs = await Promise.all(Object.entries(files ?? {}).map(async ([id, file]) => [id, keep(await load.pixels(file))] as const));
  return new Map(pairs.filter((e): e is readonly [string, ArtPixels] => e[1] !== null));
}

/* Each plant kind with painted variants, with those that loaded. */
async function plantPixels(pack: WorldPackManifest, load: Loaders): Promise<Map<string, readonly PlantArtImage[]>> {
  const kinds = (pack.plants ?? []).filter(k => (k.art?.length ?? 0) > 0);
  const pairs = await Promise.all(
    kinds.map(async k => [k.id, (await Promise.all(k.art!.map(a => loadPlant(load, a.image, a.windMask, a.passport)))).filter((x): x is PlantArtImage => x !== null)] as const),
  );
  return new Map(pairs.filter(([, list]) => list.length > 0));
}

/* The liquid's painted bed and ripples, and its ditch water only for a pack that tills plots, where it is drawn. */
async function liquidPixels(pack: WorldPackManifest, load: Loaders): Promise<LoadedTerrainArt['liquid']> {
  const liq = pack.terrainArt?.liquid;
  if (!liq) return null;
  const [bed, ripples, surface] = await Promise.all([load.pixels(liq.bed), load.pixels(liq.ripples), packTillsPlots(pack) && liq.surface ? load.pixels(liq.surface) : null]);
  return bed && ripples ? { bed, ripples, surface: squareTexture(surface), baseColor: liq.baseColor } : null;
}

/* Decodes the painted files the pack names, each once, from `read`, and keeps the result as the pack's art; null when
   the pack names none or none of them loads. The ditch water (liquid.surface) is drawn only in tilled plots, so only a
   pack that tills plots loads it. */
export async function decodeTerrainArt(pack: WorldPackManifest, read: ReadFile): Promise<LoadedTerrainArt | null> {
  const load = loadersOnce(read);
  const spec: Partial<TerrainArtSpec> = pack.terrainArt ?? {};
  const one = (path: string | undefined) => (path ? load.pixels(path) : Promise.resolve(null));
  const [ground, edges, plants, liquid, defaultEdge, shoreEdge, pathStrip, roads] = await Promise.all([
    slotPixels(spec.ground, load, squareTexture),
    slotPixels(spec.edges, load),
    plantPixels(pack, load),
    liquidPixels(pack, load),
    one(spec.defaultEdge),
    one(spec.shoreEdge),
    one(spec.pathStrip),
    loadRoadStrips(spec, load.pixels),
  ]);
  if (ground.size === 0 && plants.size === 0) return null;
  const art: LoadedTerrainArt = { ground, texelsPerTile: spec.texelsPerTile ?? 256, edges, defaultEdge, shoreEdge, liquid, pathStrip, roads, plants };
  loaded.set(pack, art);
  return art;
}
