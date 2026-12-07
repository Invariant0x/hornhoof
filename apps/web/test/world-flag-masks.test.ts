import { Container, MeshSimple, Texture } from 'pixi.js';
import { describe, expect, it } from 'vitest';
import {
  ART_CONTRACT_VERSION,
  drawnArtPaths,
  resolveBuildingArt,
  validateArtIndex,
  type ArtIndex,
  type ArtIndexEntry,
  type BuildingArtLayer,
  type BuildingPicturePassport,
  type WorldArtCatalog,
} from '../src/world/art';
import { WorldArtFiles } from '../src/world/art-files';
import { DisplayRunPool, WorldArtLibrary, type GreyReader, type PixelReader } from '../src/world/art-runtime';
import type { CityBuilding } from '../src/world/city-layout';
import { placeCloth, type CityArtContext, type ClothLayer } from '../src/world/city-renderer';
import type { WorldPackManifest } from '../src/world/manifest';
import { STUB_DIAMOND_PACK } from '../src/world/packs/stub-pack';
import { maskedPremultiplied, tintMaskPath } from '../src/world/tint-mask';

/* #2034: Design's flags come with a tint mask, `<flag>_t.png` (the cloth alone, without its outline, pole or crossbar),
   and a cloth mask, `<flag>_w.png` (how far each pixel moves in the wind). The engine tints only the cloth and sways the
   flag by its cloth mask; a flag without a tint mask is tinted whole, as before. */

const CATALOG: WorldArtCatalog = {
  baseUrl: '/art/',
  buildings: { house: [{ id: 'large', footprint: '3x3', label: 'Large' }], department: [{ id: 'hall', footprint: '3x3', label: 'Hall' }] },
  flags: { district: true, department: true },
};
const PACK: WorldPackManifest = { ...STUB_DIAMOND_PACK, art: CATALOG };

function picture(extra: Partial<BuildingPicturePassport> = {}): ArtIndexEntry {
  const fp = PACK.projection.buildingFootprintsMaster4x['3x3'];
  const w = fp.diamondW + 16;
  const h = 900;
  const cx = w / 2;
  const cy = h - fp.diamondH / 2 - 8;
  const passport: BuildingPicturePassport = {
    groundAnchor: { x: cx, y: cy },
    corners: {
      top: { x: cx, y: cy - fp.diamondH / 2 },
      right: { x: cx + fp.diamondW / 2, y: cy },
      bottom: { x: cx, y: cy + fp.diamondH / 2 },
      left: { x: cx - fp.diamondW / 2, y: cy },
    },
    ...extra,
  };
  return { w, h, passport };
}

const FW = 160;
const FH = 288;
const FLAG: ArtIndexEntry = { w: FW, h: FH, passport: { anchor: { x: 80, y: 276 } } };
const MASK: ArtIndexEntry = { w: FW, h: FH };
const HOUSE = 'buildings/house/large/complete.png';

const index = (files: Record<string, ArtIndexEntry>): ArtIndex => ({ contract: ART_CONTRACT_VERSION, pack: PACK.id, files });

const house: CityBuilding = {
  id: 'h1',
  kind: 'house',
  label: 'H',
  col: 10,
  row: 20,
  spanCol: 3,
  spanRow: 3,
  level: 9,
  stage: 9,
  maxStage: 10,
  districtId: 'd1',
} as CityBuilding;

