import { realpathSync } from 'node:fs';
import { lstat, readdir } from 'node:fs/promises';
import { join, relative } from 'node:path';
import { folderBytes } from './disk/clean.js';
import { dropDependencies } from './disk/dependencies.js';
import { treesOf, type CloneRun } from './task-copies.js';

/* The folders of one-shot calls, one for each call, in which it starts from nothing. */
export const callsFolder = (dir: string) => join(dir, 'work', 'calls');
export const callFolder = (dir: string, jobId: string) => join(callsFolder(dir), jobId);

/* The folders right in a folder, a link never among them. */
async function foldersIn(path: string): Promise<string[]> {
  const entries = await readdir(path, { withFileTypes: true }).catch(() => []);
  return entries.filter(entry => entry.isDirectory()).map(entry => join(path, entry.name));
}

/* The repositories and worktrees in a call's folder: the folder itself and the folders right in it that git knows. */
async function repositoriesIn(folder: string): Promise<string[]> {
  const found: string[] = [];
  for (const path of [folder, ...(await foldersIn(folder)).sort()]) if (await lstat(join(path, '.git')).catch(() => null)) found.push(path);
  return found;
}

const nameIn = (folder: string, path: string) => (path === folder ? '.' : `./${relative(folder, path)}`);
const firstLine = (err: unknown) => (err instanceof Error ? err.message : String(err)).split('\n')[0]!;

/* What a worktree holds that is on no remote: changes, or commits on its branches or where it stands. A tag that came with
   the clone is no work. */
async function heldIn(git: CloneRun, tree: string): Promise<string | null> {
  if (await git(['status', '--porcelain', '--ignore-submodules=none'], tree)) return 'has changes that are not committed';
  const head = await git(['rev-parse', '--verify', '--quiet', 'HEAD'], tree).catch(() => '');
  if (!head && !(await git(['for-each-ref', '--count=1', 'refs/heads'], tree))) return null;
  const ahead = await git(['rev-list', '--count', ...(head ? ['HEAD'] : []), '--branches', '--not', '--remotes'], tree);
  if (ahead === '0') return null;
  if (!/^\d+$/.test(ahead)) return 'holds commits git could not count';
  return `has ${ahead === '1' ? '1 commit that is' : `${ahead} commits that are`} not on the remote`;
}

async function heldByRepository(git: CloneRun, folder: string, repository: string, seen: Set<string>): Promise<string | null> {
  if (await git(['stash', 'list'], repository)) return `${nameIn(folder, repository)} has stashed changes`;
  const trees = treesOf(await git(['worktree', 'list', '--porcelain', '-z'], repository)).filter(tree => !tree.prunable && !seen.has(tree.path));
  for (const { path } of trees) {
    seen.add(path);
    const held = await heldIn(git, path);
    if (held) return `${nameIn(folder, path)} ${held}`;
  }
  return null;
}

/* Why a call's folder stays: work in it that is on no remote, or that git could not say there is none. Null when nothing
   in it would be lost. git: null where it would run as root, and then nothing is looked at. */
async function unpushedWork(folder: string, git: CloneRun | null): Promise<string | null> {
  const seen = new Set<string>();
  for (const repository of await repositoriesIn(folder)) {
    if (!git) return `git would run there as root, so what ${nameIn(folder, repository)} holds was not looked at`;
    const held = await heldByRepository(git, folder, repository, seen).catch((err: unknown) => `git could not look at ${nameIn(folder, repository)}: ${firstLine(err)}`);
    if (held) return held;
  }
  return null;
}

const real = (path: string) => {
  try {
    return realpathSync(path);
  } catch {
    return path;
  }
};

type Clearing = {
  /* Whether the call's program ran: before it does, nothing in the folder is work. */
  started: boolean;
  git: CloneRun | null;
  remove: (path: string) => Promise<void>;
};

/* Removes the folder of a call that ended, unless it holds work no remote has. Says why it stays, or null once it is gone. */
export async function clearCallFolder(folder: string, { started, git, remove }: Clearing): Promise<string | null> {
  /* git names worktrees by their real paths. */
  const kept = started ? await unpushedWork(real(folder), git) : null;
  if (!kept) await remove(folder);
  return kept;
}

/* The folders of calls that run no longer and were left, such as by a restart of the node: each goes as at its call's end.
   One that stays for its work loses only its installed dependencies, and the node's log names it once. */
export function leftCallFolders(dir: string, git: CloneRun, remove: Clearing['remove'], log: (line: string) => void): (running: () => ReadonlySet<string>) => Promise<number> {
  const told = new Set<string>();
  const clear = async (folder: string, jobId: string): Promise<number> => {
    const bytes = await folderBytes(folder);
    const kept = await clearCallFolder(folder, { started: true, git, remove });
    if (!kept) return bytes;
    let freed = 0;
    for (const repository of await repositoriesIn(folder)) freed += await dropDependencies(repository, git).catch(() => 0);
    if (!told.has(jobId)) log(`Kept the folder of one-shot call ${jobId} at ${folder}: ${kept}.`);
    told.add(jobId);
    return freed;
  };
  return async running => {
    let freed = 0;
    for (const folder of await foldersIn(callsFolder(dir))) {
      const jobId = relative(callsFolder(dir), folder);
      if (running().has(jobId)) continue;
      freed += await clear(folder, jobId).catch((err: unknown) => {
        log(`The folder of one-shot call ${jobId} could not be removed: ${firstLine(err)}`);
        return 0;
      });
    }
    return freed;
  };
}
