import { execFileSync, spawn } from 'node:child_process';
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { ServerMessage } from '@hornhoof/protocol';
import { describe, expect, it, vi } from 'vitest';
import { runJob, type ProviderAdapter } from '../src/runner.js';
import { agentGit, closedCopies, processPaths, removeClosedCopies, standaloneClosedCopy, type CloneRun } from '../src/task-copies.js';

const git = (cwd: string, ...args: string[]) =>
  execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8' });

const OWNER = { user: null, home: null };

/* An agent's folder with its clone of a repository whose origin is a bare repository next to it, as the node leaves it. */
function agentFolder() {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'hh-copies-')));
  const origin = join(root, 'origin.git'), agent = join(root, 'agent'), clone = join(agent, 'shop');
  mkdirSync(agent);
  git(root, 'init', '-q', '--bare', '-b', 'main', origin);
  git(root, 'clone', '-q', origin, clone);
  git(clone, 'commit', '-q', '--allow-empty', '-m', 'start');
  git(clone, 'push', '-q', 'origin', 'HEAD:main');
  /* A task's copy on its branch task-<n>, with one commit of its own, pushed unless told otherwise. */
  const copy = (folder: string, branch: string, { push = true } = {}) => {
    const path = join(agent, folder);
    git(clone, 'worktree', 'add', '-q', '-b', branch, path, 'origin/main');
    writeFileSync(join(path, `${branch}.txt`), 'work\n');
    git(path, 'add', '.');
    git(path, 'commit', '-q', '-m', branch);
    if (push) git(path, 'push', '-q', 'origin', branch);
    return path;
  };
  const trees = () => git(clone, 'worktree', 'list', '--porcelain').split('\n').filter(l => l.startsWith('worktree ')).map(l => l.slice('worktree '.length));
  return { root, agent, clone, copy, trees };
}

