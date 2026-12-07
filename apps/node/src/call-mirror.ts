import { createHash } from 'node:crypto';
import { existsSync, readdirSync, statSync } from 'node:fs';
import { readdir, stat } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { repoFolder, type Workspace } from '@hornhoof/protocol';
import { ownFs, type AgentFs } from './agent-fs.js';
import { folderBytes } from './disk/clean.js';
import type { JobUser } from './isolation.js';
import { gitEnv, GitPreparationError, gitRunEnv, prepareRepo, realGit, type Git } from './workspace.js';

/* The clones of one-shot calls come from a mirror of the repository that the node keeps: one download brings the host's
   commits to the node, however many calls start at once, and each call's clone links the mirror's objects instead of
   holding its own. The clone stays whole when the mirror changes or goes. */

type Repo = NonNullable<Workspace['repo']>;
type Owner = { user: JobUser | null; home: string | null };

export const mirrorsFolder = (dir: string) => join(dir, 'work', '.git-mirrors');
/* How long a mirror no call takes a clone from stays. */
export const MIRROR_IDLE_MS = 7 * 24 * 60 * 60_000;
const RETRY_PAUSE_MS = 5_000;
/* Written in a mirror at each clone from it, so its time says when it was last used. */
const USED = 'hh-used';
const REFS = ['+refs/heads/*:refs/heads/*', '+refs/tags/*:refs/tags/*'];
/* A mirror's upkeep stays inside the command that starts it, so it never runs under a clone. */
const IN_STEP = ['-c', 'gc.autoDetach=false', '-c', 'maintenance.autoDetach=false'];
/* What fails the same way however often it is tried: no access, no such repository or branch, no room. */
const LASTING = /authentication failed|could not read (?:username|password)|terminal prompts disabled|repository .* (?:not found|does not exist)|does not appear to be a git repository|remote branch .* not found|couldn't find remote ref|access denied|permission denied|returned error: 40[134]|no space left on device|disk quota exceeded/i;
/* What a mirror does not get over by itself, such as a lock a killed git left, so it is made anew. */
const BROKEN = /\.lock': File exists|is corrupt|bad object|missing (?:blob|tree|commit)|unable to read (?:tree|sha1)|not a git repository/i;

type Trying = {
  signal: AbortSignal;
  pauseMs: number;
  log: (line: string) => void;
  /* Takes away what the failed try left, going by what git said. */
  clear: (stderr: string) => Promise<void>;
};

const pause = (ms: number, signal: AbortSignal) =>
  new Promise<void>((done, failed) => {
    const leave = () => {
      clearTimeout(timer);
      failed(signal.reason as Error);
    };
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', leave);
      done();
    }, ms);
    signal.addEventListener('abort', leave, { once: true });
    if (signal.aborted) leave();
  });

/* Runs a step of the preparation, and once more after a failure that may pass. */
async function twice<T>(step: () => Promise<T>, { signal, pauseMs, log, clear }: Trying): Promise<T> {
  try {
    return await step();
  } catch (err) {
    if (signal.aborted || !(err instanceof GitPreparationError) || LASTING.test(err.outcome.stderr)) throw err;
    log(`${err.message} Trying once more.`);
    await pause(pauseMs, signal);
    await clear(err.outcome.stderr);
    return step().catch((again: unknown) => {
      signal.throwIfAborted();
      throw new Error(`Tried twice. ${again instanceof Error ? again.message : String(again)}`, { cause: again });
    });
  }
}

/* A download into a mirror, and the calls and later downloads that wait for it. */
type Download = { done: Promise<void>; stop: AbortController; waiting: number; forget: () => void };
/* turns: what runs in the mirror, one after another. queued and running: its downloads, by the token they go with. calls: how
   many calls wait for one of them. */
type Mirror = { turns: Promise<unknown>; busy: number; queued: Map<string, Download>; running: Map<string, Download>; calls: number };

const mirrors = new Map<string, Mirror>();

function mirrorAt(path: string): Mirror {
  const known = mirrors.get(path);
  if (known) return known;
  const mirror: Mirror = { turns: Promise.resolve(), busy: 0, queued: new Map(), running: new Map(), calls: 0 };
  mirrors.set(path, mirror);
  return mirror;
}

