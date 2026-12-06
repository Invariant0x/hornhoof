import { createHash, randomBytes } from 'node:crypto';
import { lstat, mkdir, readdir, readFile, realpath, rename, rm, rmdir, statfs, unlink, writeFile } from 'node:fs/promises';
import { basename, dirname, isAbsolute, join, normalize, sep } from 'node:path';
import { keepReason, processPaths, type CloneRun, type Holder, type KeptWhy } from '../task-copies.js';
import { GUARDS, type Block, type CleanupKind, type CleanupObject, type CleanupPlan, type Guard, type Planned, type Skip, type SkipReason } from './cleanup-plan.js';

/* The folder in each area where a cleaning puts an object aside before it removes it, on the same disk, so an object is
   either whole where it was or out of every path anyone uses: never half gone where it lay. */
export const CLEANUP_FOLDER = '.hh-cleanup';
/* How many entries one object may hold before the look gives up on it, and then it stays. */
export const WALK_MAX = 200_000;
/* How long a measure of a disk counts after it was taken, as the disk's accounting reads it (#2374). */
export const MEASURE_VALID_MS = 15 * 60_000;

/* A folder a cleaning may take from: a company's files or a part of an installation, by its name and where it is. */
export type CleanupArea = { name: string; root: string };
/* An object of an area, named by its path in it by the part of the node that keeps it, with what that part knows of it: a
   verified restore point, or the only copy of what it holds. */
export type CleanupEntry = { area: string; path: string; kind: CleanupKind; owner: string; restorePoint?: boolean; onlyCopy?: boolean };
/* What runs on the machine now. holders: the files processes hold open and the folders they work in, null where they
   cannot be read; activeJobs: the folders jobs work in; unpublished: why a temporary copy holds work that is on no remote;
   uids: the users whose files may go. */
export type CleanupLive = {
  holders?: () => Promise<Holder[] | null>;
  activeJobs?: () => Iterable<string>;
  unpublished?: (path: string) => Promise<Guard | null>;
  uids?: readonly number[];
};
/* A measure of one disk, in the form the disk's accounting takes (#2374, DiskMeasure). */
export type DiskMeasure = {
  scope: 'host' | 'dockerVm';
  source: 'node' | 'updater' | 'hostMount';
  state: 'measured' | 'unavailable' | 'expired';
  totalBytes: number | null;
  freeBytes: number | null;
  measuredAt: string | null;
  validUntil: string | null;
  why: string | null;
};
export type Released = { id: string; bytes: number };
/* What a cleaning did: complete when all the plan took went or was gone already, partial when some stayed at the second look,
   interrupted when it was stopped between objects. actualBytes are the bytes of the blocks whose last link it removed, null
   when they could not be counted. before and after measure the disk itself. */
export type CleanupResult = {
  state: 'complete' | 'partial' | 'interrupted';
  scope: DiskMeasure['scope'];
  expectedBytes: number;
  actualBytes: number | null;
  measurement: 'measured' | 'unavailable';
  released: Released[];
  skips: Skip[];
  before: DiskMeasure;
  after: DiskMeasure;
};

const why = (err: unknown) => (err instanceof Error ? err.message : String(err));
const code = (err: unknown) => (err as NodeJS.ErrnoException | null)?.code ?? '';
const within = (path: string, folder: string) => path === folder || path.startsWith(folder + sep);
const idOf = (entry: Pick<CleanupEntry, 'area' | 'path'>) => `${entry.area}/${entry.path}`;

type Inode = { bytes: number; links: number; here: number };
/* The index of a git repository, which git status itself writes again to note what it saw: the look that tells whether a
   copy holds unpublished work changes it, so it is no change of the copy's. What it holds is checked again at the cleaning. */
const GIT_INDEX = /\/\.git(\/modules\/.+)?\/index$/;
type Walk = { inodes: Map<string, Inode>; changedAt: number; fingerprint: string; root: string };

