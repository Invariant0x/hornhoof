import { execFile } from 'node:child_process';
import { lstatSync, readFileSync, realpathSync, renameSync, writeFileSync } from 'node:fs';
import { lstat, readdir, readFile, rm } from 'node:fs/promises';
import { join, relative, sep } from 'node:path';
import type { JobUser } from '../isolation.js';
import { keepReason, treesOf, type CloneRun, type KeptWhy } from '../task-copies.js';
import { folderBytes } from './clean.js';
import { DISK_GB } from './state.js';

/* Why an agent's folder stays: where in it (a clone or worktree by its folder, or '.' for the folder itself), and what
   of it is on no remote. */
export type FolderStay = { why: KeptWhy; reason: string; path: string; ignored?: string[] };

/* What the node writes in an agent's folder for its program at each turn, which the next turn writes again: its standing
   words, tools and context at the top (.hh-*), the notes file programs other than Claude read, and the tool settings of
   Antigravity and Kimi. The skills it placed it names in .hh-skills.json. */
const NODE_FILES = ['AGENTS.md', '.agents/mcp_config.json', '.agents/hooks.json', '.kimi-code/mcp.json'];
const PLACED = '.hh-skills.json';
const SKILL = /^\.(?:claude|agents)\/skills\/[a-z][a-z0-9-]{0,63}$/;
/* How many of the agent's own files a folder that stays for them names. */
const NAMED_MAX = 20;

const real = (path: string): string | null => {
  try {
    return realpathSync(path);
  } catch {
    return null;
  }
};

const failure = (err: unknown) => (err instanceof Error ? err.message : String(err)).split('\n').map(line => line.trim()).find(Boolean) ?? 'no reason was given';

/* The skills the node placed, as its own record names them; a path outside the skills folders is none of the node's. */
async function placedSkills(agentDir: string): Promise<string[]> {
  try {
    const placed = JSON.parse(await readFile(join(agentDir, PLACED), 'utf8')) as { paths?: unknown };
    return Array.isArray(placed.paths) ? placed.paths.filter((path): path is string => typeof path === 'string' && SKILL.test(path)) : [];
  } catch {
    return [];
  }
}

/* The node's own paths in the folder, and the folders that hold them, which are looked into rather than taken whole. */
function nodePaths(skills: string[]): { own: Set<string>; holders: Set<string> } {
  const own = new Set([...NODE_FILES, ...skills]);
  const holders = new Set<string>();
  for (const path of own) {
    const parts = path.split('/');
    for (let depth = 1; depth < parts.length; depth++) holders.add(parts.slice(0, depth).join('/'));
  }
  return { own, holders };
}

type Entry = { path: string; folder: boolean; repo: 'clone' | 'worktree' | null };

async function entriesOf(agentDir: string, path: string): Promise<Entry[]> {
  const entries: Entry[] = [];
  for (const name of (await readdir(join(agentDir, path))).toSorted()) {
    const at = path ? `${path}/${name}` : name;
    const st = await lstat(join(agentDir, at));
    const dotGit = st.isDirectory() ? await lstat(join(agentDir, at, '.git')).catch(() => null) : null;
    entries.push({ path: at, folder: st.isDirectory(), repo: dotGit?.isDirectory() ? 'clone' : dotGit?.isFile() ? 'worktree' : null });
  }
  return entries;
}

/* Whether anything of an agent runs on the node now: a turn in its folder, or its program in a terminal. */
export function agentBusy(jobs: Iterable<{ agent: string | null }>, live: string[] | null, agent: string): boolean {
  for (const job of jobs) if (job.agent === agent) return true;
  return live?.includes(agent) ?? false;
}

/* Whether the node wrote this path of an agent's folder: one of its own files there, or at the top one it names .hh-*. */
const nodeWrote = (path: string, top: boolean, nodeOwn: ReadonlySet<string>): boolean => nodeOwn.has(path) || (top && path.startsWith('.hh-'));

/* An entry as the card names it: a folder with a slash after it. */
const shownEntry = (entry: { path: string; folder: boolean }): string => (entry.folder ? `${entry.path}/` : entry.path);

/* The repositories at the top of the folder, and what else is in it that the node did not write: the agent's own files,
   which no remote has. A link is one of them, never followed. Outside a repository nothing comes back by itself, whatever
   it is called: a build or dist folder here holds what the agent made, with no sources beside it to make it again. */
async function folderParts(agentDir: string): Promise<{ clones: string[]; worktrees: string[]; own: string[] }> {
  const { own: nodeOwn, holders } = nodePaths(await placedSkills(agentDir));
  const clones: string[] = [], worktrees: string[] = [], own: string[] = [];
  const look = async (path: string): Promise<void> => {
    for (const entry of await entriesOf(agentDir, path)) {
      if (!path && entry.repo) (entry.repo === 'clone' ? clones : worktrees).push(entry.path);
      else if (holders.has(entry.path) && entry.folder) await look(entry.path);
      else if (!nodeWrote(entry.path, !path, nodeOwn)) own.push(shownEntry(entry));
    }
  };
  await look('');
  return { clones, worktrees, own };
}

