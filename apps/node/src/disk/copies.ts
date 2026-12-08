import { realpathSync } from 'node:fs';
import { lstat, readdir } from 'node:fs/promises';
import { join, relative, sep } from 'node:path';
import { DISK_IGNORED_MAX, type TaskStates } from '@hornhoof/protocol';
import { agentFs, ownFs } from '../agent-fs.js';
import { leftCallFolders } from '../call-folder.js';
import { expireMirrors } from '../call-mirror.js';
import { closedCopies, standaloneClosedCopy, taskOfTree, treesOf, type ClosedCopy, type CloneRun, type Tree } from '../task-copies.js';
import { goneFolder, plainFolder, removerAs, sweepGone, type FolderStay, type Idle, type Remove } from './agent-folders.js';
import type { Cleaner, ListedCopy, Stay } from './clean.js';
import { folderBytes } from './du.js';
import { runDedupeForOwner, type DedupeTarget } from './dedupe.js';
import { dropDependencies } from './dependencies.js';
import type { StoreOwner } from './store.js';

/* A finished task's working copy, or the whole folder of an agent who works no more on the node, that stays because work
   in it is on no remote: whose it is, where in that agent's folder, which task (none for a folder), what it takes, and why,
   for a person to see. */
export type KeptCopy = Stay;

type Options = {
  dir: string;
  /* git as the agents' user; null where it would run as root, and then nothing goes. */
  git: CloneRun | null;
  /* The company's open tasks as the last turn on this node named them; null before any did, and then nothing goes. */
  tasks: () => TaskStates | null;
  /* Per-UID shared package store for content-addressed hard-link dedup and CAS GC; omitted in tests that skip dedup. */
  store?: string | null;
  /* The unprivileged user whose workspaces are deduplicated (never root). */
  owner?: StoreOwner;
  /* When true (disk below threshold), unreferenced CAS entries are pruned immediately instead of waiting for retention. */
  aggressive?: () => boolean;
  /* Which agents' whole folders may go: those with no turn on the node for long enough and nothing running here. None:
     only the worktrees of closed tasks go. */
  idle?: Idle;
  /* The one-shot calls the node runs now, whose folders stay; none given, no call's folder goes here. */
  runningCalls?: () => ReadonlySet<string>;
  /* The node's log, which names a call's folder that stays for its work. */
  log?: (line: string) => void;
};

const DEPENDENCIES = /(^|\/)node_modules\/$/;

/* Removes as the user whose folders these are, so a link left among them takes the node nowhere that user cannot go. */
const removeAs = ({ user }: StoreOwner) => async (path: string) => {
  const fs = user ? agentFs(user) : ownFs;
  try {
    await fs.remove(path);
  } finally {
    fs.stop();
  }
};

const real = (path: string): string | null => {
  try {
    return realpathSync(path);
  } catch {
    return null;
  }
};

const folders = async (path: string): Promise<string[]> => {
  const names = await readdir(path).catch(() => [] as string[]);
  const realFolders: string[] = [];
  for (const name of names) {
    const st = await lstat(join(path, name)).catch(() => null);
    if (st?.isDirectory()) realFolders.push(name);
  }
  return realFolders;
};

const isClone = async (path: string) => Boolean((await lstat(join(path, '.git')).catch(() => null))?.isDirectory());

async function liveCloneTrees(clone: string, agentDir: string, git: CloneRun): Promise<Tree[]> {
  const folder = real(agentDir);
  if (!folder) return [];
  const listed = await git(['worktree', 'list', '--porcelain', '-z'], clone).catch(() => '');
  return treesOf(listed).filter(tree => {
    if (tree.prunable) return false;
    const at = real(tree.path);
    return Boolean(at && at.startsWith(folder + sep));
  });
}

async function treeNodeModules(trees: Tree[], git: CloneRun): Promise<DedupeTarget[]> {
  const targets: DedupeTarget[] = [];
  for (const tree of trees) {
    const ignored = await git(['ls-files', '-z', '--others', '--ignored', '--exclude-standard', '--directory'], tree.path).catch(() => '');
    for (const entry of ignored.split('\0').filter(name => DEPENDENCIES.test(name))) {
      targets.push({ rootDir: tree.path, nodeModulesDir: join(tree.path, entry) });
    }
  }
  return targets;
}

/* What one cleaning of the working copies found and freed so far. */
type Pass = {
  git: CloneRun;
  /* Takes a copy or a folder away as the agents' user. */
  remove: Remove;
  states: TaskStates | null;
  store: string | null;
  idle: Idle | undefined;
  freed: number;
  removedAny: boolean;
  stays: KeptCopy[];
  found: ListedCopy[];
  seen: Set<string>;
  targets: DedupeTarget[];
};

