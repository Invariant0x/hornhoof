import type { BigIntStats } from 'node:fs';
import { createHash, randomBytes } from 'node:crypto';
import { lstat, mkdir, readdir, readFile, realpath, rename, rm, rmdir, statfs, unlink, writeFile } from 'node:fs/promises';
import { basename, dirname, isAbsolute, join, normalize, resolve, sep } from 'node:path';
import { keepReason, processPaths, treesOf, type CloneRun, type Holder, type KeptWhy } from '../task-copies.js';
import { CLEANUP_POLICY, filesOf, GUARDS, STORE_MIN_COPIES, type Block, type CleanupKind, type CleanupObject, type CleanupPlan, type CleanupPolicy, type Guard, type Planned, type Skip, type SkipReason, type StoredCopy } from './cleanup-plan.js';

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
   verified restore point, the only copy of what it holds, the line of backups it is in, or what the file store knows of it.
   seenSince: when the node first saw it, from which on its term counts at the earliest, whatever its files say (#2393). */
export type CleanupEntry = { area: string; path: string; kind: CleanupKind; owner: string; restorePoint?: boolean; onlyCopy?: boolean; series?: string; stored?: StoredCopy; seenSince?: number };
/* What runs on the machine now. holders: the files processes hold open and the folders they work in, null where they
   cannot be read: by default as /proc shows them, which only root reads whole; activeJobs: the folders jobs work in;
   unpublished: why a temporary copy holds work that is on no remote; uids: the users whose files may go, by default the
   node's own user alone. */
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
/* The user the node runs as. */
const self = () => process.geteuid?.() ?? -1;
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

type Place = { name: string; root: string; real: string; waySteady: boolean };
/* What the parts of the node say must stay, by where it really is: a database, a restore point, the only copy, a file of
   the store something refers to. What holds one, or lies in one, stays with it. */
type Told = { real: string; guards: Guard[] };
type Look = { areas: Map<string, Place>; holders: Holder[] | null; jobs: string[]; live: CleanupLive; told: Told[] };

/* Where a path really is, through the deepest folder of it that is there: a job may name a folder it has not made yet. */
async function realOf(path: string): Promise<string> {
  const rest: string[] = [];
  for (let at = resolve(path); ; at = dirname(at)) {
    const real = await realpath(at).catch(() => null);
    if (real) return join(real, ...rest);
    if (dirname(at) === at) return resolve(path);
    rest.unshift(basename(at));
  }
}

/* The machine as it is now: where each area really is, what processes hold and where jobs work, each job's folder both as
   it names it and as it really is, as an object's path is its real one. */
async function lookNow(areas: CleanupArea[], live: CleanupLive, entries: readonly CleanupEntry[] = []): Promise<Look> {
  const places = new Map<string, Place>();
  for (const area of areas) {
    const real = await realpath(area.root).catch(() => null);
    if (real) places.set(area.name, { ...area, real, waySteady: await steadyWay(area.root) });
  }
  const holders = await heldNow(live);
  const named = [...(live.activeJobs?.() ?? [])].map(job => resolve(job));
  return { areas: places, holders, jobs: [...new Set([...named, ...(await Promise.all(named.map(realOf)))])], live, told: await toldOf(places, entries) };
}

/* What processes hold now; null where it cannot be told: /proc shows another user's files only to root. */
const heldNow = (live: CleanupLive): Promise<Holder[] | null> => (live.holders ?? (self() === 0 ? () => processPaths() : async () => null))().catch(() => null);

/* Where each object the parts of the node say must stay really is, of those named more than once by every name. */
async function toldOf(places: Map<string, Place>, entries: readonly CleanupEntry[]): Promise<Told[]> {
  const told: Told[] = [];
  for (const entry of entries) {
    const guards = toldGuards(entry).filter((guard): guard is Guard => guard !== null);
    const place = guards.length ? places.get(entry.area) : undefined;
    const real = place && plainPath(entry.path) ? await placeOf(place, entry.path) : null;
    if (real && real !== 'gone') told.push({ real, guards });
  }
  return told;
}

/* Where an object really is; null when a folder on its way is a link, so the path leads elsewhere than into its area, or
   cannot be read; gone when a folder on its way is not there, and so neither is the object. */
async function placeOf(place: Place, path: string): Promise<string | null | 'gone'> {
  const parent = await realpath(join(place.root, dirname(path))).catch((err: unknown) => (code(err) === 'ENOENT' ? 'gone' : null));
  if (parent === 'gone') return parent;
  return parent === join(place.real, dirname(path)) ? join(parent, basename(path)) : null;
}

/* A folder no one but the node can change: a real folder of root or of the node's user, which no group or other user may
   write to, or only as /tmp lets them, where none may rename or remove what is not theirs. */
const steadyFolder = (st: { uid: number; mode: number; isDirectory(): boolean }) =>
  st.isDirectory() && [0, self()].includes(st.uid) && ((st.mode & 0o022) === 0 || (st.mode & 0o1000) !== 0);

/* Whether no one but the node can change a real path to a folder, from the root of the disk down: none of its folders can
   be renamed or put in place of another, so a path the cleaning looked at leads where it did when it moves or removes. A
   move or a removal goes by path, as Node has no renameat, so where another user may change a folder on the way, the
   object stays (#2373). */
async function steady(real: string): Promise<boolean> {
  for (let at = real; ; at = dirname(at)) {
    const st = await lstat(at).catch(() => null);
    if (!st || !steadyFolder(st)) return false;
    if (dirname(at) === at) return true;
  }
}

/* Whether no other user can redirect the unresolved path to an area's root: every folder on its lexical path must be steady,
   and any link along it must belong to root or the node's user and lead to a steady target (#2393). */
async function steadyWay(root: string): Promise<boolean> {
  for (let at = resolve(root); ; at = dirname(at)) {
    const st = await lstat(at).catch(() => null);
    if (!st) return false;
    if (st.isSymbolicLink()) {
      const target = await realpath(at).catch(() => null);
      if (!target || ![0, self()].includes(st.uid) || !(await steady(target))) return false;
    } else if (!steadyFolder(st)) {
      return false;
    }
    if (dirname(at) === at) return true;
  }
}

/* Where an entry's object is: its area and real path, and whether no one but the node can change the folders on its way;
   no_right where its path leads out of its area, or the object is a link that does, or leads nowhere (#2393), or gone. */
async function whereIs(entry: CleanupEntry, look: Look): Promise<{ place: Place; real: string; steady: boolean } | 'no_right' | 'gone'> {
  const place = look.areas.get(entry.area);
  const real = place && plainPath(entry.path) ? await placeOf(place, entry.path) : null;
  if (!place || !real) return 'no_right';
  if (real === 'gone') return real;
  return (await objectAt(real, place)) ?? { place, real, steady: place.waySteady && (await steady(dirname(real))) };
}

/* Whether the object itself keeps the cleaning out: gone when it is not there, no_right when it is a link that leads out of
   its area or nowhere; null when it may be looked at. */
async function objectAt(real: string, place: Place): Promise<'gone' | 'no_right' | null> {
  const st = await lstat(real).catch((err: unknown) => (code(err) === 'ENOENT' ? null : 'unread'));
  if (!st) return 'gone';
  return st !== 'unread' && st.isSymbolicLink() && !(await leadsWithin(real, place)) ? 'no_right' : null;
}

/* Whether a link leads to a place inside its area. */
const leadsWithin = async (link: string, place: Place): Promise<boolean> => {
  const target = await realpath(link).catch(() => null);
  return target !== null && within(target, place.real);
};

/* Whether an object holds another area, or lies in one nested deeper than its own or in the same folder by another path. */
function inOtherArea(real: string, own: Place, look: Look): boolean {
  return [...look.areas.values()].some(other => other.name !== own.name && (within(other.real, real) || (within(real, other.real) && other.real.length >= own.real.length)));
}

const GIT_GUARDS: Record<KeptWhy, Guard> = { uncommitted: 'uncommitted', ignored: 'uncommitted', unpushed: 'unpushed', locked: 'in_use', failed: 'unreadable' };

/* Whether git keeps a copy in use now, whatever it holds: git at work in it, by its index.lock; its worktree locked; or,
   of a whole clone, another worktree whose repository is in it and would go with it. */
async function gitBusy(run: CloneRun, path: string, clone: boolean): Promise<Guard | null> {
  const there = async (name: string) => Boolean(await lstat((await run(['rev-parse', '--path-format=absolute', '--git-path', name], path)).trim()).catch(() => null));
  if (await there('index.lock')) return 'in_use';
  if (!clone) return (await there('locked')) ? 'in_use' : null;
  return treesOf(await run(['worktree', 'list', '--porcelain', '-z'], path)).slice(1).some(tree => !tree.prunable) ? 'in_use' : null;
}

/* Why a temporary copy holds work that is on no remote, by git, as the remote itself says: uncommitted, stashed or ignored
   files, commits that are not pushed, of any branch where the copy is a whole clone, whose repository goes with it. A copy
   git works in, a locked worktree and a clone another worktree needs are in use; a folder that is no repository of its own,
   or that git cannot read, stays as unreadable. */
export function gitGuard(run: CloneRun): (path: string) => Promise<Guard | null> {
  return async path => {
    try {
      const repository = await lstat(join(path, '.git')).catch(() => null);
      if (!repository) return 'unreadable';
      const clone = repository.isDirectory();
      const stay = (await gitBusy(run, path, clone)) ?? (await keepReason(run, path, clone, path));
      return typeof stay === 'string' ? stay : stay ? GIT_GUARDS[stay.why] : null;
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

/* Whether an entry of an object belongs to a user whose files may not go: any but the node's own, unless the caller names them. */
const foreign = (uids: Set<number>, live: CleanupLive) => {
  const allowed = live.uids ?? [self()];
  return [...uids].some(uid => !allowed.includes(uid));
};
const jobIn = (real: string, look: Look) => look.jobs.some(job => within(job, real) || within(real, job));

/* Why an object must stay, as the part of the node that keeps it says: a database, a verified restore point, the only
   copy, or a file of the store something refers to. */
const toldGuards = (entry: CleanupEntry): (Guard | null)[] => [
  entry.kind === 'database' ? 'database' : null,
  entry.restorePoint ? 'restore_point' : null,
  entry.onlyCopy ? 'only_copy' : null,
  entry.stored?.referenced ? 'referenced' : null,
];

/* What must stay that this object holds, or lies in, or is under another name. */
const toldAround = (real: string, look: Look): Guard[] => look.told.filter(told => within(told.real, real) || within(real, told.real)).flatMap(told => told.guards);

/* Why an object must stay now, as the machine is. */
async function guardsOf(at: { real: string; place: Place; steady: boolean }, entry: CleanupEntry, found: Walk, look: Look): Promise<Guard[]> {
  const { real, place: own } = at;
  const guards: (Guard | null)[] = [
    ...toldGuards(entry),
    ...toldAround(real, look),
    at.steady ? null : 'no_right',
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
  const guards = await guardsOf(at, entry, found, look);
  const changedAt = Math.max(found.changedAt, entry.seenSince ?? 0);
  const object = { id: idOf(entry), area: entry.area, kind: entry.kind, owner: entry.owner, changedAt, blocks: blocksOf(found), guards, fingerprint: found.fingerprint, ...known(entry) };
  return { object, real: at.real, root: found.root };
}

/* A look at the objects the parts of the node name, as the plan of a cleaning takes them. One not there is left out. */
export async function lookAt(areas: CleanupArea[], entries: CleanupEntry[], live: CleanupLive): Promise<CleanupObject[]> {
  const look = await lookNow(areas, live, entries);
  const seen: CleanupObject[] = [];
  for (const entry of entries) {
    const one = await lookAtOne(entry, look);
    if (one) seen.push(one.object);
  }
  return seen;
}

const removeFolder = (path: string) => rm(path, { recursive: true, force: true });

/* A folder of the node's own that no one else may write to. */
const ownFolder = (st: { uid: number; mode: number; isDirectory(): boolean }) => st.isDirectory() && st.uid === self() && (st.mode & 0o022) === 0;

/* The folder where cleanings put objects aside in an area: the node's own, which no one else may change, on a way no one
   else may change either, made where it is not there yet when asked. Another user's, a link in its place, or one others may
   write to could lead the cleaning to move objects, or finish removing them, elsewhere (#2373). */
async function asideFolder(place: Place, make: boolean): Promise<string | null> {
  const folder = join(place.real, CLEANUP_FOLDER);
  if (!place.waySteady || !(await steady(place.real))) return null;
  if (make) await mkdir(folder, { mode: 0o700 }).catch(() => {});
  const st = await lstat(folder).catch(() => null);
  return st && ownFolder(st) ? folder : null;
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
  /* Back only where nothing came in its place meanwhile, which it would replace; else it stays aside as changed, its note
     beside it, and a finishing keeps it. */
  const free = await lstat(from).then(
    () => false,
    (err: unknown) => code(err) === 'ENOENT',
  );
  if (free) await move(to, from).catch(() => {});
  return 'changed';
}

type Outcome = { released: Released } | { skip: SkipReason };

/* Why an object aside stays there now: a process holds it, or what processes hold cannot be told. */
async function heldIn(target: string, live: CleanupLive): Promise<SkipReason | null> {
  const held = await heldNow(live);
  if (!held) return 'unreadable';
  return held.some(holder => within(holder.path, target)) ? 'in_use' : null;
}

/* The folders where one cleaning puts objects aside, one in each area, with a note beside each object naming it and the
   inode it looked at, written before the object moves, so a cleaning cut off can be finished, and only with that inode. */
class Aside {
  private readonly run = `${Date.now()}-${randomBytes(4).toString('hex')}`;
  private readonly used = new Set<string>();
  private next = 0;

  constructor(private readonly remove: (path: string) => Promise<void>) {}

  /* The folder of this cleaning in an area's folder aside: the node's own, made by this cleaning alone. */
  private async folderIn(aside: string): Promise<string | null> {
    const folder = join(aside, this.run);
    if (!this.used.has(folder)) await mkdir(folder, { mode: 0o700 });
    this.used.add(folder);
    const st = await lstat(folder);
    return ownFolder(st) ? folder : null;
  }

  /* The folder of this cleaning in an area, or null where the area's folder aside is not the node's own. */
  private async folderFor(place: Place): Promise<string | null> {
    const aside = await asideFolder(place, true);
    return aside && this.folderIn(aside);
  }

  /* An object that did not move, or moved back: its note goes with it. One that moved and could not go back stays aside as
     changed, with its note, which a finishing reads. */
  private async stayed(stays: SkipReason, target: string, notePath: string): Promise<Outcome> {
    if (stays !== 'changed' || !(await lstat(target).catch(() => null))) await unlink(notePath).catch(() => {});
    return { skip: stays };
  }

  /* Moves an object aside, counts what comes back as it lies there, and removes it. One a process holds once it is aside,
     as one may that had it open before, stays there with its note, for a finishing to take once it is free. */
  async take(id: string, seen: Seen, place: Place, live: CleanupLive): Promise<Outcome> {
    const folder = await this.folderFor(place);
    if (!folder) return { skip: 'no_right' };
    const target = join(folder, String(this.next++)), notePath = `${target}.json`;
    await writeFile(notePath, JSON.stringify({ id, root: seen.root }), { mode: 0o600, flag: 'wx' });
    const stays = await putAside(seen.real!, target, seen.root!);
    if (stays) return this.stayed(stays, target, notePath);
    const held = await heldIn(target, live);
    if (held) return { skip: held };
    const bytes = await walk(target).then(
      found => freedOf(found.inodes.values()),
      () => freedOf(seen.object.blocks),
    );
    await this.remove(target);
    await unlink(notePath).catch(() => {});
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
  /* The terms the plan was made with: of a kind whose newest stay, they are counted again before one goes. */
  policy?: CleanupPolicy;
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

/* What the node knows now of the files of the store its objects are copies of, and how many copies of each this cleaning
   took already: each one that goes leaves one fewer on the machines. */
type Store = { files: Map<string, StoredCopy>; taken: Map<string, number> };

/* Why the node names an object otherwise than the plan did: as a database, which never goes, or as another kind, of
   another owner or in another area, which a new plan judges. */
function renamed(item: Planned, entry: CleanupEntry): SkipReason | null {
  if (entry.kind === 'database' || item.kind === 'database') return 'database';
  return entry.area !== item.area || entry.kind !== item.kind || entry.owner !== item.owner ? 'changed' : null;
}

/* Why the store keeps the file an object is a copy of: something refers to it, or too few copies would stay. */
function storeKeeps(entry: CleanupEntry, store: Store, minCopies: number): SkipReason | null {
  const file = entry.stored && store.files.get(entry.stored.sha256);
  if (!file) return null;
  if (file.referenced) return 'referenced';
  return file.copies - (store.taken.get(file.sha256) ?? 0) - 1 < minCopies ? 'too_few_copies' : null;
}

/* One copy of a file of the store this cleaning took. */
function took(store: Store, entry: CleanupEntry | undefined): void {
  const sha256 = entry?.stored?.sha256;
  if (sha256) store.taken.set(sha256, (store.taken.get(sha256) ?? 0) + 1);
}

/* Why an object of the plan is not to be touched now, before it is looked at again: the node names it no more, or names it
   otherwise; its area is no longer to be cleaned; or the store keeps its file. */
async function refused(item: Planned, entry: CleanupEntry | undefined, options: RunOptions, store: Store): Promise<SkipReason | null> {
  if (!entry) return 'gone';
  const otherwise = renamed(item, entry);
  if (otherwise) return otherwise;
  if (!(await (options.mayClean ?? (() => true))(entry.area))) return 'no_right';
  return storeKeeps(entry, store, options.minCopies ?? STORE_MIN_COPIES);
}

/* One object of the plan, looked at again as it is now: its area still to be cleaned, the object still there, nothing
   guarding it, and unchanged since the plan; only then it goes. */
async function cleanOne(item: Planned, entry: CleanupEntry | undefined, options: RunOptions, aside: Aside, store: Store): Promise<Outcome> {
  const no = await refused(item, entry, options, store);
  if (no || !entry) return { skip: no ?? 'gone' };
  const look = await lookNow(options.areas, options.live, options.entries);
  const seen = await lookAtOne(entry, look);
  if (!seen) return { skip: 'gone' };
  const guard = GUARDS.find(g => seen.object.guards.includes(g));
  if (guard) return { skip: guard };
  if (seen.object.fingerprint !== item.fingerprint) return { skip: 'changed' };
  if (await amongNewest(entry, seen.object, options, look)) return { skip: 'not_due' };
  return aside.take(item.id, seen, look.areas.get(item.area)!, options.live);
}

/* Whether an object is still among the newest of its owner's in its kind and line, which stay: the others of them may have
   gone since the plan, and then an older one is the newest left (#2373). Each is looked at again; as at the plan, one a
   guard keeps takes no place among them. */
async function amongNewest(entry: CleanupEntry, object: CleanupObject, options: RunOptions, look: Look): Promise<boolean> {
  const keep = keepOf(entry.kind, options.policy ?? CLEANUP_POLICY);
  if (!keep) return false;
  const others = new Map(options.entries.filter(other => sameLine(other, entry) && idOf(other) !== idOf(entry)).map(other => [idOf(other), other]));
  return (await newerOf(others.values(), object.changedAt, look)) < keep;
}

/* How many of the newest of a kind stay. */
const keepOf = (kind: CleanupKind, policy: CleanupPolicy): number => (kind === 'database' ? 0 : policy[kind].keepNewest);
/* Whether two objects are of one owner's line of a kind, in one area. */
const sameLine = (one: CleanupEntry, other: CleanupEntry): boolean =>
  one.area === other.area && one.owner === other.owner && one.kind === other.kind && (one.series ?? null) === (other.series ?? null);

/* How many of the objects are there now, newer than a time, and kept by no guard. */
async function newerOf(entries: Iterable<CleanupEntry>, changedAt: number, look: Look): Promise<number> {
  let newer = 0;
  for (const entry of entries) {
    const one = await lookAtOne(entry, look);
    if (one && !one.object.guards.length && one.object.changedAt > changedAt) newer++;
  }
  return newer;
}

type Done = { released: Released[]; skips: Skip[]; interrupted: boolean };

/* The plan, object by object, until it ends or is stopped. */
async function carryOut(plan: CleanupPlan, options: RunOptions, aside: Aside): Promise<Done> {
  const byId = new Map(options.entries.map(entry => [idOf(entry), entry]));
  const store: Store = { files: filesOf(options.entries.map(entry => entry.stored)), taken: new Map() };
  const done: Done = { released: [], skips: [], interrupted: false };
  for (const item of plan.take) {
    if (options.signal?.aborted) return { ...done, interrupted: true };
    const entry = byId.get(item.id);
    const outcome = await cleanOne(item, entry, options, aside, store);
    if ('skip' in outcome) done.skips.push({ id: item.id, reason: outcome.skip, ...(outcome.skip === 'gone' ? {} : { bytes: item.bytes }) });
    else {
      done.released.push(outcome.released);
      took(store, entry);
    }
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

type Note = { id: string; root: string };

/* What a note beside an object put aside says, or null when it cannot be read whole: one cut off as it was written. */
async function readNote(path: string): Promise<Note | null> {
  try {
    const note = JSON.parse(await readFile(path, 'utf8')) as Partial<Record<keyof Note, unknown>>;
    return typeof note.id === 'string' && typeof note.root === 'string' ? { id: note.id, root: note.root } : null;
  } catch {
    return null;
  }
}

/* One object a cleaning put aside and was cut off before removing, by the note beside it; a note whose object is not
   there is of one that never moved, or went already. Only the inode the cleaning looked at goes: another in its place, as
   a move that took the wrong one and could not move it back leaves, stays as changed, and one whose note cannot be read,
   by the place it lies at, as unreadable. One a process holds, of a user whose files may not go, or that cannot be
   counted or removed now, stays. */
async function finishOne(target: string, place: string, look: Look, remove: (path: string) => Promise<void>, into: Finished): Promise<void> {
  const notePath = `${target}.json`;
  const note = await readNote(notePath);
  const st = await lstat(target, { bigint: true }).catch((err: unknown) => (code(err) === 'ENOENT' ? 'none' : null));
  if (st === 'none') return unlink(notePath).catch(() => {});
  const id = note?.id ?? place;
  const reason = keptAside(note, st, target, look) ?? (await removeAside(id, target, look, remove, into));
  if (reason) into.skips.push({ id, reason });
  else await unlink(notePath).catch(() => {});
}

/* Why an object put aside stays before it is looked through: its note cannot be read, another inode lies in its place,
   or a process holds it. */
function keptAside(note: Note | null, st: BigIntStats | null, target: string, look: Look): SkipReason | null {
  if (!note || !st) return 'unreadable';
  if (`${st.dev}:${st.ino}` !== note.root) return 'changed';
  return heldGuard(target, look);
}

/* Counts what an object put aside frees and removes it; or why it stays: a file in it of a user whose files may not go,
   or one that cannot be counted or removed now. */
async function removeAside(id: string, target: string, look: Look, remove: (path: string) => Promise<void>, into: Finished): Promise<SkipReason | null> {
  try {
    const found = await walk(target);
    if (foreign(found.uids, look.live)) return 'no_right';
    await remove(target);
    into.released.push({ id, bytes: freedOf(found.inodes.values()) });
    return null;
  } catch {
    return 'unreadable';
  }
}

/* The folders of the cleanings cut off in an area, each a real folder of the node's own, never one a link leads to or
   another user made. */
async function cutOff(place: Place): Promise<string[]> {
  const folder = await asideFolder(place, false);
  const runs = folder ? await readdir(folder, { withFileTypes: true }).catch(() => []) : [];
  const own: string[] = [];
  for (const run of runs) {
    const st = run.isDirectory() ? await lstat(join(folder!, run.name)).catch(() => null) : null;
    if (st && ownFolder(st)) own.push(join(folder!, run.name));
  }
  return own;
}

/* The objects a cleaning cut off left in its folder, by the notes beside them: each a file, never a link. */
async function notedIn(run: string): Promise<string[]> {
  const entries = await readdir(run, { withFileTypes: true }).catch(() => []);
  return entries.filter(entry => entry.isFile() && entry.name.endsWith('.json')).map(entry => entry.name.slice(0, -'.json'.length));
}

/* Finishes what cleanings that were cut off left aside: each object there passed every check before it moved, and no
   path leads to it any more. One a process holds, or that cannot be removed now, stays for the next time; the others go. */
export async function finishCleanup(areas: CleanupArea[], live: CleanupLive, remove: (path: string) => Promise<void> = removeFolder): Promise<Finished & { actualBytes: number }> {
  const look = await lookNow(areas, live);
  const finished: Finished = { released: [], skips: [] };
  for (const place of look.areas.values()) {
    if (!place.waySteady) continue;
    for (const run of await cutOff(place)) {
      for (const name of await notedIn(run)) await finishOne(join(run, name), `${place.name}/${CLEANUP_FOLDER}/${basename(run)}/${name}`, look, remove, finished);
      await rmdir(run).catch(() => {});
    }
    await rmdir(join(place.real, CLEANUP_FOLDER)).catch(() => {});
  }
  return { ...finished, actualBytes: total(finished.released) };
}
