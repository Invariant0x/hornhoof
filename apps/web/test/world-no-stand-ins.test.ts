import { Graphics, Sprite, Texture } from 'pixi.js';
import { describe, expect, it } from 'vitest';
import { ART_CONTRACT_VERSION, RESIDENT_BODIES, type BuildingPicturePassport, residentBody, resolveResidentArt, type ArtIndex, type ArtIndexEntry, type ResidentBody, type SheetPassport } from '../src/world/art';
import { WorldArtFiles } from '../src/world/art-files';
import { WorldArtLibrary, type DisplayRunPool } from '../src/world/art-runtime';
import {
  GROUND_SHADOW_DEPTH,
  placeLayerSprite,
  renderCityToPixi,
  RESTING_BADGE_LIFT,
  restingBadgeAt,
  restingBadgeColors,
  type CityArtContext,
} from '../src/world/city-renderer';
import { buildingLoopsFor } from '../src/world/construction';
import { createHornhoofLiveFixture, syncLiveSnapshotToCity } from '../src/world/live-sync';
import { createResidentSimulation, stepResidentSimulation, type ResidentEntity } from '../src/world/residents';
import { renderResidentsToPixi } from '../src/world/residents-renderer';
import { validateWorldPack } from '../src/world/manifest';
import { generateWorldTerrain } from '../src/world/terrain-engine';
import { EGYPT_WORLD_PACK } from '../src/world-packs/egypt/pack';

/* #2034, Design's word of 07.12: in a pack with art nothing is drawn as a flat stand-in. A building without its picture is
   not drawn; a resident whose look has sheets keeps them, its nearest own row and, for a look with a large item or a carry,
   no mirror; a look with no sheet at all is drawn as the mason by the pack's explicit list until its own sheets come. */

const PACK = EGYPT_WORLD_PACK;
const TILE_W = 120;
const TILE_H = 60;
const EVERYWHERE = { minX: -1e9, maxX: 1e9, minY: -1e9, maxY: 1e9 };

function sheet(directions: SheetPassport['directions'], frames = 8): ArtIndexEntry {
  const passport: SheetPassport = { frameW: 192, frameH: 256, frames, fps: 10, anchor: { x: 96, y: 236 }, directions };
  return { w: 192 * frames, h: 256 * (directions?.length ?? 5), passport };
}

function index(files: Record<string, ArtIndexEntry>): ArtIndex {
  return { contract: ART_CONTRACT_VERSION, pack: PACK.id, files };
}

function resident(partial: Partial<ResidentEntity>): ResidentEntity {
  return {
    id: 'r1',
    agentId: 'a1',
    name: 'R',
    roleKey: null,
    roleClass: 'executor',
    archetype: 'builder',
    look: { id: 'egypt-mason', label: 'Mason', prop: 'stone', headgear: 'none' },
    level: 1,
    outfitTier: 1,
    cloakColor: '#C96A4B',
    facing: 'S',
    walkPhase: 0,
    pose: 'walking',
    col: 5,
    row: 5,
    ...partial,
  } as ResidentEntity;
}

const look = (id: string) => ({ id, label: id, prop: 'none', headgear: 'none' }) as ResidentEntity['look'];

/* An agent id whose body is `body`. */
function agentWith(body: ResidentBody): string {
  for (let k = 0; k < 500; k++) if (residentBody(`agent-${k}`) === body) return `agent-${k}`;
  throw new Error(`no agent with body ${body}`);
}

/* A pool that remembers every Graphics it hands out; the art index names no picture, so no sprite is ever asked for. */
function recordingPool() {
  const drawn: Graphics[] = [];
  const pool = {
    depth: 0,
    begin() {},
    clear() {},
    graphics() {
      const g = new Graphics();
      drawn.push(g);
      return g;
    },
    sprite() {
      throw new Error('no picture is in the index');
    },
  };
  return { pool: pool as unknown as DisplayRunPool, drawn };
}

async function libraryWith(files: Record<string, ArtIndexEntry>): Promise<WorldArtLibrary> {
  const raw = index(files);
  const store = new WorldArtFiles({ packId: PACK.id, baseUrl: PACK.art!.baseUrl, store: null, fetch: async () => new Response(JSON.stringify(raw)) });
  const lib = await WorldArtLibrary.load(PACK, store);
  expect(lib.index, 'the library holds the index').not.toBeNull();
  return lib;
}

function liveCity() {
  const live = createHornhoofLiveFixture();
  const map = generateWorldTerrain(PACK, { seed: live.company.seed, mapSize: 150 });
  return { live, city: syncLiveSnapshotToCity(PACK, map, live).city };
}