/* Each inode under a path once, never following a link: the bytes its blocks take, its links on the disk (one for a
   folder), and how many of them are here. changedAt is the newest change of a file in it, or of the path where it holds
   none. The fingerprint changes with any entry, and a file's size or time; not with a folder's own time, which only says an
   entry came or went, nor with how many links an inode has, as the cleaning itself removes links of blocks that objects
   share. */
async function walk(path: string): Promise<Walk> {
  const inodes = new Map<string, Inode>(), lines: string[] = [], waiting = [path];
  let files = 0, own = 0, root = '';
  while (waiting.length) {
    const at = waiting.pop()!, st = await lstat(at, { bigint: true });
    if (lines.length >= WALK_MAX) throw new Error(`it holds more than ${WALK_MAX} entries`);
    const id = `${st.dev}:${st.ino}`, folder = st.isDirectory();
    if (at === path) [root, own] = [id, Number(st.mtimeMs)];
    inodes.set(id, { bytes: Number(st.blocks) * 512, links: folder ? 1 : Number(st.nlink), here: (inodes.get(id)?.here ?? 0) + 1 });
    if (!folder) files = Math.max(files, Number(st.mtimeMs));
    if (!GIT_INDEX.test(at.slice(path.length))) lines.push((folder ? [at.slice(path.length), id] : [at.slice(path.length), id, st.size, st.mtimeNs]).join('\0'));
    if (folder) for (const name of await readdir(at)) waiting.push(join(at, name));
  }
  return { inodes, changedAt: files || own, fingerprint: createHash('sha256').update(lines.sort().join('\n')).digest('hex'), root };
}

const blocksOf = (found: Walk): Block[] => [...found.inodes].map(([id, inode]) => ({ id, ...inode }));
/* The bytes that come back when a path goes: of the inodes all of whose links are under it. */
const freeable = async (path: string) => [...(await walk(path)).inodes.values()].reduce((sum, i) => sum + (i.here >= i.links ? i.bytes : 0), 0);

/* What occupies the disk under the paths, each inode once. */
export async function occupiedBytes(paths: string[]): Promise<number> {
  const all = new Map<string, number>();
  for (const path of paths) for (const [id, inode] of (await walk(path)).inodes) all.set(id, inode.bytes);
  return [...all.values()].reduce((sum, bytes) => sum + bytes, 0);
}

/* A path names an object of its area only as a plain relative path below it: no climbing out, no dot, no trailing slash,
   and never into the folder where cleanings put objects aside. */
function plainPath(path: string): boolean {
  if (!path || isAbsolute(path) || path.endsWith('/') || normalize(path) !== path) return false;
  const parts = path.split('/');
  return !parts.includes('..') && !parts.includes('.') && parts[0] !== CLEANUP_FOLDER;
}

type Place = { name: string; root: string; real: string };
type Look = { areas: Map<string, Place>; holders: Holder[] | null; jobs: string[]; live: CleanupLive };

async function lookNow(areas: CleanupArea[], live: CleanupLive): Promise<Look> {
  const places = new Map<string, Place>();
  for (const area of areas) {
    const real = await realpath(area.root).catch(() => null);
    if (real) places.set(area.name, { ...area, real });
  }
  const holders = await (live.holders ?? (() => processPaths()))().catch(() => null);
  return { areas: places, holders, jobs: [...(live.activeJobs?.() ?? [])], live };
}

/* Where an object really is, or null when a folder on its way is a link, so the path leads elsewhere than into its area. */
async function placeOf(place: Place, path: string): Promise<string | null> {
  const parent = await realpath(join(place.root, dirname(path))).catch(() => null);
  return parent === join(place.real, dirname(path)) ? join(parent, basename(path)) : null;
}

/* Whether an object holds another area, or lies in one nested deeper than its own. */
function inOtherArea(real: string, own: Place, look: Look): boolean {
  return [...look.areas.values()].some(other => other.name !== own.name && (within(other.real, real) || (within(real, other.real) && other.real.length > own.real.length)));
}

