import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import sharp from 'sharp';
import { afterEach, describe, expect, it } from 'vitest';
import { buildArtIndexFromFolder, checkDistArt, contentHash, readWebpSize } from '../scripts/world-art-index';
import { boxLevel, buildArtLevels, main as levelsMain } from '../scripts/world-art-levels';
import { ART_INDEX_FILE, artDrawScale } from '../src/world/art';
import { computeEffectiveZoomBounds } from '../src/world/camera';
import { artFileAt, artFilesOf, artLevelPath, divForScale, indexedFiles, levelDivsFor } from '../src/world/art-levels';
import { EGYPT_WORLD_PACK } from '../src/world-packs/egypt/pack';

/* #2455: the levels of a world picture, smaller lossless WebP copies the intake build makes, listed in art-index.json
   with their own size and hash, and the level the engine draws at a given scale. */

const dirs: string[] = [];
function temp(): string {
  const dir = mkdtempSync(join(tmpdir(), 'world-art-levels-'));
  dirs.push(dir);
  return dir;
}
afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

function put(root: string, rel: string, data: Buffer): void {
  mkdirSync(join(root, rel, '..'), { recursive: true });
  writeFileSync(join(root, rel), data);
}

const picture = (w: number, h: number) => sharp({ create: { width: w, height: h, channels: 4, background: { r: 200, g: 120, b: 40, alpha: 0.5 } } });
const png = (w: number, h: number) => picture(w, h).png().toBuffer();
const webp = (w: number, h: number) => picture(w, h).webp({ lossless: true }).toBuffer();