describe("the worktrees of an agent's closed tasks", () => {
  it('removes the copy of a closed task that is clean and pushed, and the repository forgets it', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const done = copy('shop-7', 'task-7');
    /* Its dependencies, which git ignores, go with it. */
    writeFileSync(join(clone, '.git', 'info', 'exclude'), 'node_modules/\n');
    mkdirSync(join(done, 'node_modules', 'left-pad'), { recursive: true });
    writeFileSync(join(done, 'node_modules', 'left-pad', 'index.js'), 'module.exports = 1;\n');
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 7 }, OWNER);
    expect(existsSync(done)).toBe(false);
    expect(trees()).toEqual([clone]);
    expect(lines).toEqual([`Removed the worktree of closed task #7 at ${done}.`]);
  });

  it('keeps the copy of a closed task with a file that is not committed, and says why', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const dirty = copy('shop-8', 'task-8');
    writeFileSync(join(dirty, 'notes.md'), 'half done\n');
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 8 }, OWNER);
    expect(existsSync(join(dirty, 'notes.md'))).toBe(true);
    expect(trees()).toEqual([clone, dirty]);
    expect(lines).toEqual([`Kept the worktree of closed task #8 at ${dirty}: it has changes that are not committed.`]);
  });

  it('removes the copy of a closed task whose ignored files all come back by themselves: dependencies, builds, caches, test output', async () => {
    const { agent, clone, copy } = agentFolder();
    const done = copy('shop-14', 'task-14');
    writeFileSync(join(clone, '.git', 'info', 'exclude'), 'node_modules/\ndist/\n.cache/\n*.tsbuildinfo\napps/web/e2e/results/\n');
    for (const folder of ['node_modules/left-pad', 'packages/web/dist', '.cache/vite', 'apps/web/e2e/results/run-1']) {
      mkdirSync(join(done, folder), { recursive: true });
      writeFileSync(join(done, folder, 'x'), 'x\n');
    }
    writeFileSync(join(done, 'tsconfig.tsbuildinfo'), '{}\n');
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 14 }, OWNER);
    expect(existsSync(done)).toBe(false);
    expect(lines).toEqual([`Removed the worktree of closed task #14 at ${done}.`]);
  });

  it('keeps the copy of a closed task that holds an ignored file that comes back from nowhere, and names it', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const done = copy('shop-15', 'task-15');
    writeFileSync(join(clone, '.git', 'info', 'exclude'), 'node_modules/\n.env\nlocal/\n');
    writeFileSync(join(done, '.env'), 'KEY=made-up\n');
    mkdirSync(join(done, 'local'));
    writeFileSync(join(done, 'local', 'data.db'), 'rows\n');
    mkdirSync(join(done, 'node_modules'));
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 15 }, OWNER);
    expect(existsSync(join(done, '.env'))).toBe(true);
    expect(trees()).toEqual([clone, done]);
    expect(lines).toEqual([`Kept the worktree of closed task #15 at ${done}: it holds what git ignores and no remote has: .env, local/.`]);
  });

  it('keeps the copy if an ignored file that comes back from nowhere appears while its size is being measured', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const done = copy('shop-16', 'task-16');
    writeFileSync(join(clone, '.git', 'info', 'exclude'), '.env\n');
    const run = agentGit(agent, OWNER)!;
    const { copies } = await closedCopies(clone, agent, { open: [], upTo: 16 }, run, async path => {
      writeFileSync(join(path, '.env'), 'KEY=late\n');
    });
    expect(existsSync(join(done, '.env'))).toBe(true);
    expect(trees()).toEqual([clone, done]);
    expect(copies).toEqual([
      { path: done, task: 16, removed: false, why: 'ignored', reason: 'it holds what git ignores and no remote has: .env', ignored: ['.env'] },
    ]);
  });

  it('keeps the copy of a closed task with a commit that is not on the remote, and says why', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const unpushed = copy('t9', 'task-9-docs', { push: false });
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 9 }, OWNER);
    expect(existsSync(unpushed)).toBe(true);
    expect(trees()).toEqual([clone, unpushed]);
    expect(lines).toEqual([`Kept the worktree of closed task #9 at ${unpushed}: 1 commit of it is not on the remote.`]);
  });

  it('keeps the copy of an open task, of a task it does not know yet, and every other worktree, whatever their age', async () => {
    const { root, agent, clone, copy, trees } = agentFolder();
    const open = copy('shop-10', 'task-10');
    const later = copy('shop-12', 'task-12');
    const own = copy('scratch', 'spike');
    const outside = join(root, 'elsewhere');
    git(clone, 'worktree', 'add', '-q', '-b', 'task-11', outside, 'origin/main');
    git(clone, 'push', '-q', 'origin', 'task-11');
    const lines = await removeClosedCopies(clone, agent, { open: [10], upTo: 11 }, OWNER);
    expect(trees().sort()).toEqual([clone, open, later, own, outside].sort());
    expect(lines).toEqual([]);
  });

  it("runs no git in the agent's folder as root, whose settings could run programs of the agent's", async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const done = copy('shop-6', 'task-6');
    const asked: string[][] = [];
    vi.spyOn(process, 'getuid').mockReturnValue(0);
    try {
      const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 6 }, OWNER, async args => { asked.push(args); return ''; });
      expect(lines).toEqual(["The worktrees of closed tasks stay: git would run in the agent's folder as root."]);
    } finally {
      vi.restoreAllMocks();
    }
    expect(asked).toEqual([]);
    expect(trees()).toEqual([clone, done]);
  });

  it('removes a merged copy whose branch was never pushed by itself', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const merged = copy('shop-3', 'task-3', { push: false });
    git(merged, 'push', '-q', 'origin', 'HEAD:main');
    await removeClosedCopies(clone, agent, { open: [], upTo: 3 }, OWNER);
    expect(trees()).toEqual([clone]);
  });
});

