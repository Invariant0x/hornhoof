import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { main, takeSlice } from '../scripts/world-art-slice';
import { ART_INDEX_FILE } from '../src/world/art';
import { EGYPT_WORLD_PACK } from '../src/world-packs/egypt/pack';

function pngHeader(width: number, height: number): Buffer {
  const buf = Buffer.alloc(33);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(buf, 0);
  buf.writeUInt32BE(13, 8);
  buf.write('IHDR', 12, 'ascii');
  buf.writeUInt32BE(width, 16);
  buf.writeUInt32BE(height, 20);
  return buf;
}

const dirs: string[] = [];
function temp(prefix: string): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
}
afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

function put(root: string, rel: string, data: Buffer | string): void {
  const full = join(root, rel);
  mkdirSync(join(full, '..'), { recursive: true });
  writeFileSync(full, data);
}

const sha = (data: Buffer | string): string => createHash('sha256').update(data).digest('hex');
const IDLE = JSON.stringify({ frameW: 192, frameH: 256, frames: 4, fps: 4, anchor: { x: 96, y: 236 }, directions: ['SE'] });

type Row = Readonly<{ path: string; verdict: string; data: Buffer | string; listedSha?: string }>;

/* A slice as the art pipeline hands it over: its files and manifest.tsv (path, kind, source_run, verdict, sha256). */
function slice(rows: readonly Row[]): string {
  const d = temp('slice-');
  const lines = ['path\tkind\tsource_run\tverdict\tsha256'];
  for (const r of rows) {
    put(d, r.path, r.data);
    lines.push(`${r.path}\tsome-kind\tsome-run\t${r.verdict}\t${r.listedSha ?? sha(r.data)}`);
  }
  writeFileSync(join(d, 'manifest.tsv'), `${lines.join('\n')}\n`);
  return d;
}

const MASON = 'residents/people/egypt-mason/tier_1';
const BASE: readonly Row[] = [
  { path: `${MASON}/idle.png`, verdict: 'TAKE (QA/ledger.tsv) + auto PASS', data: pngHeader(768, 256) },
  { path: `${MASON}/idle.json`, verdict: 'TAKE (QA/ledger.tsv) + auto PASS', data: IDLE },
  { path: 'residents/frames/egypt-mason/walk_SE_01.png', verdict: 'TAKE (QA/ledger.tsv) + auto PASS', data: pngHeader(192, 256) },
  { path: 'plants/bush_01.png', verdict: 'TAKE', data: pngHeader(300, 260) },
  { path: 'plants/README.md', verdict: '-', data: 'notes' },
  { path: 'ground/decals/pebbles_01.png', verdict: 'TAKE', data: pngHeader(120, 60) },
  { path: 'ground/roads/brick.png', verdict: 'TAKE', data: pngHeader(512, 128) },
  { path: 'ground/edges/river_bank.png', verdict: 'TAKE', data: pngHeader(512, 256) },
  { path: 'ground/textures/plain.png', verdict: 'TAKE', data: pngHeader(1024, 1024) },
  { path: 'buildings/house/hut/v01/complete.png', verdict: 'TAKE', data: pngHeader(720, 960) },
  { path: 'interface/egypt-papyrus/button.png', verdict: 'accepted by Ivan 23.11 (default pack)', data: pngHeader(64, 64) },
  { path: 'residents/people/egypt-gate-guard/tier_1/idle.png', verdict: 'TAKE (QA/ledger.tsv) + auto PASS', data: pngHeader(768, 256) },
];