/* Why a clone stays: what of it or of a worktree of it is on no remote, or a worktree git cannot let go with the folder. */
async function cloneStay(agentDir: string, clone: string, run: CloneRun, trees: Set<string>): Promise<FolderStay | null> {
  const at = join(agentDir, clone), folder = real(agentDir)!;
  const own = await keepReason(run, at, true);
  if (own) return { ...own, path: clone };
  for (const tree of treesOf(await run(['worktree', 'list', '--porcelain', '-z'], at)).slice(1)) {
    if (tree.prunable) continue;
    const place = real(tree.path);
    if (!place?.startsWith(folder + sep)) return { why: 'failed', reason: `a worktree of it is outside the agent's folder: ${tree.path}`, path: clone };
    if (tree.locked) return { why: 'locked', reason: `a worktree of it is locked: ${tree.path}`, path: clone };
    trees.add(place);
    const stay = await keepReason(run, tree.path);
    if (stay) return { ...stay, path: relative(folder, place) };
  }
  return null;
}

/* Why an agent's whole folder must stay, or null when everything in it is on a remote or comes back by itself: every clone
   has a remote, no stash, nothing uncommitted, no commit of any branch or worktree that no branch of the remote has, and of
   what git ignores only what is rebuilt; every worktree is one of those clones', in the folder, not locked, and as clean; and
   beside them only what the node writes for each turn. git runs as the agent's user. Anything it cannot tell keeps the folder. */
export async function folderStay(agentDir: string, run: CloneRun): Promise<FolderStay | null> {
  try {
    if ((await lstat(join(agentDir, '.git')).catch(() => null)) !== null) return { why: 'failed', reason: 'the folder itself is a repository', path: '.' };
    const { clones, worktrees, own } = await folderParts(agentDir);
    const trees = new Set<string>();
    for (const clone of clones) {
      const stay = await cloneStay(agentDir, clone, run, trees);
      if (stay) return stay;
    }
    const stray = worktrees.find(tree => !trees.has(real(join(agentDir, tree)) ?? ''));
    if (stray) return { why: 'failed', reason: 'it is a worktree of a clone outside the folder', path: stray };
    if (own.length) return { why: 'uncommitted', reason: 'it holds files of the agent that no remote has', path: '.', ignored: own.slice(0, NAMED_MAX) };
    return null;
  } catch (err) {
    return { why: 'failed', reason: `could not check it: ${failure(err)}`, path: '.' };
  }
}

/* When each agent last had a turn on the node, kept in the node's own folder, where agents cannot write. An agent first
   met in the work folder counts from then, as does every agent when the record cannot be read: a folder goes only after
   the node itself saw it idle for long enough. */
export class AgentTurns {
  private last: Record<string, number>;

  constructor(
    private readonly file: string,
    private readonly log: (line: string) => void = () => {},
  ) {
    this.last = AgentTurns.read(file);
  }

  private static read(file: string): Record<string, number> {
    try {
      const parsed = JSON.parse(readFileSync(file, 'utf8')) as unknown;
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {};
      return Object.fromEntries(Object.entries(parsed).filter((entry): entry is [string, number] => Number.isFinite(entry[1])));
    } catch {
      return {};
    }
  }

  private save(): void {
    try {
      writeFileSync(`${this.file}.next`, JSON.stringify(this.last), { mode: 0o600 });
      renameSync(`${this.file}.next`, this.file);
    } catch (err) {
      this.log(`The agents' last turns could not be kept for the disk's care: ${failure(err)}`);
    }
  }

  /* An agent had a turn, or its program or terminal was used, now; a job of no agent names none. */
  note(agent: string | null, at = Date.now()): void {
    if (!agent) return;
    this.last[agent] = at;
    this.save();
  }

  /* The agents with a folder now: one with no record counts from now. */
  meet(agents: string[], at = Date.now()): void {
    const fresh = agents.filter(agent => !Object.hasOwn(this.last, agent));
    for (const agent of fresh) this.last[agent] = at;
    if (fresh.length) this.save();
  }

  /* How long the agent has had no turn here; none for an agent with no record. */
  idleFor(agent: string, at = Date.now()): number {
    const last = this.last[agent];
    return last === undefined ? 0 : Math.max(0, at - last);
  }
}

/* Whether an agent's folder may go: due once it had no turn on the node for long enough, busy while anything of it runs
   here. Both are read right before the folder goes, with nothing between. order: the agents' folders in the order a pass
   takes them, the longest idle first; went: what a folder that went took. */
export type Idle = { due(agent: string): boolean; busy(agent: string): boolean; order?(agents: string[]): string[]; went?(bytes: number): void };

const HOUR_MS = 60 * 60_000;
/* How long an agent's folder waits with no turn on the node before it goes, everything in it on a remote: a week, or an
   hour while the working copies take more than the project's room on the machine. */
