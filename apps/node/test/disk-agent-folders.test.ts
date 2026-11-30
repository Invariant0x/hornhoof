import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { agentBusy, AgentTurns, COPIES_GB, copiesRoom, folderStay, goneFolder, IDLE_MS, IDLE_OVER_MS, IdleFolders, removerAs, sweepGone } from '../src/disk/agent-folders.js';
import { startDiskCare } from '../src/disk/care.js';
import { workingCopies } from '../src/disk/copies.js';
import { agentGit, type CloneRun } from '../src/task-copies.js';

const git = (cwd: string, ...args: string[]) =>
  execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8' });

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

const fill = (path: string, bytes: number) => {
  mkdirSync(join(path, '..'), { recursive: true });
  writeFileSync(path, Buffer.alloc(bytes, 1));
};

const OWNER = { user: null, home: null };
const DAY = 24 * 60 * 60 * 1000;

/* A node's folder with one agent's folder in it, as a turn leaves it: the clone of the repository, a pushed task worktree
   beside it, installed dependencies, and the files the node writes for the agent's program. */
function node() {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'hh-disk-agents-')));
  roots.push(dir);
  const origin = join(dir, 'origin.git');
  git(dir, 'init', '-q', '--bare', '-b', 'main', origin);
  const seed = join(dir, 'seed');
  git(dir, 'clone', '-q', origin, seed);
  writeFileSync(join(seed, '.gitignore'), 'node_modules/\ncoverage/\n');
  git(seed, 'add', '.');
  git(seed, 'commit', '-q', '-m', 'start');
  git(seed, 'push', '-q', 'origin', 'HEAD:main');
  const agent = (key: string) => {
    const agentDir = join(dir, 'work', 'agents', key);
    mkdirSync(agentDir, { recursive: true });
    const clone = join(agentDir, 'shop');
    git(agentDir, 'clone', '-q', origin, clone);
    fill(join(clone, 'node_modules', 'left-pad', 'index.js'), 256 * 1024);
    const tree = join(agentDir, 'shop-7');
    /* Each agent's own branch of task 7, so their pushes never meet. */
    const branch = `task-7-${key}`;
    git(clone, 'worktree', 'add', '-q', '-b', branch, tree, 'origin/main');
    writeFileSync(join(tree, 'seven.txt'), `work of ${key}\n`);
    git(tree, 'add', '.');
    git(tree, 'commit', '-q', '-m', branch);
    git(tree, 'push', '-q', 'origin', branch);
    fill(join(tree, 'node_modules', 'left-pad', 'index.js'), 256 * 1024);
    fill(join(tree, 'coverage', 'lcov.info'), 1024);
    /* What the node writes there at each turn. */
    writeFileSync(join(agentDir, '.hh-instructions.md'), 'standing words\n');
    writeFileSync(join(agentDir, '.hh-mcp.json'), '{}\n');
    mkdirSync(join(agentDir, '.hh-context'));
    writeFileSync(join(agentDir, '.hh-context', 'session.md'), 'context\n');
    mkdirSync(join(agentDir, '.claude', 'skills', 'hh-tasks'), { recursive: true });
    writeFileSync(join(agentDir, '.claude', 'skills', 'hh-tasks', 'SKILL.md'), 'skill\n');
    writeFileSync(join(agentDir, '.hh-skills.json'), JSON.stringify({ paths: ['.claude/skills/hh-tasks'] }));
    writeFileSync(join(agentDir, 'AGENTS.md'), 'words\n');
    mkdirSync(join(agentDir, '.agents'));
    writeFileSync(join(agentDir, '.agents', 'mcp_config.json'), '{}\n');
    return { agentDir, clone, tree };
  };
  return { dir, origin, agent };
}

const run = (dir: string) => agentGit(dir, OWNER)!;

