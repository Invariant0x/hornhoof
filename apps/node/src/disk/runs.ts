import type { Stats } from 'node:fs';
import { chmod, lstat, readdir, readFile, realpath, rmdir, unlink } from 'node:fs/promises';
import { basename, dirname, join } from 'node:path';
import { removeAs, runAs, type Remover, type Rights } from './leftovers.js';
import { lowPriority, type LowPriority } from './low-priority.js';

/* The node's folder of runs holds a folder of its own for each part, harness and author check, and in it the folders the
   user of checks works in: its home, its temporary folder, the clone. A program of that user may outlive its part and, while
   a removal walks its folder, swap a folder in it for a link to anywhere. A removal with the node's rights, which are root's
   on the built-in node, would then remove what that user may not (#2420). So the node walks only folders of its own that no
   one else may write in, where nobody can swap anything, and what another user owns goes with that user's rights alone, and
   only once no program of theirs runs. */

/* How long one removal with another user's rights may take. */
export const REMOVE_MS = 5 * 60_000;

export type RunsOptions = {
  /* The user and group the node runs as. */
  node?: Rights;
  /* Where the machine's processes are read, as Linux has them. */
  proc?: string;
  /* Removes a folder with its owner's rights. Without it, what other users own stays. */
  remove?: Remover;
  /* What a path is, never following a link. */
  look?: (path: string) => Promise<Stats>;
};

type Walk = Required<Omit<RunsOptions, 'remove'>> & {
  remove: Remover | undefined;
  checking: () => boolean;
  /* The disk of the folder of runs: a folder on another is a mount, and what it holds is not the node's to take. */
  dev: number;
  /* The users with a program running, read once an emptying meets what another user owns; null where they cannot be. */
  live?: Promise<Set<number> | null>;
  stays: string[];
};

const own = (): Rights => ({ uid: process.getuid?.() ?? -1, gid: process.getgid?.() ?? -1 });

/* A folder of the node that nobody else may write in: no one but the node can put, take or swap anything in it. */
const closed = (seen: Stats, node: Rights) =>
  seen.uid === node.uid && (seen.mode & 0o002) === 0 && ((seen.mode & 0o020) === 0 || seen.gid === node.gid);

/* The status of a process, null for one that has gone meanwhile; one that is there and cannot be read fails. */
async function statusOf(path: string): Promise<string | null> {
  try {
    return await readFile(path, 'utf8');
  } catch (error) {
    if (['ENOENT', 'ESRCH'].includes((error as NodeJS.ErrnoException).code ?? '')) return null;
    throw error;
  }
}

/* A process whose thread-group leader is a zombie runs nothing only when no sibling thread remains alive. */
export const deadZombie = (status: string): boolean =>
  /^State:\s+Z/m.test(status) && Number(/^Threads:\s+(\d+)/m.exec(status)?.[1] ?? '1') <= 1;

/* The users a process runs as, by any of its ids: none for one that has gone, nor for a zombie with no live threads. */
const usersOf = (status: string | null): string[] =>
  !status || deadZombie(status) ? [] : (/^Uid:\s+(.*)$/m.exec(status)?.[1]?.trim().split(/\s+/) ?? []);

/* Every user a living process of the machine runs as. Null where the processes cannot be listed or one of them cannot be read. */
export async function liveUsers(proc: string): Promise<Set<number> | null> {
  try {
    const users = new Set<number>();
    for (const name of (await readdir(proc)).filter(entry => /^\d+$/.test(entry))) {
      for (const uid of usersOf(await statusOf(join(proc, name, 'status')))) users.add(Number(uid));
    }
    return users;
  } catch {
    return null;
  }
}

/* Why what a user owns stays this time, or null when it may go. */
async function keptFor(uid: number, walk: Walk): Promise<string | null> {
  if (!walk.remove) return `the node may not take the rights of user ${uid}`;
  const live = await (walk.live ??= liveUsers(walk.proc));
  if (!live) return 'the processes of the machine cannot be read';
  return live.has(uid) ? `a program of user ${uid} still runs` : null;
}

/* What is left of a path after its owner's removal: the folder itself, which its owner may not take from a folder of the
   node, or a link it was swapped for. Neither rmdir nor unlink follows a link. */
async function removeLast(path: string, walk: Walk): Promise<void> {
  const left = await walk.look(path).catch(() => null);
  if (!left) return;
  const gone = await (left.isDirectory() ? rmdir(path) : unlink(path)).then(() => true, () => false);
  if (!gone) walk.stays.push(`${path} stays: not all of it could be removed`);
}

/* rm with the owner's rights stops at a folder its owner made read-only, as Go makes its cache of modules, where the node's
   removal used to go through. The owner may open its own folders again, so a removal that failed opens what is in the folder
   with the same rights, following no link in it, and tries once more, all within the time given. */
const ownedRemover = (priority: LowPriority | null): Remover => async (path, as, timeoutMs) => {
  const until = Date.now() + timeoutMs, left = () => until - Date.now();
  if (await removeAs(path, as, timeoutMs, priority)) return true;
  if (left() > 0) await runAs('chmod', ['-R', 'u+rwX', '--', path], as, left(), priority);
  return left() > 0 && removeAs(path, as, left(), priority);
};
/* A part's end and an author check's: at the machine's usual priority, so that the next part does not wait behind it. */
export const removeOwned: Remover = ownedRemover(null);
/* The disk care's: last in line for the disk and the processor (#2393). */
export const removeOwnedLowly: Remover = ownedRemover(lowPriority);