const GIT_GUARDS: Record<KeptWhy, Guard> = { uncommitted: 'uncommitted', ignored: 'uncommitted', unpushed: 'unpushed', locked: 'in_use', failed: 'unreadable' };

/* Why a temporary copy holds work that is on no remote, by git: uncommitted or ignored files, commits that are not pushed;
   a locked worktree is in use, and one git cannot read stays as unreadable. */
export function gitGuard(run: CloneRun): (path: string) => Promise<Guard | null> {
  return async path => {
    try {
      const stay = await keepReason(run, path);
      return stay ? GIT_GUARDS[stay.why] : null;
    } catch {
      return 'unreadable';
    }
  };
}

function heldGuard(real: string, look: Look): Guard | null {
  if (!look.holders) return 'unreadable';
  return look.holders.some(holder => within(holder.path, real)) ? 'in_use' : null;
}

/* Why a temporary copy holds work that is on no remote; where nothing can tell, it stays as unreadable. */
const unpublishedGuard = (real: string, live: CleanupLive): Promise<Guard | null> => (live.unpublished ? live.unpublished(real) : Promise.resolve('unreadable'));

/* Why an object must stay now, as the machine is. */
async function guardsOf(real: string, entry: CleanupEntry, own: Place, uid: number, look: Look): Promise<Guard[]> {
  const guards: (Guard | null)[] = [
    entry.restorePoint ? 'restore_point' : null,
    entry.onlyCopy ? 'only_copy' : null,
    look.live.uids && !look.live.uids.includes(uid) ? 'no_right' : null,
    inOtherArea(real, own, look) ? 'other_area' : null,
    look.jobs.some(job => within(job, real) || within(real, job)) ? 'active_job' : null,
    heldGuard(real, look),
    entry.kind === 'temporaryCopy' ? await unpublishedGuard(real, look.live) : null,
  ];
  return guards.filter((guard): guard is Guard => guard !== null);
}

type Seen = { object: CleanupObject; real: string | null; root: string | null };

const kept = (entry: CleanupEntry, guard: Guard): Seen => ({
  object: { id: idOf(entry), area: entry.area, kind: entry.kind, owner: entry.owner, changedAt: 0, blocks: [], guards: [guard], fingerprint: '' },
  real: null,
  root: null,
});

/* One object as it is now, or null when it is not there. */
async function lookAtOne(entry: CleanupEntry, look: Look): Promise<Seen | null> {
  const place = look.areas.get(entry.area);
  const real = place && plainPath(entry.path) ? await placeOf(place, entry.path) : null;
  if (!place || !real) return kept(entry, 'no_right');
  const st = await lstat(real).then(
    found => found,
    (err: unknown) => (code(err) === 'ENOENT' ? null : undefined),
  );
  if (st === null) return null;
  const found = st && (await walk(real).catch(() => null));
  if (!st || !found) return kept(entry, 'unreadable');
  const guards = await guardsOf(real, entry, place, st.uid, look);
  return { object: { id: idOf(entry), area: entry.area, kind: entry.kind, owner: entry.owner, changedAt: found.changedAt, blocks: blocksOf(found), guards, fingerprint: found.fingerprint }, real, root: found.root };
}

/* A look at the objects the parts of the node name, as the plan of a cleaning takes them. One not there is left out. */
export async function lookAt(areas: CleanupArea[], entries: CleanupEntry[], live: CleanupLive): Promise<CleanupObject[]> {
  const look = await lookNow(areas, live);
  const seen: CleanupObject[] = [];
  for (const entry of entries) {
    const one = await lookAtOne(entry, look);
    if (one) seen.push(one.object);
  }
  return seen;
}

const removeFolder = (path: string) => rm(path, { recursive: true, force: true });

/* The folders where one cleaning puts objects aside, one in each area, with a note beside each object naming it, written
   before the object moves, so a cleaning cut off can be finished. */