describe("a flag's masks (#2034)", () => {
  it('names the tint mask beside its picture', () => {
    expect(tintMaskPath('flags/district.png')).toBe('flags/district_t.png');
  });

  it('draws a flag with a tint mask as drawn, and over it its cloth alone in the district colour', () => {
    const files = index({ [HOUSE]: picture({ flagAnchor: { x: 200, y: 140 } }), 'flags/district.png': FLAG, 'flags/district_t.png': MASK });
    const layers = resolveBuildingArt(PACK, files, house, null, { districtColor: '#AA3355' })!.layers;
    expect(layers.map(l => [l.path, l.tint, l.tintMask])).toEqual([
      [HOUSE, undefined, undefined],
      ['flags/district.png', undefined, undefined],
      ['flags/district.png', '#AA3355', 'flags/district_t.png'],
    ]);
    /* Both flag layers stand on the same pole foot. */
    expect(layers[2]!.offset).toEqual(layers[1]!.offset);
    expect(layers[2]!.anchor).toEqual({ x: 80, y: 276 });
  });

  it('tints a flag without a tint mask whole, as before, and leaves out a tint mask of another size', () => {
    const plain = index({ [HOUSE]: picture({ flagAnchor: { x: 200, y: 140 } }), 'flags/district.png': FLAG });
    expect(resolveBuildingArt(PACK, plain, house, null, { districtColor: '#AA3355' })!.layers.map(l => [l.path, l.tint, l.tintMask])).toEqual([
      [HOUSE, undefined, undefined],
      ['flags/district.png', '#AA3355', undefined],
    ]);
    const odd = index({ ...plain.files, 'flags/district_t.png': { w: FW, h: FH - 1 } });
    expect(resolveBuildingArt(PACK, odd, house, null, { districtColor: '#AA3355' })!.layers.map(l => l.tintMask)).toEqual([undefined, undefined]);
  });

  it('sways both flag layers alike by the cloth mask, so the tinted cloth stays on the drawn one', () => {
    const files = index({
      [HOUSE]: picture({ flagAnchor: { x: 200, y: 140 } }),
      'flags/district.png': FLAG,
      'flags/district_t.png': MASK,
      'flags/district_w.png': MASK,
    });
    const flags = resolveBuildingArt(PACK, files, house, null, { districtColor: '#AA3355' })!.layers.slice(1);
    expect(flags.map(l => l.sway)).toEqual([
      { mask: 'flags/district_w.png', amplitude: 3 },
      { mask: 'flags/district_w.png', amplitude: 3 },
    ]);
    /* Without its cloth mask a flag stands still. */
    const still = index({ ...files.files });
    delete (still.files as Record<string, ArtIndexEntry>)['flags/district_w.png'];
    expect(resolveBuildingArt(PACK, still, house, null, { districtColor: '#AA3355' })!.layers.map(l => l.sway)).toEqual([undefined, undefined, undefined]);
  });

  it("takes a flag's masks as part of the flag in the art check, and rejects a mask of another size", () => {
    const files = index({
      'flags/district.png': FLAG,
      'flags/district_t.png': MASK,
      'flags/district_w.png': MASK,
      'flags/department.png': FLAG,
      'flags/department_t.png': { w: FW - 2, h: FH },
    });
    const report = validateArtIndex(PACK, files);
    expect(report.warnings.filter(w => w.includes('flags/'))).toEqual([]);
    expect(report.errors).toEqual(['flags/department_t.png: a flag mask must be the same size as flags/department.png (160 x 288)']);
    const drawn = drawnArtPaths(PACK, files);
    for (const p of ['flags/district_t.png', 'flags/district_w.png', 'flags/department_t.png', 'flags/department_w.png']) expect(drawn.has(p), p).toBe(true);
  });
});

describe('a picture kept by its tint mask', () => {
  it('keeps each pixel by the mask and premultiplies it for upload', () => {
    /* Two pixels: an opaque red one under a full mask, an opaque grey one under a half mask, and one transparent. */
    const rgba = new Uint8ClampedArray([255, 0, 0, 255, 200, 200, 200, 255, 90, 90, 90, 0]);
    const mask = new Uint8ClampedArray([255, 128, 255]);
    expect(Array.from(maskedPremultiplied(rgba, mask))).toEqual([255, 0, 0, 255, 100, 100, 100, 128, 0, 0, 0, 0]);
  });
});

const AT = 'flags/';
const RUNTIME_INDEX: ArtIndex = {
  contract: ART_CONTRACT_VERSION,
  pack: 'stub-diamond',
  files: { [`${AT}district.png`]: FLAG, [`${AT}district_t.png`]: MASK, [`${AT}department.png`]: FLAG, [`${AT}department_t.png`]: MASK },
};
const runtimePack: WorldPackManifest = { ...PACK, id: 'stub-diamond' };
const files = new WorldArtFiles({ packId: 'stub-diamond', baseUrl: '/art/', store: null, fetch: async () => new Response(JSON.stringify(RUNTIME_INDEX)) });
const pixelsOf = (w: number, h: number): Uint8ClampedArray => new Uint8ClampedArray(w * h * 4).fill(255);
const settle = () => new Promise(resolve => setTimeout(resolve, 0));

