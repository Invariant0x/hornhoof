/* Takes a slice of the art pipeline into a pack's art folder in one command (#2034):
     npx tsx apps/web/scripts/world-art-slice.ts <slice folder> --to <art folder> --pack <id> [--hold <path prefix>]...
   A slice is a folder with manifest.tsv, tab separated: path, kind, source_run, verdict, sha256. Of its rows the command
   takes those whose verdict starts with TAKE, from the areas a slice brings: the people sheets (residents/people), the
   plants and the ground. Buildings come from the pack's accepted deliveries and stay as they are; the interface has its
   own pack; frames are only the sources of the sheets. Every file taken is checked against its sha256 first: a file that
   differs or is missing, or a path that leaves the slice, and nothing is placed. A look the pack draws as another
   (people.standInLooks) keeps waiting for its own new sheets, and each --hold leaves out the art paths it starts with.
   The files placed replace those of the slice before under the same names. Then the levels of the folder's pictures are
   built (world-art-levels.ts, #2455), the art check runs and art-index.json is written with them, as world-art-index.ts
   --write does. Art never goes into the repository: the art folder lives outside it (ARTIST_CONTRACT.md, section 1). */

import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import type { WorldPackManifest } from '../src/world/manifest';
import { resolveWorldPack } from '../src/world-packs/registry';
import { runArtCheck } from './world-art-index';
import { buildArtLevels } from './world-art-levels';

export const SLICE_MANIFEST = 'manifest.tsv';

/* Where each area of a slice lies in the art folder, by the art contract. */
const SLICE_AREAS: readonly (readonly [string, string])[] = [
  ['residents/people/', 'people/'],
  ['plants/', 'veg/'],
  ['ground/decals/', 'decals/'],
  ['ground/roads/', 'roads/'],
  ['ground/edges/', 'ground/edges/'],
  ['ground/textures/', 'ground/'],
];

const ART_FILE = /\.(png|json)$/;

type SliceRow = Readonly<{ path: string; verdict: string; sha256: string }>;
type Placement = Readonly<{ from: string; to: string; sha256: string }>;

export type SliceOptions = Readonly<{
  slice: string;
  to: string;
  pack: WorldPackManifest;
  holds: readonly string[];
  print: (line: string) => void;
}>;

export type SliceResult = Readonly<{
  ok: boolean;
  placed: string[];
  held: string[];
  mismatched: string[];
  refused: string[];
  indexWritten: boolean;
}>;

function readManifest(slice: string): SliceRow[] {
  const [header, ...lines] = readFileSync(join(slice, SLICE_MANIFEST), 'utf8').split('\n');
  const cols = (header ?? '').split('\t');
  const at = (name: string): number => cols.indexOf(name);
  return lines
    .filter(line => line.trim() !== '')
    .map(line => line.split('\t'))
    .map(cells => ({ path: cells[at('path')] ?? '', verdict: cells[at('verdict')] ?? '', sha256: cells[at('sha256')] ?? '' }));
}

/* The art path of a slice file, or null where the slice's area is not one a slice brings. */
function artPath(slicePath: string): string | null {
  const area = SLICE_AREAS.find(([prefix]) => slicePath.startsWith(prefix));
  return area && ART_FILE.test(slicePath) ? area[1] + slicePath.slice(area[0].length) : null;
}

const leavesSlice = (path: string): boolean => path.startsWith('/') || path.split('/').includes('..');

/* Why a file stays out though its row says TAKE, or null. */
function holdReason(pack: WorldPackManifest, holds: readonly string[], to: string): string | null {
  const look = /^people\/([^/]+)\//.exec(to)?.[1];
  const drawnAs = look ? pack.art?.people?.standInLooks?.[look] : undefined;
  if (drawnAs) return `the pack draws ${look} as ${drawnAs} (standInLooks)`;
  const hold = holds.find(h => to.startsWith(h));
  return hold ? `held by --hold ${hold}` : null;
}

type SlicePlan = { take: Placement[]; held: string[]; refused: string[]; outside: number };

