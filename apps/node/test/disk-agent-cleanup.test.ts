/* The folders of agents a node serves no more, at the owner's word (#2489): a plan names the folders of agents removed or
   moved to another plan, each with its bytes and where its work on no remote is; one whose all is on a remote goes with the
   cleaning, one with work on no remote only where the owner chose it, and each is looked at again right before it goes.
   Real git folders in a temporary node folder. */
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it, onTestFinished } from 'vitest';
import { CleanupPlanWire, CleanupResultWire, type NodeMessage } from '@hornhoof/protocol';
import { cleanAgentFolders, planAgentFolders, type AgentFolders } from '../src/disk/agent-cleanup.js';
import { startDiskCare, takeNodeDiskWord, type CleanupWord } from '../src/disk/care.js';
import { agentGit } from '../src/task-copies.js';

const OWNER = { user: null, home: null };
const REQUEST = '6f1c2a10-0000-4000-8000-000000000003';

const git = (cwd: string, ...args: string[]) =>
  execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8' });

const cares: { stop(): void }[] = [];
afterEach(() => {
  for (const care of cares.splice(0)) care.stop();
});

/* A node's folder with a remote, and the folder of each agent named, with a clean, pushed clone of it inside. */
function node(...names: string[]) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'hh-agent-cleanup-')));
  onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
  const origin = join(dir, 'origin.git');
  git(dir, 'init', '-q', '--bare', '-b', 'main', origin);
  const seed = join(dir, 'seed');
  git(dir, 'clone', '-q', origin, seed);
  writeFileSync(join(seed, 'README.md'), 'shop\n');
  git(seed, 'add', '.');
  git(seed, 'commit', '-q', '-m', 'start');
  git(seed, 'push', '-q', 'origin', 'HEAD:main');
  const root = join(dir, 'work', 'agents');
  for (const name of names) {
    mkdirSync(join(root, name), { recursive: true });
    git(join(root, name), 'clone', '-q', origin, 'shop');
    writeFileSync(join(root, name, 'shop', 'big.bin'), Buffer.alloc(64 * 1024, 1));
    git(join(root, name, 'shop'), 'add', '.');
    git(join(root, name, 'shop'), 'commit', '-q', '-m', `work of ${name}`);
    git(join(root, name, 'shop'), 'push', '-q', 'origin', `HEAD:${name}`);
  }
  return { dir, root };
}

/* A file in an agent's clone that no remote has. */
const unsaved = (root: string, name: string) => writeFileSync(join(root, name, 'shop', 'draft.md'), 'not committed\n');

function foldersOf(dir: string, running: string[] = []): AgentFolders {
  return { root: join(dir, 'work', 'agents'), git: agentGit(join(dir, 'work'), OWNER), busy: agent => running.includes(agent), remove: path => rm(path, { recursive: true, force: true }) };
}

const reasons = (skips: { id: string; reason: string }[]) => Object.fromEntries(skips.map(skip => [skip.id, skip.reason]));

describe("the plan of the agents' folders a node serves no more", () => {
  it('names the folders of agents not served, each with its bytes, and where the work on no remote is; never a served one, a busy one, or what the node writes', async () => {
    const { dir, root } = node('served', 'removed', 'moved', 'running');
    unsaved(root, 'moved');
    mkdirSync(join(root, '.gone-old-1'));
    const plan = await planAgentFolders(foldersOf(dir, ['running']), ['served']);
    expect(plan.take).toEqual([{ id: 'agents/removed', area: 'agents', kind: 'temporaryCopy', owner: 'removed', bytes: expect.any(Number), fingerprint: '' }]);
    expect(plan.take[0]!.bytes, 'the folder measured whole').toBeGreaterThanOrEqual(64 * 1024);
    expect(reasons(plan.skips)).toEqual({ 'agents/moved': 'uncommitted', 'agents/running': 'in_use' });
    expect(plan.skips.find(skip => skip.id === 'agents/moved')).toMatchObject({ path: 'shop', bytes: expect.any(Number) });
  });

  it('names nothing while work/agents is a link, or git cannot run', async () => {
    const { dir, root } = node('removed');
    symlinkSync(root, join(dir, 'work', 'linked'));
    expect(await planAgentFolders({ ...foldersOf(dir), root: join(dir, 'work', 'linked') }, [])).toEqual({ take: [], skips: [] });
    expect(reasons((await planAgentFolders({ ...foldersOf(dir), git: null }, [])).skips)).toEqual({ 'agents/removed': 'unreadable' });
  });
});