describe('A pack with art draws no flat stand-ins (#2034)', () => {
  it('leaves a building out while its picture is missing, instead of a flat shape on its lot', async () => {
    const { city } = liveCity();
    const library = await libraryWith({});
    const { pool, drawn } = recordingPool();
    const main = new Graphics();
    renderCityToPixi(main, { city, worldMode: 'active' }, PACK, TILE_W, TILE_H, null, { library, pool, variants: new Map() });
    expect(city.buildings.length).toBeGreaterThan(0);
    expect(drawn.filter(g => g.context.instructions.length > 0)).toEqual([]);
  });

  it('draws no resident or altar as a flat shape', async () => {
    const { live, city } = liveCity();
    const sim = createResidentSimulation(PACK, city, live);
    stepResidentSimulation(sim, 0.5);
    const library = await libraryWith({});
    const { pool, drawn } = recordingPool();
    const main = new Graphics();
    renderResidentsToPixi(main, sim, city, PACK, EVERYWHERE, TILE_W, TILE_H, null, undefined, { library, pool });
    expect(sim.residents.length).toBeGreaterThan(0);
    expect(drawn.filter(g => g.context.instructions.length > 0)).toEqual([]);
  });

  it('leaves the district of a machine that is off as it is: no night shade (Ivan 23.11, Design note #33)', async () => {
    const { live, city } = liveCity();
    const sim = createResidentSimulation(PACK, city, live);
    expect(sim.nightDistrictIds.size, 'the fixture has a machine that is off').toBeGreaterThan(0);
    const library = await libraryWith({});
    const { pool } = recordingPool();
    const main = new Graphics();
    renderResidentsToPixi(main, sim, city, PACK, EVERYWHERE, TILE_W, TILE_H, null, undefined, { library, pool });
    expect(main.context.instructions).toEqual([]);
  });

  it('runs no water loop by a granary: it keeps grain, not water (Design 08.12)', () => {
    const { city } = liveCity();
    const granary = city.buildings.find(b => b.kind === 'supply')!;
    expect(buildingLoopsFor({ ...granary, fullness: 0.9, resting: false }, null, PACK).map(l => l.kind)).not.toContain('water');
  });
});

describe('Building shadows lie on the ground (#2034, Design 08.12)', () => {
  it('puts a multiply shadow layer below every building, plant and person, and the picture at its own depth', () => {
    const depths: { depth: number; blend: string }[] = [];
    const pool = {
      depth: 500,
      sprite() {
        const sprite = new Sprite(Texture.EMPTY);
        depths.push({ depth: pool.depth, blend: 'normal' });
        return sprite;
      },
    } as unknown as DisplayRunPool;
    const ctx = { pool } as unknown as CityArtContext;
    const base = { path: 'p.png', frame: { x: 0, y: 0, w: 10, h: 10 }, anchor: { x: 5, y: 10 }, offset: { x: 0, y: 0 } };
    placeLayerSprite(ctx, base, Texture.EMPTY, { x: 0, y: 0 }, 1);
    placeLayerSprite(ctx, { ...base, blend: 'multiply' }, Texture.EMPTY, { x: 0, y: 0 }, 1);
    expect(depths[0]!.depth).toBe(500);
    expect(depths[1]!.depth).toBe(GROUND_SHADOW_DEPTH);
    expect(GROUND_SHADOW_DEPTH).toBeLessThan(-1e6);
    expect(pool.depth, 'the pool keeps the building depth for its next layer').toBe(500);
  });
});

describe('The sleep badge (#2034, Design 08.12)', () => {
  it('is a papyrus disc with a bronze rim and a dark brown crescent, on the ground before the door', () => {
    expect(restingBadgeColors(PACK)).toEqual({ disc: 0xd2ae7a, rim: 0x8a6535, crescent: 0x4a2e1a });
    const passport = { groundAnchor: { x: 100, y: 200 }, door: { x: 140, y: 230 } } as unknown as BuildingPicturePassport;
    expect(restingBadgeAt(passport, { x: 1000, y: 2000 }, 0.5)).toEqual({ x: 1020, y: 2015 + RESTING_BADGE_LIFT });
    expect(RESTING_BADGE_LIFT).toBeGreaterThan(0);
    /* A picture with no door in its passport (the granary's fill stages) shows it on the ground at its front corner, not
       over its top. */
    const corners = { top: { x: 100, y: 140 }, right: { x: 220, y: 200 }, bottom: { x: 100, y: 260 }, left: { x: -20, y: 200 } };
    const doorless = { groundAnchor: { x: 100, y: 200 }, corners } as unknown as BuildingPicturePassport;
    expect(restingBadgeAt(doorless, { x: 1000, y: 2000 }, 0.5)).toEqual({ x: 1000, y: 2030 + RESTING_BADGE_LIFT });
  });

  it("keeps the engine's colours for a pack that names none, and the pack check refuses a badge colour that is none", () => {
    const plain = { ...PACK.palette, restingBadge: undefined };
    expect(restingBadgeColors({ ...PACK, palette: plain })).toEqual({ disc: 0x263244, rim: 0x99b8e0, crescent: 0xcbe0ff });
    const bad = { ...PACK, palette: { ...PACK.palette, restingBadge: { disc: 'sand', rim: '#8A6535', crescent: '#4A2E1A' } } };
    expect(validateWorldPack(bad)).toEqual({ ok: false, errors: ['invalid palette.restingBadge.disc colour'] });
    expect(validateWorldPack(PACK)).toEqual({ ok: true });
  });
});

