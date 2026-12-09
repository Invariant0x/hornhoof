import { renameSync } from 'node:fs';
import { lstat, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { AGENT_FOLDERS } from '@hornhoof/protocol';
import type { CloneRun, KeptWhy } from '../task-copies.js';
import { folderStay, plainFolder, type FolderStay, type Remove } from './agent-folders.js';
import type { Planned, Skip, SkipReason } from './cleanup-plan.js';
import type { Released } from './cleanup-run.js';
import { folderBytes } from './du.js';

/* The folders of agents a node serves no more, removed or moved to another plan, at the owner's word (#2489): Hornhoof says
   which agents the node serves now, and a plan names each other folder in work/agents, with its bytes and what of it is on no
   remote. One whose all is on a remote goes with the cleaning; one with work on no remote goes only where the owner chose it,
   by its id in the plan. Each is looked at again right before it goes. */

/* An agent's folder by the name Hornhoof gives it, as the workspace key is: nothing the node itself writes there, which begins
   with a dot, and nothing an agent could name otherwise. */
const AGENT_KEY = /^[A-Za-z0-9-]{1,64}$/;
const idOf = (agent: string) => `${AGENT_FOLDERS}/${agent}`;

export type AgentFolders = {
  /* work/agents of the node. */
  root: string;
  /* git as the agents' user, which reads what of a folder is on no remote; null where the node cannot run it. */
  git: CloneRun | null;
  /* Whether anything of an agent runs on the node now: a turn, or its program in a terminal. */
  busy: (agent: string) => boolean;
  /* Takes a folder moved aside away, as the agents' user. */
  remove: Remove;
};

/* What a plan names of the agents' folders, as the cleaning takes it. */
export type AgentFoldersPlan = { take: Planned[]; skips: Skip[] };
/* The owner's word at the cleaning: the agents the node serves then, and the folders with work on no remote the owner chose. */
export type AgentFoldersWord = { live: readonly string[]; unsaved: readonly string[] };

export const NO_AGENT_FOLDERS: AgentFoldersPlan = { take: [], skips: [] };

/* Why a folder stays, as a cleaning names it. Work on no remote is the owner's to let go; a locked worktree or a folder git
   cannot read never goes. */
const STAY_REASONS: Record<KeptWhy, SkipReason> = { uncommitted: 'uncommitted', ignored: 'uncommitted', unpushed: 'unpushed', locked: 'in_use', failed: 'unreadable' };
const owners = (why: KeptWhy) => why === 'uncommitted' || why === 'ignored' || why === 'unpushed';

/* The folders in work/agents of agents not among those served: real folders only, never a link, and nothing while work/agents
   itself is one. */
async function strayFolders(root: string, live: ReadonlySet<string>): Promise<string[]> {
  if (!plainFolder(root)) return [];
  const entries = await readdir(root, { withFileTypes: true }).catch(() => []);
  return entries.filter(entry => entry.isDirectory() && AGENT_KEY.test(entry.name) && !live.has(entry.name)).map(entry => entry.name).sort();
}

const stayOf = async (folders: AgentFolders, agent: string): Promise<FolderStay | null> =>
  folders.git ? folderStay(join(folders.root, agent), folders.git) : { why: 'failed', reason: 'git cannot run on this node', path: '.' };

const bytesOf = (folders: AgentFolders, agent: string): Promise<number | undefined> => folderBytes(join(folders.root, agent)).catch(() => undefined);

/* One folder as a plan names it: to go, or to stay with why and where in it. */
async function planOne(folders: AgentFolders, agent: string): Promise<{ take: Planned } | { skip: Skip }> {
  const id = idOf(agent);
  if (folders.busy(agent)) return { skip: { id, reason: 'in_use' } };
  const stay = await stayOf(folders, agent);
  const bytes = await bytesOf(folders, agent);
  if (!stay) return { take: { id, area: AGENT_FOLDERS, kind: 'temporaryCopy', owner: agent, bytes: bytes ?? 0, fingerprint: '' } };
  return { skip: { id, reason: STAY_REASONS[stay.why], ...(bytes === undefined ? {} : { bytes }), path: stay.path } };
}

/* What of the agents' folders may go now: the folders of agents the node does not serve, the busy ones staying. */
export async function planAgentFolders(folders: AgentFolders, live: readonly string[]): Promise<AgentFoldersPlan> {
  const plan: AgentFoldersPlan = { take: [], skips: [] };
  for (const agent of await strayFolders(folders.root, new Set(live))) {
    const one = await planOne(folders, agent);
    if ('take' in one) plan.take.push(one.take);
    else plan.skips.push(one.skip);
  }
  return plan;
}

/* Why a folder of the plan stays at the cleaning, looked at again: its agent is served again or runs here, it is gone, or it
   holds work on no remote the owner did not choose to let go, or work that never goes. */
async function stayNow(folders: AgentFolders, agent: string, word: AgentFoldersWord): Promise<SkipReason | null> {
  if (word.live.includes(agent) || folders.busy(agent)) return 'in_use';
  if (!plainFolder(folders.root)) return 'no_right';
  const st = await lstat(join(folders.root, agent)).catch(() => null);
  if (!st) return 'gone';
  if (!st.isDirectory()) return 'no_right';
  const stay = await stayOf(folders, agent);
  if (!stay) return null;
  return owners(stay.why) && word.unsaved.includes(idOf(agent)) ? null : STAY_REASONS[stay.why];
}

/* Takes one folder of the plan: looked at once more after it is measured, moved aside in one step, so a turn that comes next
   starts in a new folder, and removed. What could not be removed stays aside, and the care's next pass of the working
   copies takes it. */
async function cleanOne(folders: AgentFolders, agent: string, word: AgentFoldersWord): Promise<{ released: Released } | { skip: SkipReason }> {
  const first = await stayNow(folders, agent, word);
  if (first) return { skip: first };
  const bytes = (await bytesOf(folders, agent)) ?? 0;
  const again = await stayNow(folders, agent, word);
  if (again) return { skip: again };
  const aside = join(folders.root, `.gone-${agent}-${Date.now()}`);
  try {
    renameSync(join(folders.root, agent), aside);
  } catch {
    return { skip: 'gone' };
  }
  return folders.remove(aside).then(
    () => ({ released: { id: idOf(agent), bytes } }),
    () => ({ skip: 'unreadable' as const }),
  );
}

/* The folders a cleaning may take: those the plan takes, and of those it keeps for work on no remote, the ones the owner chose. */
function chosen(plan: AgentFoldersPlan, word: AgentFoldersWord): Planned['id'][] {
  const unsaved = plan.skips.filter(skip => (skip.reason === 'uncommitted' || skip.reason === 'unpushed') && word.unsaved.includes(skip.id));
  return [...plan.take, ...unsaved].map(item => item.id);
}

/* What a cleaning of the agents' folders did: what went, what it tried and stayed, and what the plan kept that the owner did
   not choose, which stays as the plan said. */
export type AgentFoldersDone = { released: Released[]; skips: Skip[]; kept: Skip[]; interrupted: boolean };

/* Carries out what a plan named of the agents' folders, at the owner's word, until it ends or is stopped. */
export async function cleanAgentFolders(folders: AgentFolders, plan: AgentFoldersPlan, word: AgentFoldersWord, signal?: AbortSignal): Promise<AgentFoldersDone> {
  const going = chosen(plan, word);
  const done: AgentFoldersDone = { released: [], skips: [], kept: plan.skips.filter(skip => !going.includes(skip.id)), interrupted: false };
  const planned = new Map([...plan.take, ...plan.skips].map(item => [item.id, item.bytes]));
  for (const id of going) {
    if (signal?.aborted) return { ...done, interrupted: true };
    const outcome = await cleanOne(folders, id.slice(AGENT_FOLDERS.length + 1), word);
    if ('released' in outcome) done.released.push(outcome.released);
    else done.skips.push({ id, reason: outcome.skip, ...(outcome.skip === 'gone' ? {} : { bytes: planned.get(id) ?? 0 }) });
  }
  return done;
}