/* #2332: what a machine's disk showed, the closed tasks' copies a person had to take away. */
describe('the closed copies the node did not know or let go', () => {
  it('removes one whose other ignored files are only the reports the author check writes again', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const done = copy('shop-20', 'task-20');
    writeFileSync(join(clone, '.git', 'info', 'exclude'), 'node_modules/\n.metrics/\n');
    for (const file of ['.metrics/crap.edn', '.metrics/dry.edn', 'apps/node/.metrics/crap.edn']) {
      mkdirSync(join(done, file, '..'), { recursive: true });
      writeFileSync(join(done, file), '[]\n');
    }
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 20 }, OWNER);
    expect(lines).toEqual([`Removed the worktree of closed task #20 at ${done}.`]);
    expect(trees()).toEqual([clone]);
  });

  it('keeps one with any other file among those reports, and names it', async () => {
    const { agent, clone, copy } = agentFolder();
    const done = copy('shop-21', 'task-21');
    writeFileSync(join(clone, '.git', 'info', 'exclude'), '.metrics/\n');
    mkdirSync(join(done, '.metrics', 'mutate', 'judges'), { recursive: true });
    writeFileSync(join(done, '.metrics', 'crap.edn'), '[]\n');
    writeFileSync(join(done, '.metrics', 'mutate', 'judges', 'a.json'), '{}\n');
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 21 }, OWNER);
    expect(lines).toEqual([`Kept the worktree of closed task #21 at ${done}: it holds what git ignores and no remote has: .metrics/mutate/judges/a.json.`]);
  });

  it('knows a detached copy by its folder wt-<n> or work-<n>, and leaves one of an open task or of no task', async () => {
    const { agent, clone, trees } = agentFolder();
    const detached = (folder: string) => {
      const path = join(agent, folder);
      git(clone, 'worktree', 'add', '-q', '--detach', path, 'origin/main');
      return path;
    };
    const closed = [detached('wt-22'), detached('work-23')], open = detached('wt-24'), none = detached('wt-review');
    const lines = await removeClosedCopies(clone, agent, { open: [24], upTo: 30 }, OWNER);
    expect(lines.sort()).toEqual([`Removed the worktree of closed task #22 at ${closed[0]}.`, `Removed the worktree of closed task #23 at ${closed[1]}.`]);
    expect(trees().sort()).toEqual([clone, open, none].sort());
  });

  it('knows a copy on a branch of another name only when its folder names the same task, and never a turn branch', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const design = copy('work-25', 'design-25'), other = copy('work-99', 'design-26'), turn = copy('wt-27', 'turn-27');
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 99 }, OWNER);
    expect(lines).toEqual([`Removed the worktree of closed task #25 at ${design}.`]);
    expect(trees().sort()).toEqual([clone, other, turn].sort());
  });

  it("keeps one whose commit the remote no longer has, though the clone still remembers the remote's branch", async () => {
    const { root, agent, clone, copy, trees } = agentFolder();
    const gone = copy('shop-28', 'task-28');
    git(join(root, 'origin.git'), 'branch', '-q', '-D', 'task-28');
    expect(git(clone, 'branch', '-r').includes('origin/task-28')).toBe(true);
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 28 }, OWNER);
    expect(lines).toEqual([`Kept the worktree of closed task #28 at ${gone}: 1 commit of it is not on the remote.`]);
    expect(trees()).toEqual([clone, gone]);
  });

  it('keeps one while its remote cannot be asked, and says so', async () => {
    const { root, agent, clone, copy, trees } = agentFolder();
    const done = copy('shop-29', 'task-29');
    git(clone, 'remote', 'set-url', 'origin', join(root, 'gone.git'));
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 29 }, OWNER);
    expect(lines).toEqual([expect.stringMatching(new RegExp(`^Kept the worktree of closed task #29 at ${done}: the remote could not be asked whether it has its commits: .+\\.$`))]);
    expect(trees()).toEqual([clone, done]);
  });

  it('asks the remote, and fetches what it has, for a commit another clone merged there', async () => {
    const { root, agent, clone, copy, trees } = agentFolder();
    const merged = copy('shop-30', 'task-30', { push: false });
    const other = join(root, 'other');
    git(root, 'clone', '-q', join(root, 'origin.git'), other);
    git(other, 'fetch', '-q', clone, 'task-30');
    git(other, 'push', '-q', 'origin', 'FETCH_HEAD:main');
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 30 }, OWNER);
    expect(lines).toEqual([`Removed the worktree of closed task #30 at ${merged}.`]);
    expect(trees()).toEqual([clone]);
  });

  it('keeps a clone of its own whose commit only a ref of another kind holds, as refs/original', async () => {
    const { root, agent } = agentFolder();
    const clone = join(agent, 'origin-40');
    git(root, 'clone', '-q', join(root, 'origin.git'), clone);
    git(clone, 'checkout', '-q', '-b', 'task-40');
    git(clone, 'commit', '-q', '--allow-empty', '-m', 'task-40');
    git(clone, 'push', '-q', 'origin', 'task-40');
    const kept = git(clone, 'commit-tree', 'HEAD^{tree}', '-p', 'HEAD', '-m', 'before a rewrite').trim();
    git(clone, 'update-ref', 'refs/original/refs/heads/task-40', kept);
    const copy = await standaloneClosedCopy(clone, agent, { open: [], upTo: 40 }, agentGit(agent, OWNER)!);
    expect(copy).toEqual({ path: clone, task: 40, removed: false, why: 'unpushed', reason: '1 commit of it is not on the remote' });
    expect(existsSync(clone)).toBe(true);
  });

  it('asks the remote of a repository in its rebuilt folders too, which no longer has a branch the repository remembers', async () => {
    const { root, agent, clone, copy, trees } = agentFolder();
    const done = copy('shop-41', 'task-41');
    writeFileSync(join(clone, '.git', 'info', 'exclude'), 'node_modules/\n');
    const nested = join(done, 'node_modules', 'lib');
    git(root, 'clone', '-q', join(root, 'origin.git'), nested);
    git(nested, 'checkout', '-q', '-b', 'x');
    git(nested, 'commit', '-q', '--allow-empty', '-m', 'x');
    git(nested, 'push', '-q', 'origin', 'x');
    git(join(root, 'origin.git'), 'branch', '-q', '-D', 'x');
    expect(git(nested, 'branch', '-r').includes('origin/x')).toBe(true);
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 41 }, OWNER);
    expect(lines).toEqual([`Kept the worktree of closed task #41 at ${done}: in the repository node_modules/lib in what git ignores, 1 commit of it is not on the remote.`]);
    expect(trees()).toEqual([clone, done]);
  });

  it('sees what works where by lsof where there is no /proc, as on a Mac, and nothing where neither answers', async () => {
    const listed = ['p41', 'csleep', 'fcwd', 'n/work/agents/a/wt-5', 'p42', 'cnode', 'f12', 'n/work/agents/a/wt-6/x.log', 'f13', 'nlocalhost:7080->localhost:51000', ''].join('\n');
    expect(await processPaths('/no/proc/here', async () => listed)).toEqual([
      { path: '/work/agents/a/wt-5', pid: '41', name: 'sleep' },
      { path: '/work/agents/a/wt-6/x.log', pid: '42', name: 'node' },
    ]);
    expect(await processPaths('/no/proc/here', async () => { throw new Error('lsof: command not found'); })).toBeNull();
  });

  it('keeps one a process works in, or where git is at work', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const busy = copy('shop-31', 'task-31'), locked = copy('shop-32', 'task-32');
    const child = spawn('sleep', ['60'], { cwd: busy, stdio: 'ignore' });
    try {
      writeFileSync(git(locked, 'rev-parse', '--path-format=absolute', '--git-path', 'index.lock').trim(), '');
      const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 32 }, OWNER);
      expect(lines.sort()).toEqual([
        `Kept the worktree of closed task #31 at ${busy}: process ${child.pid} (sleep) works in it.`,
        `Kept the worktree of closed task #32 at ${locked}: git is at work in it, as its index.lock says.`,
      ]);
      expect(trees().sort()).toEqual([clone, busy, locked].sort());
    } finally {
      child.kill();
    }
  });
});

