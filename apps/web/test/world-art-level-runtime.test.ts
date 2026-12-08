import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ART_CONTRACT_VERSION, type ArtIndex } from '../src/world/art';
import { WorldArtFiles } from '../src/world/art-files';
import { artTextureBudget, deviceTextureBudget, WorldArtLibrary, type GreyPicture } from '../src/world/art-runtime';
import { EGYPT_WORLD_PACK } from '../src/world-packs/egypt/pack';

/* #2455: the engine draws each picture from the level its zoom needs (art-levels.ts): a level keeps the picture's own
   size, a zoom never leaves a hole while the next level loads, and the textures no sprite holds are let go once the
   pictures hold more than the device's budget. */

const PACK = { ...EGYPT_WORLD_PACK, art: { ...EGYPT_WORLD_PACK.art!, baseUrl: '/art/' } };
const SHRINE = 'buildings/department/shrine/complete.png';
const HALF = 'buildings/department/shrine/complete.l2.h.webp';
const QUARTER = 'buildings/department/shrine/complete.l4.h.webp';
const W = 736;
const H = 900;

const INDEX: ArtIndex = {
  contract: ART_CONTRACT_VERSION,
  pack: 'egypt',
  files: {
    [SHRINE]: {
      w: W,
      h: H,
      bytes: 100,
      hash: 'full',
      passport: { groundAnchor: { x: 368, y: 712 }, corners: { top: { x: 368, y: 532 }, right: { x: 728, y: 712 }, bottom: { x: 368, y: 892 }, left: { x: 8, y: 712 } } },
      levels: [
        { div: 2, path: HALF, w: W / 2, h: H / 2, bytes: 30, hash: 'half' },
        { div: 4, path: QUARTER, w: W / 4, h: H / 4, bytes: 10, hash: 'quarter' },
      ],
    },
  },
};

const SIZES: Record<string, readonly [number, number]> = { [SHRINE]: [W, H], [HALF]: [W / 2, H / 2], [QUARTER]: [W / 4, H / 4] };

/* An art folder whose files tell their own size, the bitmaps decoded from them, and every file read. */
function folder(failing: readonly string[] = []) {
  const reads: string[] = [];
  const files = new WorldArtFiles({
    packId: 'egypt',
    baseUrl: '/art/',
    store: null,
    fetch: async url => {
      const path = url.slice('/art/'.length);
      if (path === 'art-index.json') return new Response(JSON.stringify(INDEX));
      reads.push(path);
      return SIZES[path] && !failing.includes(path) ? new Response(SIZES[path].join('x')) : new Response('missing', { status: 404 });
    },
  });
  return { files, reads };
}

beforeEach(() => {
  vi.stubGlobal('createImageBitmap', async (blob: Blob) => {
    const [width, height] = (await blob.text()).split('x').map(Number);
    return { width, height, close() {} };
  });
});
afterEach(() => vi.unstubAllGlobals());

async function loaded<T>(get: () => T | null): Promise<T> {
  return vi.waitFor(() => {
    const got = get();
    if (!got) throw new Error('not yet');
    return got;
  });
}