class Aside {
  private readonly run = `${Date.now()}-${randomBytes(4).toString('hex')}`;
  private readonly used = new Set<string>();
  private next = 0;

  constructor(private readonly remove: (path: string) => Promise<void>) {}

  /* Moves an object aside, checks it is the one looked at, counts what comes back, and removes it. */
  async take(id: string, seen: Seen, place: Place): Promise<{ released: Released; counted: boolean } | { skip: SkipReason }> {
    const folder = join(place.real, CLEANUP_FOLDER, this.run);
    await mkdir(folder, { recursive: true, mode: 0o700 });
    this.used.add(folder);
    const target = join(folder, String(this.next++)), note = `${target}.json`;
    await writeFile(note, JSON.stringify({ id }), { mode: 0o600 });
    const moved = await this.moveAside(seen, target, note);
    if (moved) return { skip: moved };
    const bytes = await freeable(target).catch(() => null);
    await this.remove(target);
    await unlink(note);
    return { released: { id, bytes: bytes ?? 0 }, counted: bytes !== null };
  }

  /* Null once the object is aside; else why it stays where it is. */
  private async moveAside(seen: Seen, target: string, note: string): Promise<SkipReason | null> {
    try {
      await rename(seen.real!, target);
    } catch (err) {
      await unlink(note);
      if (code(err) === 'EXDEV') return 'other_disk';
      if (code(err) === 'ENOENT') return 'gone';
      throw err;
    }
    const st = await lstat(target, { bigint: true });
    if (`${st.dev}:${st.ino}` === seen.root) return null;
    await rename(target, seen.real!);
    await unlink(note);
    return 'changed';
  }

  /* Takes away the folders this cleaning used where nothing is left in them. */
  async close(): Promise<void> {
    for (const folder of this.used) {
      await rmdir(folder).catch(() => {});
      await rmdir(dirname(folder)).catch(() => {});
    }
  }
}

type RunOptions = {
  areas: CleanupArea[];
  entries: CleanupEntry[];
  live: CleanupLive;
  /* The disk the areas are on, as the accounting names it. */
  scope: DiskMeasure['scope'];
  /* Whether this cleaning may still take from an area, asked again before each object. */
  mayClean?: (area: string) => boolean | Promise<boolean>;
  signal?: AbortSignal;
  measure?: () => Promise<DiskMeasure>;
  remove?: (path: string) => Promise<void>;
};

/* The disk a path is on, measured now. */
export async function measureDisk(scope: DiskMeasure['scope'], path: string, now = Date.now()): Promise<DiskMeasure> {
  const fs = await statfs(path);
  return { scope, source: 'node', state: 'measured', totalBytes: fs.blocks * fs.bsize, freeBytes: fs.bavail * fs.bsize, measuredAt: new Date(now).toISOString(), validUntil: new Date(now + MEASURE_VALID_MS).toISOString(), why: null };
}

const unmeasured = (scope: DiskMeasure['scope'], err: unknown): DiskMeasure => ({ scope, source: 'node', state: 'unavailable', totalBytes: null, freeBytes: null, measuredAt: null, validUntil: null, why: why(err).slice(0, 300) });

type Outcome = { released: Released; counted: boolean } | { skip: SkipReason };

/* One object of the plan, looked at again as it is now: its area still to be cleaned, the object still there, nothing
   guarding it, and unchanged since the plan; only then it goes. */
async function cleanOne(item: Planned, entry: CleanupEntry | undefined, options: RunOptions, aside: Aside): Promise<Outcome> {
  if (!entry) return { skip: 'gone' };
  if (!(await (options.mayClean ?? (() => true))(item.area))) return { skip: 'no_right' };
  const look = await lookNow(options.areas, options.live);
  const seen = await lookAtOne(entry, look);
  if (!seen) return { skip: 'gone' };
  const guard = GUARDS.find(g => seen.object.guards.includes(g));
  if (guard) return { skip: guard };
  if (seen.object.fingerprint !== item.fingerprint) return { skip: 'changed' };
  return aside.take(item.id, seen, look.areas.get(item.area)!);
}