/* #2332 Security: what of a closed copy the node took away or looked through though it was the agent's to keep. */
describe('the closed copies whose work the node could lose', () => {
  /* A clone of its own of task <n>, on its pushed branch task-<n>. */
  const ownClone = (root: string, agent: string, n: number) => {
    const clone = join(agent, `origin-${n}`);
    git(root, 'clone', '-q', join(root, 'origin.git'), clone);
    git(clone, 'checkout', '-q', '-b', `task-${n}`);
    git(clone, 'commit', '-q', '--allow-empty', '-m', `task-${n}`);
    git(clone, 'push', '-q', 'origin', `task-${n}`);
    return clone;
  };

  it("keeps a clone whose own settings would have the node's fetch take away a branch or a tag on no remote", async () => {
    const { root, agent } = agentFolder();
    const settings: [number, string, [string, string][]][] = [
      [42, 'refs/heads/keep', [['remote.origin.fetch', '+refs/heads/main:refs/heads/keep']]],
      [43, 'refs/tags/keep', [['remote.origin.prune', 'true'], ['remote.origin.pruneTags', 'true']]],
    ];
    for (const [n, ref, config] of settings) {
      const clone = ownClone(root, agent, n);
      const kept = git(clone, 'commit-tree', 'HEAD^{tree}', '-p', 'HEAD', '-m', 'not pushed').trim();
      git(clone, 'update-ref', ref, kept);
      for (const [key, value] of config) git(clone, 'config', key, value);
      const copy = await standaloneClosedCopy(clone, agent, { open: [], upTo: n }, agentGit(agent, OWNER)!);
      expect(copy).toEqual({ path: clone, task: n, removed: false, why: 'unpushed', reason: '1 commit of it is not on the remote' });
      expect(git(clone, 'rev-parse', ref).trim()).toBe(kept);
    }
  });

  it('names nothing outside a copy whose reports folder the agent makes a link to elsewhere once git has named it', async () => {
    const { root, agent, clone, copy } = agentFolder();
    const done = copy('shop-44', 'task-44');
    writeFileSync(join(clone, '.git', 'info', 'exclude'), '.metrics/\n');
    mkdirSync(join(done, '.metrics'));
    writeFileSync(join(done, '.metrics', 'crap.edn'), '[]\n');
    const outside = join(root, 'outside');
    mkdirSync(outside);
    writeFileSync(join(outside, 'outside-name'), 'elsewhere\n');
    const agentRun = agentGit(agent, OWNER)!;
    const run: CloneRun = async (args, cwd) => {
      const out = await agentRun(args, cwd);
      if (args.includes('--directory') && cwd === done) {
        rmSync(join(done, '.metrics'), { recursive: true });
        symlinkSync(outside, join(done, '.metrics'));
      }
      return out;
    };
    const { copies } = await closedCopies(clone, agent, { open: [], upTo: 44 }, run);
    expect(copies).toEqual([expect.objectContaining({ path: done, task: 44 })]);
    expect(JSON.stringify(copies)).not.toContain('outside-name');
    expect(existsSync(join(outside, 'outside-name'))).toBe(true);
  });

  it('keeps a clone whose submodule with a commit on no remote was taken out, or removed from it, while git keeps its repository', async () => {
    const { root, agent } = agentFolder();
    const lib = join(root, 'lib.git'), seed = join(root, 'lib-seed');
    git(root, 'init', '-q', '--bare', '-b', 'main', lib);
    git(root, 'clone', '-q', lib, seed);
    git(seed, 'commit', '-q', '--allow-empty', '-m', 'lib');
    git(seed, 'push', '-q', 'origin', 'HEAD:main');
    for (const [n, takeOut] of [[45, ['submodule', 'deinit', '-q', '-f', 'lib']], [46, ['rm', '-q', '-f', 'lib']]] as const) {
      const clone = ownClone(root, agent, n);
      git(clone, '-c', 'protocol.file.allow=always', 'submodule', 'add', '-q', lib, 'lib');
      git(clone, 'commit', '-q', '-m', 'lib');
      git(clone, 'push', '-q', 'origin', `task-${n}`);
      git(join(clone, 'lib'), 'commit', '-q', '--allow-empty', '-m', 'not pushed');
      git(clone, ...takeOut);
      if (takeOut[0] === 'rm') {
        git(clone, 'commit', '-q', '-m', 'no lib');
        git(clone, 'push', '-q', 'origin', `task-${n}`);
      }
      const copy = await standaloneClosedCopy(clone, agent, { open: [], upTo: n }, agentGit(agent, OWNER)!);
      expect(copy).toEqual({ path: clone, task: n, removed: false, why: 'unpushed', reason: 'git keeps the repository of its submodule lib, which is not checked out, and what of it is on no remote cannot be told' });
      expect(existsSync(join(clone, '.git', 'modules', 'lib'))).toBe(true);
    }
  });

  it('removes a clone whose submodule is checked out and pushed, its repository git keeps among them', async () => {
    const { root, agent } = agentFolder();
    const lib = join(root, 'lib.git'), seed = join(root, 'lib-seed');
    git(root, 'init', '-q', '--bare', '-b', 'main', lib);
    git(root, 'clone', '-q', lib, seed);
    git(seed, 'commit', '-q', '--allow-empty', '-m', 'lib');
    git(seed, 'push', '-q', 'origin', 'HEAD:main');
    const clone = ownClone(root, agent, 47);
    git(clone, '-c', 'protocol.file.allow=always', 'submodule', 'add', '-q', lib, 'lib');
    git(clone, 'commit', '-q', '-m', 'lib');
    git(clone, 'push', '-q', 'origin', 'task-47');
    const copy = await standaloneClosedCopy(clone, agent, { open: [], upTo: 47 }, agentGit(agent, OWNER)!);
    expect(copy).toEqual({ path: clone, task: 47, removed: true });
  });

  it("keeps a clone where git's folder of its submodules' repositories is no folder to look through", async () => {
    const { root, agent } = agentFolder();
    const clone = ownClone(root, agent, 49);
    writeFileSync(join(clone, '.git', 'modules'), '');
    const copy = await standaloneClosedCopy(clone, agent, { open: [], upTo: 49 }, agentGit(agent, OWNER)!);
    expect(copy).toEqual({ path: clone, task: 49, removed: false, why: 'failed', reason: "git's folder of its submodules' repositories could not be looked through" });
    expect(existsSync(clone)).toBe(true);
  });

  it('keeps a clone whose remote is the clone itself, whose own branches would say every commit of it is on the remote', async () => {
    const { root, agent } = agentFolder();
    const clone = join(agent, 'task-50');
    git(root, 'clone', '-q', join(root, 'origin.git'), clone);
    git(clone, 'checkout', '-q', '-b', 'task-50');
    git(clone, 'commit', '-q', '--allow-empty', '-m', 'not pushed');
    git(clone, 'remote', 'set-url', 'origin', '.');
    const copy = await standaloneClosedCopy(clone, agent, { open: [], upTo: 50 }, agentGit(agent, OWNER)!);
    expect(copy).toEqual({ path: clone, task: 50, removed: false, why: 'unpushed', reason: 'its remote is in the copy itself, and goes with it' });
    expect(git(clone, 'log', '-1', '--format=%s').trim()).toBe('not pushed');
  });

  /* #2333: whatever of it cannot be looked through keeps the copy. Root reads a folder whatever its mode. */
  it.skipIf(process.getuid?.() === 0)("keeps a clone where a folder in git's folder of its submodules' repositories cannot be read", async () => {
    const { root, agent } = agentFolder();
    const clone = ownClone(root, agent, 50), locked = join(clone, '.git', 'modules', 'locked');
    mkdirSync(locked, { recursive: true });
    chmodSync(locked, 0o000);
    try {
      const copy = await standaloneClosedCopy(clone, agent, { open: [], upTo: 50 }, agentGit(agent, OWNER)!);
      expect(copy).toEqual({ path: clone, task: 50, removed: false, why: 'failed', reason: "git's folder of its submodules' repositories could not be looked through" });
      expect(existsSync(clone)).toBe(true);
    } finally {
      chmodSync(locked, 0o755);
    }
  });

  it("keeps a clone whose folder of its submodules' repositories holds more than the look goes through", async () => {
    const { root, agent } = agentFolder();
    const clone = ownClone(root, agent, 51), many = join(clone, '.git', 'modules', 'many');
    mkdirSync(many, { recursive: true });
    for (let i = 0; i <= 10_000; i++) writeFileSync(join(many, `f${i}`), '');
    const copy = await standaloneClosedCopy(clone, agent, { open: [], upTo: 51 }, agentGit(agent, OWNER)!);
    expect(copy).toEqual({ path: clone, task: 51, removed: false, why: 'failed', reason: "git's folder of its submodules' repositories could not be looked through" });
    expect(existsSync(clone)).toBe(true);
  });

  it('keeps a clone whose submodule taken out keeps work on no remote in a repository whose HEAD is a link', async () => {
    const { root, agent } = agentFolder();
    const lib = join(root, 'lib.git'), seed = join(root, 'lib-seed');
    git(root, 'init', '-q', '--bare', '-b', 'main', lib);
    git(root, 'clone', '-q', lib, seed);
    git(seed, 'commit', '-q', '--allow-empty', '-m', 'lib');
    git(seed, 'push', '-q', 'origin', 'HEAD:main');
    const clone = ownClone(root, agent, 52);
    git(clone, '-c', 'protocol.file.allow=always', 'submodule', 'add', '-q', lib, 'lib');
    git(clone, 'commit', '-q', '-m', 'lib');
    git(clone, 'push', '-q', 'origin', 'task-52');
    git(join(clone, 'lib'), 'checkout', '-q', '-b', 'work');
    git(join(clone, 'lib'), 'commit', '-q', '--allow-empty', '-m', 'not pushed');
    git(clone, 'submodule', 'deinit', '-q', '-f', 'lib');
    /* HEAD as git writes it with core.preferSymlinkRefs. Nothing else in it has a HEAD of its own, as the reflog's
       logs/HEAD and the clone's refs/remotes/origin/HEAD do, which would mark a folder of it instead and keep the copy
       by chance: on the code before, the copy goes, and the commit with it. */
    const kept = join(clone, '.git', 'modules', 'lib');
    git(kept, '-c', 'core.preferSymlinkRefs=true', 'symbolic-ref', 'HEAD', 'refs/heads/work');
    rmSync(join(kept, 'logs'), { recursive: true, force: true });
    rmSync(join(kept, 'refs', 'remotes', 'origin', 'HEAD'), { force: true });
    expect(lstatSync(join(kept, 'HEAD')).isSymbolicLink()).toBe(true);
    const copy = await standaloneClosedCopy(clone, agent, { open: [], upTo: 52 }, agentGit(agent, OWNER)!);
    expect(copy).toEqual({ path: clone, task: 52, removed: false, why: 'unpushed', reason: 'git keeps the repository of its submodule lib, which is not checked out, and what of it is on no remote cannot be told' });
    expect(existsSync(kept)).toBe(true);
  });

  it('keeps the worktree of a commit on no remote that only a ref of its own worktree holds, which git would remove with it', async () => {
    const { agent, clone, copy, trees } = agentFolder();
    const done = copy('shop-48', 'task-48');
    git(done, 'commit', '-q', '--allow-empty', '-m', 'not pushed');
    git(done, 'update-ref', 'refs/worktree/keep', 'HEAD');
    git(done, 'reset', '-q', '--hard', 'origin/task-48');
    const lines = await removeClosedCopies(clone, agent, { open: [], upTo: 48 }, OWNER);
    expect(lines).toEqual([`Kept the worktree of closed task #48 at ${done}: it has refs of its own worktree, which go with it.`]);
    expect(trees()).toEqual([clone, done]);
  });
});

