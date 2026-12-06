import type { BigIntStats } from 'node:fs';
import { createHash, randomBytes } from 'node:crypto';
import { lstat, mkdir, readdir, readFile, realpath, rename, rm, rmdir, statfs, unlink, writeFile } from 'node:fs/promises';
import { basename, dirname, isAbsolute, join, normalize, sep } from 'node:path';
import { keepReason, processPaths, type CloneRun, type Holder, type KeptWhy } from '../task-copies.js';
import { GUARDS, STORE_MIN_COPIES, type Block, type CleanupKind, type CleanupObject, type CleanupPlan, type Guard, type Planned, type Skip, type SkipReason, type StoredCopy } from './cleanup-plan.js';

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
   verified restore point, the only copy of what it holds, the line of backups it is in, or what the file store knows of it. */
export type CleanupEntry = { area: string; path: string; kind: CleanupKind; owner: string; restorePoint?: boolean; onlyCopy?: boolean; series?: string; stored?: StoredCopy };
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
   interrupted when it was stopped between objects. actualBytes are the bytes of the blocks whose last link it removed;
   before and after measure the disk itself, each with its own state. */
export type CleanupResult = {
  state: 'complete' | 'partial' | 'interrupted';
  scope: DiskMeasure['scope'];
  expectedBytes: number;
  actualBytes: number;
  released: Released[];
  skips: Skip[];
  before: DiskMeasure;
  after: DiskMeasure;
};

const why = (err: unknown) => (err instanceof Error ? err.message : String(err));
const code = (err: unknown) => (err as NodeJS.ErrnoException | null)?.code ?? '';
const within = (path: string, folder: string) => path === folder || path.startsWith(folder + sep);
const idOf = (entry: Pick<CleanupEntry, 'area' | 'path'>) => `${entry.area}/${entry.path}`;
const total = (released: Released[]) => released.reduce((sum, r) => sum + r.bytes, 0);

type Inode = { bytes: number; links: number; here: number };
/* The index of a git repository, which git status itself writes again to note what it saw: the look that tells whether a
   copy holds unpublished work changes it, so it is no change of the copy's. What it holds is checked again at the cleaning. */
const GIT_INDEX = /\/\.git(\/modules\/.+)?\/index$/;

/* What a walk of one object found: each inode once, its lines for the fingerprint, the users its entries belong to, the
   newest change of a file in it and of the object itself, and the inode of the object itself. */
type Walked = { inodes: Map<string, Inode>; lines: string[]; uids: Set<number>; files: number; own: number; root: string };
export type Walk = { inodes: Map<string, Inode>; changedAt: number; fingerprint: string; root: string; uids: Set<number> };

/* One entry of a walk: a folder counts one link, as no other link to it can be; a folder's own time says only that an
   entry came or went, which its entries show, and the index of git counts for neither the fingerprint nor the age. */
function note(walked: Walked, rel: string, st: BigIntStats): void {
  const id = `${st.dev}:${st.ino}`, folder = st.isDirectory();
  if (!rel) [walked.root, walked.own] = [id, Number(st.mtimeMs)];
  walked.inodes.set(id, { bytes: Number(st.blocks) * 512, links: folder ? 1 : Number(st.nlink), here: (walked.inodes.get(id)?.here ?? 0) + 1 });
  walked.uids.add(Number(st.uid));
  if (GIT_INDEX.test(rel)) return;
  if (!folder) walked.files = Math.max(walked.files, Number(st.mtimeMs));
  walked.lines.push((folder ? [rel, id] : [rel, id, st.size, st.mtimeNs]).join('\0'));
}

/* Each inode under a path once, never following a link: the bytes its blocks take, its links on the disk and how many of
   them are here. changedAt is the newest change of a file in it, or of the path where it holds none. The fingerprint
   changes with any entry, and a file's size or time; not with how many links an inode has, as the cleaning itself removes
   links of blocks that objects share. */