/* What a folder or copy that stays is named for on the card; one locked or that git could not read is not. */
const SHOWN: ReadonlySet<string> = new Set(['uncommitted', 'unpushed', 'ignored']);
const shown = (why: string): why is KeptCopy['why'] => SHOWN.has(why);

async function recordOutcome(pass: Pass, agent: string, agentDir: string, copy: ClosedCopy, sizes: Map<string, number>): Promise<void> {
  if (copy.removed) {
    pass.freed += sizes.get(copy.path) ?? 0;
    pass.removedAny = true;
    return;
  }
  if (!shown(copy.why)) return;
  pass.freed += await dropDependencies(copy.path, pass.git).catch(() => 0);
  const ignored = copy.ignored ? { ignored: copy.ignored.slice(0, DISK_IGNORED_MAX) } : {};
  pass.stays.push({ agent, path: relative(agentDir, copy.path), task: copy.task, bytes: await folderBytes(copy.path).catch(() => 0), why: copy.why, ...ignored });
}

/* The worktrees and standalone clone of closed tasks in one clone; true when the clone itself went. */
async function closedPass(pass: Pass, states: TaskStates, agent: string, agentDir: string, clone: string): Promise<boolean> {
  const sizes = new Map<string, number>();
  const measure = async (path: string) => {
    sizes.set(path, await folderBytes(path).catch(() => 0));
  };
  const standalone = await standaloneClosedCopy(clone, agentDir, states, pass.git, measure, pass.remove);
  if (standalone) {
    await recordOutcome(pass, agent, agentDir, standalone, sizes);
    if (standalone.removed) return true;
  }
  const { copies } = await closedCopies(clone, agentDir, states, pass.git, measure);
  for (const copy of copies) await recordOutcome(pass, agent, agentDir, copy, sizes);
  return false;
}

async function listTrees(pass: Pass, agent: string, agentDir: string, name: string, trees: Tree[]): Promise<void> {
  for (let index = 0; index < trees.length; index++) {
    const tree = trees[index]!;
    const relPath = relative(agentDir, tree.path);
    const key = `${agent}\0${relPath}`;
    if (pass.seen.has(key)) continue;
    pass.seen.add(key);
    const taskNum = taskOfTree(tree, index === 0 ? '' : name);
    pass.found.push({ agent, path: relPath, task: taskNum > 0 ? taskNum : null, bytes: await folderBytes(tree.path).catch(() => 0) });
  }
}

/* The installed dependencies of a folder that is due to go but stays, in each of its trees while the agent is still away. */
async function restDependencies(pass: Pass, idle: Idle, agent: string, trees: Tree[]): Promise<void> {
  for (const tree of trees) {
    if (idle.due(agent) && !idle.busy(agent)) pass.freed += await dropDependencies(tree.path, pass.git).catch(() => 0);
  }
}

/* The standalone clones of closed tasks one folder down, in a folder of the agent's that is no clone: design-<n>-src/repo. */
async function nestedPass(pass: Pass, agent: string, agentDir: string, holder: string): Promise<void> {
  if (!pass.states) return;
  for (const name of await folders(holder)) {
    const clone = join(holder, name), sizes = new Map<string, number>();
    if (!(await isClone(clone))) continue;
    const copy = await standaloneClosedCopy(clone, agentDir, pass.states, pass.git, async path => void sizes.set(path, await folderBytes(path).catch(() => 0)), pass.remove);
    if (copy) await recordOutcome(pass, agent, agentDir, copy, sizes);
  }
}

async function clonePass(pass: Pass, agent: string, agentDir: string, name: string, resting: boolean): Promise<void> {
  const clone = join(agentDir, name);
  if (!(await isClone(clone))) return nestedPass(pass, agent, agentDir, clone);
  if (pass.states && (await closedPass(pass, pass.states, agent, agentDir, clone))) return;
  const trees = await liveCloneTrees(clone, agentDir, pass.git);
  await listTrees(pass, agent, agentDir, name, trees);
  if (resting && pass.idle) await restDependencies(pass, pass.idle, agent, trees);
  else if (pass.store) pass.targets.push(...(await treeNodeModules(trees, pass.git)));
}

/* Names a folder that is due to go but stays, with no task: the server tells Operations of such folders, not of the copies
   of closed tasks. The folder's name stands for the closed tasks' copies in it that stay too, so none is named twice. */