type JobRun = Extract<ServerMessage, { type: 'job.run' }>;
const AGENT = '7d3c2a10-0000-4000-8000-000000000001';

describe("an agent's turn", () => {
  it('starts after the copies of closed tasks have gone, and the node log says what went', async () => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), 'hh-copies-turn-')));
    const agent = join(root, 'work', 'agents', AGENT), clone = join(agent, 'shop'), origin = join(root, 'shop.git');
    mkdirSync(agent, { recursive: true });
    git(root, 'init', '-q', '--bare', '-b', 'main', origin);
    git(root, 'clone', '-q', origin, clone);
    git(clone, 'commit', '-q', '--allow-empty', '-m', 'start');
    git(clone, 'push', '-q', 'origin', 'HEAD:main');
    const closed = join(agent, 'shop-4'), open = join(agent, 'shop-5');
    git(clone, 'worktree', 'add', '-q', '-b', 'task-4', closed, 'origin/main');
    git(clone, 'push', '-q', 'origin', 'task-4');
    git(clone, 'worktree', 'add', '-q', '-b', 'task-5', open, 'origin/main');
    const seen: boolean[] = [];
    const adapter: ProviderAdapter = {
      install: async () => {}, loggedIn: async () => true, login: async () => {}, secrets: async () => [],
      run: async () => { seen.push(existsSync(closed), existsSync(open)); return { ok: true, sessionId: 's', result: '', output: '', error: null, limits: null }; },
    };
    const lines: string[] = [];
    const msg: JobRun = {
      type: 'job.run', jobId: 'job-1', subscriptionId: 's1', provider: 'claude', prompt: 'hi', sessionId: null, model: null, timeoutMs: 60_000, secret: null, instructions: null, toolToken: null,
      workspace: { key: AGENT, repo: { url: `file://${origin}`, branch: 'main', token: '' }, tasks: { open: [5], upTo: 5 } },
    };
    const done = await runJob(adapter, msg, root, { prepareRepoBrowser: async () => {}, log: line => lines.push(line) });
    expect(done.ok).toBe(true);
    expect(seen).toEqual([false, true]);
    expect(lines).toEqual([`Removed the worktree of closed task #4 at ${closed}.`]);
  });
});