describe("the check that everything in an agent's folder is on a remote", () => {
  it('passes a folder whose clones and worktrees are clean and pushed, holding only what comes back by itself', async () => {
    const { dir, agent } = node();
    const { agentDir } = agent('agent-a');
    expect(await folderStay(agentDir, run(dir))).toBeNull();
  });

  it('keeps a folder with a commit on no remote', async () => {
    const { dir, agent } = node();
    const { agentDir, tree } = agent('agent-a');
    writeFileSync(join(tree, 'seven.txt'), 'more work\n');
    git(tree, 'commit', '-qam', 'not pushed');
    expect(await folderStay(agentDir, run(dir))).toMatchObject({ why: 'unpushed', path: 'shop' });
  });

  it('keeps a folder with a change not committed, in the clone or in a worktree, or a result file not handed in that git does not know', async () => {
    const { dir, agent } = node();
    const a = agent('agent-a');
    writeFileSync(join(a.clone, '.gitignore'), 'changed\n');
    expect(await folderStay(a.agentDir, run(dir))).toMatchObject({ why: 'uncommitted', path: 'shop' });
    const b = agent('agent-b');
    writeFileSync(join(b.tree, 'seven.txt'), 'changed\n');
    expect(await folderStay(b.agentDir, run(dir))).toMatchObject({ why: 'uncommitted', path: 'shop-7' });
    const c = agent('agent-c');
    writeFileSync(join(c.tree, 'result.png'), 'picture\n');
    expect(await folderStay(c.agentDir, run(dir))).toMatchObject({ why: 'uncommitted', path: 'shop-7' });
  });

  it("keeps a file git does not know even where the agent's git settings hide such files", async () => {
    const { dir, agent } = node();
    const { agentDir, tree } = agent('agent-a');
    git(tree, 'config', 'status.showUntrackedFiles', 'no');
    writeFileSync(join(tree, 'result.png'), 'picture\n');
    expect(await folderStay(agentDir, run(dir))).toMatchObject({ why: 'uncommitted', path: 'shop-7' });
  });

  it('keeps a folder with a branch that has no upstream and a commit of its own', async () => {
    const { dir, agent } = node();
    const { agentDir, clone } = agent('agent-a');
    git(clone, 'switch', '-q', '-c', 'own-idea');
    writeFileSync(join(clone, 'idea.txt'), 'idea\n');
    git(clone, 'add', '.');
    git(clone, 'commit', '-q', '-m', 'idea');
    git(clone, 'switch', '-q', 'main');
    expect(git(clone, 'for-each-ref', '--format=%(upstream)', 'refs/heads/own-idea').trim()).toBe('');
    expect(await folderStay(agentDir, run(dir))).toMatchObject({ why: 'unpushed', path: 'shop' });
  });

  it('keeps a folder with a commit only a detached worktree holds', async () => {
    const { dir, agent } = node();
    const { agentDir, tree } = agent('agent-a');
    git(tree, 'switch', '-q', '--detach');
    writeFileSync(join(tree, 'seven.txt'), 'detached work\n');
    git(tree, 'commit', '-qam', 'detached');
    expect(await folderStay(agentDir, run(dir))).toMatchObject({ why: 'unpushed' });
  });

  it('keeps a clone with no remote at all, and one with stashed changes', async () => {
    const { dir, agent } = node();
    const a = agent('agent-a');
    git(a.clone, 'remote', 'remove', 'origin');
    expect(await folderStay(a.agentDir, run(dir))).toMatchObject({ why: 'unpushed', path: 'shop' });
    const b = agent('agent-b');
    writeFileSync(join(b.clone, '.gitignore'), 'stashed\n');
    git(b.clone, 'stash', '-q');
    expect(await folderStay(b.agentDir, run(dir))).toMatchObject({ why: 'uncommitted', path: 'shop' });
  });

  it('keeps a folder whose submodule holds a commit on no remote, though the pointer to it is pushed', async () => {
    const { dir, agent } = node();
    const { agentDir, clone } = agent('agent-a');
    const lib = join(dir, 'lib.git');
    git(dir, 'init', '-q', '--bare', '-b', 'main', lib);
    const libSeed = join(dir, 'lib-seed');
    git(dir, 'clone', '-q', lib, libSeed);
    writeFileSync(join(libSeed, 'lib.txt'), 'lib\n');
    git(libSeed, 'add', '.');
    git(libSeed, 'commit', '-q', '-m', 'lib');
    git(libSeed, 'push', '-q', 'origin', 'HEAD:main');
    git(clone, '-c', 'protocol.file.allow=always', 'submodule', 'add', '-q', lib, 'lib');
    git(clone, 'commit', '-q', '-m', 'with lib');
    git(clone, 'push', '-q', 'origin', 'HEAD:main');
    expect(await folderStay(agentDir, run(dir))).toBeNull();
    writeFileSync(join(clone, 'lib', 'lib.txt'), 'only here\n');
    git(join(clone, 'lib'), 'commit', '-qam', 'only here');
    git(clone, 'commit', '-qam', 'lib moves on');
    git(clone, 'push', '-q', 'origin', 'HEAD:main');
    expect(git(clone, 'status', '--porcelain', '--ignore-submodules=none')).toBe('');
    expect(await folderStay(agentDir, run(dir))).toMatchObject({ why: 'unpushed', path: 'shop', reason: expect.stringContaining('submodule lib') });
  });

  it("keeps a folder with a change git is told to overlook, whatever the repository's file system monitor says", async () => {
    const { dir, agent } = node();
    const a = agent('agent-a');
    writeFileSync(join(a.clone, '.gitignore'), 'node_modules/\ncoverage/\nlocal-change\n');
    git(a.clone, 'update-index', '--assume-unchanged', '.gitignore');
    expect(git(a.clone, 'status', '--porcelain')).toBe('');
    expect(await folderStay(a.agentDir, run(dir))).toMatchObject({ why: 'uncommitted', path: 'shop' });
    const b = agent('agent-b');
    git(b.clone, 'update-index', '--skip-worktree', '.gitignore');
    writeFileSync(join(b.clone, '.gitignore'), 'node_modules/\ncoverage/\nchanged\n');
    expect(git(b.clone, 'status', '--porcelain')).toBe('');
    expect(await folderStay(b.agentDir, run(dir))).toMatchObject({ why: 'uncommitted', path: 'shop' });
    const c = agent('agent-c');
    const asked = join(dir, 'monitor-asked');
    const monitor = join(dir, 'monitor');
    writeFileSync(monitor, `#!/bin/sh\ntouch '${asked}'\nprintf '/\\0'\n`, { mode: 0o755 });
    git(c.clone, 'config', 'core.fsmonitor', monitor);
    writeFileSync(join(c.clone, '.gitignore'), 'node_modules/\ncoverage/\nchanged by the agent\n');
    expect(await folderStay(c.agentDir, run(dir))).toMatchObject({ why: 'uncommitted', path: 'shop' });
    expect(existsSync(asked)).toBe(false);
  });

  it('keeps a folder with a repository of its own commits inside what git ignores as rebuilt', async () => {
    const { dir, agent } = node();
    const { agentDir, clone } = agent('agent-a');
    const nested = join(clone, 'node_modules', 'own-fork');
    mkdirSync(nested, { recursive: true });
    git(nested, 'init', '-q', '-b', 'main');
    writeFileSync(join(nested, 'fix.js'), 'fixed\n');
    git(nested, 'add', '.');
    git(nested, 'commit', '-q', '-m', 'only here');
    expect(await folderStay(agentDir, run(dir))).toMatchObject({ why: 'unpushed', path: 'shop', ignored: ['node_modules/own-fork/'] });
  });

  it('keeps a folder with an ignored file no remote has', async () => {
    const { dir, agent } = node();
    const { agentDir, clone, tree } = agent('agent-a');
    writeFileSync(join(clone, '.git', 'info', 'exclude'), '.env\n');
    writeFileSync(join(tree, '.env'), 'KEY=made-up\n');
    expect(await folderStay(agentDir, run(dir))).toMatchObject({ why: 'ignored', path: 'shop-7', ignored: ['.env'] });
  });

  it("keeps a folder with the agent's own files beside the clones, and names them", async () => {
    const { dir, agent } = node();
    const { agentDir } = agent('agent-a');
    writeFileSync(join(agentDir, 'notes.md'), 'notes\n');
    mkdirSync(join(agentDir, 'drafts'));
    writeFileSync(join(agentDir, 'drafts', 'poster.png'), 'picture\n');
    writeFileSync(join(agentDir, '.claude', 'settings.local.json'), '{}\n');
    const stay = await folderStay(agentDir, run(dir));
    expect(stay).toMatchObject({ why: 'uncommitted', path: '.' });
    expect(stay?.ignored?.toSorted()).toEqual(['.claude/settings.local.json', 'drafts/', 'notes.md']);
  });

  it('keeps a folder with files of the agent beside the clones in folders named like builds, as nothing there makes them again', async () => {
    const { dir, agent } = node();
    const { agentDir } = agent('agent-a');
    fill(join(agentDir, 'build', 'report.pdf'), 1024);
    fill(join(agentDir, 'dist', 'site', 'index.html'), 1024);
    const stay = await folderStay(agentDir, run(dir));
    expect(stay).toMatchObject({ why: 'uncommitted', path: '.' });
    expect(stay?.ignored?.toSorted()).toEqual(['build/', 'dist/']);
  });

  it('keeps a folder with a skill the node did not place', async () => {
    const { dir, agent } = node();
    const { agentDir } = agent('agent-a');
    mkdirSync(join(agentDir, '.claude', 'skills', 'own-skill'));
    writeFileSync(join(agentDir, '.claude', 'skills', 'own-skill', 'SKILL.md'), 'mine\n');
    expect(await folderStay(agentDir, run(dir))).toMatchObject({ why: 'uncommitted', ignored: ['.claude/skills/own-skill/'] });
  });

  it('keeps a folder with a link of its own, never following it', async () => {
    const { dir, agent } = node();
    const { agentDir } = agent('agent-a');
    symlinkSync('/', join(agentDir, 'root'));
    expect(await folderStay(agentDir, run(dir))).toMatchObject({ why: 'uncommitted', ignored: ['root'] });
  });

  it('keeps a folder with a locked worktree, or one whose worktree lives outside it', async () => {
    const { dir, agent } = node();
    const a = agent('agent-a');
    git(a.clone, 'worktree', 'lock', a.tree);
    expect(await folderStay(a.agentDir, run(dir))).toMatchObject({ why: 'locked', path: 'shop' });
    const b = agent('agent-b');
    const outside = join(dir, 'elsewhere-8');
    git(b.clone, 'worktree', 'add', '-q', '-b', 'task-8', outside, 'origin/main');
    expect(await folderStay(b.agentDir, run(dir))).toMatchObject({ why: 'failed', path: 'shop' });
  });

  it('keeps a folder when git fails to answer', async () => {
    const { agent } = node();
    const { agentDir } = agent('agent-a');
    const broken: CloneRun = () => Promise.reject(new Error('git is gone'));
    expect(await folderStay(agentDir, broken)).toMatchObject({ why: 'failed' });
  });
});