describe("a flag's tint mask in the art runtime", () => {
  it('makes the cloth-only texture once both pictures are read, null until then', async () => {
    const reads: string[] = [];
    const grey: GreyReader = async url => {
      reads.push(url);
      return { data: new Uint8ClampedArray(FW * FH).fill(255), w: FW, h: FH };
    };
    const pixels: PixelReader = async url => {
      reads.push(url);
      return { data: pixelsOf(FW, FH), w: FW, h: FH };
    };
    const lib = await WorldArtLibrary.load(runtimePack, files, grey, pixels);
    let changes = 0;
    lib.onChange(() => (changes += 1));
    expect(lib.maskedTexture(`${AT}district.png`, `${AT}district_t.png`)).toBeNull();
    expect(lib.maskedTexture(`${AT}district.png`, `${AT}district_t.png`)).toBeNull();
    await settle();
    const tex = lib.maskedTexture(`${AT}district.png`, `${AT}district_t.png`)!;
    expect(tex).toBeInstanceOf(Texture);
    expect([tex.width, tex.height]).toEqual([FW, FH]);
    expect(reads.sort()).toEqual(['/art/flags/district.png', '/art/flags/district_t.png']);
    expect(changes).toBe(1);
    /* A frame of the masked picture comes from the masked texture. */
    expect(lib.frame(`${AT}district.png`, { x: 0, y: 0, w: FW, h: FH }, `${AT}district_t.png`)?.source).toBe(tex.source);
    /* A mask the index does not list draws nothing. */
    expect(lib.maskedTexture(`${AT}district.png`, `${AT}missing_t.png`)).toBeNull();
    lib.destroy();
  });

  it('draws nothing tinted when the mask does not fit the picture or cannot be read', async () => {
    const small: GreyReader = async () => ({ data: new Uint8ClampedArray(4), w: 2, h: 2 });
    const pixels: PixelReader = async () => ({ data: pixelsOf(FW, FH), w: FW, h: FH });
    const lib = await WorldArtLibrary.load(runtimePack, files, small, pixels);
    lib.maskedTexture(`${AT}department.png`, `${AT}department_t.png`);
    await settle();
    expect(lib.maskedTexture(`${AT}department.png`, `${AT}department_t.png`)).toBeNull();
    const broken = await WorldArtLibrary.load(runtimePack, files, () => Promise.reject(new Error('404')), pixels);
    broken.maskedTexture(`${AT}department.png`, `${AT}department_t.png`);
    await settle();
    expect(broken.maskedTexture(`${AT}department.png`, `${AT}department_t.png`)).toBeNull();
  });

  it('sways a tinted cloth layer as a mesh of the cloth-only texture in its tint', async () => {
    const lib = await WorldArtLibrary.load(runtimePack, files);
    const cloth = Texture.WHITE;
    const library = Object.assign(Object.create(lib) as WorldArtLibrary, {
      clothWeights: () => new Float32Array(12 * 9).fill(1),
      maskedTexture: (path: string, mask: string) => (path === `${AT}district.png` && mask === `${AT}district_t.png` ? cloth : null),
      texture: () => Texture.EMPTY,
    });
    const swaying: ClothLayer[] = [];
    const ctx: CityArtContext = { library, pool: new DisplayRunPool(new Container()), variants: new Map(), swaying };
    const layer: BuildingArtLayer = {
      path: `${AT}district.png`,
      frame: { x: 0, y: 0, w: FW, h: FH },
      anchor: { x: 80, y: 276 },
      offset: { x: 0, y: 0 },
      tint: '#336699',
      tintMask: `${AT}district_t.png`,
      sway: { mask: `${AT}district_w.png`, amplitude: 3 },
    };
    expect(placeCloth(ctx, layer, { x: 0, y: 0 }, 1, 'h1')).toBe(true);
    const mesh = swaying[0]!.mesh;
    expect(mesh).toBeInstanceOf(MeshSimple);
    expect(mesh.texture).toBe(cloth);
    expect(mesh.tint).toBe(0x336699);
    /* The untinted flag under it: the whole picture, no tint. */
    expect(placeCloth(ctx, { ...layer, tint: undefined, tintMask: undefined }, { x: 0, y: 0 }, 1, 'h1')).toBe(true);
    expect(swaying[1]!.mesh.texture).toBe(Texture.EMPTY);
    expect(swaying[1]!.mesh.tint).toBe(0xffffff);
  });
});