describe("the cleaning of the agents' folders at the owner's word", () => {
  it('takes a folder whose all is on a remote, and one with work on no remote only where the owner chose it', async () => {
    const { dir, root } = node('removed', 'moved');
    unsaved(root, 'moved');
    const folders = foldersOf(dir);
    const plan = await planAgentFolders(folders, []);

    const first = await cleanAgentFolders(folders, plan, { live: [], unsaved: [] });
    expect(first.released.map(r => r.id)).toEqual(['agents/removed']);
    expect(first.released[0]!.bytes).toBeGreaterThanOrEqual(64 * 1024);
    expect(first.skips).toEqual([]);
    expect(reasons(first.kept), 'not chosen: it stays as the plan said').toEqual({ 'agents/moved': 'uncommitted' });
    expect(existsSync(join(root, 'moved', 'shop', 'draft.md'))).toBe(true);

    const chosen = await cleanAgentFolders(folders, plan, { live: [], unsaved: ['agents/moved'] });
    expect(chosen.released.map(r => r.id)).toEqual(['agents/moved']);
    expect(reasons(chosen.skips), 'what went already').toEqual({ 'agents/removed': 'gone' });
    expect(readdirSync(root), 'nothing left aside').toEqual([]);
  });

  it('looks again before each folder goes: work on no remote since the plan keeps it unless chosen; an agent served again or running now keeps it', async () => {
    const { dir, root } = node('later', 'back', 'busy');
    const plan = await planAgentFolders(foldersOf(dir), []);
    expect(plan.take.map(item => item.id)).toEqual(['agents/back', 'agents/busy', 'agents/later']);
    unsaved(root, 'later');

    const done = await cleanAgentFolders(foldersOf(dir, ['busy']), plan, { live: ['back'], unsaved: [] });
    expect(done.released).toEqual([]);
    expect(reasons(done.skips)).toEqual({ 'agents/later': 'uncommitted', 'agents/back': 'in_use', 'agents/busy': 'in_use' });
    expect(readdirSync(root).sort()).toEqual(['back', 'busy', 'later']);
  });

  it('never takes a folder a worktree lock keeps, even chosen; and a chosen id of no folder with unsaved work takes nothing', async () => {
    const { dir, root } = node('locked', 'removed');
    git(join(root, 'locked', 'shop'), 'worktree', 'add', '-q', '--lock', '-b', 'task-7', join(root, 'locked', 'shop-7'));
    const folders = foldersOf(dir);
    const plan = await planAgentFolders(folders, []);
    expect(reasons(plan.skips)).toEqual({ 'agents/locked': 'in_use' });

    const done = await cleanAgentFolders(folders, plan, { live: [], unsaved: ['agents/locked', 'agents/elsewhere'] });
    expect(done.released.map(r => r.id)).toEqual(['agents/removed']);
    expect(reasons(done.kept)).toEqual({ 'agents/locked': 'in_use' });
    expect(existsSync(join(root, 'locked', 'shop'))).toBe(true);
  });

  it('stops between folders when the node stops', async () => {
    const { dir } = node('one', 'two');
    const folders = foldersOf(dir);
    const plan = await planAgentFolders(folders, []);
    const stop = new AbortController();
    stop.abort();
    expect(await cleanAgentFolders(folders, plan, { live: [], unsaved: [] }, stop.signal)).toMatchObject({ released: [], interrupted: true });
  });
});