describe('levels of a world picture (#2455)', () => {
  it('names a level by its picture, its part and the hash of the picture it was made from', () => {
    expect(artLevelPath('buildings/altar/complete.png', 2, '0123456789abcdef')).toBe('buildings/altar/complete.l2.0123456789abcdef.webp');
  });

  it('makes a level only where it parts the picture evenly and keeps 32 pixels a side', () => {
    expect(levelDivsFor(1200, 1440)).toEqual([1, 2, 4]);
    expect(levelDivsFor(1202, 1440)).toEqual([1, 2]);
    expect(levelDivsFor(1201, 1440)).toEqual([1]);
    expect(levelDivsFor(96, 64)).toEqual([1, 2]);
    expect(levelDivsFor(24, 24)).toEqual([1]);
  });

  it('draws the coarsest level that still has a pixel for every screen pixel, never one drawn larger than its pixels', () => {
    /* Buildings are painted at 240 pixels a tile and drawn at 120 a tile at 100 %: half a pixel per picture pixel. */
    expect(divForScale(0.5)).toBe(2);
    expect(divForScale(0.25)).toBe(4);
    expect(divForScale(0.26)).toBe(2);
    expect(divForScale(0.51)).toBe(1);
    expect(divForScale(1)).toBe(1);
    expect(divForScale(2)).toBe(1);
    /* Past one screen pixel per picture pixel there is nothing finer than the picture itself. */
    for (let scale = 0.05; scale <= 3; scale += 0.005) {
      const div = divForScale(scale);
      expect(scale * div, `scale ${scale}`).toBeLessThanOrEqual(Math.max(1 + 1e-6, scale));
      if (div < 4) expect(scale * div * 2, `scale ${scale}`).toBeGreaterThan(1);
    }
  });

  it('draws the pictures themselves at 200 % and at the largest zoom on every screen, and 1/2 at 100 % on a desktop', () => {
    for (const dpr of [1, 1.25, 1.5, 2, 3]) {
      const { maxZoom } = computeEffectiveZoomBounds(EGYPT_WORLD_PACK, dpr);
      for (const zoom of [Math.min(2, maxZoom), maxZoom]) expect(divForScale(artDrawScale(EGYPT_WORLD_PACK, zoom, dpr)), `dpr ${dpr} zoom ${zoom}`).toBe(1);
    }
    expect(divForScale(artDrawScale(EGYPT_WORLD_PACK, 1, 1))).toBe(2);
    expect(divForScale(artDrawScale(EGYPT_WORLD_PACK, 0.5, 1))).toBe(4);
    /* The lowest frame quality renders half the pixels: the level follows the pixels drawn. */
    expect(divForScale(artDrawScale(EGYPT_WORLD_PACK, 2, 1, 0.5))).toBe(2);
  });

  it('reads a level where the index lists one, else the picture itself', () => {
    const entry = { w: 8, h: 8, levels: [{ div: 2 as const, path: 'a.l2.x.webp', w: 4, h: 4, bytes: 10, hash: 'h2' }] };
    expect(artFileAt('a.png', entry, 2)).toEqual({ file: 'a.l2.x.webp', div: 2 });
    /* 4 does not part this picture: the nearest finer level. */
    expect(artFileAt('a.png', entry, 4)).toEqual({ file: 'a.l2.x.webp', div: 2 });
    expect(artFileAt('a.png', entry, 1)).toEqual({ file: 'a.png', div: 1 });
    expect(artFileAt('a.png', undefined, 2)).toEqual({ file: 'a.png', div: 1 });
    const all = { ...entry, levels: [...entry.levels, { div: 1 as const, path: 'a.l1.x.webp', w: 8, h: 8, bytes: 30, hash: 'h0' }] };
    expect(artFileAt('a.png', all, 1)).toEqual({ file: 'a.l1.x.webp', div: 1 });
    expect(artFilesOf('a.png', all).map(f => f.file)).toEqual(['a.l1.x.webp', 'a.png', 'a.l2.x.webp']);
    expect([...indexedFiles({ 'a.png': { ...entry, bytes: 50, hash: 'h1' } })]).toEqual([
      ['a.png', { bytes: 50, hash: 'h1' }],
      ['a.l2.x.webp', { bytes: 10, hash: 'h2' }],
    ]);
  });

  it('reads the size of a lossless WebP from its header, and refuses other files', async () => {
    expect(readWebpSize(await webp(300, 64))).toEqual({ w: 300, h: 64 });
    expect(readWebpSize(await picture(300, 64).webp({ lossless: true }).withMetadata().toBuffer())).toEqual({ w: 300, h: 64 });
    expect(readWebpSize(await picture(300, 64).webp({ quality: 80 }).toBuffer())).toEqual({ w: 300, h: 64 });
    expect(readWebpSize(await png(300, 64))).toBeNull();
  });

  it('lists the levels made from the picture as it is, with their own size, bytes and hash, and none of an older picture', async () => {
    const root = temp();
    const rel = 'buildings/altar/complete.png';
    const master = await png(240, 420);
    put(root, rel, master);
    const hash = contentHash(master);
    const half = await webp(120, 210);
    put(root, artLevelPath(rel, 2, hash), half);
    put(root, artLevelPath(rel, 4, 'ffffffffffffffff'), await webp(60, 105));
    /* A level of the wrong size is a broken build, never drawn. */
    put(root, artLevelPath(rel, 4, hash), await webp(61, 105));

    const entry = buildArtIndexFromFolder(root, 'egypt').files[rel];
    expect(entry?.levels).toEqual([{ div: 2, path: artLevelPath(rel, 2, hash), w: 120, h: 210, bytes: half.length, hash: contentHash(half) }]);
    expect(Object.keys(buildArtIndexFromFolder(root, 'egypt').files)).toEqual([rel]);
  });

  it('fails a built dist whose index lists a level the dist lacks or holds with other bytes', async () => {
    const dist = temp();
    const folder = join(dist, 'world-art', 'egypt');
    const rel = 'buildings/department/shrine/complete.png';
    const master = await png(736, 900);
    put(folder, rel, master);
    const passport = { groundAnchor: [368, 712], corners: { top: [368, 532], right: [728, 712], bottom: [368, 892], left: [8, 712] } };
    put(folder, rel.replace('.png', '.json'), Buffer.from(JSON.stringify(passport)));
    const half = await webp(368, 450);
    const levelPath = artLevelPath(rel, 2, contentHash(master));
    put(folder, levelPath, half);
    const index = buildArtIndexFromFolder(folder, 'egypt');
    put(folder, ART_INDEX_FILE, Buffer.from(JSON.stringify(index)));
    const lines: string[] = [];
    expect(checkDistArt({ dist, pack: 'egypt', print: l => lines.push(l) }).ok).toBe(true);

    put(folder, levelPath, await webp(368, 451));
    expect(checkDistArt({ dist, pack: 'egypt', print: l => lines.push(l) }).ok).toBe(false);
    expect(lines.at(-2)).toContain(levelPath);
    rmSync(join(folder, levelPath));
    expect(checkDistArt({ dist, pack: 'egypt', print: l => lines.push(l) }).ok).toBe(false);
    expect(lines.at(-2)).toContain(`${levelPath} is listed but not in the build`);
  });
});

