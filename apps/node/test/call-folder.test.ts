import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { ServerMessage } from '@hornhoof/protocol';
import { afterEach, describe, expect, it } from 'vitest';
import { startDiskCare } from '../src/disk/care.js';
import { workingCopies } from '../src/disk/copies.js';
import { runJob, type ProviderAdapter, type RunInput, type RunResult } from '../src/runner.js';
import { agentGit } from '../src/task-copies.js';
import { realGit, type Git } from '../src/workspace.js';

type JobRun = Extract<ServerMessage, { type: 'job.run' }>;

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});
const folder = (name: string) => {
  const made = realpathSync(mkdtempSync(join(tmpdir(), `hh-${name}-`)));
  roots.push(made);
  return made;
};

const git = (cwd: string, ...args: string[]) =>
  execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();

function hosted() {
  const root = folder('hosted');
  const bare = join(root, 'shop.git'), seed = join(root, 'seed');
  git(root, 'init', '-q', '--bare', '-b', 'main', bare);
  git(root, 'clone', '-q', bare, seed);
  writeFileSync(join(seed, '.gitignore'), 'node_modules/\n*.log\n');
  git(seed, 'add', '.');
  git(seed, 'commit', '-q', '-m', 'start');
  git(seed, 'push', '-q', 'origin', 'HEAD:main');
  /* A release's tag on a commit no branch holds any more. */
  git(seed, 'commit', '-q', '--allow-empty', '-m', 'old release');
  git(seed, 'tag', 'v1');
  git(seed, 'push', '-q', 'origin', 'v1');
  return { url: `file://${bare}`, bare };
}

const call = (jobId: string, url: string | null): JobRun => ({
  type: 'job.run', jobId, subscriptionId: 's1', provider: 'claude', prompt: 'hi', sessionId: null, model: null, timeoutMs: 0, secret: null, instructions: null, toolToken: null, call: true,
  ...(url ? { workspace: { key: jobId, repo: { url, branch: 'main', token: '' } } } : {}),
});

/* Runs one call whose program does the given work in its folder, on the repository's clone when it has one. */
async function ran(work: (clone: string, callDir: string) => void, { url = hosted().url as string | null, git: run = realGit as Git, ok = true } = {}) {
  const dir = folder('node'), lines: string[] = [];
  const adapter: ProviderAdapter = {
    install: async () => {},
    loggedIn: async () => true,
    login: async () => {},
    secrets: async () => [],
    run: async () => { throw new Error('not a turn'); },
    oneCall: async (input: RunInput): Promise<RunResult> => {
      work(join(input.workDir, 'shop'), input.workDir);
      if (!ok) throw new Error('crashed');
      return { ok: true, sessionId: null, result: 'done', output: '', error: null, limits: null };
    },
  };
  const done = await runJob(adapter, call('call-1', url), dir, { git: run, prepareRepoBrowser: async () => {}, log: line => void lines.push(line), retryPauseMs: 0 });
  const at = join(dir, 'work', 'calls', 'call-1');
  return { done, lines, at, there: existsSync(at) };
}

const kept = (at: string, why: string) => [`Kept the folder of one-shot call call-1 at ${at}: ${why}.`];

const commit = (clone: string, file: string) => {
  writeFileSync(join(clone, file), 'work\n');
  git(clone, 'add', file);
  git(clone, 'commit', '-q', '-m', file);
};