describe('the engine draws a picture from the level its zoom needs (#2455)', () => {
  it('reads the level of the scale and keeps the picture’s own size, so frames and anchors stay in its pixels', async () => {
    const { files, reads } = folder();
    const lib = await WorldArtLibrary.load(PACK, files);
    lib.setScale(0.5);
    expect(lib.texture(SHRINE)).toBeNull();
    const tex = await loaded(() => lib.texture(SHRINE));
    expect(reads).toEqual([HALF]);
    expect([tex.source.pixelWidth, tex.source.pixelHeight]).toEqual([W / 2, H / 2]);
    expect([tex.width, tex.height]).toEqual([W, H]);
    const frame = lib.frame(SHRINE, { x: 368, y: 0, w: 368, h: 450 })!;
    expect([frame.frame.x, frame.frame.width, frame.width]).toEqual([368, 368, 368]);
    expect(lib.stats.levelDiv).toBe(2);
  });

  it('draws the picture itself with no scale told, as before levels', async () => {
    const { files, reads } = folder();
    const lib = await WorldArtLibrary.load(PACK, files);
    const tex = await loaded(() => lib.texture(SHRINE));
    expect(reads).toEqual([SHRINE]);
    expect(tex.source.pixelWidth).toBe(W);
  });

  it('on a zoom in keeps drawing the coarser level until the finer one is in, and redraws when it comes', async () => {
    const { files, reads } = folder();
    const lib = await WorldArtLibrary.load(PACK, files);
    const redraws = vi.fn();
    lib.onChange(redraws);
    lib.setScale(0.25);
    const quarter = await loaded(() => lib.texture(SHRINE));
    expect(quarter.source.pixelWidth).toBe(W / 4);
    redraws.mockClear();

    lib.setScale(1);
    expect(redraws).toHaveBeenCalledTimes(1);
    expect(lib.texture(SHRINE)).toBe(quarter);
    const full = await loaded(() => {
      const t = lib.texture(SHRINE);
      return t && t !== quarter ? t : null;
    });
    expect(full.source.pixelWidth).toBe(W);
    expect(reads).toEqual([QUARTER, SHRINE]);
    expect(redraws).toHaveBeenCalledTimes(2);
  });

  it('draws the picture itself where its level fails to load', async () => {
    const { files, reads } = folder([HALF]);
    const lib = await WorldArtLibrary.load(PACK, files);
    lib.setScale(0.5);
    lib.texture(SHRINE);
    await vi.waitFor(() => expect(reads).toContain(HALF));
    const tex = await loaded(() => lib.texture(SHRINE));
    expect(tex.source.pixelWidth).toBe(W);
  });

  it('lets go of the textures no city pass took lately once over the budget, never one a sprite may hold', async () => {
    const { files } = folder();
    /* Room for the 1/4 level, not for the picture itself as well. */
    const budget = Math.round((W / 4) * (H / 4) * 4 * (4 / 3)) + 1000;
    const lib = await WorldArtLibrary.load(PACK, files, undefined, undefined, budget);
    lib.setScale(0.25);
    const quarter = await loaded(() => lib.texture(SHRINE));
    const quarterFrame = lib.frame(SHRINE, { x: 0, y: 0, w: 100, h: 100 })!;
    lib.setScale(1);
    lib.texture(SHRINE);
    const full = await loaded(() => {
      const t = lib.texture(SHRINE);
      return t && t !== quarter ? t : null;
    });
    expect(lib.stats.textureBytes).toBeGreaterThan(budget);

    /* The pass that drew the 1/4 level as a stand-in may still hold it on a sprite. */
    lib.cityDrawn();
    expect(quarter.destroyed).toBe(false);
    /* A pass that took only the full picture: the 1/4 level is on no sprite now. */
    lib.texture(SHRINE);
    lib.cityDrawn();
    lib.texture(SHRINE);
    lib.cityDrawn();
    expect(quarter.destroyed).toBe(true);
    expect(quarterFrame.destroyed).toBe(true);
    expect(full.destroyed).toBe(false);
    expect(lib.stats.textureBytes).toBe(Math.round(W * H * 4 * (4 / 3)));
  });

  it('reads a masked picture and its mask at the same level, at the picture’s own size', async () => {
    const MASK = 'buildings/department/shrine/complete_t.png';
    const index: ArtIndex = {
      ...INDEX,
      files: { ...INDEX.files, [MASK]: { w: W, h: H, bytes: 5, hash: 'mask', levels: [{ div: 2, path: 'm.l2.webp', w: W / 2, h: H / 2, bytes: 2, hash: 'm2' }] } },
    };
    const files = new WorldArtFiles({ packId: 'egypt', baseUrl: '/art/', store: null, fetch: async () => new Response(JSON.stringify(index)) });
    const urls: string[] = [];
    const picture = async (url: string): Promise<GreyPicture> => {
      urls.push(url);
      const w = url.includes('.l2.') ? W / 2 : W;
      const h = url.includes('.l2.') ? H / 2 : H;
      return { data: new Uint8ClampedArray(w * h * (url.endsWith('.png') && url.includes('_t') ? 1 : 4)), w, h };
    };
    const lib = await WorldArtLibrary.load(PACK, files, picture, picture);
    lib.setScale(0.5);
    lib.maskedTexture(SHRINE, MASK);
    const tex = await loaded(() => lib.maskedTexture(SHRINE, MASK));
    expect(urls.sort()).toEqual([`/art/${HALF}`, '/art/m.l2.webp']);
    expect([tex.source.pixelWidth, tex.width]).toEqual([W / 2, W]);
  });

  it('reads the device class from the browser window, and takes a desktop without one', () => {
    const MB = 1024 * 1024;
    const win = (coarse: boolean | null, w: number, h: number, memory?: number) => ({
      ...(coarse === null ? {} : { matchMedia: () => ({ matches: coarse }) }),
      screen: { width: w, height: h },
      navigator: memory === undefined ? {} : { deviceMemory: memory },
    });
    expect(deviceTextureBudget(win(false, 1920, 1080))).toBe(384 * MB);
    expect(deviceTextureBudget(win(true, 1920, 1080))).toBe(160 * MB);
    expect(deviceTextureBudget(win(false, 360, 800))).toBe(160 * MB);
    expect(deviceTextureBudget(win(null, 1920, 1080, 2))).toBe(160 * MB);
    expect(deviceTextureBudget(null)).toBe(384 * MB);
  });

  it('gives a phone, a touch screen or a small memory less room for pictures than a desktop', () => {
    const MB = 1024 * 1024;
    expect(artTextureBudget({ coarsePointer: false, shortSide: 1080 })).toBe(384 * MB);
    expect(artTextureBudget({ coarsePointer: true, shortSide: 1080 })).toBe(160 * MB);
    expect(artTextureBudget({ coarsePointer: false, shortSide: 360 })).toBe(160 * MB);
    expect(artTextureBudget({ coarsePointer: false, shortSide: 1080, memoryGb: 4 })).toBe(160 * MB);
    expect(artTextureBudget({ coarsePointer: false, shortSide: 1080, memoryGb: 8 })).toBe(384 * MB);
  });
});
