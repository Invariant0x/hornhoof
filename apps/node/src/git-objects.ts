import { createHash } from 'node:crypto';
import { statSync } from 'node:fs';
import { lstat, readdir, readFile, realpath, stat } from 'node:fs/promises';
import { basename, dirname, join, sep } from 'node:path';
import { RepositoryScope } from '@hornhoof/protocol';
import type { AgentFs } from './agent-fs.js';
import { folderBytes } from './disk/clean.js';

/* #2327: the clones of a node's agents may take the Git objects they share from one store of the node, a bare repository
   for each repository and access boundary (the turn's repositoryScope: company, the department that owns the repository,
   and its address). A clone reads the store's objects through objects/info/alternates and keeps all else of its own: its
   files, index, branches, settings, hooks and the objects it makes or fetches itself. The store holds no token: the node
   fetches into it with the turn's own, which git asks for through GIT_ASKPASS as in any clone, and a clone links to it only
   after such a fetch went through, so the host itself said that turn may read the repository.
   The store loses no object while it stands: its git keeps unreachable objects for ever, in a cruft pack, so a branch gone
   on the host stays whole in every clone that still stands on it. The store goes whole, in the node's disk care, once no
   clone in the agents' folders links it and no turn used it for STORE_IDLE_MS.
   The machine's owner turns it on with HORNHOOF_GIT_OBJECTS=shared; separate gives each linked clone its objects back at its
   next turn. Unset, the node clones as before. */

export type GitObjectsMode = 'off' | 'shared' | 'separate';

export function gitObjectsMode(env: Record<string, string | undefined>): GitObjectsMode {
  const value = env.HORNHOOF_GIT_OBJECTS;
  return value === 'shared' || value === 'separate' ? value : 'off';
}

export const storesFolder = (dir: string) => join(dir, 'work', '.git-objects');
/* How often the turns of linked clones bring the store up to the host. */
export const STORE_FRESH_MS = 60 * 60_000;
/* How long a store no clone links and no turn used stays. */
export const STORE_IDLE_MS = 7 * 24 * 60 * 60_000;
/* Written in a store at each fetch into it, and at each turn that uses it. */
const FETCHED = 'hh-fetched', USED = 'hh-used';
/* A store keeps every object it ever had, and does its upkeep inside the command that starts it. */
const SETTINGS = [['gc.pruneExpire', 'never'], ['gc.cruftPacks', 'true'], ['gc.autoDetach', 'false'], ['maintenance.autoDetach', 'false']] as const;
const REFS = ['+refs/heads/*:refs/heads/*', '+refs/tags/*:refs/tags/*'];

/* root: where the stores of the turn's user are. */
export type SharedObjects = { mode: GitObjectsMode; root: string; scope: RepositoryScope; fs: AgentFs; log: (line: string) => void };

type Run = (args: string[], cwd: string, how?: { watched?: boolean; signal?: AbortSignal }) => Promise<string>;
/* The clone a turn gets ready: where it is, as the agent's folder names it, and how git runs there. */
export type Place = { url: string; target: string; run: Run; signal?: AbortSignal };

const message = (err: unknown) => (err instanceof Error ? err.message : String(err)).split('\n').map(line => line.trim()).filter(Boolean).join(' ');
const named = ({ target }: Place) => `./${basename(target)} for ${basename(dirname(target))}`;
const alternatesOf = (target: string) => join(target, '.git', 'objects', 'info', 'alternates');
const objectsOf = (store: string) => join(store, 'objects');
/* git writes the real path of a store in a clone's alternates, so paths are compared as they really are. */
const real = (path: string) => realpath(path).catch(() => path);

function hasLogin(url: string): boolean {
  try {
    const parsed = new URL(url);
    return Boolean(parsed.username || parsed.password);
  } catch {
    return true;
  }
}

/* The store of the repository within the turn's access boundary, or why there is none. */
function storePath({ root, scope }: SharedObjects, url: string): { path: string } | { why: string } {
  if (!RepositoryScope.safeParse(scope).success || createHash('sha256').update(url).digest('hex') !== scope.repoUrlHash) return { why: `the access boundary the turn names is not that of ${url}` };
  if (hasLogin(url)) return { why: 'its address carries a login' };
  return { path: join(root, scope.companyId, scope.repositoryOwnerId, `${scope.repoUrlHash}.git`) };
}