describe("the owner's words of a cleaning with the agents' folders", () => {
  function careOf(dir: string, running: string[] = []) {
    const started = startDiskCare({
      dir,
      owner: OWNER,
      env: { HORNHOOF_DISK_SHARE: '0', HORNHOOF_DISK_GB: '20' },
      checking: () => false,
      log: () => {},
      disk: () => ({ total: 500 * 1e9, free: 300 * 1e9 }),
      firstMs: 3600_000,
      busy: agent => running.includes(agent),
      cleanupLive: { holders: async () => [] },
    });
    cares.push(started);
    return started;
  }

  it('plans the folders of agents not served only when the word names those served, and takes the unsaved one only when the run word chooses it', async () => {
    const { dir, root } = node('served', 'removed', 'moved');
    unsaved(root, 'moved');
    const care = careOf(dir);
    const said: NodeMessage[] = [];
    const word = async (m: CleanupWord) => {
      await takeNodeDiskWord(care, m, () => {}, one => void said.push(one));
      return said.at(-1)!;
    };

    const bare = (await word({ type: 'disk.cleanup.plan', requestId: REQUEST })) as Extract<NodeMessage, { type: 'disk.cleanup.planned' }>;
    expect(bare.plan!.take.filter(item => item.area === 'agents'), 'without the agents served, no folder of theirs').toEqual([]);

    const planned = (await word({ type: 'disk.cleanup.plan', requestId: REQUEST, agents: ['served'] })) as Extract<NodeMessage, { type: 'disk.cleanup.planned' }>;
    const plan = planned.plan!;
    expect(CleanupPlanWire.safeParse(plan).success).toBe(true);
    expect(plan.take.filter(item => item.area === 'agents').map(item => item.id)).toEqual(['agents/removed']);
    expect(plan.skips.find(skip => skip.id === 'agents/moved')).toMatchObject({ reason: 'uncommitted', path: 'shop' });
    expect(plan.expectedBytes).toBeGreaterThanOrEqual(64 * 1024);

    const without = (await word({ type: 'disk.cleanup.run', requestId: REQUEST, planAt: plan.at, areas: ['cache'] })) as Extract<NodeMessage, { type: 'disk.cleanup.done' }>;
    expect(without.result!.released.filter(item => item.id.startsWith('agents/')), 'a run word without the agents takes none of their folders').toEqual([]);
    expect(existsSync(join(root, 'removed'))).toBe(true);

    await word({ type: 'disk.cleanup.plan', requestId: REQUEST, agents: ['served'] });
    const again = (said.at(-1) as Extract<NodeMessage, { type: 'disk.cleanup.planned' }>).plan!;
    const done = (await word({ type: 'disk.cleanup.run', requestId: REQUEST, planAt: again.at, areas: ['cache'], agents: { live: ['served'], unsaved: [] } })) as Extract<NodeMessage, { type: 'disk.cleanup.done' }>;
    const result = done.result!;
    expect(CleanupResultWire.safeParse(result).success).toBe(true);
    expect(result.released.map(item => ({ id: item.id, kind: item.kind }))).toEqual([{ id: 'agents/removed', kind: 'temporaryCopy' }]);
    expect(result.skips.find(skip => skip.id === 'agents/moved')).toMatchObject({ reason: 'uncommitted', path: 'shop' });
    expect(readdirSync(root).sort()).toEqual(['moved', 'served']);

    await word({ type: 'disk.cleanup.plan', requestId: REQUEST, agents: ['served'] });
    const last = (said.at(-1) as Extract<NodeMessage, { type: 'disk.cleanup.planned' }>).plan!;
    const chosen = (await word({ type: 'disk.cleanup.run', requestId: REQUEST, planAt: last.at, areas: ['cache'], agents: { live: ['served'], unsaved: ['agents/moved'] } })) as Extract<NodeMessage, { type: 'disk.cleanup.done' }>;
    expect(chosen.result!.released.map(item => item.id)).toEqual(['agents/moved']);
    expect(readdirSync(root)).toEqual(['served']);
  });
});