describe('the folder of a one-shot call that ended', () => {
  it('goes once its commits are pushed, whatever the repository ignores or tags there', async () => {
    const { done, lines, there } = await ran((clone, callDir) => {
      commit(clone, 'answer.txt');
      git(clone, 'push', '-q', 'origin', 'HEAD:refs/heads/call-1');
      writeFileSync(join(clone, 'build.log'), 'output');
      writeFileSync(join(callDir, 'notes.md'), 'scratch');
    });
    expect(done).toMatchObject({ ok: true, result: 'done' });
    expect(there).toBe(false);
    expect(lines).toEqual([]);
  });

  it('goes after a program that failed and left nothing behind', async () => {
    const { done, there } = await ran(() => {}, { ok: false });
    expect(done).toMatchObject({ ok: false, error: 'agent_failed' });
    expect(there).toBe(false);
  });

  it('goes with a repository the call began that holds nothing yet', async () => {
    const { there, lines } = await ran((_, callDir) => git(callDir, 'init', '-q', 'scratch'));
    expect(there).toBe(false);
    expect(lines).toEqual([]);
  });

  it('says how many commits no remote has', async () => {
    const { lines, at } = await ran(clone => {
      commit(clone, 'one.txt');
      commit(clone, 'two.txt');
    });
    expect(lines).toEqual(kept(at, './shop has 2 commits that are not on the remote'));
  });

  it('goes without a repository', async () => {
    const { there, lines } = await ran((_, callDir) => writeFileSync(join(callDir, 'notes.md'), 'scratch'), { url: null });
    expect(there).toBe(false);
    expect(lines).toEqual([]);
  });

  it('stays with changes that are not committed, and the log says where and why', async () => {
    const { done, lines, at, there } = await ran(clone => writeFileSync(join(clone, 'draft.txt'), 'draft'));
    expect(done).toMatchObject({ ok: true, result: 'done' });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './shop has changes that are not committed'));
  });

  it('stays with a commit no remote has, also after a program that failed', async () => {
    const { lines, at, there } = await ran(clone => commit(clone, 'answer.txt'), { ok: false });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './shop has 1 commit that is not on the remote'));
  });

  it('stays with a commit only a tag of its own holds', async () => {
    const { lines, at, there } = await ran(clone => {
      commit(clone, 'answer.txt');
      git(clone, 'tag', 'answer');
      git(clone, 'reset', '-q', '--hard', 'HEAD~1');
    });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './shop has 1 commit that is not on the remote'));
  });

  it('stays with a file git is set not to show', async () => {
    const { lines, at, there } = await ran(clone => {
      git(clone, 'config', 'status.showUntrackedFiles', 'no');
      writeFileSync(join(clone, 'draft.txt'), 'draft');
    });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './shop has changes that are not committed'));
  });

  it('stays with a commit of a submodule, though the repository around it was pushed', async () => {
    const lib = hosted();
    const { lines, at, there } = await ran(clone => {
      git(clone, '-c', 'protocol.file.allow=always', 'submodule', 'add', '-q', lib.url, 'lib');
      commit(join(clone, 'lib'), 'fix.txt');
      git(clone, 'add', 'lib');
      git(clone, 'commit', '-q', '-m', 'lib');
      git(clone, 'push', '-q', 'origin', 'HEAD:refs/heads/call-1');
    });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './shop/lib has 1 commit that is not on the remote'));
  });

  it('goes with a submodule whose work is all on its remote', async () => {
    const lib = hosted();
    const { lines, there } = await ran(clone => {
      git(clone, '-c', 'protocol.file.allow=always', 'submodule', 'add', '-q', lib.url, 'lib');
      git(clone, 'commit', '-q', '-m', 'lib');
      git(clone, 'push', '-q', 'origin', 'HEAD:refs/heads/call-1');
    });
    expect(there).toBe(false);
    expect(lines).toEqual([]);
  });

  it('stays with stashed changes in a submodule', async () => {
    const lib = hosted();
    const { lines, at, there } = await ran(clone => {
      git(clone, '-c', 'protocol.file.allow=always', 'submodule', 'add', '-q', lib.url, 'lib');
      git(clone, 'commit', '-q', '-m', 'lib');
      git(clone, 'push', '-q', 'origin', 'HEAD:refs/heads/call-1');
      writeFileSync(join(clone, 'lib', '.gitignore'), 'changed\n');
      git(join(clone, 'lib'), 'stash', '-q');
    });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './shop/lib has stashed changes'));
  });

  it('stays with a commit made on no branch', async () => {
    const { lines, at, there } = await ran(clone => {
      git(clone, 'checkout', '-q', '--detach');
      commit(clone, 'answer.txt');
    });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './shop has 1 commit that is not on the remote'));
  });

  it('stays with stashed changes', async () => {
    const { lines, at, there } = await ran(clone => {
      writeFileSync(join(clone, '.gitignore'), 'changed\n');
      git(clone, 'stash', '-q');
    });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './shop has stashed changes'));
  });

  it('stays while a worktree the call made holds work', async () => {
    const { lines, at, there } = await ran((clone, callDir) => {
      git(clone, 'worktree', 'add', '-q', '--detach', join(callDir, 'side'));
      writeFileSync(join(callDir, 'side', 'draft.txt'), 'draft');
    });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './side has changes that are not committed'));
  });

  it('stays while a repository the call made itself holds work no remote has', async () => {
    const { lines, at, there } = await ran((_, callDir) => {
      mkdirSync(join(callDir, 'tool'));
      git(join(callDir, 'tool'), 'init', '-q', '-b', 'main');
      commit(join(callDir, 'tool'), 'tool.sh');
    });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, './tool has 1 commit that is not on the remote'));
  });

  it('stays when git cannot say what it holds', async () => {
    const failing: Git = async (args, opts) => {
      if (args[0] === 'status') throw new Error('index file corrupt');
      return realGit(args, opts);
    };
    const { lines, at, there } = await ran(() => {}, { git: failing });
    expect(there).toBe(true);
    expect(lines).toEqual(kept(at, 'git could not look at ./shop: index file corrupt'));
  });

  it('goes when its program never started, with all that was prepared', async () => {
    const dir = folder('node'), { url } = hosted();
    const adapter: ProviderAdapter = { install: async () => {}, loggedIn: async () => true, login: async () => {}, secrets: async () => [], run: async () => { throw new Error('not a turn'); }, oneCall: async () => { throw new Error('never'); } };
    const done = await runJob(adapter, call('call-1', url), dir, {
      prepareRepoBrowser: async () => {},
      beforeRun: async () => {
        writeFileSync(join(dir, 'work', 'calls', 'call-1', 'shop', 'half.txt'), 'half');
        throw new Error('The program could not be installed.');
      },
    });
    expect(done).toMatchObject({ ok: false, unstarted: true });
    expect(existsSync(join(dir, 'work', 'calls', 'call-1'))).toBe(false);
  });
});

