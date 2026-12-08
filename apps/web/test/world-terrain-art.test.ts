import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { drawnArtPaths, packTillsPlots, type ArtIndex } from '../src/world/art';
import type { WorldPackManifest } from '../src/world/manifest';
import { decodeTerrainArt, type ArtPixels } from '../src/world/terrain-art';
import { EGYPT_WORLD_PACK } from '../src/world-packs/egypt/pack';

/* #2455 (win 7 of #2079): the ground art of a pack is read and decoded once per file, however many slots name it,
   and the ditch water (liquid.surface) is loaded only by a pack that tills plots, the only place it is drawn. */

const SIDE = 4;
const decoded: string[] = [];

beforeEach(() => {
  decoded.length = 0;
  vi.stubGlobal('createImageBitmap', async (blob: Blob) => {
    decoded.push(await blob.text());
    return { width: SIDE, height: SIDE, close() {} };
  });
  const getContext = function getContext(this: HTMLCanvasElement) {
    const canvas = this;
    return {
      drawImage() {},
      getImageData: () => ({ data: new Uint8ClampedArray(canvas.width * canvas.height * 4) }),
    };
  };
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(getContext as unknown as HTMLCanvasElement['getContext']);
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/* A reader that hands each path its own small file and counts how often each is read. */
function countingReader() {
  const reads = new Map<string, number>();
  const read = async (path: string) => {
    reads.set(path, (reads.get(path) ?? 0) + 1);
    return new Blob([path.endsWith('.json') ? '{}' : path]);
  };
  return { read, reads };
}

const SURFACE = EGYPT_WORLD_PACK.terrainArt!.liquid!.surface!;

/* Egypt as if one of its materials tilled plots. */
function tillingPack(): WorldPackManifest {
  const [first, ...rest] = EGYPT_WORLD_PACK.materials!;
  return { ...EGYPT_WORLD_PACK, materials: [{ ...first!, plots: { sizeU: 2, sizeV: 2, ridgeColor: '#5a4630' } }, ...rest] };
}

describe('ground art of a pack, loaded for the chunk baker and the plant layer', () => {
  it('reads and decodes every file once, also the files that several slots name', async () => {
    const t = EGYPT_WORLD_PACK.terrainArt!;
    const ground = Object.values(t.ground ?? {});
    expect(new Set(ground).size, 'Egypt names some ground files twice').toBeLessThan(ground.length);

    const { read, reads } = countingReader();
    await decodeTerrainArt(EGYPT_WORLD_PACK, read);

    expect([...reads.values()].every(n => n === 1), `read more than once: ${[...reads].filter(([, n]) => n > 1).map(([p]) => p).join(', ')}`).toBe(true);
    expect(decoded.length).toBe(new Set(decoded).size);
    for (const file of ground) expect(reads.get(file)).toBe(1);
  });

  it('gives the slots that name one file the same pixels', async () => {
    const t = EGYPT_WORLD_PACK.terrainArt!;
    const [[a, file], [b]] = Object.entries(t.ground ?? {})
      .map(([id, f]) => [id, f] as const)
      .filter(([, f], _, all) => all.filter(([, g]) => g === f).length > 1);
    const { read } = countingReader();
    const art = await decodeTerrainArt(EGYPT_WORLD_PACK, read);
    expect(file).toBeTruthy();
    const pa: ArtPixels | undefined = art?.ground.get(a!);
    expect(pa).toBeDefined();
    expect(art?.ground.get(b!)).toBe(pa);
  });

  it('leaves the ditch water out of a pack that tills no plots, where it is never drawn', async () => {
    expect(packTillsPlots(EGYPT_WORLD_PACK)).toBe(false);
    const { read, reads } = countingReader();
    const art = await decodeTerrainArt(EGYPT_WORLD_PACK, read);
    expect(reads.has(SURFACE)).toBe(false);
    expect(art?.liquid?.surface ?? null).toBeNull();
    const index: ArtIndex = { contract: 2, pack: 'egypt', files: {} };
    expect(drawnArtPaths(EGYPT_WORLD_PACK, index).has(SURFACE)).toBe(false);
  });

  it('reads nothing and gives no art for a pack that paints no ground and no plants', async () => {
    const { read, reads } = countingReader();
    const bare: WorldPackManifest = { ...EGYPT_WORLD_PACK, terrainArt: undefined, plants: [] };
    expect(await decodeTerrainArt(bare, read)).toBeNull();
    expect(reads.size).toBe(0);
  });

  it('gives the plants of a pack that paints plants and no ground, at the default 256 texels a tile', async () => {
    const { read } = countingReader();
    const art = await decodeTerrainArt({ ...EGYPT_WORLD_PACK, terrainArt: undefined }, read);
    expect(art?.ground.size).toBe(0);
    expect(art?.plants.size).toBeGreaterThan(0);
    expect(art?.texelsPerTile).toBe(256);
    expect(art?.liquid).toBeNull();
  });

  it('loads and downloads the ditch water for a pack that tills plots', async () => {
    const pack = tillingPack();
    expect(packTillsPlots(pack)).toBe(true);
    const { read, reads } = countingReader();
    await decodeTerrainArt(pack, read);
    expect(reads.get(SURFACE)).toBe(1);
    const index: ArtIndex = { contract: 2, pack: 'egypt', files: {} };
    expect(drawnArtPaths(pack, index).has(SURFACE)).toBe(true);
  });
});