function stateOf(interrupted: boolean, skips: Skip[]): CleanupResult['state'] {
  if (interrupted) return 'interrupted';
  return skips.some(skip => skip.reason !== 'gone') ? 'partial' : 'complete';
}

/* Carries out a plan, object by object, each looked at again first, and says what came back. It may be stopped between
   objects. An error stops it where it is: an object already aside is finished by finishCleanup. A plan run again finds
   what went gone, and takes nothing twice. */
export async function runCleanup(plan: CleanupPlan, options: RunOptions): Promise<CleanupResult> {
  const { areas, entries, scope, signal } = options;
  const measure = options.measure ?? (() => measureDisk(scope, areas[0]?.root ?? '.'));
  const before = await measure().catch((err: unknown) => unmeasured(scope, err));
  const byId = new Map(entries.map(entry => [idOf(entry), entry]));
  const aside = new Aside(options.remove ?? removeFolder);
  const released: Released[] = [], skips: Skip[] = [];
  let interrupted = false, counted = true;
  try {
    for (const item of plan.take) {
      if (signal?.aborted) {
        interrupted = true;
        break;
      }
      const outcome = await cleanOne(item, byId.get(item.id), options, aside);
      if ('skip' in outcome) skips.push({ id: item.id, reason: outcome.skip });
      else {
        released.push(outcome.released);
        counted &&= outcome.counted;
      }
    }
  } finally {
    await aside.close();
  }
  const after = await measure().catch((err: unknown) => unmeasured(scope, err));
  const actual = counted ? released.reduce((sum, r) => sum + r.bytes, 0) : null;
  return { state: stateOf(interrupted, skips), scope, expectedBytes: plan.expectedBytes, actualBytes: actual, measurement: counted ? 'measured' : 'unavailable', released, skips: [...skips, ...plan.skips], before, after };
}

/* One object a cleaning put aside and was cut off before removing, by the note beside it; a note whose object is not
   there is of one that never moved, or went already. */
async function finishOne(target: string, look: Look, remove: (path: string) => Promise<void>): Promise<Outcome | null> {
  const note = `${target}.json`;
  const id = (JSON.parse(await readFile(note, 'utf8')) as { id: string }).id;
  if (!(await lstat(target).catch(() => null))) {
    await unlink(note);
    return null;
  }
  const guard = heldGuard(target, look);
  if (guard) return { skip: guard };
  const bytes = await freeable(target).catch(() => null);
  await remove(target);
  await unlink(note);
  return { released: { id, bytes: bytes ?? 0 }, counted: bytes !== null };
}

/* Finishes what cleanings that were cut off left aside: each object there passed every check before it moved, and no
   path leads to it any more. One a process holds stays for the next time. */
export async function finishCleanup(areas: CleanupArea[], live: CleanupLive, remove: (path: string) => Promise<void> = removeFolder): Promise<{ released: Released[]; skips: Skip[]; actualBytes: number | null }> {
  const look = await lookNow(areas, live);
  const released: Released[] = [], skips: Skip[] = [];
  let counted = true;
  for (const place of look.areas.values()) {
    const folder = join(place.real, CLEANUP_FOLDER);
    for (const run of await readdir(folder).catch(() => [] as string[])) {
      for (const name of (await readdir(join(folder, run))).filter(n => n.endsWith('.json'))) {
        const target = join(folder, run, name.slice(0, -'.json'.length));
        const outcome = await finishOne(target, look, remove);
        if (outcome && 'skip' in outcome) skips.push({ id: target, reason: outcome.skip });
        else if (outcome) {
          released.push(outcome.released);
          counted &&= outcome.counted;
        }
      }
      await rmdir(join(folder, run)).catch(() => {});
    }
    await rmdir(folder).catch(() => {});
  }
  return { released, skips, actualBytes: counted ? released.reduce((sum, r) => sum + r.bytes, 0) : null };
}