describe("the folders of calls that ran no longer, in a node's disk care", () => {
  /* A node's folder with the calls a restart left behind: a clean one, one with work, one that runs, and a link. */
  function left() {
    const dir = folder('node'), { url } = hosted(), outside = folder('outside');
    const calls = join(dir, 'work', 'calls');
    mkdirSync(calls, { recursive: true });
    const cloned = (name: string) => {
      mkdirSync(join(calls, name));
      git(join(calls, name), 'clone', '-q', url, 'shop');
      return join(calls, name, 'shop');
    };
    cloned('clean');
    cloned('running');
    const worked = cloned('worked');
    commit(worked, 'answer.txt');
    mkdirSync(join(worked, 'node_modules', 'left-pad'), { recursive: true });
    writeFileSync(join(worked, 'node_modules', 'left-pad', 'index.js'), Buffer.alloc(64 * 1024, 1));
    mkdirSync(join(calls, 'empty'));
    writeFileSync(join(outside, 'keep.txt'), 'keep');
    symlinkSync(outside, join(calls, 'link'));
    return { dir, calls, worked, outside };
  }

  it('go unless they hold work on no remote, which keeps its commits and loses its installed dependencies', async () => {
    const { dir, calls, worked, outside } = left();
    const lines: string[] = [];
    const cleaner = workingCopies({ dir, git: agentGit(dir, { user: null, home: null }), tasks: () => null, runningCalls: () => new Set(['running']), log: line => void lines.push(line) });
    expect(await cleaner.clean()).toBeGreaterThan(0);
    expect(readdirSync(calls).sort()).toEqual(['link', 'running', 'worked']);
    expect(existsSync(join(worked, 'answer.txt'))).toBe(true);
    expect(existsSync(join(worked, 'node_modules'))).toBe(false);
    expect(existsSync(join(outside, 'keep.txt'))).toBe(true);
    const line = `Kept the folder of one-shot call worked at ${join(calls, 'worked')}: ./shop has 1 commit that is not on the remote.`;
    expect(lines).toEqual([line]);
    /* Said once; once the work is on the remote the folder goes. */
    await cleaner.clean();
    expect(lines).toEqual([line]);
    git(worked, 'push', '-q', 'origin', 'HEAD:refs/heads/worked');
    await cleaner.clean();
    expect(readdirSync(calls).sort()).toEqual(['link', 'running']);
  });

  it('stay where the node cannot tell which calls run', async () => {
    const { dir, calls } = left();
    await workingCopies({ dir, git: agentGit(dir, { user: null, home: null }), tasks: () => null }).clean();
    expect(readdirSync(calls).sort()).toEqual(['clean', 'empty', 'link', 'running', 'worked']);
  });

  it("go in the pass of the node's disk care", async () => {
    const { dir, calls } = left();
    const care = startDiskCare({ dir, owner: { user: null, home: null }, env: { HORNHOOF_DISK_SHARE: '0', HORNHOOF_DISK_GB: '1' }, checking: () => false, log: () => {}, disk: () => ({ total: 100e9, free: 50e9 }), runningCalls: () => new Set(['running']), firstMs: 3_600_000 });
    try {
      await care.pass();
    } finally {
      care.stop();
    }
    expect(readdirSync(calls).sort()).toEqual(['link', 'running', 'worked']);
  });
});