describe('the turns an agent had on a node', () => {
  it('count an agent first seen now from now, and keep each last turn across a restart', () => {
    const dir = realpathSync(mkdtempSync(join(tmpdir(), 'hh-disk-turns-')));
    roots.push(dir);
    const file = join(dir, 'disk-agents.json');
    const start = Date.parse('2026-11-01T00:00:00Z');
    const turns = new AgentTurns(file);
    turns.meet(['agent-a', 'agent-b'], start);
    turns.note('agent-a', start + DAY);
    const again = new AgentTurns(file);
    expect(again.idleFor('agent-a', start + 3 * DAY)).toBe(2 * DAY);
    expect(again.idleFor('agent-b', start + 3 * DAY)).toBe(3 * DAY);
    again.meet(['agent-a', 'agent-c'], start + 3 * DAY);
    expect(again.idleFor('agent-c', start + 3 * DAY)).toBe(0);
    expect(again.idleFor('agent-z', start + 3 * DAY)).toBe(0);
  });

  it('count every agent from now when the record cannot be read', () => {
    const dir = realpathSync(mkdtempSync(join(tmpdir(), 'hh-disk-turns-')));
    roots.push(dir);
    const file = join(dir, 'disk-agents.json');
    writeFileSync(file, 'not json');
    const turns = new AgentTurns(file);
    turns.meet(['agent-a'], 1000);
    expect(turns.idleFor('agent-a', 1000)).toBe(0);
  });

  it('note nothing for a job of no agent', () => {
    const dir = realpathSync(mkdtempSync(join(tmpdir(), 'hh-disk-turns-')));
    roots.push(dir);
    const file = join(dir, 'disk-agents.json');
    new AgentTurns(file).note(null, 1000);
    expect(existsSync(file)).toBe(false);
  });

  it("say an agent is busy while a job works in its folder or its program runs in a terminal, and only then", () => {
    const jobs = [{ agent: 'agent-a' }, { agent: null }];
    expect(agentBusy(jobs, null, 'agent-a')).toBe(true);
    expect(agentBusy(jobs, ['agent-b'], 'agent-b')).toBe(true);
    expect(agentBusy(jobs, ['agent-b'], 'agent-c')).toBe(false);
    expect(agentBusy([], null, 'agent-c')).toBe(false);
  });
});