export const IDLE_MS = 7 * 24 * HOUR_MS;
export const IDLE_OVER_MS = HOUR_MS;
/* The project's room for working copies on the machine, in decimal GB, unless its owner sets HORNHOOF_COPIES_GB. */
export const COPIES_GB = 20;

/* The room the working copies may take, in bytes: HORNHOOF_COPIES_GB where it is a whole number from 1 to 4096. */
export function copiesRoom(env: Record<string, string | undefined>): number {
  const set = env.HORNHOOF_COPIES_GB;
  const gb = set && /^\d+$/.test(set) && Number(set) >= 1 && Number(set) <= 4096 ? Number(set) : COPIES_GB;
  return gb * DISK_GB;
}

type IdleOptions = {
  turns: AgentTurns;
  busy: (agent: string) => boolean;
  /* The room the working copies may take, and what they took when last measured; null before they were. */
  room: number;
  used: () => number | null;
  now?: () => number;
};

/* The agents' folders as a node's disk care lets them go: after a week with no turn, or, while the working copies take more
   than their room, after an hour, the longest idle first, until they fit again. */
export class IdleFolders implements Idle {
  private used: number | null = null;

  constructor(private readonly options: IdleOptions) {}

  private idleFor(agent: string): number {
    return this.options.turns.idleFor(agent, (this.options.now ?? Date.now)());
  }

  order(agents: string[]): string[] {
    this.options.turns.meet(agents, (this.options.now ?? Date.now)());
    this.used = this.options.used();
    return agents.toSorted((a, b) => this.idleFor(b) - this.idleFor(a) || a.localeCompare(b));
  }

  due(agent: string): boolean {
    const over = this.used !== null && this.used > this.options.room;
    return this.idleFor(agent) >= (over ? IDLE_OVER_MS : IDLE_MS);
  }

  busy(agent: string): boolean {
    return this.options.busy(agent);
  }

  went(bytes: number): void {
    if (this.used !== null) this.used = Math.max(0, this.used - bytes);
  }
}

const free = (idle: Idle, agent: string) => idle.due(agent) && !idle.busy(agent);

/* Takes a path in the agents' folder away whole. */
export type Remove = (path: string) => Promise<void>;

/* How long the agents' user has to take one folder away. */
const REMOVE_MS = 10 * 60_000;

/* Where the node runs as root, the agents' user takes away what is in their folder: they can put a link anywhere in it, and
   root walking it could be led out of it, so the agents' user can take no more than is theirs already. rm stays on one file
   system, so a mount in the folder keeps what it holds. A node that is not root runs as the agents' user itself. */
export function removerAs(user: JobUser | null): Remove {
  if (!user) return path => rm(path, { recursive: true, force: true });
  return path =>
    new Promise((resolve, reject) => {
      const env = { PATH: process.env.PATH ?? '/usr/local/bin:/usr/bin:/bin' };
      execFile('rm', ['-rf', '--one-file-system', '--', path], { uid: user.uid, gid: user.gid, env, timeout: REMOVE_MS }, err => (err ? reject(err) : resolve()));
    });
}

/* Whether the agents' folder is a folder of its own, and not a link the agents put in its place to lead the node elsewhere. */
export function plainFolder(path: string): boolean {
  try {
    return lstatSync(path).isDirectory();
  } catch {
    return false;
  }
}

/* What the folder of an agent who works no more on the node came to: it went, with what it took; it stays, with why; or it
   was not due. */
export type GoneFolder = { removed: true; bytes: number } | { removed: false; stay: FolderStay | null } | null;

/* Takes away the whole folder of an agent who has had no turn on the node for long enough, once nothing of it runs here and
   everything in it is on a remote, checked once more after it is measured. It is moved aside in one step right after the
   last look, so a turn that comes next starts in a new folder, and then removed. What could not be removed yet stays aside
   for the next pass. */
export async function goneFolder(agents: string, agent: string, run: CloneRun, idle: Idle, remove: Remove): Promise<GoneFolder> {
  if (!free(idle, agent)) return null;
  const agentDir = join(agents, agent);
  const first = await folderStay(agentDir, run);
  if (first) return { removed: false, stay: first };
  const bytes = await folderBytes(agentDir).catch(() => 0);
  const stay = await folderStay(agentDir, run);
  if (stay || !free(idle, agent) || !plainFolder(agents)) return { removed: false, stay };
  const aside = join(agents, `.gone-${agent}-${Date.now()}`);
  renameSync(agentDir, aside);
  return { removed: true, bytes: await remove(aside).then(() => bytes, () => 0) };
}

/* Removes what a pass that stopped halfway, or could not remove, left moved aside, and says how many bytes that freed. */
export async function sweepGone(agents: string, remove: Remove): Promise<number> {
  let freed = 0;
  for (const name of (await readdir(agents).catch(() => [] as string[])).filter(entry => entry.startsWith('.gone-'))) {
    const path = join(agents, name);
    const bytes = await folderBytes(path).catch(() => 0);
    freed += await remove(path).then(() => bytes, () => 0);
  }
  return freed;
}