describe('A slice of the art pipeline goes into the art folder in one command (#2034)', () => {
  it('places the sheets, plants and ground at the engine’s paths, checks the result and writes the index', () => {
    const from = slice(BASE);
    const to = temp('art-');
    put(to, 'buildings/house/hut/v01/complete.png', pngHeader(720, 960));
    const before = readFileSync(join(to, 'buildings/house/hut/v01/complete.png'));
    const lines: string[] = [];
    const result = takeSlice({ slice: from, to, pack: EGYPT_WORLD_PACK, holds: [], print: l => lines.push(l) });

    expect(result.placed.sort()).toEqual(
      [
        'decals/pebbles_01.png',
        'ground/edges/river_bank.png',
        'ground/plain.png',
        'people/egypt-mason/tier_1/idle.json',
        'people/egypt-mason/tier_1/idle.png',
        'roads/brick.png',
        'veg/bush_01.png',
      ].sort(),
    );
    expect(readFileSync(join(to, 'people/egypt-mason/tier_1/idle.json'), 'utf8')).toBe(IDLE);
    /* Buildings come from the accepted deliveries, the interface has its own pack, frames are the sheets' sources. */
    expect(readFileSync(join(to, 'buildings/house/hut/v01/complete.png'))).toEqual(before);
    expect(existsSync(join(to, 'interface'))).toBe(false);
    expect(existsSync(join(to, 'frames'))).toBe(false);
    /* A look the pack draws as another (standInLooks) keeps waiting for its own new sheets. */
    expect(result.held).toEqual(['people/egypt-gate-guard/tier_1/idle.png: the pack draws egypt-gate-guard as egypt-mason (standInLooks)']);
    expect(existsSync(join(to, 'people/egypt-gate-guard'))).toBe(false);
    expect(result.indexWritten).toBe(true);
    expect(JSON.parse(readFileSync(join(to, ART_INDEX_FILE), 'utf8')).files['people/egypt-mason/tier_1/idle.png']).toBeDefined();
    /* Taken rows outside them: the frame and the building; the interface's and the notes' verdicts are not TAKE. */
    expect(lines).toContain('placed 7 files from the slice, held 1, left 2 rows outside the areas a slice brings');
  });

  it('places nothing when one file does not match its sha256 or is missing, and names each', () => {
    const rows = [...BASE, { path: 'plants/bush_02.png', verdict: 'TAKE', data: pngHeader(300, 260), listedSha: 'f'.repeat(64) }];
    const from = slice(rows);
    rmSync(join(from, 'ground/textures/plain.png'));
    const to = temp('art-');
    const lines: string[] = [];
    const result = takeSlice({ slice: from, to, pack: EGYPT_WORLD_PACK, holds: [], print: l => lines.push(l) });
    expect(result.ok).toBe(false);
    expect(result.placed).toEqual([]);
    expect(result.mismatched.sort()).toEqual(['ground/textures/plain.png', 'plants/bush_02.png']);
    expect(lines).toContain('MISMATCH plants/bush_02.png: its sha256 is not the one manifest.tsv lists');
    expect(lines).toContain('MISMATCH ground/textures/plain.png: listed in manifest.tsv, not in the slice');
    expect(existsSync(join(to, 'veg'))).toBe(false);
    expect(existsSync(join(to, ART_INDEX_FILE))).toBe(false);
  });

  it('leaves out what a --hold names, takes only rows whose verdict is TAKE, and refuses a path out of the slice', () => {
    const from = slice([
      ...BASE,
      { path: 'plants/bush_03.png', verdict: 'REJECT (arm through the shield)', data: pngHeader(300, 260) },
      { path: 'plants/../../outside.png', verdict: 'TAKE', data: pngHeader(10, 10) },
    ]);
    const to = temp('art-');
    const result = takeSlice({ slice: from, to, pack: EGYPT_WORLD_PACK, holds: ['roads/'], print: () => undefined });
    expect(result.held).toContain('roads/brick.png: held by --hold roads/');
    expect(existsSync(join(to, 'roads'))).toBe(false);
    expect(existsSync(join(to, 'veg/bush_03.png'))).toBe(false);
    expect(result.refused).toEqual(['plants/../../outside.png']);
    expect(result.ok).toBe(false);
    expect(result.placed).toEqual([]);
  });

  it('runs from the command line and tells how to call it', () => {
    const from = slice(BASE.slice(0, 2));
    const to = temp('art-');
    const lines: string[] = [];
    expect(main([from, '--to', to, '--pack', 'egypt', '--hold', 'veg/'], l => lines.push(l))).toBe(0);
    expect(existsSync(join(to, 'people/egypt-mason/tier_1/idle.png'))).toBe(true);
    expect(main([from, '--pack', 'egypt'], l => lines.push(l))).toBe(2);
    expect(lines.at(-1)).toMatch(/^Usage: world-art-slice\.ts <slice folder> --to <art folder> --pack <id>/);
    expect(main([from, '--to', to, '--pack', 'no-such-pack'], l => lines.push(l))).toBe(2);
    expect(main(['--to', to, '--pack', 'egypt', from], l => lines.push(l))).toBe(2);
    /* A slice that is not the one its manifest lists ends with exit code 1, so nobody misses it. */
    const broken = slice([{ path: 'plants/bush_01.png', verdict: 'TAKE', data: pngHeader(300, 260), listedSha: '0'.repeat(64) }]);
    expect(main([broken, '--to', to, '--pack', 'egypt'], l => lines.push(l))).toBe(1);
  });
});