describe("the folders of agents who no longer work on a node, in the disk's care", () => {
  const idle = (gone: string[], busy: string[] = []) => ({ due: (agent: string) => gone.includes(agent), busy: (agent: string) => busy.includes(agent) });

  it("are taken away by the remover the node is given, the agents' user's where the node is root, never by the node itself", async () => {
    const { dir, agent } = node();
    agent('agent-a');
    const agents = join(dir, 'work', 'agents');
    mkdirSync(join(agents, '.gone-agent-z-1', 'left'), { recursive: true });
    const asked: string[] = [];
    const remove = async (path: string) => void asked.push(path);
    await sweepGone(agents, remove);
    const gone = await goneFolder(agents, 'agent-a', run(dir), idle(['agent-a']), remove);
    expect(gone).toEqual({ removed: true, bytes: expect.any(Number) });
    expect(asked).toHaveLength(2);
    expect(asked[0]).toBe(join(agents, '.gone-agent-z-1'));
    expect(asked[1]).toMatch(new RegExp(`^${agents}/\\.gone-agent-a-\\d+$`));
    for (const path of asked) expect(existsSync(path)).toBe(true);
    const fails = async () => {
      throw new Error('rm: cannot remove');
    };
    expect(await sweepGone(agents, fails)).toBe(0);
    await removerAs(null)(asked[1]!);
    expect(existsSync(asked[1]!)).toBe(false);
    /* As a user: here the one the tests run as, which may remove what it owns. */
    await removerAs({ uid: process.getuid!(), gid: process.getgid!() })(asked[0]!);
    expect(existsSync(asked[0]!)).toBe(false);
  });

  /* The calls' folders (#2210) and the agents' go in one pass, each from its own place. */
  it("go in the same pass as the folders one-shot calls left, and neither touches the other's", async () => {
    const { dir, agent } = node();
    agent('agent-a');
    agent('left-call');
    const calls = join(dir, 'work', 'calls');
    mkdirSync(join(calls, 'agent-a'), { recursive: true });
    mkdirSync(join(calls, 'left-call'));
    const copies = workingCopies({ dir, git: run(dir), tasks: () => ({ open: [7], upTo: 7 }), idle: idle(['agent-a']), runningCalls: () => new Set(['agent-a']), log: () => {} });
    expect(await copies.clean()).toBeGreaterThan(0);
    expect(readdirSync(calls)).toEqual(['agent-a']);
    expect(readdirSync(join(dir, 'work', 'agents')).filter(name => !name.startsWith('.'))).toEqual(['left-call']);
  });

  it("still clear the calls' folders while work/agents is a link", async () => {
    const { dir } = node();
    const outside = join(dir, 'outside');
    mkdirSync(join(outside, 'victim'), { recursive: true });
    mkdirSync(join(dir, 'work', 'calls', 'left-call'), { recursive: true });
    symlinkSync(outside, join(dir, 'work', 'agents'));
    const copies = workingCopies({ dir, git: run(dir), tasks: () => ({ open: [], upTo: 7 }), idle: idle(['victim']), runningCalls: () => new Set(), log: () => {} });
    await copies.clean();
    expect(readdirSync(join(dir, 'work', 'calls'))).toEqual([]);
    expect(existsSync(join(outside, 'victim'))).toBe(true);
  });

  it('take nothing while work/agents is a link, which only an agent puts there', async () => {
    const { dir } = node();
    const outside = join(dir, 'outside');
    mkdirSync(join(outside, 'victim'), { recursive: true });
    mkdirSync(join(outside, '.gone-x'));
    writeFileSync(join(outside, '.gone-x', 'file'), 'kept\n');
    mkdirSync(join(dir, 'work'), { recursive: true });
    symlinkSync(outside, join(dir, 'work', 'agents'));
    const copies = workingCopies({ dir, git: run(dir), tasks: () => ({ open: [], upTo: 7 }), idle: idle(['victim']) });
    expect(await copies.clean()).toBe(0);
    expect(existsSync(join(outside, 'victim'))).toBe(true);
    expect(readFileSync(join(outside, '.gone-x', 'file'), 'utf8')).toBe('kept\n');
  });

  it('go whole once everything in them is on a remote, and the bytes they took count', async () => {
    const { dir, agent } = node();
    const gone = agent('agent-a');
    const stays = agent('agent-b');
    const copies = workingCopies({ dir, git: run(dir), tasks: () => ({ open: [7], upTo: 7 }), idle: idle(['agent-a']) });
    const freed = await copies.clean();
    expect(existsSync(gone.agentDir)).toBe(false);
    expect(existsSync(join(stays.tree, 'seven.txt'))).toBe(true);
    expect(freed).toBeGreaterThanOrEqual(2 * 256 * 1024);
    expect(readdirSync(join(dir, 'work', 'agents'))).toEqual(['agent-b']);
  });

  it('stay while the agent works there now, or while it worked there lately', async () => {
    const { dir, agent } = node();
    const working = agent('agent-a');
    const lately = agent('agent-b');
    const copies = workingCopies({ dir, git: run(dir), tasks: () => ({ open: [7], upTo: 7 }), idle: idle(['agent-a'], ['agent-a']) });
    await copies.clean();
    expect(existsSync(join(working.tree, 'seven.txt'))).toBe(true);
    expect(existsSync(join(lately.tree, 'seven.txt'))).toBe(true);
  });

  it('stay when a turn starts while the check runs', async () => {
    const { dir, agent } = node();
    const { agentDir } = agent('agent-a');
    let started = false;
    const slow: CloneRun = async (args, cwd) => {
      const out = await run(dir)(args, cwd);
      started = true;
      return out;
    };
    const copies = workingCopies({ dir, git: slow, tasks: () => ({ open: [7], upTo: 7 }), idle: { due: () => !started, busy: () => started } });
    await copies.clean();
    expect(existsSync(join(agentDir, 'shop-7', 'seven.txt'))).toBe(true);
  });

  it('stay with work on no remote, and are named for the card with why', async () => {
    const { dir, agent } = node();
    const { agentDir, tree } = agent('agent-a');
    writeFileSync(join(tree, 'seven.txt'), 'more work\n');
    git(tree, 'commit', '-qam', 'not pushed');
    writeFileSync(join(agentDir, 'notes.md'), 'notes\n');
    const copies = workingCopies({ dir, git: run(dir), tasks: () => ({ open: [7], upTo: 7 }), idle: idle(['agent-a']) });
    await copies.clean();
    expect(readFileSync(join(agentDir, 'notes.md'), 'utf8')).toBe('notes\n');
    expect(git(tree, 'log', '-1', '--format=%s').trim()).toBe('not pushed');
    expect(copies.kept()).toEqual([{ agent: 'agent-a', path: 'shop', task: null, bytes: expect.any(Number), why: 'unpushed' }]);
  });

  it('are named once, as the folder with no task that Operations hears of, when a closed task in them stays too', async () => {
    const { dir, agent } = node();
    const { tree } = agent('agent-a');
    writeFileSync(join(tree, 'seven.txt'), 'more work\n');
    git(tree, 'commit', '-qam', 'not pushed');
    const away = workingCopies({ dir, git: run(dir), tasks: () => ({ open: [], upTo: 7 }), idle: idle(['agent-a']) });
    await away.clean();
    expect(away.kept()).toEqual([{ agent: 'agent-a', path: 'shop', task: null, bytes: expect.any(Number), why: 'unpushed' }]);
    /* While its agent still works here, the closed task's copy is named as before. */
    const working = workingCopies({ dir, git: run(dir), tasks: () => ({ open: [], upTo: 7 }), idle: idle([]) });
    await working.clean();
    expect(working.kept()).toEqual([{ agent: 'agent-a', path: 'shop-7', task: 7, bytes: expect.any(Number), why: 'unpushed' }]);
  });

  it('never go through a link, nor where git would run as root', async () => {
    const { dir, agent } = node();
    const { agentDir } = agent('agent-a');
    const elsewhere = realpathSync(mkdtempSync(join(tmpdir(), 'hh-disk-elsewhere-')));
    roots.push(elsewhere);
    execFileSync('mv', [agentDir, join(elsewhere, 'agent-a')]);
    symlinkSync(join(elsewhere, 'agent-a'), agentDir);
    agent('agent-b');
    await workingCopies({ dir, git: run(dir), tasks: () => ({ open: [7], upTo: 7 }), idle: idle(['agent-a']) }).clean();
    expect(existsSync(join(elsewhere, 'agent-a', 'shop', '.git'))).toBe(true);
    await workingCopies({ dir, git: null, tasks: () => ({ open: [7], upTo: 7 }), idle: idle(['agent-b']) }).clean();
    expect(existsSync(join(dir, 'work', 'agents', 'agent-b', 'shop', '.git'))).toBe(true);
  });

  it('finish going after a pass that stopped halfway', async () => {
    const { dir, agent } = node();
    agent('agent-b');
    const left = join(dir, 'work', 'agents', '.gone-agent-a-1');
    fill(join(left, 'shop', 'big.bin'), 256 * 1024);
    const copies = workingCopies({ dir, git: run(dir), tasks: () => ({ open: [7], upTo: 7 }), idle: idle([]) });
    expect(await copies.clean()).toBeGreaterThanOrEqual(256 * 1024);
    expect(existsSync(left)).toBe(false);
  });
});