/* One thing at a time in a mirror: a download into it, a clone from it, its removal. A caller that leaves while it waits
   does nothing there. */
function inTurn<T>(mirror: Mirror, signal: AbortSignal, work: () => Promise<T>): Promise<T> {
  mirror.busy += 1;
  return new Promise((resolve, reject) => {
    let began = false;
    const leave = () => {
      if (!began) reject(signal.reason as Error);
    };
    signal.addEventListener('abort', leave, { once: true });
    const done = mirror.turns.then(() => {
      signal.throwIfAborted();
      began = true;
      return work();
    });
    mirror.turns = done.catch(() => {}).finally(() => { mirror.busy -= 1; });
    void done.then(resolve, reject).finally(() => signal.removeEventListener('abort', leave));
    if (signal.aborted) leave();
  });
}

/* Waits for a download. The last one to leave it unfinished calls it off. */
function waitFor(download: Download, signal: AbortSignal): Promise<void> {
  download.waiting += 1;
  return new Promise<void>((resolve, reject) => {
    const leave = () => reject(signal.reason as Error);
    signal.addEventListener('abort', leave, { once: true });
    void download.done.then(resolve, reject).finally(() => signal.removeEventListener('abort', leave));
    if (signal.aborted) leave();
  }).finally(() => {
    download.waiting -= 1;
    if (download.waiting || !signal.aborted) return;
    download.forget();
    download.stop.abort(signal.reason);
  });
}

/* A download that begins after the caller came, shared with every caller that comes before it begins. It waits for the one
   that runs, and fails with it: a repository that cannot be had starts none of the calls that wait for it. */
function nextDownload(mirror: Mirror, key: string, update: (signal: AbortSignal) => Promise<void>): Download {
  const queued = mirror.queued.get(key);
  if (queued) return queued;
  const before = mirror.running.get(key);
  const download: Download = {
    done: Promise.resolve(),
    stop: new AbortController(),
    waiting: 0,
    forget: () => {
      for (const downloads of [mirror.queued, mirror.running]) if (downloads.get(key) === download) downloads.delete(key);
    },
  };
  const { signal } = download.stop;
  mirror.queued.set(key, download);
  download.done = (async () => {
    if (before) await waitFor(before, signal);
    await inTurn(mirror, signal, () => {
      mirror.queued.delete(key);
      mirror.running.set(key, download);
      return update(signal);
    });
  })().finally(download.forget);
  download.done.catch(() => {});
  return download;
}

export type CallRepoOptions = {
  /* Where the node keeps its mirrors; null where each call runs as a user of its own, who shares nothing. */
  mirrors: string | null;
  jobId: string;
  /* The files of the call's user. */
  fs?: AgentFs;
  git?: Git;
  signal: AbortSignal;
  log: (line: string) => void;
  retryPauseMs?: number;
  /* The call only reads the code and the diff of its branch (#2332): its clone holds only the folders the branch changed. */
  read?: boolean;
};

type Preparing = Required<Omit<CallRepoOptions, 'mirrors'>> & { workDir: string; repo: Repo; owner: Owner; path: string; mirror: Mirror };

/* git in a call's clone. */
type CloneRun = (args: string[], cwd: string) => Promise<string>;

/* A reading call's clone holds only the folders its branch changed against the host's default branch, and the files at its
   top; git shows every other file of every revision. Where what the branch changed cannot be told, as with no default
   branch or none in common with it, or git cannot narrow the clone so, it holds every file, as any call's. A folder's name
   may read as a pattern, such as app/[slug]: git is told it is a folder (--skip-checks). */
async function readingOnly(run: CloneRun, target: string): Promise<void> {
  const base = await run(['merge-base', 'refs/remotes/origin/HEAD', 'HEAD'], target).catch(() => '');
  const changed = base ? await run(['diff', '--name-only', '-z', base, 'HEAD', '--'], target).catch(() => null) : null;
  if (changed === null) return;
  const folders = [...new Set(changed.split('\0').filter(Boolean).map(path => dirname(path)).filter(folder => folder !== '.'))];
  await run(['sparse-checkout', 'set', '--cone', '--skip-checks', '--', ...folders], target).catch(() => run(['sparse-checkout', 'disable'], target));
}