function planSlice(rows: readonly SliceRow[], pack: WorldPackManifest, holds: readonly string[]): SlicePlan {
  const plan: SlicePlan = { take: [], held: [], refused: [], outside: 0 };
  for (const row of rows.filter(r => r.verdict.startsWith('TAKE'))) {
    const to = artPath(row.path);
    const reason = to && holdReason(pack, holds, to);
    if (leavesSlice(row.path)) plan.refused.push(row.path);
    else if (!to) plan.outside++;
    else if (reason) plan.held.push(`${to}: ${reason}`);
    else plan.take.push({ from: row.path, to, sha256: row.sha256 });
  }
  return plan;
}

function mismatchOf(slice: string, p: Placement): string | null {
  const file = join(slice, p.from);
  if (!existsSync(file)) return `${p.from}: listed in ${SLICE_MANIFEST}, not in the slice`;
  const actual = createHash('sha256').update(readFileSync(file)).digest('hex');
  return actual === p.sha256.toLowerCase() ? null : `${p.from}: its sha256 is not the one ${SLICE_MANIFEST} lists`;
}

const failed = (plan: SlicePlan, mismatched: string[]): SliceResult => ({
  ok: false,
  placed: [],
  held: plan.held,
  mismatched,
  refused: plan.refused,
  indexWritten: false,
});

export async function takeSlice(opts: SliceOptions): Promise<SliceResult> {
  const plan = planSlice(readManifest(opts.slice), opts.pack, opts.holds);
  for (const path of plan.refused) opts.print(`REFUSED ${path}: the path leaves the slice`);
  const mismatches = plan.take.map(p => [p.from, mismatchOf(opts.slice, p)] as const).filter(([, m]) => m !== null);
  for (const [, m] of mismatches) opts.print(`MISMATCH ${m}`);
  if (plan.refused.length > 0 || mismatches.length > 0) {
    opts.print('Nothing placed: the slice is not the one its manifest lists.');
    return failed(plan, mismatches.map(([from]) => from));
  }
  for (const p of plan.take) {
    mkdirSync(dirname(join(opts.to, p.to)), { recursive: true });
    copyFileSync(join(opts.slice, p.from), join(opts.to, p.to));
  }
  for (const h of plan.held) opts.print(`HELD ${h}`);
  opts.print(`placed ${plan.take.length} files from the slice, held ${plan.held.length}, left ${plan.outside} rows outside the areas a slice brings`);
  await buildArtLevels(opts.to, opts.pack, opts.print);
  const check = runArtCheck({ folder: opts.to, pack: opts.pack.id, write: true, list: false, print: opts.print });
  return { ok: check.ok, placed: plan.take.map(p => p.to), held: plan.held, mismatched: [], refused: [], indexWritten: check.written };
}

const USAGE = 'Usage: world-art-slice.ts <slice folder> --to <art folder> --pack <id> [--hold <art path prefix>]...';

function flagValue(argv: readonly string[], flag: string): string | undefined {
  const value = argv[argv.indexOf(flag) + 1];
  return argv.includes(flag) && value && !value.startsWith('--') ? value : undefined;
}

const holdsOf = (argv: readonly string[]): string[] => argv.filter((_, i) => argv[i - 1] === '--hold');

/* The slice folder comes first, before any flag. */
const sliceFolder = (argv: readonly string[]): string | undefined => (argv[0]?.startsWith('--') === false ? argv[0] : undefined);

function sliceArgs(argv: readonly string[]): Readonly<{ slice: string; to: string; pack: WorldPackManifest }> | null {
  const slice = sliceFolder(argv);
  const to = flagValue(argv, '--to');
  const pack = resolveWorldPack(flagValue(argv, '--pack') ?? '');
  return slice && to && pack?.art ? { slice, to, pack } : null;
}

export async function main(argv: readonly string[], print: (line: string) => void = l => console.log(l)): Promise<number> {
  const args = sliceArgs(argv);
  if (!args) {
    print(USAGE);
    return 2;
  }
  return (await takeSlice({ ...args, holds: holdsOf(argv), print })).ok ? 0 : 1;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  void main(process.argv.slice(2)).then(code => {
    process.exitCode = code;
  });
}