describe("the room an agent's folders wait in", () => {
  const GB = 1_000_000_000;
  const HOUR = 60 * 60_000;

  it('is 20 GB unless the machine sets a whole number of GB from 1 to 4096', () => {
    expect(COPIES_GB).toBe(20);
    expect(copiesRoom({})).toBe(20 * GB);
    expect(copiesRoom({ HORNHOOF_COPIES_GB: '5' })).toBe(5 * GB);
    for (const wrong of ['0', '4097', '2.5', 'lots', '']) expect(copiesRoom({ HORNHOOF_COPIES_GB: wrong })).toBe(20 * GB);
  });

  function folders(idle: Record<string, number>, used: number | null, room = 100) {
    const dir = realpathSync(mkdtempSync(join(tmpdir(), 'hh-disk-idle-')));
    roots.push(dir);
    const now = Date.parse('2026-11-29T00:00:00Z');
    const turns = new AgentTurns(join(dir, 'turns.json'));
    for (const [agent, ms] of Object.entries(idle)) turns.note(agent, now - ms);
    return new IdleFolders({ turns, busy: agent => agent === 'busy', room, used: () => used, now: () => now });
  }

  it('lets a folder go after a week with no turn while the copies fit their room', () => {
    const idle = folders({ week: IDLE_MS, day: 24 * HOUR }, 50);
    idle.order(['week', 'day']);
    expect(idle.due('week')).toBe(true);
    expect(idle.due('day')).toBe(false);
    expect(IDLE_MS).toBe(7 * 24 * HOUR);
  });

  it('lets folders go after an hour while the copies take more than their room, the longest idle first, until they fit', () => {
    const idle = folders({ fresh: 30 * 60_000, two: 2 * HOUR, three: 3 * HOUR, busy: 5 * HOUR }, 150);
    expect(idle.order(['fresh', 'two', 'three', 'busy'])).toEqual(['busy', 'three', 'two', 'fresh']);
    expect(IDLE_OVER_MS).toBe(HOUR);
    expect(idle.due('three')).toBe(true);
    expect(idle.due('two')).toBe(true);
    expect(idle.due('fresh')).toBe(false);
    expect(idle.busy('busy')).toBe(true);
    idle.went(60);
    expect(idle.due('two')).toBe(false);
  });

  it('waits a week while the copies were never measured', () => {
    const idle = folders({ two: 2 * HOUR }, null);
    idle.order(['two']);
    expect(idle.due('two')).toBe(false);
  });

  it('takes the idle folders over the room in a pass, the oldest first, and stops once they fit', async () => {
    const { dir, agent } = node();
    const older = agent('agent-a');
    const newer = agent('agent-b');
    const now = Date.now();
    const turns = new AgentTurns(join(dir, 'turns.json'));
    turns.note('agent-a', now - 3 * HOUR);
    turns.note('agent-b', now - 2 * HOUR);
    const idle = new IdleFolders({ turns, busy: () => false, room: 1, used: () => 2 });
    await workingCopies({ dir, git: run(dir), tasks: () => ({ open: [7], upTo: 7 }), idle }).clean();
    expect(existsSync(older.agentDir)).toBe(false);
    expect(existsSync(join(newer.tree, 'seven.txt'))).toBe(true);
  });
});