describe('Residents keep their own look and hand (#2034, Design 07.12)', () => {
  it('draws the looks with no sheet at all as the mason, by the pack list, and no other look', () => {
    const files = index({ 'people/egypt-mason/tier_1/walk.png': sheet(['NE', 'SE']) });
    for (const id of ['egypt-architect', 'egypt-scribe', 'egypt-day-laborer', 'egypt-gate-guard']) {
      const art = resolveResidentArt(PACK, files, resident({ look: look(id), roleClass: 'checker' }), 0);
      expect(art?.layers[0]?.path, id).toBe('people/egypt-mason/tier_1/walk.png');
    }
    expect(resolveResidentArt(PACK, files, resident({ look: look('egypt-keykeeper'), roleClass: 'checker' }), 0)).toBeNull();
  });

  it('keeps a look that has its own sheets on them, never the mason', () => {
    const files = index({
      'people/egypt-mason/tier_1/walk.png': sheet(['NE', 'SE']),
      'people/egypt-architect/tier_1/idle.png': sheet(['SE']),
    });
    const art = resolveResidentArt(PACK, files, resident({ look: look('egypt-architect'), roleClass: 'checker' }), 0);
    expect(art?.layers[0]?.path).toBe('people/egypt-architect/tier_1/idle.png');
  });

  it('shows the nearest own row, unmirrored, for a look with a large item: SW from SE, NW from NE', () => {
    const files = index({ 'people/egypt-overseer/tier_1/walk.png': sheet(['NE', 'SE']) });
    const overseer = (facing: ResidentEntity['facing']) =>
      resolveResidentArt(PACK, files, resident({ look: look('egypt-overseer'), roleClass: 'head', facing }), 0);
    expect(overseer('SW')).toMatchObject({ mirror: false });
    expect(overseer('SW')?.layers[0]?.frame.y).toBe(1 * 256);
    expect(overseer('NW')).toMatchObject({ mirror: false });
    expect(overseer('NW')?.layers[0]?.frame.y).toBe(0);
  });

  it('shows a carry unmirrored too, and still mirrors a plain walk', () => {
    const files = index({
      'people/egypt-scout/tier_1/walk.png': sheet(['NE', 'SE']),
      'people/egypt-scout/tier_1/carry.png': sheet(['NE', 'SE']),
    });
    const scout = (pose: ResidentEntity['pose']) => resolveResidentArt(PACK, files, resident({ look: look('egypt-scout'), pose, facing: 'SW' }), 0);
    expect(scout('walking')).toMatchObject({ mirror: true });
    expect(scout('carrying_stone')).toMatchObject({ mirror: false });
  });

  it("draws a resident whose body has no sheet from another drawn body of its own look", () => {
    const files = index({ 'people/egypt-scout/tier_1/female_slim/walk.png': sheet(['NE', 'SE']) });
    for (const body of RESIDENT_BODIES) {
      const art = resolveResidentArt(PACK, files, resident({ agentId: agentWith(body), look: look('egypt-scout') }), 0);
      expect(art?.layers[0]?.path, body).toBe('people/egypt-scout/tier_1/female_slim/walk.png');
    }
  });
});

describe('Egypt streets (#2034, Design 07.12)', () => {
  it('paints every street without lines along its edge: trodden earth, the higher tier paved with slabs', () => {
    /* Design's sample (08.12) is the road to the bridge and the residence, the brick strip; stone stays paving slabs. */
    expect(PACK.terrainArt?.roads?.trail).toBe('roads/brick.png');
    expect(PACK.terrainArt?.roads?.dirt).toBe('roads/brick.png');
    expect(PACK.terrainArt?.roads?.stone).toBe('roads/stone.png');
  });
});