/* One thing at a time writes in a store. */
const queues = new Map<string, Promise<unknown>>();
function inTurn<T>(path: string, work: () => Promise<T>): Promise<T> {
  const done = (queues.get(path) ?? Promise.resolve()).then(work);
  const settled = done.catch(() => {});
  queues.set(path, settled);
  void settled.then(() => {
    if (queues.get(path) === settled) queues.delete(path);
  });
  return done;
}

/* Makes the store where there is none, and brings it up to the host's branches and tags with the turn's token. */
async function fetchInto(path: string, objects: SharedObjects, { url, run, signal }: Place): Promise<void> {
  const kind = await objects.fs.entry(path);
  if (kind !== null && kind !== 'dir') throw new Error(`${path} is not a folder`);
  if (kind === null) {
    await objects.fs.mkdir(dirname(path));
    await run(['init', '--bare', '--quiet', '--template=', '--', path], dirname(path), { signal });
  }
  for (const [key, value] of SETTINGS) await run(['config', key, value], path, { signal });
  await run(['fetch', '--progress', '--prune', '--no-write-fetch-head', '--', url, ...REFS], path, { watched: true, signal });
  await objects.fs.write(join(path, FETCHED), '');
}

const fetched = (path: string, objects: SharedObjects, place: Place) => inTurn(path, () => fetchInto(path, objects, place));

/* The store a new clone takes its objects from, brought up to the host by the turn, or null where it takes none. */
async function readyStore(objects: SharedObjects, place: Place): Promise<string | null> {
  const store = storePath(objects, place.url);
  try {
    if ('why' in store) throw new Error(store.why);
    await fetched(store.path, objects, place);
    await objects.fs.write(join(store.path, USED), '');
    return store.path;
  } catch (err) {
    place.signal?.throwIfAborted();
    objects.log(`Cloned ${named(place)} with objects of its own, not from the node's store: ${message(err)}.`);
    return null;
  }
}

/* A new clone: from the host, with the objects the store has, or plain where the store cannot be had. clone: runs git clone
   with what it is given more. */
export async function cloneShared(objects: SharedObjects, place: Place, clone: (more: string[]) => Promise<unknown>): Promise<void> {
  const store = objects.mode === 'shared' ? await readyStore(objects, place) : null;
  if (!store) return void (await clone([]));
  try {
    await clone(['--reference', store]);
  } catch (err) {
    place.signal?.throwIfAborted();
    objects.log(`Cloned ${named(place)} with objects of its own: the clone from the node's store failed: ${message(err)}.`);
    await objects.fs.remove(place.target);
    await clone([]);
  }
}

/* The stores a clone reads, by the lines of its alternates. */
async function linksOf(fs: AgentFs, target: string): Promise<string[]> {
  return ((await fs.readPlain(alternatesOf(target))) ?? '').split('\n').map(line => line.trim()).filter(Boolean);
}

const stale = (path: string) => (statSync(join(path, FETCHED), { throwIfNoEntry: false })?.mtimeMs ?? 0) + STORE_FRESH_MS <= Date.now();

/* A linked clone's turn brings the store up to the host once an hour; what keeps it from that only goes to the log. */
async function freshen(store: string, objects: SharedObjects, place: Place): Promise<void> {
  await objects.fs.write(join(store, USED), '');
  if (!stale(store)) return;
  await fetched(store, objects, place).catch((err: unknown) => {
    place.signal?.throwIfAborted();
    objects.log(`The node's store of ${named(place)} could not be brought up to the host: ${message(err)}.`);
  });
}

/* A plain clone reads the store from now on, and keeps only the objects that are its own. */
async function link(store: string, objects: SharedObjects, place: Place): Promise<void> {
  await fetched(store, objects, place);
  await objects.fs.write(join(store, USED), '');
  await objects.fs.write(alternatesOf(place.target), `${await real(objectsOf(store))}\n`);
  await place.run(['repack', '-a', '-d', '-l', '-q'], place.target, { watched: true, signal: place.signal });
  objects.log(`Linked ${named(place)} to the node's store of its objects: it keeps only its own now.`);
}