/* What a killed git left half downloaded takes room for nothing. */
async function dropHalfDownloads(path: string, fs: AgentFs): Promise<void> {
  const packs = join(path, 'objects', 'pack');
  for (const name of await readdir(packs).catch(() => [] as string[])) if (name.startsWith('tmp_')) await fs.remove(join(packs, name));
}

/* Brings the mirror up to the host's branches and tags, made first where there is none. A new one gets its name only once
   it is whole. */
async function update({ path, repo, owner, git, fs, retryPauseMs, log }: Preparing, signal: AbortSignal): Promise<void> {
  const root = join(path, '..'), fresh = `${path}.new`;
  const run = (args: string[], cwd: string) => git(args, { cwd, user: owner.user, env: gitRunEnv(owner, gitEnv(repo), root), watched: true, signal });
  const make = async () => {
    await fs.remove(fresh);
    await run(['clone', '--bare', '--progress', '--template=', '--', repo.url, fresh], root).catch(async (err: unknown) => {
      await fs.remove(fresh);
      throw err;
    });
    await fs.move(fresh, path);
  };
  await twice(async () => {
    await dropHalfDownloads(path, fs);
    if (existsSync(path)) await run([...IN_STEP, 'fetch', '--progress', '--prune', '--', repo.url, ...REFS], path);
    else await make();
  }, { signal, pauseMs: retryPauseMs, log, clear: async stderr => { if (BROKEN.test(stderr)) await fs.remove(path); } });
}

/* A download goes with one call's token, and only calls with that token share it. */
async function download(preparing: Preparing): Promise<void> {
  preparing.mirror.calls += 1;
  try {
    await waitFor(nextDownload(preparing.mirror, preparing.repo.token, signal => update(preparing, signal)), preparing.signal);
  } finally {
    preparing.mirror.calls -= 1;
  }
}

const mirrorPath = (root: string, url: string) => join(root, `${createHash('sha256').update(url).digest('hex')}.git`);

/* How many calls wait for a download into the node's mirror of a repository, as a test waits for a batch to gather. */
export const callsWaiting = (root: string, url: string) => mirrors.get(mirrorPath(root, url))?.calls ?? 0;

/* What a call's clone held when it came: where it stood, and the host's tags, apart from the tags of the clone, so a tag the
   call makes later is its own work and one that came with the clone is not (call-folder.ts). */
export const CLONED = 'refs/hh/cloned', CLONE_TAGS = 'refs/hh/clone-tags';
async function markCloned(target: string, workDir: string, repo: Repo, owner: Owner, git: Git, signal: AbortSignal): Promise<void> {
  const run = (args: string[]) => git(args, { cwd: target, user: owner.user, env: gitRunEnv(owner, gitEnv({ url: repo.url, token: '' }), workDir), signal });
  await run(['update-ref', CLONED, 'HEAD']);
  await run(['fetch', '--quiet', '--no-tags', '.', `+refs/tags/*:${CLONE_TAGS}/*`]);
}

/* One object file of a repository, a pack before a loose one, by its path among the objects. */
function anObject(objects: string): string | null {
  const names = (folder: string) => (existsSync(folder) ? readdirSync(folder) : []);
  for (const sub of ['pack', ...names(objects).filter(name => /^[0-9a-f]{2}$/.test(name))]) {
    const [name] = names(join(objects, sub));
    if (name) return join(sub, name);
  }
  return null;
}

/* git copies the objects, saying nothing, where it cannot link them: says why the clone's are copies, or null for links. */
function whyCopied(mirror: string, clone: string): string | null {
  const object = anObject(join(mirror, 'objects'));
  if (!object) return null;
  const from = statSync(join(mirror, 'objects', object)), to = statSync(join(clone, '.git', 'objects', object), { throwIfNoEntry: false });
  if (to && to.dev === from.dev && to.ino === from.ino) return null;
  return statSync(mirror).dev === statSync(clone).dev ? 'the filesystem did not take the links' : 'they are on different filesystems';
}