describe('the art intake builds the levels of every picture the engine draws as a texture (#2455)', () => {
  /* Opaque red up to one pixel past the middle, clear (transparent black) after it: a level keeps the red, and the block
     across the edge fades out in red, never in a darker red. */
  async function twoHalves(w: number, h: number): Promise<Buffer> {
    const raw = Buffer.alloc(w * h * 4);
    for (let y = 0; y < h; y++) for (let x = 0; x <= w / 2; x++) raw.set([220, 30, 20, 255], (y * w + x) * 4);
    return sharp(raw, { raw: { width: w, height: h, channels: 4 } }).png().toBuffer();
  }

  it('averages each block of the picture with the alpha premultiplied, as the GPU makes mipmaps', () => {
    /* One 2 x 2 block: opaque red, half-clear blue, two clear pixels. */
    const block = Buffer.from([255, 0, 0, 255, 0, 0, 255, 127, 9, 9, 9, 0, 0, 0, 0, 0]);
    const [r, g, b, a] = boxLevel(block, 2, 2, 2);
    expect(a).toBe(Math.round((255 + 127) / 4));
    expect([r, g, b]).toEqual([Math.round((255 * 255) / 382), 0, Math.round((255 * 127) / 382)]);
    expect([...boxLevel(Buffer.alloc(16), 2, 2, 2)]).toEqual([0, 0, 0, 0]);
  });

  it('makes 1/2 and 1/4 of a building picture, level 1 only where smaller, none for the ground the CPU bakes', async () => {
    const root = temp();
    const rel = 'buildings/department/shrine/complete.png';
    const master = await twoHalves(240, 420);
    put(root, rel, master);
    const ground = Object.values(EGYPT_WORLD_PACK.terrainArt!.ground!)[0]!;
    put(root, ground, await png(64, 64));
    const lines: string[] = [];

    const built = await buildArtLevels(root, EGYPT_WORLD_PACK, l => lines.push(l));
    const hash = contentHash(master);
    for (const div of [2, 4] as const) {
      const level = readFileSync(join(root, artLevelPath(rel, div, hash)));
      expect(readWebpSize(level)).toEqual({ w: 240 / div, h: 420 / div });
      const { data, info } = await sharp(level).raw().toBuffer({ resolveWithObject: true });
      const at = (x: number, y: number) => [...data.subarray((y * info.width + x) * 4, (y * info.width + x) * 4 + 4)];
      expect(at(2, 10)).toEqual([220, 30, 20, 255]);
      expect(at(info.width - 3, 10)[3]).toBe(0);
      /* The block across the edge holds one red column of `div`: its alpha is that share, and averaged with the alpha
         premultiplied, as the GPU makes mipmaps, its colour stays red (a straight average would give half the red). */
      expect(at(120 / div, 10)).toEqual([220, 30, 20, Math.round(255 / div)]);
    }
    const one = artLevelPath(rel, 1, hash);
    if (existsSync(join(root, one))) expect(readFileSync(join(root, one)).length).toBeLessThan(master.length);
    expect(readdirSync(join(root, ground, '..')).filter(f => f.endsWith('.webp'))).toEqual([]);
    expect(built.failed).toEqual([]);
    expect(built.made).toBe(existsSync(join(root, one)) ? 3 : 2);

    /* Again: nothing to make. */
    expect(await buildArtLevels(root, EGYPT_WORLD_PACK, () => undefined)).toMatchObject({ made: 0, kept: built.made, removed: 0 });
  });

  it('makes the levels of a grey mask (a cloth or tint mask) with its grey kept', async () => {
    const root = temp();
    const rel = 'buildings/department/shrine/awning_w.png';
    const raw = Buffer.alloc(64 * 64);
    for (let y = 0; y < 64; y++) for (let x = 0; x < 64; x++) raw[y * 64 + x] = x < 32 ? 40 : 200;
    const mask = await sharp(raw, { raw: { width: 64, height: 64, channels: 1 } }).png().toBuffer();
    put(root, rel, mask);
    expect((await buildArtLevels(root, EGYPT_WORLD_PACK, () => undefined)).failed).toEqual([]);
    const level = readFileSync(join(root, artLevelPath(rel, 2, contentHash(mask))));
    const { data, info } = await sharp(level).ensureAlpha().raw().toBuffer({ resolveWithObject: true });
    expect([info.width, info.channels]).toEqual([32, 4]);
    expect([...data.subarray(0, 4)]).toEqual([40, 40, 40, 255]);
    expect([...data.subarray(31 * 4, 32 * 4)]).toEqual([200, 200, 200, 255]);
  });

  it('removes the levels of an older version of a picture and names a picture it cannot decode', async () => {
    const root = temp();
    const rel = 'buildings/department/shrine/complete.png';
    const first = await twoHalves(240, 420);
    put(root, rel, first);
    await buildArtLevels(root, EGYPT_WORLD_PACK, () => undefined);
    const second = await png(240, 420);
    put(root, rel, second);
    const again = await buildArtLevels(root, EGYPT_WORLD_PACK, () => undefined);
    const webps = readdirSync(join(root, rel, '..')).filter(f => f.endsWith('.webp'));
    expect(webps.every(f => f.includes(contentHash(second)))).toBe(true);
    expect(again.removed).toBeGreaterThanOrEqual(2);

    put(root, 'buildings/altar/complete.png', Buffer.from('not a picture'));
    const lines: string[] = [];
    const broken = await buildArtLevels(root, EGYPT_WORLD_PACK, l => lines.push(l));
    expect(broken.failed).toEqual([]);
    put(root, 'buildings/altar/complete.png', Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]), Buffer.from('IHDR'), Buffer.from([0, 0, 0, 240, 0, 0, 1, 164]), Buffer.alloc(9)]));
    const cut = await buildArtLevels(root, EGYPT_WORLD_PACK, l => lines.push(l));
    expect(cut.failed).toEqual(['buildings/altar/complete.png']);
    expect(lines.some(l => l.startsWith('NO LEVELS buildings/altar/complete.png: '))).toBe(true);
  });

  it('runs from the command line, then writes the index with the levels', async () => {
    const root = temp();
    const rel = 'buildings/department/shrine/complete.png';
    put(root, rel, await twoHalves(736, 900));
    const passport = { groundAnchor: [368, 712], corners: { top: [368, 532], right: [728, 712], bottom: [368, 892], left: [8, 712] } };
    put(root, rel.replace('.png', '.json'), Buffer.from(JSON.stringify(passport)));
    const lines: string[] = [];
    expect(await levelsMain([root, '--pack', 'egypt'], l => lines.push(l))).toBe(0);
    const index = JSON.parse(readFileSync(join(root, ART_INDEX_FILE), 'utf8'));
    expect(index.files[rel].levels.map((l: { div: number }) => l.div)).toEqual(expect.arrayContaining([2, 4]));
    expect(await levelsMain([root], l => lines.push(l))).toBe(2);
    expect(lines.at(-1)).toBe('Usage: world-art-levels.ts <art folder> --pack <id>');
  });
});
