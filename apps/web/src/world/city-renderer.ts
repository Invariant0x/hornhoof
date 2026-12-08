/* Pack-agnostic 2:1 isometric city renderer for live cities. Draws roads and bridges, then every building from its
   pictures in depth order; a building with no picture yet, the outer wall and the empty-lot stakes show one flat
   placeholder each (placeholders.ts, #1947 item 11). Pending God's Word relocation overlays go on top.
   Contains zero theme-specific words. */

import type { WorldMode } from '@hornhoof/protocol/world';
import type { Graphics, MeshSimple, Texture } from 'pixi.js';
import { artFootprintCentre, bridgePicturePath, masterTileW, resolveBuildingArt, type BuildingArt, type BuildingArtLayer, type BuildingPicturePassport } from './art';
import { parseArtTint, type DisplayRunPool, type WorldArtLibrary } from './art-runtime';
import { bridgePieceAt, bridgePieceTiles } from './bridge-site';
import { cityDepthY, type CityBuilding, type CityState, type RoadTier, type RoadTile } from './city-layout';
import { clothWind, swayClothVertices } from './cloth';
import type { BuildingConstructionState } from './construction';
import { tileCenterToWorld, tileDiamondVertices, type Point2D, type TileCoord } from './coords';
import type { WorldPackManifest } from './manifest';
import {
  buildingPlaceholder,
  fillDiamond2D,
  fillDiamondPixi,
  lotDiamond,
  parseHexColor,
  type FlatDiamond,
} from './placeholders';

export type RelocationTargetPreview = Readonly<{
  col: number;
  row: number;
  spanCol: number;
  spanRow: number;
  valid: boolean;
}>;

export type TileWindow = Readonly<{
  minCol: number;
  maxCol: number;
  minRow: number;
  maxRow: number;
}>;

/* Artist pictures for buildings: drawn as sprites in the pool, with placeholders between them in depth order. */
export type CityArtContext = Readonly<{
  library: WorldArtLibrary;
  pool: DisplayRunPool;
  upgradingHouseIds?: ReadonlySet<string>;
  /* The drawn variant of each building's step (building-variants.ts). */
  variants: ReadonlyMap<string, number>;
  /* Streets are baked into the ground (street-field.ts): draw only the bridge. */
  paintedRoads?: boolean;
  /* Filled with the cloth layers drawn, for the per-frame wind pass (swayCloths). */
  swaying?: ClothLayer[];
}>;

/* A cloth layer drawn as a mesh by the last city pass (cloth.ts), for the per-frame wind pass. */
export type ClothLayer = {
  mesh: MeshSimple;
  /* Vertex weights from the cloth mask, and the layer's size in picture pixels. */
  weights: Float32Array;
  w: number;
  h: number;
  amplitude: number;
  phase: number;
};

/* Lifts and drops every cloth by its mask for the wind at `timeSec`; the still parts of its mask never move. */
export function swayCloths(cloths: readonly ClothLayer[], timeSec: number): void {
  for (const c of cloths) {
    if (c.mesh.destroyed) continue;
    swayClothVertices(c.mesh.geometry.positions, c.w, c.h, c.weights, c.amplitude, clothWind(timeSec, c.phase));
    c.mesh.geometry.getBuffer('aPosition').update();
  }
}

/* A steady phase in [0, 2pi) per building, so neighbouring awnings do not flap in step. */
function hashPhase(id: string): number {
  let h = 2166136261;
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 16777619);
  return ((h >>> 0) / 4294967296) * Math.PI * 2;
}

const DEPARTMENT_BANNER_COLOR = '#5CA6E6';

export type CityRenderState = Readonly<{
  city: CityState;
  worldMode: WorldMode;
  emptyLotStakes?: readonly TileCoord[];
  districtColors?: Readonly<Record<string, string>>;
  relocationPreview?: RelocationTargetPreview | null;
  constructionJobs?: ReadonlyMap<string, BuildingConstructionState>;
}>;

const ROAD_COLORS: Readonly<Record<RoadTier, { fill: number; stroke: number; alpha: number }>> = {
  trail: { fill: 0xb79b72, stroke: 0x8e7450, alpha: 0.62 },
  dirt: { fill: 0xc2a376, stroke: 0x92754d, alpha: 0.78 },
  brick: { fill: 0xbd8861, stroke: 0x7f563a, alpha: 0.88 },
  stone: { fill: 0xc8c2b6, stroke: 0x80796d, alpha: 0.93 },
};