async function cloneFromMirror(preparing: Preparing, target: string): Promise<void> {
  const { workDir, repo, owner, path, mirror, git, fs, signal, log, jobId } = preparing;
  const run = (args: string[], cwd: string, env = gitEnv({ url: repo.url, token: '' })) => git(args, { cwd, user: owner.user, env: gitRunEnv(owner, env, workDir), watched: true, signal });
  await twice(async () => {
    await inTurn(mirror, signal, async () => {
      await run(['clone', '--progress', '--no-checkout', '--branch', repo.branch, '--', path, target], workDir);
      const copied = whyCopied(path, target);
      if (copied) log(`The clone of one-shot call ${jobId} holds copies of the objects of the node's mirror, not links to them: ${copied}.`);
      await fs.write(join(path, USED), '');
    });
    /* The files come out of a clone already pointed at its host, with the way to reach it: a filter may get files there. */
    await run(['remote', 'set-url', 'origin', repo.url], target);
    if (preparing.read) await readingOnly(run, target);
    await run(['checkout', '--progress', '--force', 'HEAD', '--'], target, gitEnv(repo));
  }, {
    signal, log, pauseMs: preparing.retryPauseMs,
    clear: async stderr => {
      await fs.remove(target);
      if (!BROKEN.test(stderr)) return;
      await inTurn(mirror, signal, () => fs.remove(path));
      await download(preparing);
    },
  });
}

/* The repository of a one-shot call, in its folder: cloned from the node's mirror, which was brought up to date after the
   call came, then pointed at its host as any clone of the node's. Returns what the program needs to reach the host. */
export async function prepareCallRepo(workDir: string, repo: Repo, owner: Owner, { mirrors: root, jobId, fs = ownFs, git = realGit, signal, log, retryPauseMs = RETRY_PAUSE_MS, read = false }: CallRepoOptions): Promise<Record<string, string>> {
  const target = join(workDir, repoFolder(repo.url));
  const pointed = () => prepareRepo(workDir, repo, owner, git, signal);
  if (existsSync(target)) return pointed();
  if (!root) {
    const env = await twice(pointed, { signal, log, pauseMs: retryPauseMs, clear: () => fs.remove(target) });
    if (read) await readingOnly((args, cwd) => git(args, { cwd, user: owner.user, env: gitRunEnv(owner, gitEnv({ url: repo.url, token: '' }), workDir), signal }), target);
    await markCloned(target, workDir, repo, owner, git, signal);
    return env;
  }
  const path = mirrorPath(root, repo.url);
  const preparing: Preparing = { workDir, repo, owner, path, mirror: mirrorAt(path), jobId, fs, git, signal, log, retryPauseMs, read };
  await download(preparing);
  await cloneFromMirror(preparing, target);
  await markCloned(target, workDir, repo, owner, git, signal);
  return pointed();
}

async function removeIdle(path: string, remove: AgentFs['remove'], now: number): Promise<number> {
  const used = await stat(join(path, USED)).catch(() => stat(path)).catch(() => stat(`${path}.new`));
  if (now - used.mtimeMs < MIRROR_IDLE_MS) return 0;
  let freed = 0;
  for (const folder of [path, `${path}.new`]) {
    freed += await folderBytes(folder);
    await remove(folder);
  }
  return freed;
}

/* A mirror no call took a clone from for MIRROR_IDLE_MS goes, with what a download left half made beside it; one at work
   stays. Says how many bytes that freed. */
export async function expireMirrors(dir: string, remove: AgentFs['remove'] = ownFs.remove, now = Date.now()): Promise<number> {
  const root = mirrorsFolder(dir);
  const names = await readdir(root).catch(() => [] as string[]);
  let freed = 0;
  for (const name of new Set(names.map(each => each.replace(/\.new$/, '')))) {
    const path = join(root, name), mirror = mirrorAt(path);
    if (!mirror.busy) freed += await inTurn(mirror, new AbortController().signal, () => removeIdle(path, remove, now));
  }
  return freed;
}
