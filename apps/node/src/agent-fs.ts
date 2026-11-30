import { spawn, type ChildProcessByStdio } from 'node:child_process';
import { closeSync, constants, cpSync, fstatSync, linkSync, lstatSync, mkdirSync, openSync, readFileSync, readlinkSync, renameSync, rmSync, statSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import type { Readable, Writable } from 'node:stream';
import { fileURLToPath } from 'node:url';
import type { JobUser } from './isolation.js';

/* What the node does in an agent's home and work folder: they belong to the agents, who can put a link anywhere in them. */
export type AgentFs = {
  mkdir(path: string): Promise<void>;
  /* The file's text, or null when there is none. */
  read(path: string): Promise<string | null>;
  /* What is at the path as the agents' user sees it, links followed: a file, a folder, or nothing it can reach. */
  kind(path: string): Promise<'file' | 'dir' | null>;
  /* What stands at the path itself, a link not followed: a plain file, a folder, a link, anything else, or nothing. */
  entry(path: string): Promise<Entry | null>;
  /* The text of a plain file at the path itself, or null when there is none. Never through a link, and never waiting on a pipe
     or a device: anything else there fails at once. */
  readPlain(path: string): Promise<string | null>;
  /* Replaces the file whole, readable by the agents' user only. */
  write(path: string, data: string): Promise<void>;
  /* Takes away a file or a folder whole; a link goes, not what it points at. */
  remove(path: string): Promise<void>;
  /* Copies a folder of the node's own, such as one from the image, with its files' modes. */
  copy(from: string, to: string): Promise<void>;
  /* Moves a file or a folder whole, its links as they are, and never over anything already there, a link included. */
  move(from: string, to: string): Promise<void>;
  stop(): void;
};

export type Entry = 'file' | 'dir' | 'link' | 'other';

function entryAt(path: string): Entry | null {
  try {
    const stat = lstatSync(path);
    return stat.isSymbolicLink() ? 'link' : stat.isDirectory() ? 'dir' : stat.isFile() ? 'file' : 'other';
  } catch (err) {
    if (['ENOENT', 'ENOTDIR'].includes((err as NodeJS.ErrnoException).code ?? '')) return null;
    throw err;
  }
}

function plainText(path: string): string | null {
  let fd: number;
  try {
    fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  } catch (err) {
    const code = (err as NodeJS.ErrnoException).code;
    if (code === 'ENOENT') return null;
    if (code === 'ELOOP') throw new Error(`${path} is a link, not a plain file.`);
    throw err;
  }
  try {
    if (!fstatSync(fd).isFile()) throw new Error(`${path} is not a plain file.`);
    return readFileSync(fd, 'utf8');
  } finally {
    closeSync(fd);
  }
}

/* What already stands at a path, a link that leads nowhere too, keeps it from being moved over. A file or a link gets its
   new name in one step that fails when the name is taken; a folder can only ever be moved over an empty folder. */
function moveInto(from: string, to: string): void {
  const taken = () => new Error(`${to} is there already, so nothing was moved over it.`);
  try {
    const stat = lstatSync(from);
    if (stat.isDirectory()) {
      if (entryAt(to)) throw taken();
      renameSync(from, to);
      return;
    }
    if (stat.isSymbolicLink()) symlinkSync(readlinkSync(from), to);
    else linkSync(from, to);
  } catch (err) {
    if (['EEXIST', 'ENOTEMPTY'].includes((err as NodeJS.ErrnoException).code ?? '')) throw taken();
    throw err;
  }
  unlinkSync(from);
}

const HELPER = fileURLToPath(new URL('../hh-fs.cjs', import.meta.url));

/* A node that runs as the agents' own user does the work itself. */
export const ownFs: AgentFs = {
  async mkdir(path) {
    mkdirSync(path, { recursive: true });
  },
  async read(path) {
    try {
      return readFileSync(path, 'utf8');
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code === 'ENOENT') return null;
      throw err;
    }
  },
  async kind(path) {
    try {
      return statSync(path).isDirectory() ? 'dir' : 'file';
    } catch {
      return null;
    }
  },
  async entry(path) {
    return entryAt(path);
  },
  async readPlain(path) {
    return plainText(path);
  },
  async write(path, data) {
    const temp = `${path}.hh-${process.pid}`;
    writeFileSync(temp, data, { mode: 0o600 });
    renameSync(temp, path);
  },
  async remove(path) {
    rmSync(path, { recursive: true, force: true });
  },
  async copy(from, to) {
    cpSync(from, to, { recursive: true });
  },
  async move(from, to) {
    moveInto(from, to);
  },
  stop() {},
};

type Pending = { resolve(data: unknown): void; reject(err: Error): void };
/* A helper process and what it was asked and has not answered. */
type Helper = { child: ChildProcessByStdio<Writable, Readable, null>; pending: Map<number, Pending> };

/* A line the helper wrote: the answer to what it was asked. */
function answered(pending: Map<number, Pending>, line: string): void {
  let reply: { id: number; ok?: boolean; data?: unknown; error?: string };
  try {
    reply = JSON.parse(line);
  } catch {
    return;
  }
  const waiting = pending.get(reply.id);
  if (!waiting) return;
  pending.delete(reply.id);
  if (reply.ok) waiting.resolve(reply.data);
  else waiting.reject(new Error(reply.error ?? 'The file helper failed.'));
}