describe("a node's disk care of the folders of agents who work there no more", () => {
  const care = (dir: string, busy: (agent: string) => boolean) =>
    startDiskCare({ dir, owner: OWNER, env: { HORNHOOF_DISK_SHARE: '0', HORNHOOF_DISK_GB: '1' }, checking: () => false, log: () => {}, disk: () => ({ total: 100e9, free: 50e9 }), busy, firstMs: 60_000, everyMs: 600_000 });

  it('takes away the folder of an agent with no turn for a week, and keeps one first met now and one whose turn it noted', async () => {
    const { dir, agent } = node();
    const away = agent('agent-a');
    const met = agent('agent-b');
    const noted = agent('agent-c');
    writeFileSync(join(dir, 'disk-agents.json'), JSON.stringify({ 'agent-a': Date.now() - IDLE_MS - 60_000, 'agent-c': Date.now() - IDLE_MS - 60_000 }));
    const disk = care(dir, () => false);
    try {
      disk.noteTurn('agent-c');
      disk.noteTurn(null);
      await disk.pass();
    } finally {
      disk.stop();
    }
    expect(existsSync(away.agentDir)).toBe(false);
    expect(existsSync(join(met.tree, 'seven.txt'))).toBe(true);
    expect(existsSync(join(noted.tree, 'seven.txt'))).toBe(true);
    expect(Object.keys(JSON.parse(readFileSync(join(dir, 'disk-agents.json'), 'utf8')) as object).toSorted()).toEqual(['agent-a', 'agent-b', 'agent-c']);
  });

  it('keeps the folder of an agent whose program still runs here', async () => {
    const { dir, agent } = node();
    const away = agent('agent-a');
    writeFileSync(join(dir, 'disk-agents.json'), JSON.stringify({ 'agent-a': Date.now() - IDLE_MS - 60_000 }));
    const disk = care(dir, agent => agent === 'agent-a');
    try {
      await disk.pass();
    } finally {
      disk.stop();
    }
    expect(existsSync(join(away.tree, 'seven.txt'))).toBe(true);
  });
});