const WALL_MARK_COLOR = 0x9c9281;
const STAKE_MARK_COLOR = 0xd9be8a;
const GROUND_MARK_ALPHA = 0.7;

/* The wall's tiles and an empty lot's survey stakes, each a flat tile on the ground until their art exists. */
function groundMarks(state: CityRenderState): Array<TileCoord & { color: number; inset: number }> {
  const marks: Array<TileCoord & { color: number; inset: number }> = [];
  for (const key of state.city.wallTiles) {
    const [c, r] = key.split(',');
    marks.push({ col: Number(c), row: Number(r), color: WALL_MARK_COLOR, inset: 0.06 });
  }
  if (state.worldMode === 'empty_lot') {
    for (const s of state.emptyLotStakes ?? []) marks.push({ ...s, color: STAKE_MARK_COLOR, inset: 0.3 });
  }
  return marks;
}

/* The sleep badge stands on the ground this many world px before the door (Design, 08.12). */
export const RESTING_BADGE_LIFT = 12;

export type RestingBadgeColors = Readonly<{ disc: number; rim: number; crescent: number }>;

/* The sleep badge's colours from the pack's palette; a pack that names none keeps the engine's night blue. */
export function restingBadgeColors(pack: WorldPackManifest): RestingBadgeColors {
  const own = pack.palette.restingBadge;
  return {
    disc: parseHexColor(own?.disc, 0x263244),
    rim: parseHexColor(own?.rim, 0x99b8e0),
    crescent: parseHexColor(own?.crescent, 0xcbe0ff),
  };
}

function drawRestingBadgePixi(g: Graphics, x: number, y: number, c: RestingBadgeColors): void {
  g.circle(x, y, 8).fill({ color: c.disc, alpha: 0.96 }).stroke({ color: c.rim, alpha: 1, width: 1.8 });
  g.circle(x - 1.2, y, 4.4).fill({ color: c.crescent, alpha: 1 });
  g.circle(x + 0.6, y - 1.2, 3.9).fill({ color: c.disc, alpha: 1 });
}

/* Where the sleep badge stands: on the ground before the picture's door, or, with no door in its passport, by its top. */
export function restingBadgeAt(passport: BuildingPicturePassport, centre: Point2D, s: number): Point2D {
  const ground = passport.groundAnchor;
  if (passport.door) {
    return { x: centre.x + (passport.door.x - ground.x) * s, y: centre.y + (passport.door.y - ground.y) * s + RESTING_BADGE_LIFT };
  }
  const top = passport.topAnchor ?? { x: ground.x, y: 0 };
  return { x: centre.x + (top.x - ground.x) * s + 12, y: centre.y + (top.y - ground.y) * s + 10 };
}

/* Building shadows lie on the ground under every building, plant and person (Design, 08.12): a multiply layer goes in
   at this depth, below anything standing in the pool. */
export const GROUND_SHADOW_DEPTH = -1e9;

/* Rebuilds the cached static isometric city geometry layer inside a PixiJS Graphics object,
   strictly frustum-culled to cullWindow so off-screen walls/roads/buildings never inflate GPU triangle counts. */
/* A layer drawn still: a sprite on the picture's registration, tinted or multiplied as the layer says. */
export function placeLayerSprite(ctx: CityArtContext, layer: BuildingArtLayer, texture: Texture, centre: Point2D, s: number): void {
  const depth = ctx.pool.depth;
  if (layer.blend === 'multiply') ctx.pool.depth = GROUND_SHADOW_DEPTH;
  const sprite = ctx.pool.sprite(texture);
  ctx.pool.depth = depth;
  sprite.anchor.set(layer.anchor.x / layer.frame.w, layer.anchor.y / layer.frame.h);
  sprite.scale.set(s);
  sprite.position.set(centre.x + layer.offset.x * s, centre.y + layer.offset.y * s);
  if (layer.tint) sprite.tint = parseArtTint(layer.tint);
  if (layer.blend === 'multiply') sprite.blendMode = 'multiply';
}