export async function walk(path: string): Promise<Walk> {
  const walked: Walked = { inodes: new Map(), lines: [], uids: new Set(), files: 0, own: 0, root: '' };
  const waiting = [path];
  for (let seen = 0; waiting.length; seen++) {
    if (seen >= WALK_MAX) throw new Error(`it holds more than ${WALK_MAX} entries`);
    const at = waiting.pop()!, st = await lstat(at, { bigint: true });
    note(walked, at.slice(path.length), st);
    if (st.isDirectory()) for (const name of await readdir(at)) waiting.push(join(at, name));
  }
  const fingerprint = createHash('sha256').update(walked.lines.sort().join('\n')).digest('hex');
  return { inodes: walked.inodes, changedAt: walked.files || walked.own, fingerprint, root: walked.root, uids: walked.uids };
}

const blocksOf = (found: Walk): Block[] => [...found.inodes].map(([id, inode]) => ({ id, ...inode }));
/* The bytes that come back when the blocks go: of those all of whose links are among them. */
const freedOf = (blocks: Iterable<Inode>) => [...blocks].reduce((sum, b) => sum + (b.here >= b.links ? b.bytes : 0), 0);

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

/* The machine as it is now: where each area really is, what processes hold and where jobs work. */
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

/* Where an entry's object is: its area and real path, no_right where its path leads out of its area, or gone. */
async function whereIs(entry: CleanupEntry, look: Look): Promise<{ place: Place; real: string } | 'no_right' | 'gone'> {
  const place = look.areas.get(entry.area);
  const real = place && plainPath(entry.path) ? await placeOf(place, entry.path) : null;
  if (!place || !real) return 'no_right';
  const there = await lstat(real).then(
    () => true,
    (err: unknown) => code(err) !== 'ENOENT',
  );
  return there ? { place, real } : 'gone';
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

/* Whether an entry of an object belongs to a user whose files may not go. */
const foreign = (uids: Set<number>, live: CleanupLive) => Boolean(live.uids && [...uids].some(uid => !live.uids!.includes(uid)));
const jobIn = (real: string, look: Look) => look.jobs.some(job => within(job, real) || within(real, job));

/* Why an object must stay now, as the machine is. */
async function guardsOf(real: string, entry: CleanupEntry, own: Place, found: Walk, look: Look): Promise<Guard[]> {
  const guards: (Guard | null)[] = [
    entry.restorePoint ? 'restore_point' : null,
    entry.onlyCopy ? 'only_copy' : null,
    entry.stored?.referenced ? 'referenced' : null,
    foreign(found.uids, look.live) ? 'no_right' : null,
    inOtherArea(real, own, look) ? 'other_area' : null,
    jobIn(real, look) ? 'active_job' : null,
    heldGuard(real, look),
  ];
  if (entry.kind === 'temporaryCopy') guards.push(await unpublishedGuard(real, look.live));
  return guards.filter((guard): guard is Guard => guard !== null);
}

type Seen = { object: CleanupObject; real: string | null; root: string | null };

/* What the part that keeps an object knows of it, as the plan takes it. */
const known = ({ series, stored }: CleanupEntry) => ({ ...(series === undefined ? {} : { series }), ...(stored ? { stored } : {}) });

const kept = (entry: CleanupEntry, guard: Guard): Seen => ({
  object: { id: idOf(entry), area: entry.area, kind: entry.kind, owner: entry.owner, changedAt: 0, blocks: [], guards: [guard], fingerprint: '' },
  real: null,
  root: null,
});

/* One object as it is now, or null when it is not there. */
async function lookAtOne(entry: CleanupEntry, look: Look): Promise<Seen | null> {
  const at = await whereIs(entry, look);
  if (at === 'gone') return null;
  if (at === 'no_right') return kept(entry, at);
  const found = await walk(at.real).catch(() => null);
  if (!found) return kept(entry, 'unreadable');
  const guards = await guardsOf(at.real, entry, at.place, found, look);
  const object = { id: idOf(entry), area: entry.area, kind: entry.kind, owner: entry.owner, changedAt: found.changedAt, blocks: blocksOf(found), guards, fingerprint: found.fingerprint, ...known(entry) };
  return { object, real: at.real, root: found.root };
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

/* The folder where cleanings put objects aside in an area, when it is a real folder there or not there yet: a link in its
   place could lead the cleaning to move objects, or finish removing them, elsewhere. */
async function asideFolder(place: Place): Promise<string | null> {
  const folder = join(place.real, CLEANUP_FOLDER);
  const st = await lstat(folder).catch((err: unknown) => (code(err) === 'ENOENT' ? 'none' : null));
  return st === 'none' || (st && st.isDirectory()) ? folder : null;
}

/* What a move that failed means: the object went meanwhile, or lies on another disk than its area's folder aside. */
const MOVE_FAILED: Record<string, SkipReason> = { ENOENT: 'gone', EXDEV: 'other_disk' };

/* Moves an object aside and checks that what moved is the inode looked at, or moves it back: a folder on its way may have
   become a link since the look. Null once it is aside; else why it stays where it is. */
export async function putAside(from: string, to: string, root: string, move: typeof rename = rename): Promise<SkipReason | null> {
  const failed = await move(from, to).then(
    () => null,
    (err: unknown) => err,
  );
  if (failed) {
    if (MOVE_FAILED[code(failed)]) return MOVE_FAILED[code(failed)]!;
    throw failed;
  }
  const st = await lstat(to, { bigint: true });
  if (`${st.dev}:${st.ino}` === root) return null;
  await move(to, from);
  return 'changed';
}

type Outcome = { released: Released } | { skip: SkipReason };

/* The folders where one cleaning puts objects aside, one in each area, with a note beside each object naming it, written
   before the object moves, so a cleaning cut off can be finished. */
class Aside {
  private readonly run = `${Date.now()}-${randomBytes(4).toString('hex')}`;
  private readonly used = new Set<string>();
  private next = 0;

  constructor(private readonly remove: (path: string) => Promise<void>) {}

  /* Moves an object aside, counts what comes back as it lies there, and removes it. */
  async take(id: string, seen: Seen, place: Place): Promise<Outcome> {
    const aside = await asideFolder(place);
    if (!aside) return { skip: 'no_right' };
    const folder = join(aside, this.run);
    await mkdir(folder, { recursive: true, mode: 0o700 });
    this.used.add(folder);
    const target = join(folder, String(this.next++)), notePath = `${target}.json`;
    await writeFile(notePath, JSON.stringify({ id }), { mode: 0o600 });
    const stays = await putAside(seen.real!, target, seen.root!);
    if (stays) {
      await unlink(notePath);
      return { skip: stays };
    }
    const bytes = await walk(target).then(
      found => freedOf(found.inodes.values()),
      () => freedOf(seen.object.blocks),
    );
    await this.remove(target);
    await unlink(notePath);
    return { released: { id, bytes } };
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
  /* The fewest copies of a file of the store that stay on the machines. */
  minCopies?: number;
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

/* Why an object of the plan is not to be touched now, before it is looked at again: the node names it no more, its area is
   no longer to be cleaned, or too few copies of its file would stay on the machines. */
async function refused(item: Planned, entry: CleanupEntry | undefined, options: RunOptions): Promise<SkipReason | null> {
  if (!entry) return 'gone';
  if (!(await (options.mayClean ?? (() => true))(item.area))) return 'no_right';
  return entry.stored && entry.stored.copies - 1 < (options.minCopies ?? STORE_MIN_COPIES) ? 'too_few_copies' : null;
}

/* One object of the plan, looked at again as it is now: its area still to be cleaned, the object still there, nothing
   guarding it, and unchanged since the plan; only then it goes. */
async function cleanOne(item: Planned, entry: CleanupEntry | undefined, options: RunOptions, aside: Aside): Promise<Outcome> {
  const no = await refused(item, entry, options);
  if (no || !entry) return { skip: no ?? 'gone' };
  const look = await lookNow(options.areas, options.live);
  const seen = await lookAtOne(entry, look);
  if (!seen) return { skip: 'gone' };
  const guard = GUARDS.find(g => seen.object.guards.includes(g));
  if (guard) return { skip: guard };
  if (seen.object.fingerprint !== item.fingerprint) return { skip: 'changed' };
  return aside.take(item.id, seen, look.areas.get(item.area)!);
}

type Done = { released: Released[]; skips: Skip[]; interrupted: boolean };

/* The plan, object by object, until it ends or is stopped. */
async function carryOut(plan: CleanupPlan, options: RunOptions, aside: Aside): Promise<Done> {
  const byId = new Map(options.entries.map(entry => [idOf(entry), entry]));
  const done: Done = { released: [], skips: [], interrupted: false };
  for (const item of plan.take) {
    if (options.signal?.aborted) return { ...done, interrupted: true };
    const outcome = await cleanOne(item, byId.get(item.id), options, aside);
    if ('skip' in outcome) done.skips.push({ id: item.id, reason: outcome.skip });
    else done.released.push(outcome.released);
  }
  return done;
}

function stateOf({ interrupted, skips }: Done): CleanupResult['state'] {
  if (interrupted) return 'interrupted';
  return skips.some(skip => skip.reason !== 'gone') ? 'partial' : 'complete';
}

/* Carries out a plan, object by object, each looked at again first, and says what came back. It may be stopped between
   objects. An error stops it where it is: an object already aside is finished by finishCleanup. A plan run again finds
   what went gone, and takes nothing twice. */
export async function runCleanup(plan: CleanupPlan, options: RunOptions): Promise<CleanupResult> {
  const { areas, scope } = options;
  const measure = () => (options.measure ?? (() => measureDisk(scope, areas[0]?.root ?? '.')))().catch((err: unknown) => unmeasured(scope, err));
  const before = await measure();
  const aside = new Aside(options.remove ?? removeFolder);
  const done = await carryOut(plan, options, aside).finally(() => aside.close());
  const after = await measure();
  return { state: stateOf(done), scope, expectedBytes: plan.expectedBytes, actualBytes: total(done.released), released: done.released, skips: [...done.skips, ...plan.skips], before, after };
}

type Finished = { released: Released[]; skips: Skip[] };

/* One object a cleaning put aside and was cut off before removing, by the note beside it; a note whose object is not
   there is of one that never moved, or went already. One a process holds, or that cannot be counted or removed now, stays. */
async function finishOne(target: string, look: Look, remove: (path: string) => Promise<void>, into: Finished): Promise<void> {
  const notePath = `${target}.json`;
  const id = String((JSON.parse(await readFile(notePath, 'utf8')) as { id?: unknown }).id);
  if (!(await lstat(target).catch(() => null))) return unlink(notePath);
  const guard = heldGuard(target, look);
  if (guard) return void into.skips.push({ id, reason: guard });
  try {
    const bytes = freedOf((await walk(target)).inodes.values());
    await remove(target);
    into.released.push({ id, bytes });
  } catch {
    return void into.skips.push({ id, reason: 'unreadable' });
  }
  await unlink(notePath);
}

/* The folders of the cleanings cut off in an area, each a real folder, never one a link leads to. */
async function cutOff(place: Place): Promise<string[]> {
  const folder = await asideFolder(place);
  const runs = folder ? await readdir(folder, { withFileTypes: true }).catch(() => []) : [];
  return runs.filter(run => run.isDirectory()).map(run => join(folder!, run.name));
}

/* Finishes what cleanings that were cut off left aside: each object there passed every check before it moved, and no
   path leads to it any more. One a process holds, or that cannot be removed now, stays for the next time; the others go. */
export async function finishCleanup(areas: CleanupArea[], live: CleanupLive, remove: (path: string) => Promise<void> = removeFolder): Promise<Finished & { actualBytes: number }> {
  const look = await lookNow(areas, live);
  const finished: Finished = { released: [], skips: [] };
  for (const place of look.areas.values()) {
    for (const run of await cutOff(place)) {
      for (const name of (await readdir(run)).filter(n => n.endsWith('.json'))) await finishOne(join(run, name.slice(0, -'.json'.length)), look, remove, finished);
      await rmdir(run).catch(() => {});
    }
    await rmdir(join(place.real, CLEANUP_FOLDER)).catch(() => {});
  }
  return { ...finished, actualBytes: total(finished.released) };
}