function startHelper(user: JobUser | null, gone: (ended: Helper) => void): Helper {
  const child = spawn(process.execPath, [HELPER], { ...user, env: { PATH: process.env.PATH ?? '/usr/bin:/bin' }, stdio: ['pipe', 'pipe', 'ignore'] });
  const helper: Helper = { child, pending: new Map() };
  createInterface({ input: child.stdout }).on('line', line => answered(helper.pending, line));
  const ended = () => {
    gone(helper);
    for (const [id, waiting] of helper.pending) {
      helper.pending.delete(id);
      waiting.reject(new Error('The file helper ended.'));
    }
  };
  child.on('exit', ended);
  child.on('error', ended);
  /* A request written as the helper ends fails with it, as its end rejects what waits. */
  child.stdin.on('error', () => {});
  return helper;
}

/* Why a request was let go: what its signal says. */
const stopped = (path: string, signal: AbortSignal) => {
  const reason: unknown = signal.reason;
  return new Error(`Reading ${path} stopped: ${reason instanceof Error ? reason.message : String(reason ?? 'it was aborted')}`);
};

/* One long-lived helper of a user, or of the node's own, started when first asked and again after it ends. A helper let go,
   as when what asked stops waiting, is killed with all it was asked: it answers one request at a time, so what waits behind
   one that does not end waits as long, and the agents can stop the helper of their own user (#2242). */
function helperOf(user: JobUser | null) {
  let current: Helper | null = null;
  let next = 0;
  const letGo = (helper: Helper, why: Error) => {
    if (current === helper) current = null;
    helper.child.kill('SIGKILL');
    for (const [id, waiting] of helper.pending) {
      helper.pending.delete(id);
      waiting.reject(why);
    }
  };
  return {
    ask: (op: string, path: string, more: Record<string, unknown> = {}, signal?: AbortSignal) =>
      new Promise<unknown>((resolve, reject) => {
        if (signal?.aborted) {
          reject(stopped(path, signal));
          return;
        }
        const helper = (current ??= startHelper(user, ended => { if (current === ended) current = null; }));
        const id = next++;
        const letItGo = () => letGo(helper, stopped(path, signal!));
        signal?.addEventListener('abort', letItGo, { once: true });
        const settled = () => signal?.removeEventListener('abort', letItGo);
        helper.pending.set(id, { resolve: data => { settled(); resolve(data); }, reject: err => { settled(); reject(err); } });
        helper.child.stdin.write(JSON.stringify({ id, op, path, ...more }) + '\n');
      }),
    stop() {
      if (current) letGo(current, new Error('The file helper was stopped.'));
    },
  };
}

const entryOf = (data: unknown): Entry | null => data === 'file' || data === 'dir' || data === 'link' || data === 'other' ? data : null;
const textOf = (data: unknown): string | null => typeof data === 'string' ? data : null;

/* A node that runs as root asks one long-lived helper of the agents' user, started again if it ends. */
export function agentFs(user: JobUser): AgentFs {
  const { ask, stop } = helperOf(user);

  return {
    mkdir: async path => void (await ask('mkdir', path)),
    read: async path => textOf(await ask('read', path)),
    kind: async path => {
      const data = await ask('kind', path);
      return data === 'file' || data === 'dir' ? data : null;
    },
    entry: async path => entryOf(await ask('entry', path)),
    readPlain: async path => textOf(await ask('readPlain', path)),
    write: async (path, data) => void (await ask('write', path, { data })),
    remove: async path => void (await ask('remove', path)),
    copy: async (from, to) => void (await ask('copy', to, { from })),
    move: async (from, to) => void (await ask('move', to, { from })),
    stop,
  };
}

/* What the node reads of a repository a check runs in (#2242): its agents' files, who can put a link, a pipe or a device
   anywhere in them. A helper reads them as the agents' user, never the node itself, so no file the agents may not read
   reaches them and nothing there holds the node up. It follows no link below the folder it is given, reads plain files
   only, and no more of one than max bytes. Each request ends when its signal does: the helper goes, and the next request
   starts another. */
export type RepositoryFiles = {
  /* What stands at the path itself, a link not followed; null for nothing, or what the user cannot reach. */
  entry(path: string, signal?: AbortSignal): Promise<Entry | null>;
  /* The plain files below the path, or the path itself when it is one, none of .git or node_modules; none at all behind a
     link or outside under. Fails past max files and folders. */
  files(path: string, under: string, max: number, signal?: AbortSignal): Promise<string[]>;
  /* The text of a plain file below under, or null when there is none. */
  readWithin(path: string, under: string, max: number, signal?: AbortSignal): Promise<string | null>;
  /* The SHA-256 of each file, each as readWithin reads it, and of no more than budget bytes of them all. */
  digests(paths: readonly string[], under: string, max: number, budget?: number, signal?: AbortSignal): Promise<string[]>;
  stop(): void;
};

/* A helper of user, or of the node's own user. */
export function repositoryFiles(user: JobUser | null): RepositoryFiles {
  const { ask, stop } = helperOf(user);
  const strings = (data: unknown) => data as string[];
  return {
    entry: async (path, signal) => entryOf(await ask('reach', path, {}, signal)),
    files: async (path, under, max, signal) => strings(await ask('files', path, { under, max }, signal)),
    readWithin: async (path, under, max, signal) => textOf(await ask('readWithin', path, { under, max }, signal)),
    digests: async (paths, under, max, budget, signal) => strings(await ask('digests', under, { paths, under, max, ...(budget === undefined ? {} : { budget }) }, signal)),
    stop,
  };
}