/* A layer with a loaded cloth mask goes in as a cloth mesh for the wind pass; false for any other, drawn still. */
export function placeCloth(ctx: CityArtContext, layer: BuildingArtLayer, centre: Point2D, s: number, buildingId: string): boolean {
  const weights = layer.sway && ctx.swaying ? ctx.library.clothWeights(layer.sway.mask) : null;
  const texture = weights ? ctx.library.pictureTexture(layer.path, layer.tintMask) : null;
  if (!weights || !texture || !layer.sway || !ctx.swaying) return false;
  const mesh = ctx.pool.cloth(texture);
  mesh.tint = parseArtTint(layer.tint);
  mesh.scale.set(s);
  mesh.position.set(centre.x + (layer.offset.x - layer.anchor.x) * s, centre.y + (layer.offset.y - layer.anchor.y) * s);
  const cloth: ClothLayer = { mesh, weights, w: layer.frame.w, h: layer.frame.h, amplitude: layer.sway.amplitude, phase: hashPhase(buildingId) };
  swayClothVertices(mesh.geometry.positions, cloth.w, cloth.h, weights, cloth.amplitude, 0);
  mesh.geometry.getBuffer('aPosition').update();
  ctx.swaying.push(cloth);
  return true;
}

/* Draws one building from its pictures; false while any texture is still loading. */
function drawBuildingArtPixi(
  ctx: CityArtContext,
  pack: WorldPackManifest,
  art: BuildingArt,
  b: CityBuilding,
  tileW: number,
  tileH: number,
): boolean {
  const textures = art.layers.map(l => ctx.library.frame(l.path, l.frame, l.tintMask));
  if (textures.some(t => !t)) return false;
  const centre = artFootprintCentre(b, tileW, tileH);
  const s = tileW / art.artPxPerTile;
  art.layers.forEach((layer, i) => {
    if (!placeCloth(ctx, layer, centre, s, b.id)) placeLayerSprite(ctx, layer, textures[i]!, centre, s);
  });
  if (b.resting) {
    const at = restingBadgeAt(art.passport, centre, s);
    drawRestingBadgePixi(ctx.pool.graphics(), at.x, at.y, restingBadgeColors(pack));
  }
  ctx.library.stats.buildingsDrawn++;
  return true;
}

/* One building through the pool at its own depth among the plants and people: its pictures, or, in a pack with no art
   index, its flat placeholder. A pack with art draws no stand-in: a building whose pictures are missing or still
   loading is left out (#2034, Design 07.12). */
function drawBuildingThroughPool(
  art: CityArtContext,
  pack: WorldPackManifest,
  item: Readonly<{ building: CityBuilding; job: BuildingConstructionState | null }>,
  districtColors: Readonly<Record<string, string>>,
  tileW: number,
  tileH: number,
): void {
  const b = item.building;
  art.pool.depth = cityDepthY(b, tileH);
  const artIndex = art.library.index;
  if (!artIndex) {
    const p = buildingPlaceholder(b, pack, districtColors, item.job, tileW, tileH);
    fillDiamondPixi(art.pool.graphics(), p.diamond, p.color, p.alpha);
    return;
  }
  const resolved = resolveBuildingArt(pack, artIndex, b, item.job, {
    upgrading: b.kind === 'house' && Boolean(art.upgradingHouseIds?.has(b.id)),
    districtColor: b.districtId ? districtColors[b.districtId] : undefined,
    departmentColor: DEPARTMENT_BANNER_COLOR,
    variant: art.variants.get(b.id),
  });
  if (resolved) drawBuildingArtPixi(art, pack, resolved, b, tileW, tileH);
}

export type BridgeMark = Readonly<{ road: RoadTile; path: string }>;
export type RoadMarks = Readonly<{ streets: readonly RoadTile[]; bridge: readonly BridgeMark[] }>;

/* What the city draws of its roads: the street tiles unless the streets are baked into the ground, and the bridge's
   pieces on its water tiles and on a bank tile the drawn water spills over. A road tile on water off the bridge, which
   only an older rule could have left, is drawn by nothing, and nothing stands in for a bridge piece (#1985). */
export function roadMarks(city: Pick<CityState, 'roads' | 'bridge'>, paintedRoads: boolean): RoadMarks {
  const streets = paintedRoads ? [] : [...city.roads.values()].filter(road => !road.bridge);
  const site = city.bridge ?? null;
  if (!site) return { streets, bridge: [] };
  const drawn = bridgePieceTiles(site);
  const bridge = drawn.flatMap((t, k) => {
    const road = city.roads.get(`${t.col},${t.row}`);
    return road ? [{ road, path: bridgePicturePath(site.axis, bridgePieceAt(drawn.length, k)) }] : [];
  });
  return { streets, bridge };
}

