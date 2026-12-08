/* Builds the levels of every picture of a pack's art folder that the engine draws as a texture (#2455, art-levels.ts):
     npx tsx apps/web/scripts/world-art-levels.ts <art folder> --pack <id>
   then writes art-index.json, as world-art-index.ts --write does; world-art-slice.ts runs it for every slice it takes.
   Each level is a lossless WebP of the picture at 1/1, 1/2 and 1/4 of its size (only where that parts it evenly); level
   1 is kept only where it is smaller than the PNG. A smaller level is the average of each block of the picture's pixels
   with the alpha premultiplied, the way the GPU makes the mipmaps it drew the picture from at that zoom before levels,
   so a level shows the city as it was shown (a sharper filter rings at hard edges). sharp decodes and encodes. A level made before
   for these bytes is kept, and the levels of an older version of the picture are removed with it. The ground, liquid,
   street and plant files the pack names get none: the ground is baked from them on the CPU at full size. sharp is a
   development dependency of the web app for this command alone and reaches neither the browser nor the server image
   (world-art-build.test.ts). Art never goes into the repository: the art folder lives outside it. */

import { existsSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import sharp from 'sharp';
import { terrainArtPaths } from '../src/world/art';
import { artLevelPath, levelDivsFor, type ArtLevelDiv } from '../src/world/art-levels';
import type { WorldPackManifest } from '../src/world/manifest';
import { resolveWorldPack } from '../src/world-packs/registry';
import { contentHash, readPngSize, readWebpSize, runArtCheck, walkPngs } from './world-art-index';

export type LevelBuild = { made: number; kept: number; removed: number; failed: string[] };

/* sharp decodes and encodes on its own threads; a few pictures at a time keep them busy without holding every one. */
const PARALLEL = 4;

/* The level files beside a picture, of any version: <name>.l<div>.<hash>.webp. */
function levelFilesBeside(folder: string, rel: string): string[] {
  const dir = join(folder, dirname(rel));
  const stem = basename(rel).replace(/\.png$/i, '');
  const pattern = new RegExp(`^${stem.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\.l[124]\\.[0-9a-f]{16}\\.webp$`);
  return readdirSync(dir).filter(name => pattern.test(name)).map(name => join(dirname(rel), name).split('\\').join('/'));
}

/* The picture's RGBA pixels at 1/div: each div x div block averaged with the alpha premultiplied, then straight again. */
export function boxLevel(rgba: Buffer, w: number, h: number, div: number): Buffer {
  const W = w / div;
  const H = h / div;
  const out = Buffer.alloc(W * H * 4);
  const n = div * div;
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (let dy = 0; dy < div; dy++) {
        for (let dx = 0; dx < div; dx++) {
          const i = ((y * div + dy) * w + x * div + dx) * 4;
          const alpha = rgba[i + 3]!;
          r += rgba[i]! * alpha;
          g += rgba[i + 1]! * alpha;
          b += rgba[i + 2]! * alpha;
          a += alpha;
        }
      }
      if (a > 0) out.set([Math.round(r / a), Math.round(g / a), Math.round(b / a), Math.round(a / n)], (y * W + x) * 4);
    }
  }
  return out;
}

async function encodeLevel(data: Buffer, w: number, h: number, div: ArtLevelDiv): Promise<Buffer> {
  if (div === 1) return sharp(data).webp({ lossless: true, effort: 4 }).toBuffer();
  const { data: rgba, info } = await sharp(data).toColourspace('srgb').ensureAlpha().raw().toBuffer({ resolveWithObject: true });
  if (info.channels !== 4) throw new Error(`decoded to ${info.channels} channels, not RGBA`);
  return sharp(boxLevel(rgba, w, h, div), { raw: { width: w / div, height: h / div, channels: 4 } })
    .webp({ lossless: true, effort: 4 })
    .toBuffer();
}

/* Whether a level made before is the one these bytes give: there, and at its size. */
function levelReady(full: string, w: number, h: number, div: ArtLevelDiv): boolean {
  if (!existsSync(full)) return false;
  const size = readWebpSize(readFileSync(full));
  return size?.w === w / div && size.h === h / div;
}

async function buildPictureLevels(folder: string, rel: string, out: LevelBuild): Promise<void> {
  const data = readFileSync(join(folder, rel));
  const size = readPngSize(data);
  if (!size) return;
  const hash = contentHash(data);
  const wanted = new Set<string>();
  for (const div of levelDivsFor(size.w, size.h)) {
    const path = artLevelPath(rel, div, hash);
    wanted.add(path);
    if (levelReady(join(folder, path), size.w, size.h, div)) {
      out.kept++;
      continue;
    }
    const level = await encodeLevel(data, size.w, size.h, div);
    /* Level 1 is the same pixels: worth it only where it is smaller on the wire. */
    if (div === 1 && level.length >= data.length) {
      wanted.delete(path);
      continue;
    }
    writeFileSync(join(folder, path), level);
    out.made++;
  }
  for (const old of levelFilesBeside(folder, rel).filter(p => !wanted.has(p))) {
    rmSync(join(folder, old));
    out.removed++;
  }
}

/* Makes the missing levels of every picture of the folder the engine draws as a texture; a picture that cannot be
   decoded is named and keeps none, so the engine draws it from the picture itself. */
export async function buildArtLevels(folder: string, pack: WorldPackManifest, print: (line: string) => void): Promise<LevelBuild> {
  const terrain = terrainArtPaths(pack);
  const pictures = walkPngs(folder).filter(rel => !terrain.has(rel));
  const out: LevelBuild = { made: 0, kept: 0, removed: 0, failed: [] };
  const queue = [...pictures];
  const worker = async () => {
    for (let rel = queue.shift(); rel !== undefined; rel = queue.shift()) {
      try {
        await buildPictureLevels(folder, rel, out);
      } catch (err) {
        out.failed.push(rel);
        print(`NO LEVELS ${rel}: ${(err as Error).message}`);
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(PARALLEL, queue.length) }, worker));
  print(`levels of ${pictures.length} pictures: made ${out.made}, kept ${out.kept}, removed ${out.removed} of older versions, ${out.failed.length} pictures without levels`);
  return out;
}

const USAGE = 'Usage: world-art-levels.ts <art folder> --pack <id>';

export async function main(argv: readonly string[], print: (line: string) => void = l => console.log(l)): Promise<number> {
  const packId = argv[argv.indexOf('--pack') + 1];
  const pack = argv.includes('--pack') && packId ? resolveWorldPack(packId) : null;
  const folder = argv.find((a, i) => !a.startsWith('--') && argv[i - 1] !== '--pack');
  if (!pack?.art || !folder) {
    print(USAGE);
    return 2;
  }
  await buildArtLevels(folder, pack, print);
  return runArtCheck({ folder, pack: pack.id, write: true, list: false, print }).ok ? 0 : 1;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  void main(process.argv.slice(2)).then(code => {
    process.exitCode = code;
  });
}