/* A linked clone takes every object it needs into its own packs and stops reading the store, once it proves whole without. */
async function separate(objects: SharedObjects, place: Place): Promise<void> {
  const file = alternatesOf(place.target), off = `${file}.hh-off`;
  await place.run(['repack', '-a', '-d', '-q'], place.target, { watched: true, signal: place.signal });
  await objects.fs.move(file, off);
  try {
    await place.run(['fsck', '--connectivity-only', '--no-dangling', '--no-progress'], place.target, { watched: true, signal: place.signal });
  } catch (err) {
    await objects.fs.move(off, file);
    throw err;
  }
  await objects.fs.remove(off);
  objects.log(`Gave ${named(place)} all its objects back: it reads the node's store no more.`);
}

async function keep(objects: SharedObjects, place: Place): Promise<void> {
  const links = await Promise.all((await linksOf(objects.fs, place.target)).map(real));
  if (objects.mode === 'separate') {
    const root = await real(objects.root);
    if (links.some(line => line.startsWith(`${root}${sep}`))) await separate(objects, place);
    return;
  }
  const store = storePath(objects, place.url);
  if (objects.mode !== 'shared' || 'why' in store) return;
  if (links.includes(await real(objectsOf(store.path)))) await freshen(store.path, objects, place);
  else if (!links.length) await link(store.path, objects, place);
}

/* An existing clone at its turn: linked to the store, given its objects back, or left as it is, as the setting says. What
   fails leaves the clone whole and the turn going, and goes to the log. */
export async function keepShared(objects: SharedObjects, place: Place): Promise<void> {
  await keep(objects, place).catch((err: unknown) => {
    place.signal?.throwIfAborted();
    objects.log(`Left the objects of ${named(place)} as they were: ${message(err)}.`);
  });
}

async function folders(path: string): Promise<string[]> {
  return (await readdir(path, { withFileTypes: true }).catch(() => [])).filter(entry => entry.isDirectory()).map(entry => join(path, entry.name));
}

/* The stores the clones in the agents' folders read, one and two levels down, as their alternates name them. */
async function linkedStores(dir: string): Promise<Set<string>> {
  const linked = new Set<string>();
  const note = async (clone: string) => {
    if (!(await lstat(join(clone, '.git')).catch(() => null))?.isDirectory()) return;
    for (const line of (await readFile(alternatesOf(clone), 'utf8').catch(() => '')).split('\n')) if (line.trim()) linked.add(await real(line.trim()));
  };
  for (const agent of await folders(join(dir, 'work', 'agents'))) {
    for (const clone of await folders(agent)) {
      await note(clone);
      for (const inner of await folders(clone)) await note(inner);
    }
  }
  return linked;
}

/* Every store of the node, by its path: <root>/<user>/<company>/<owner>/<hash>.git. */
async function stores(dir: string): Promise<string[]> {
  let level = [storesFolder(dir)];
  for (let depth = 0; depth < 3; depth++) level = (await Promise.all(level.map(folders))).flat();
  return (await Promise.all(level.map(folders))).flat().filter(path => path.endsWith('.git'));
}

const lastUse = async (store: string) => (await stat(join(store, USED)).catch(() => stat(store))).mtimeMs;

/* A store no clone links and no turn used for STORE_IDLE_MS goes; one at work stays. Says how many bytes that freed. */
export async function expireStores(dir: string, remove: AgentFs['remove'], now = Date.now()): Promise<number> {
  const all = await stores(dir);
  if (!all.length) return 0;
  const linked = await linkedStores(dir);
  let freed = 0;
  for (const store of all) {
    if (queues.has(store) || linked.has(await real(objectsOf(store))) || now - (await lastUse(store)) < STORE_IDLE_MS) continue;
    const bytes = await folderBytes(store).catch(() => 0);
    await remove(store);
    freed += bytes;
  }
  return freed;
}