/* The bridge's pieces from their pictures, each with its ground anchor on its tile's centre, at the depth of its tile;
   a piece whose picture is still loading is left out until the redraw it brings. */
export function drawBridgePieces(ctx: CityArtContext, pack: WorldPackManifest, marks: readonly BridgeMark[], tileW: number, tileH: number): void {
  const scale = tileW / masterTileW(pack);
  for (const mark of marks) {
    const anchor = (ctx.library.index?.files[mark.path]?.passport as BuildingPicturePassport | undefined)?.groundAnchor;
    const tex = anchor ? ctx.library.texture(mark.path) : null;
    if (!tex || !anchor) continue;
    const { col, row } = mark.road;
    const centre = tileCenterToWorld(col, row, tileW, tileH);
    ctx.pool.depth = cityDepthY({ col, row, spanCol: 1, spanRow: 1 }, tileH);
    const sprite = ctx.pool.sprite(tex);
    sprite.anchor.set(anchor.x / tex.width, anchor.y / tex.height);
    sprite.scale.set(scale);
    sprite.position.set(centre.x, centre.y);
  }
}

export function renderCityToPixi(
  g: Graphics,
  state: CityRenderState,
  pack: WorldPackManifest,
  tileW: number,
  tileH: number,
  cullWindow?: TileWindow | null,
  art?: CityArtContext | null,
): void {
  g.clear();
  art?.pool.begin();
  if (art) art.library.stats.buildingsDrawn = 0;
  if (art?.swaying) art.swaying.length = 0;
  const { city } = state;
  const districtColors = state.districtColors ?? {};

  const tileInWindow = (col: number, row: number): boolean => {
    if (!cullWindow) return true;
    return (
      col >= cullWindow.minCol &&
      col <= cullWindow.maxCol &&
      row >= cullWindow.minRow &&
      row <= cullWindow.maxRow
    );
  };

  const rectInWindow = (col: number, row: number, spanCol: number, spanRow: number): boolean => {
    if (!cullWindow) return true;
    return (
      col + spanCol - 1 >= cullWindow.minCol &&
      col <= cullWindow.maxCol &&
      row + spanRow - 1 >= cullWindow.minRow &&
      row <= cullWindow.maxRow
    );
  };

  /* 1. Streets (viewport-culled, fill-only without heavy per-tile stroke triangulation) unless they are baked into the
     ground, and the bridge from its pictures. */
  const marks = roadMarks(city, Boolean(art?.paintedRoads));
  if (art) drawBridgePieces(art, pack, marks.bridge, tileW, tileH);
  for (const road of marks.streets) {
    if (!tileInWindow(road.col, road.row)) continue;
    const pts = tileDiamondVertices(road.col, road.row, tileW, tileH);
    const style = ROAD_COLORS[road.tier];
    g.moveTo(pts[0].x, pts[0].y)
      .lineTo(pts[1].x, pts[1].y)
      .lineTo(pts[2].x, pts[2].y)
      .lineTo(pts[3].x, pts[3].y)
      .closePath()
      .fill({ color: style.fill, alpha: style.alpha });
  }

  /* 2. The outer city wall and an empty lot's stakes, flat on the ground (strictly viewport-culled). */
  for (const pt of groundMarks(state)) {
    if (!tileInWindow(pt.col, pt.row)) continue;
    fillDiamondPixi(g, lotDiamond(pt.col, pt.row, 1, 1, tileW, tileH, pt.inset), pt.color, GROUND_MARK_ALPHA);
  }

  /* 3. Depth-sorted structures + relocating old-site demolition ghosts (viewport-culled). */
  const jobs = state.constructionJobs;
  const renderItems: Array<{ building: CityBuilding; job: BuildingConstructionState | null }> = [];
  const seenIds = new Set<string>();
  for (const b of city.buildings) {
    seenIds.add(b.id);
    const job = jobs?.get(b.id) ?? null;
    if (job && job.phase === 'cleared') continue;
    if (!rectInWindow(b.col, b.row, b.spanCol, b.spanRow)) continue;
    renderItems.push({ building: b, job });
  }
  if (jobs) {
    for (const job of jobs.values()) {
      if (seenIds.has(job.buildingId) || job.phase === 'cleared') continue;
      const snap = job.buildingSnapshot;
      if (!rectInWindow(snap.col, snap.row, snap.spanCol, snap.spanRow)) continue;
      renderItems.push({ building: snap, job });
    }
  }
  renderItems.sort((a, b) => {
    const ba = a.building;
    const bb = b.building;
    const da = ba.col + ba.row + (ba.spanCol + ba.spanRow) * 0.5;
    const db = bb.col + bb.row + (bb.spanCol + bb.spanRow) * 0.5;
    return da - db || ba.col - bb.col;
  });
  for (const item of renderItems) {
    if (art) {
      drawBuildingThroughPool(art, pack, item, districtColors, tileW, tileH);
      continue;
    }
    const p = buildingPlaceholder(item.building, pack, districtColors, item.job, tileW, tileH);
    fillDiamondPixi(g, p.diamond, p.color, p.alpha);
  }

  /* 4. Pending God's Word relocation destination markers (building itself stays at old tile!), above everything. */
  let markerG: Graphics | null = null;
  for (const b of city.buildings) {
    const pend = b.pendingRelocation;
    if (!pend) continue;
    if (
      !rectInWindow(b.col, b.row, b.spanCol, b.spanRow) &&
      !rectInWindow(pend.toCol, pend.toRow, b.spanCol, b.spanRow)
    ) {
      continue;
    }
    const fromPt = tileCenterToWorld(b.col + b.spanCol * 0.5 - 0.5, b.row + b.spanRow * 0.5 - 0.5, tileW, tileH);
    const toPt = tileCenterToWorld(pend.toCol + b.spanCol * 0.5 - 0.5, pend.toRow + b.spanRow * 0.5 - 0.5, tileW, tileH);
    if (!markerG) {
      if (art) art.pool.depth = Number.MAX_SAFE_INTEGER;
      markerG = art ? art.pool.graphics() : g;
    }
    const [top, right, bottom, left] = lotDiamond(pend.toCol, pend.toRow, b.spanCol, b.spanRow, tileW, tileH, 0.05);
    markerG.moveTo(top.x, top.y)
      .lineTo(right.x, right.y)
      .lineTo(bottom.x, bottom.y)
      .lineTo(left.x, left.y)
      .closePath()
      .fill({ color: 0xffd166, alpha: 0.25 })
      .stroke({ color: 0xffd166, alpha: 0.96, width: 2.4 });
    markerG.moveTo(fromPt.x, fromPt.y - 24)
      .lineTo(toPt.x, toPt.y - 8)
      .stroke({ color: 0xffd166, alpha: 0.9, width: 2.2 });
    markerG.circle(toPt.x, toPt.y - 8, 5).fill({ color: 0xffd166, alpha: 1 });
  }
}