async function keepFolder(pass: Pass, agent: string, agentDir: string, stay: FolderStay, before: number): Promise<void> {
  if (!shown(stay.why)) return;
  pass.stays.splice(before);
  const ignored = stay.ignored ? { ignored: stay.ignored.slice(0, DISK_IGNORED_MAX) } : {};
  pass.stays.push({ agent, path: stay.path, task: null, bytes: await folderBytes(agentDir).catch(() => 0), why: stay.why, ...ignored });
}

/* The agents' folders, without what a pass moved aside, in the order the idle ones go. */
async function agentsInOrder(agents: string, idle: Idle | undefined): Promise<string[]> {
  const names = (await folders(agents)).filter(name => !name.startsWith('.'));
  return idle?.order ? idle.order(names) : names;
}

async function agentPass(pass: Pass, agents: string, agent: string): Promise<void> {
  const gone = pass.idle ? await goneFolder(agents, agent, pass.git, pass.idle, pass.remove) : null;
  if (gone?.removed) {
    pass.freed += gone.bytes;
    pass.removedAny = true;
    pass.idle?.went?.(gone.bytes);
    return;
  }
  const agentDir = join(agents, agent), before = pass.stays.length;
  for (const name of await folders(agentDir)) await clonePass(pass, agent, agentDir, name, gone !== null);
  if (gone?.stay) await keepFolder(pass, agent, agentDir, gone.stay, before);
}

/* What one-shot calls left on the node and no call needs: repository mirrors unused for a week, and, where the node says
   which calls it runs, the folders of the others. Says how many bytes that freed. */
function leftByCalls({ dir, git, owner = { user: null, home: null }, runningCalls, log = () => {} }: Options): () => Promise<number> {
  if (!git) return async () => 0;
  const remove = removeAs(owner);
  const folders = leftCallFolders(dir, git, remove, log);
  return async () => (await expireMirrors(dir, remove)) + (runningCalls ? await folders(runningCalls) : 0);
}

/* The working copies of the agents on a node, in work/agents/<agent>: each clone's worktrees (and standalone task clones) of
   finished and cancelled tasks go once everything in them is on the remote, in every clone of every agent and between turns
   too. One that stays for work on no remote loses only its installed dependencies, and is named for the card. The whole
   folder of an agent who has had no turn on the node for long enough goes once nothing of it runs here and everything in it
   is on a remote; one that stays loses its installed dependencies and is named for the card the same way. Remaining active
   working copies are measured largest-first for the machine card, and their ignored node_modules are hard-linked into the
   per-UID shared store so multiple clones do not duplicate packages. An agent's folder that is a link is never followed, and
   while work/agents itself is one, which only an agent puts there, nothing in it goes. What goes the agents' user removes.
   What one-shot calls left in work/calls goes here too, in the same pass: those folders are the calls', not an agent's. */
export function workingCopies(options: Options): Cleaner & { kept(): KeptCopy[]; copies(): ListedCopy[] } {
  const { dir, git, tasks, store = null, owner = { user: null, home: null }, aggressive, idle } = options;
  const agents = join(dir, 'work', 'agents');
  const clearCalls = leftByCalls(options);
  let kept: KeptCopy[] = [];
  let listed: ListedCopy[] = [];
  return {
    part: 'workingCopies',
    size: () => folderBytes(join(dir, 'work')),
    kept: () => [...kept],
    copies: () => [...listed],
    async clean() {
      if (!git) return 0;
      /* The calls' folders are apart from the agents', so they go even while work/agents is a link. */
      const calls = await clearCalls();
      if (!plainFolder(agents)) return calls;
      const remove = removerAs(owner.user);
      const pass: Pass = { git, remove, states: tasks(), store, idle, freed: calls + (await sweepGone(agents, remove)), removedAny: false, stays: [], found: [], seen: new Set(), targets: [] };
      for (const agent of await agentsInOrder(agents, idle)) await agentPass(pass, agents, agent);
      if (pass.states) kept = pass.stays.sort((a, b) => b.bytes - a.bytes);
      listed = pass.found.sort((a, b) => b.bytes - a.bytes || a.path.localeCompare(b.path));
      if (store) {
        const deduped = await runDedupeForOwner({
          store,
          targets: pass.targets,
          owner,
          prune: { aggressive: pass.removedAny || (aggressive?.() ?? false) },
        }).catch(() => ({ hashed: 0, linked: 0, freed: 0, exdev: false, gcPruned: 0, gcFreed: 0 }));
        pass.freed += deduped.freed + deduped.gcFreed;
      }
      return pass.freed;
    },
  };
}