/* What another user owns goes with that user's rights, once no program of theirs runs. */
async function removeTheirs(path: string, seen: Stats, walk: Walk): Promise<void> {
  const why = await keptFor(seen.uid, walk);
  if (why) {
    walk.stays.push(`${path} stays: ${why}`);
    return;
  }
  if (seen.isDirectory()) await walk.remove!(path, { uid: seen.uid, gid: seen.gid }, REMOVE_MS).catch(() => false);
  await removeLast(path, walk);
}

/* Why the node may not walk a folder of its own, or null: it is on another disk, others may write in it, or it is no longer
   the folder the node looked at, where it is now and as it was. */
async function unwalkable(path: string, real: string, seen: Stats, walk: Walk): Promise<string | null> {
  if (seen.dev !== walk.dev) return 'it is on another disk';
  if (!closed(seen, walk.node)) return 'others may write in it';
  const now = await realpath(path).catch(() => null);
  const again = await lstat(path).catch(() => null);
  const same = now === real && again?.isDirectory() && again.dev === seen.dev && again.ino === seen.ino;
  return same ? null : 'it changed while the node looked at it';
}

/* A folder of the node that a part made read-only is the node's to open again, so that what is in it can go. */
async function openUp(path: string, seen: Stats): Promise<void> {
  if ((seen.mode & 0o700) !== 0o700) await chmod(path, (seen.mode & 0o777) | 0o700).catch(() => {});
}

/* A folder of the node goes by its own walk: what is in it, then the folder. */
async function removeOwnFolder(path: string, real: string, seen: Stats, walk: Walk): Promise<void> {
  const why = await unwalkable(path, real, seen, walk);
  if (why) {
    walk.stays.push(`${path} stays: ${why}`);
    return;
  }
  await openUp(path, seen);
  await emptyFolder(path, real, walk);
  if (!walk.checking()) await rmdir(path).catch(() => {});
}

/* One entry of a folder the node walks: a link or a file of the node goes itself, never what a link points to. */
async function removeEntry(path: string, real: string, walk: Walk): Promise<void> {
  const seen = await walk.look(path).catch(() => null);
  if (!seen) return;
  if (seen.uid !== walk.node.uid) await removeTheirs(path, seen, walk);
  else if (seen.isDirectory()) await removeOwnFolder(path, real, seen, walk);
  else await unlink(path).catch(() => {});
}

/* What is in a folder the node walks, one entry at a time, until a check starts. */
async function emptyFolder(path: string, real: string, walk: Walk): Promise<void> {
  for (const name of await readdir(path).catch(() => [] as string[])) {
    if (walk.checking()) return;
    await removeEntry(join(path, name), join(real, name), walk);
  }
}

/* What a path is, null where it is not there; a look that fails otherwise fails. */
async function lookAt(look: (path: string) => Promise<Stats>, path: string): Promise<Stats | null> {
  try {
    return await look(path);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
    throw error;
  }
}

/* The folder of runs as the node finds it, never following a link: null where there is no folder, and why where it cannot
   be looked at. */
async function runsFolder(runs: string, look: (path: string) => Promise<Stats>): Promise<{ seen: Stats; real: string } | string | null> {
  let seen: Stats | null;
  try {
    seen = await lookAt(look, runs);
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
  const real = seen?.isDirectory() ? await realpath(runs).catch(() => null) : null;
  return seen && real ? { seen, real } : null;
}

/* Empties the folder of runs, which stays; what stays in it, and why, one line each. A folder of runs that others may write
   in is not walked at all, and one that cannot be looked at stays with the reason. */
export async function emptyRuns(runs: string, checking: () => boolean, options: RunsOptions = {}): Promise<string[]> {
  const look = options.look ?? lstat, node = options.node ?? own();
  const found = await runsFolder(runs, look);
  if (typeof found === 'string') return [`${runs} stays: ${found}`];
  if (!found) return [];
  if (!closed(found.seen, node)) return [`${runs} stays: others may write in it`];
  const walk: Walk = { node, proc: options.proc ?? '/proc', remove: options.remove, look, checking, dev: found.seen.dev, stays: [] };
  await openUp(runs, found.seen);
  await emptyFolder(runs, found.real, walk);
  return walk.stays;
}

/* Takes one path away from a folder of the node's own that nobody else may write in, whoever owns it: a folder of the node by
   its walk, what another user owns with that user's rights alone, once no program of theirs runs. A part's folder goes so once
   its part has ended: the stop of its user's programs looks for them once, and one that slipped past would swap a folder
   for a link while the node's own removal went through it (#2420). What stays, and why. */
export async function removeOne(path: string, options: RunsOptions = {}): Promise<string[]> {
  const look = options.look ?? lstat, node = options.node ?? own(), folder = dirname(path);
  const found = await runsFolder(folder, look);
  if (typeof found === 'string') return [`${path} stays: ${found}`];
  if (!found) return [];
  if (!closed(found.seen, node)) return [`${path} stays: others may write in ${folder}`];
  const walk: Walk = { node, proc: options.proc ?? '/proc', remove: options.remove, look, checking: () => false, dev: found.seen.dev, stays: [] };
  await removeEntry(path, join(found.real, basename(path)), walk);
  return walk.stays;
}

/* Takes a folder of runs away whole, as emptyRuns empties it and then the folder itself; what stays, and why. */
export async function removeRuns(runs: string, options: RunsOptions = {}): Promise<string[]> {
  const stays = await emptyRuns(runs, () => false, options);
  if (stays.length) return stays;
  const failed = await rmdir(runs).then(() => null, (error: NodeJS.ErrnoException) => (error.code === 'ENOENT' ? null : error));
  return failed ? [`${runs} stays: ${failed.message}`] : [];
}