/* Canvas 2D fallback renderer for environments without WebGL: roads, then the same flat placeholders. */
export function renderCityFallback2D(
  ctx: CanvasRenderingContext2D,
  state: CityRenderState,
  pack: WorldPackManifest,
  tileW: number,
  tileH: number,
): void {
  const { city } = state;
  const districtColors = state.districtColors ?? {};

  for (const road of roadMarks(city, false).streets) {
    const pts = tileDiamondVertices(road.col, road.row, tileW, tileH);
    const style = ROAD_COLORS[road.tier];
    fillDiamond2D(ctx, pts as unknown as FlatDiamond, style.fill, style.alpha);
  }
  for (const pt of groundMarks(state)) {
    fillDiamond2D(ctx, lotDiamond(pt.col, pt.row, 1, 1, tileW, tileH, pt.inset), pt.color, GROUND_MARK_ALPHA);
  }
  const jobs = state.constructionJobs;
  const sorted = [...city.buildings].sort((a, b) => a.col + a.row - (b.col + b.row));
  for (const b of sorted) {
    const job = jobs?.get(b.id) ?? null;
    if (job && job.phase === 'cleared') continue;
    const p = buildingPlaceholder(b, pack, districtColors, job, tileW, tileH);
    fillDiamond2D(ctx, p.diamond, p.color, p.alpha);
  }
}
