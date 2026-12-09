import { execFileSync, spawn, type spawnSync } from 'node:child_process';
import { chmodSync, existsSync, linkSync, lstatSync, mkdirSync, mkdtempSync, opendirSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, unlinkSync, writeFileSync, type Stats } from 'node:fs';
import { lstat } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { basename, dirname, join, relative } from 'node:path';
import { MAX_RUN_FILES, RUN_FILE_BYTES, TEST_LOG_BYTES, type ServerMessage } from '@hornhoof/protocol';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import type { Remover } from '../src/disk/leftovers.js';
import { clearShared, partFiles, partFolders, PartsAfterStart, putOutputs, removeOldParts, runTests, SHARED_WALK, stopAllOf, stopTestUser, type PartFiles } from '../src/tests.js';
import { eventually } from '../../../test-support/eventually.mjs';
import { listenIn } from '../../../test-support/ports.mjs';

/* The node's reads of folders, watched and passed on as they are (Security #2457). */
vi.mock('node:fs', async original => {
  const fs = await original<typeof import('node:fs')>();
  return { ...fs, readdirSync: vi.fn(fs.readdirSync), opendirSync: vi.fn(fs.opendirSync) };
});

type TestRun = Extract<ServerMessage, { type: 'tests.run' }>;
/* A part's time that never runs out: the longest a timer waits, less the minute what a part made may still take to go on
   the task. */
const NEVER_MS = 2_147_483_647 - 60_000;

/* A clock that moves only when the test moves it, for the part's timers, its time and the waits that end at a moment,
   which Node's own AbortSignal.timeout would keep on the real clock. */
function fakeClock(): void {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
  vi.spyOn(AbortSignal, 'timeout').mockImplementation(ms => {
    const timer = new AbortController();
    setTimeout(() => { timer.abort(new DOMException('The operation timed out.', 'TimeoutError')); }, ms);
    return timer.signal;
  });
  onTestFinished(() => { vi.restoreAllMocks(); vi.useRealTimers(); });
}

const git = (cwd: string, ...args: string[]) => execFileSync('git', args, { cwd, encoding: 'utf8', env: { ...process.env, GIT_AUTHOR_NAME: 'T', GIT_AUTHOR_EMAIL: 't@t', GIT_COMMITTER_NAME: 'T', GIT_COMMITTER_EMAIL: 't@t' } }).trim();

/* A repository with a main branch and a branch per given name, each with marker.txt saying its name. */
function origin(branches: string[] = ['task-12-checkout']): { url: string; commits: Record<string, string> } {
  const work = mkdtempSync(join(tmpdir(), 'hh-origin-'));
  git(work, 'init', '--quiet', '--initial-branch=main');
  const commits: Record<string, string> = {};
  for (const branch of ['main', ...branches]) {
    if (branch !== 'main') git(work, 'checkout', '--quiet', '-b', branch, 'main');
    writeFileSync(join(work, 'marker.txt'), `${branch}\n`);
    git(work, 'add', 'marker.txt');
    git(work, 'commit', '--quiet', '-m', branch);
    commits[branch] = git(work, 'rev-parse', 'HEAD');
  }
  git(work, 'checkout', '--quiet', 'main');
  return { url: work, commits };
}

const nodeDir = () => mkdtempSync(join(tmpdir(), 'hh-node-'));
const run = (url: string, over: Partial<TestRun> = {}): TestRun => ({
  type: 'tests.run', partId: 'part-1', repo: { url, token: '' }, branch: 'task-12-checkout', task: 12, command: 'cat marker.txt', part: 1, parts: 1, timeoutMs: NEVER_MS, ...over,
});

describe('a part of a test run on a node', () => {
  it('clones the branch into a fresh folder, runs the command there and removes the folder', async () => {
    const { url, commits } = origin();
    const dir = nodeDir();
    const done = await runTests(run(url, { command: 'cat marker.txt; ls -a ..' }), { dir, user: null, hidden: [] });
    expect(done).toMatchObject({ type: 'tests.done', partId: 'part-1', ok: true, exitCode: 0, error: null, commit: commits['task-12-checkout'] });
    expect(done.log).toContain('task-12-checkout\n');
    expect(readdirSync(join(dir, 'runs'))).toEqual([]);
  });

  it('runs in runs/<part> of the data folder, with its home and temporary folder there', async () => {
    const { url } = origin();
    const dir = realpathSync(nodeDir());
    const done = await runTests(run(url, { command: 'pwd; echo "$HOME"; echo "$TMPDIR"' }), { dir, user: null, hidden: [] });
    const root = join(dir, 'runs', 'part-1');
    expect(done.log).toContain(`${join(root, 'repo')}\n${join(root, 'home')}\n${join(root, 'tmp')}\n`);
  });

  it('runs where the image checks that the quality tools read its sources as sources', async () => {
    const { url } = origin();
    const dir = realpathSync(nodeDir());
    const done = await runTests(run(url, { command: 'pwd' }), { dir, user: null, hidden: [] });
    const repo = relative(dir, done.log.split('\n').find(line => line.startsWith(dir))!);
    expect(readFileSync(new URL('../quality/test_part_paths.py', import.meta.url), 'utf8')).toContain(`PART_REPO = Path("/data/${repo}")`);
  });

  /* The image keeps the grammars of the quality tools in place and names them; without the name crapper fetches them from the
     network and fails where it cannot. */
  it('gives the quality tools the grammars the machine keeps, and nothing else of its own environment', async () => {
    vi.stubEnv('TREE_SITTER_LANGUAGE_PACK_CACHE_DIR', '/opt/hornhoof/grammars');
    vi.stubEnv('HH_SOMETHING_OF_THE_NODE', 'secret');
    onTestFinished(() => { vi.unstubAllEnvs(); });
    const { url } = origin();
    const done = await runTests(run(url, { command: 'printf "%s|%s\n" "$TREE_SITTER_LANGUAGE_PACK_CACHE_DIR" "$HH_SOMETHING_OF_THE_NODE"' }), { dir: nodeDir(), user: null, hidden: [] });
    expect(done).toMatchObject({ ok: true, exitCode: 0 });
    expect(done.log).toContain('/opt/hornhoof/grammars|\n');
  });

  it('exposes PLAYWRIGHT_BROWSERS_PATH on /data/browsers and prepares the repository browser before running the check', async () => {
    const { url } = origin();
    const dir = nodeDir();
    const seen: string[] = [];
    const done = await runTests(
      run(url, { command: 'printf "%s|%s\n" "$PLAYWRIGHT_BROWSERS_PATH" "$PLAYWRIGHT_SKIP_BROWSER_GC"' }),
      {
        dir,
        user: null,
        hidden: [],
        prepareRepoBrowser: async repoDir => {
          seen.push(repoDir);
        },
      },
    );
    expect(done).toMatchObject({ ok: true, exitCode: 0 });
    expect(seen).toHaveLength(1);
    expect(done.log).toContain(`${join(dir, 'browsers')}|1`);

    const failed = await runTests(run(url, { partId: 'part-2', command: 'echo should-not-run' }), {
      dir,
      user: null,
      hidden: [],
      prepareRepoBrowser: async () => {
        throw new Error('Playwright browsers could not start: libgbm.so.1 missing');
      },
    });
    expect(failed).toMatchObject({ ok: false, error: 'failed', exitCode: null });
    expect(failed.log).toContain('Playwright browsers could not start: libgbm.so.1 missing');
    expect(failed.log).not.toContain('should-not-run');
  });

  it("finds the task's own branch by its number when none is named, and says which when it cannot", async () => {
    const { url, commits } = origin(['task-12-checkout', 'task-120-other', 'task-7-a', 'task-7-b']);
    const dir = nodeDir();
    expect(await runTests(run(url, { branch: null }), { dir, user: null, hidden: [] })).toMatchObject({ ok: true, commit: commits['task-12-checkout'] });
    const several = await runTests(run(url, { branch: null, task: 7 }), { dir, user: null, hidden: [] });
    expect(several).toMatchObject({ ok: false, error: 'clone_failed', exitCode: null });
    expect(several.log).toContain('task-7-a, task-7-b');
    const none = await runTests(run(url, { branch: null, task: 99 }), { dir, user: null, hidden: [] });
    expect(none).toMatchObject({ ok: false, error: 'clone_failed' });
    expect(none.log).toContain('task-99');
    const missing = await runTests(run(url, { branch: 'task-5-gone' }), { dir, user: null, hidden: [] });
    expect(missing).toMatchObject({ ok: false, error: 'clone_failed' });
  });

  it("says why it found no branch when the repository's branches cannot be listed", async () => {
    const dir = nodeDir();
    const gone = join(dir, 'no-such-repository');
    const done = await runTests(run(gone, { branch: null, command: 'echo ran-the-command' }), { dir, user: null, hidden: [] });
    expect(done).toMatchObject({ ok: false, exitCode: null, error: 'clone_failed', commit: null });
    expect(done.log).toContain('no-such-repository');
    expect(done.log).not.toContain('ran-the-command');
  });

  it('says it was stopped when stopped while looking for its branch', async () => {
    const { url } = origin();
    const stop = new AbortController();
    stop.abort();
    const done = await runTests(run(url, { branch: null, command: 'echo ran-the-command' }), { dir: nodeDir(), user: null, hidden: [], signal: stop.signal });
    expect(done).toMatchObject({ ok: false, exitCode: null, error: 'cancelled', commit: null });
    expect(done.log).not.toContain('ran-the-command');
  });

  it("fails with the command's exit code, keeping the start and the end of a long log", async () => {
    const { url } = origin();
    const command = `echo FIRST; head -c ${2 * TEST_LOG_BYTES} /dev/zero | tr '\\0' x; echo; echo LAST; exit 3`;
    const done = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [] });
    expect(done).toMatchObject({ ok: false, error: 'failed', exitCode: 3 });
    expect(Buffer.byteLength(done.log)).toBeLessThanOrEqual(TEST_LOG_BYTES + 1024);
    expect(done.log).toContain('FIRST');
    expect(done.log).toContain('LAST');
    expect(done.log).toMatch(/left out/);
  });

  it('stops at its time limit together with every program the command started', async () => {
    const { url } = origin();
    const dir = nodeDir();
    fakeClock();
    let ended = false;
    const running = runTests(run(url, { command: 'touch started; sleep 30 & sleep 30; wait', timeoutMs: 1500 }), { dir, user: null, hidden: [] }).finally(() => { ended = true; });
    await eventually(() => existsSync(join(dir, 'runs', 'part-1', 'repo', 'started')));
    await vi.advanceTimersByTimeAsync(1499);
    expect(ended).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    const done = await running;
    expect(done).toMatchObject({ ok: false, error: 'timeout', exitCode: null });
    expect(done.log).toMatch(/did not finish within 2 s/);
    expect(readdirSync(join(dir, 'runs'))).toEqual([]);
  });

  it('stops when Hornhoof calls it off', async () => {
    const { url } = origin();
    const stop = new AbortController(), dir = nodeDir();
    const done = runTests(run(url, { command: 'touch going; sleep 30' }), { dir, user: null, hidden: [], signal: stop.signal });
    await eventually(() => existsSync(join(dir, 'runs', 'part-1', 'repo', 'going')));
    stop.abort();
    expect(await done).toMatchObject({ ok: false, error: 'cancelled', exitCode: null });
  });

  it('gives the command an empty output folder, and puts what it leaves there on the task, also when the tests failed', async () => {
    const { url } = origin();
    const dir = realpathSync(nodeDir());
    const { files, put } = taskFiles();
    const command = 'echo "out=$HH_OUT"; test -z "$(ls -A "$HH_OUT")" && echo empty; echo shot > "$HH_OUT/shot-375.png"; exit 3';
    const done = await runTests(run(url, { command }), { dir, user: null, hidden: [], files });
    expect(done).toMatchObject({ ok: false, exitCode: 3, error: 'failed' });
    expect(done.log).toContain(`out=${join(dir, 'runs', 'part-1', 'out')}\nempty\n`);
    expect(done.log).toMatch(/Put on the task: shot-375\.png\./);
    expect(put).toEqual([{ partId: 'part-1', name: 'shot-375.png', text: 'shot\n' }]);
    expect(readdirSync(join(dir, 'runs'))).toEqual([]);
  });

  it('puts nothing on the task when Hornhoof calls it off', async () => {
    const { url } = origin();
    const stop = new AbortController(), dir = nodeDir();
    const { files, put } = taskFiles();
    const done = runTests(run(url, { command: 'echo shot > "$HH_OUT/shot.png"; touch going; sleep 30' }), { dir, user: null, hidden: [], signal: stop.signal, files });
    await eventually(() => existsSync(join(dir, 'runs', 'part-1', 'repo', 'going')));
    stop.abort();
    const result = await done;
    expect(result).toMatchObject({ ok: false, error: 'cancelled' });
    expect(result.log).not.toMatch(/Put on the task/);
    expect(put).toEqual([]);
    expect(readdirSync(join(dir, 'runs'))).toEqual([]);
  });

  it('puts on the task only plain files of its own folder up to the size a part may, and at most as many as a part may', async () => {
    const { url } = origin();
    const { files, put } = taskFiles();
    const secret = join(nodeDir(), 'node.key');
    writeFileSync(secret, 'node-key\n');
    const many = Array.from({ length: MAX_RUN_FILES + 1 }, (_, i) => `f${String(i).padStart(2, '0')}.txt`);
    /* A link to a file outside $HH_OUT, a folder with a file in it, and a sparse file one byte over the size, which costs
       the disk nothing. */
    const command = `cd "$HH_OUT"; ln -s ${secret} a-link; mkdir a-sub; echo x > a-sub/y; truncate -s ${RUN_FILE_BYTES + 1} big.bin; for f in ${many.join(' ')}; do echo $f > $f; done`;
    const done = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [], files });
    expect(done.ok).toBe(true);
    expect(put.map(p => p.name)).toEqual(many.slice(0, MAX_RUN_FILES));
    expect(put.map(p => p.text).join('')).not.toContain('node-key');
    expect(done.log).toContain(`Only plain files up to ${RUN_FILE_BYTES / 1024 / 1024} MB go on the task, ${MAX_RUN_FILES} at most; left out: a-link, a-sub, big.bin, ${many.at(-1)}.`);
  });

  it("keeps the repository's token and the node's key out of the command and its log, and tells the command its part", async () => {
    const { url } = origin();
    const command = 'echo "token=[$HH_GIT_PASSWORD]"; echo node-key-1234567890 ghp_repotoken0123456789; echo "part $HH_TEST_PART of $HH_TEST_PARTS"; printf "\\033[31mred\\033[0m\\n"';
    const repo = { url: `file://${url}`, token: 'ghp_repotoken0123456789' };
    const done = await runTests(run(url, { command, repo, part: 2, parts: 3 }), { dir: nodeDir(), user: null, hidden: ['node-key-1234567890'] });
    expect(done.ok).toBe(true);
    expect(done.log).toContain('token=[]');
    expect(done.log).not.toContain('node-key-1234567890');
    expect(done.log).not.toContain('ghp_repotoken0123456789');
    expect(done.log).toContain('[hidden]');
    expect(done.log).toContain('part 2 of 3');
    expect(done.log).toContain('red\n');
    expect(done.log).not.toContain('\u001b[');
  });

  it('leaves nothing behind when the clone fails', async () => {
    const dir = nodeDir();
    const done = await runTests(run(join(tmpdir(), 'no-such-repo-hh')), { dir, user: null, hidden: [] });
    expect(done).toMatchObject({ ok: false, error: 'clone_failed' });
    expect(existsSync(join(dir, 'runs', 'part-1'))).toBe(false);
  });

  /* As the product run's config does by itself: a machine of 16 cores and 7 GB free went to swap with half its cores in workers. */
  it("gives Vitest the cores the load leaves free and as many workers as the free memory holds, unless a count is named", async () => {
    const { url } = origin();
    const command = 'echo "workers=$VITEST_MAX_WORKERS"', gib = 2 ** 30;
    const idle = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [], cpus: 16, load: 0, memFree: 64 * gib, env: {} });
    expect(idle.log).toContain('workers=15\n');
    const some = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [], cpus: 16, load: 4.5, memFree: 64 * gib, env: {} });
    expect(some.log).toContain('workers=11\n');
    const busy = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [], cpus: 16, load: 12, memFree: 64 * gib, env: {} });
    expect(busy.log).toContain('workers=4\n');
    const memory = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [], cpus: 16, load: 0, memFree: 11.5 * gib, env: {} });
    expect(memory.log).toContain('workers=4\n');
    const short = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [], cpus: 16, load: 0, memFree: 2 * gib, env: {} });
    expect(short.log).toContain('workers=1\n');
    const one = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [], cpus: 1, load: 0, memFree: 64 * gib, env: {} });
    expect(one.log).toContain('workers=1\n');
    const presetEnv = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [], cpus: 16, env: { VITEST_MAX_WORKERS: '3' } });
    expect(presetEnv.log).toContain('workers=3\n');
    /* Vitest also takes a share of the cores, which the machine keeps as it named it. */
    const presetShare = await runTests(run(url, { command }), { dir: nodeDir(), user: null, hidden: [], cpus: 16, env: { VITEST_MAX_WORKERS: '50%' } });
    expect(presetShare.log).toContain('workers=50%\n');
    const presetCmd = await runTests(run(url, { command: 'VITEST_MAX_WORKERS=2 sh -c \'echo "workers=$VITEST_MAX_WORKERS"\'' }), { dir: nodeDir(), user: null, hidden: [], cpus: 16, env: {} });
    expect(presetCmd.log).toContain('workers=2\n');
  });
});

/* Hornhoof's side of a part's files: the task's files it hands out, and the files put on the task. */
function taskFiles(have: Record<string, string> = {}) {
  const put: { partId: string; name: string; text: string }[] = [];
  const files: PartFiles = {
    async get(partId, name) {
      if (!(name in have)) throw new Error(`Hornhoof answered 404: task 12 has no file ${name}.`);
      return Buffer.from(have[name]!);
    },
    async put(partId, name, bytes) {
      put.push({ partId, name, text: bytes.toString('utf8') });
    },
  };
  return { files, put };
}

/* Task files that never come and never go, until the part's signal ends the wait. stalledWaits counts the waits begun. */
let stalledWaits = 0;
const stalled: PartFiles = {
  get: (_partId, _name, signal) => new Promise((_, reject) => { stalledWaits++; signal?.addEventListener('abort', () => reject(new Error('aborted'))); }),
  put: (_partId, _name, _bytes, signal) => new Promise((_, reject) => { stalledWaits++; signal?.addEventListener('abort', () => reject(new Error('aborted'))); }),
};

/* A new commit on the branch, as when someone pushes after Hornhoof pinned the one before it. */
function moveBranch(url: string, branch: string): string {
  git(url, 'checkout', '--quiet', branch);
  writeFileSync(join(url, 'marker.txt'), 'moved\n');
  git(url, 'add', 'marker.txt');
  git(url, 'commit', '--quiet', '-m', 'moved');
  const head = git(url, 'rev-parse', 'HEAD');
  git(url, 'checkout', '--quiet', 'main');
  return head;
}

describe('a part pinned to one commit', () => {
  it('checks the pinned commit after its branch moved on, and says that is what it checked', async () => {
    const { url, commits } = origin();
    const pinned = commits['task-12-checkout']!;
    expect(moveBranch(url, 'task-12-checkout')).not.toBe(pinned);
    const done = await runTests(run(url, { commitSha: pinned }), { dir: nodeDir(), user: null, hidden: [] });
    expect(done).toMatchObject({ ok: true, exitCode: 0, error: null, commit: pinned });
    expect(done.log).toContain('task-12-checkout\n');
    expect(done.log).not.toContain('moved\n');
  });

  it('finds the pinned commit without a branch name', async () => {
    const { url, commits } = origin(['elsewhere']);
    const done = await runTests(run(url, { branch: null, commitSha: commits.elsewhere! }), { dir: nodeDir(), user: null, hidden: [] });
    expect(done).toMatchObject({ ok: true, commit: commits.elsewhere });
    expect(done.log).toContain('elsewhere\n');
  });

  it('never runs the command when the repository does not have the pinned commit', async () => {
    const { url } = origin();
    const done = await runTests(run(url, { commitSha: 'f'.repeat(40), command: 'echo ran-the-command' }), { dir: nodeDir(), user: null, hidden: [] });
    expect(done).toMatchObject({ ok: false, exitCode: null, error: 'clone_failed', commit: null });
    expect(done.log).not.toContain('ran-the-command');
  });

  it('never runs the command when the checkout lands on another commit, and reports the one it landed on', async () => {
    const { url, commits } = origin();
    /* An annotated tag's own object can be fetched, and checking it out lands on the commit it points at. */
    git(url, 'tag', '-a', 'v1', '-m', 'v1', commits['task-12-checkout']!);
    const tag = git(url, 'rev-parse', 'v1');
    expect(tag).not.toBe(commits['task-12-checkout']);
    const seen: string[] = [];
    const done = await runTests(run(url, { commitSha: tag, command: 'echo ran-the-command' }), { dir: nodeDir(), user: null, hidden: [], prepareRepoBrowser: async repoDir => void seen.push(repoDir) });
    expect(done).toMatchObject({ ok: false, exitCode: null, error: 'clone_failed', commit: commits['task-12-checkout'] });
    expect(done.log).not.toContain('ran-the-command');
    expect(seen).toEqual([]);
  });

  it('says it was stopped, not that the commit is missing, when stopped before it got there', async () => {
    const { url, commits } = origin();
    const stop = new AbortController();
    stop.abort();
    const done = await runTests(run(url, { commitSha: commits['task-12-checkout']!, command: 'echo ran-the-command' }), { dir: nodeDir(), user: null, hidden: [], signal: stop.signal });
    expect(done).toMatchObject({ ok: false, exitCode: null, error: 'cancelled', commit: null });
    expect(done.log).not.toContain('ran-the-command');
  });

  it('leaves the origin remote in place for commands that read it', async () => {
    const { url, commits } = origin();
    const done = await runTests(run(url, { commitSha: commits['task-12-checkout']!, command: 'git remote get-url origin' }), { dir: nodeDir(), user: null, hidden: [] });
    expect(done).toMatchObject({ ok: true });
    expect(done.log).toContain(`\n${url}\n`);
  });
});

describe('the folders a restart left parts in', () => {
  it('go with what parts left there, read-only folders too, and nothing else goes', async () => {
    const dir = nodeDir();
    const left = join(dir, 'tests', 'part-0', 'repo');
    mkdirSync(left, { recursive: true });
    writeFileSync(join(left, 'marker.txt'), 'left\n');
    chmodSync(left, 0o555);
    mkdirSync(join(dir, 'cache', 'dependencies'), { recursive: true });
    const lines: string[] = [];
    await removeOldParts(dir, line => lines.push(line));
    expect(readdirSync(dir)).toEqual(['cache']);
    expect(readdirSync(join(dir, 'cache'))).toEqual(['dependencies']);
    expect(lines).toEqual([]);
  });

  it('take a part and a harness sync a restart stopped, as neither comes back to its folder', async () => {
    const dir = nodeDir();
    const part = join(dir, 'runs', 'part-1', 'builders', 'unit-1');
    mkdirSync(part, { recursive: true });
    chmodSync(part, 0o555);
    mkdirSync(join(dir, 'runs', 'harness-request-1', 'repo'), { recursive: true });
    const lines: string[] = [];
    await removeOldParts(dir, line => lines.push(line));
    expect(readdirSync(dir)).toEqual([]);
    expect(lines).toEqual([]);
  });

  it('is no trouble on a node that never had it', async () => {
    const lines: string[] = [];
    await removeOldParts(nodeDir(), line => lines.push(line));
    expect(lines).toEqual([]);
  });

  it('is said, not thrown, when it cannot go', async () => {
    const file = join(nodeDir(), 'file');
    writeFileSync(file, '');
    const lines: string[] = [];
    await removeOldParts(file, line => lines.push(line));
    expect(lines).toEqual([expect.stringMatching(/^The old folder of test runs could not be removed: .+/)]);
  });

  it("take what the user of checks left with that user's rights alone, and keep it while a program of theirs runs, saying why", async () => {
    const dir = nodeDir(), proc = nodeDir();
    const repo = join(dir, 'runs', 'part-1', 'repo');
    mkdirSync(repo, { recursive: true });
    writeFileSync(join(repo, 'file'), 'left\n');
    mkdirSync(join(proc, '77'));
    writeFileSync(join(proc, '77', 'status'), 'Name:\tvitest\nState:\tS (sleeping)\nUid:\t4242\t4242\t4242\t4242\n');
    /* A test runs as one user: the clone is the user of checks' as the node is told when it looks at it. */
    const look = async (path: string): Promise<Stats> => {
      const seen = await lstat(path);
      return path === repo ? Object.assign(Object.create(seen) as Stats, { uid: 4242, gid: 4242 }) : seen;
    };
    const removals: string[] = [];
    const remove: Remover = async (path, as) => {
      removals.push(`${path} as ${as.uid}`);
      rmSync(path, { recursive: true, force: true });
      return true;
    };
    const lines: string[] = [];
    await removeOldParts(dir, line => lines.push(line), { proc, look, remove });
    expect(existsSync(join(repo, 'file'))).toBe(true);
    expect(removals).toEqual([]);
    expect(lines).toEqual([`The old folder of test runs could not be removed: ${repo} stays: a program of user 4242 still runs`]);
    rmSync(join(proc, '77'), { recursive: true });
    await removeOldParts(dir, line => lines.push(line), { proc, look, remove });
    expect(removals).toEqual([`${repo} as 4242`]);
    expect(readdirSync(dir)).toEqual([]);
    expect(lines).toHaveLength(1);
  });

  it("open what the user of checks made read-only, as Go makes its cache of modules, and take it with that user's rights", async () => {
    const dir = nodeDir(), proc = nodeDir();
    const runs = join(dir, 'runs'), part = join(runs, 'part-1'), mod = join(part, 'home', 'go', 'pkg', 'mod');
    mkdirSync(join(mod, 'm@v1'), { recursive: true });
    writeFileSync(join(mod, 'm@v1', 'go.mod'), 'module m\n');
    chmodSync(join(mod, 'm@v1'), 0o555);
    chmodSync(mod, 0o555);
    onTestFinished(() => { if (existsSync(part)) execFileSync('chmod', ['-R', 'u+rwX', part]); });
    /* A test runs as one user, the owner of the home: the node is told it runs as another, whose folders of runs and of the
       part are those it finds, so the home goes with the rights of the user of checks, which are the test's own. */
    const node = { uid: 4242, gid: 4242 };
    const look = async (path: string): Promise<Stats> => {
      const seen = await lstat(path);
      return [runs, part].includes(path) ? Object.assign(Object.create(seen) as Stats, node) : seen;
    };
    const lines: string[] = [];
    await removeOldParts(dir, line => lines.push(line), { node, proc, look });
    expect(lines).toEqual([]);
    expect(readdirSync(dir)).toEqual([]);
  });

  it('let the node go on at once, while its first part, harness sync or author check waits until they have gone', async () => {
    let gone!: () => void;
    const removal = new Promise<void>(resolve => { gone = resolve; });
    const parts = new PartsAfterStart(removal);
    const ran: string[] = [];
    const part = parts.run(undefined, async () => { ran.push('part'); return 'done'; }, () => {});
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(ran).toEqual([]);
    gone();
    await expect(part).resolves.toBe('done');
    expect(ran).toEqual(['part']);
  });

  it('end the wait of a part that is stopped meanwhile at once, and it never runs', async () => {
    const parts = new PartsAfterStart(new Promise<void>(() => {}));
    const stop = new AbortController(), ran: string[] = [];
    const part = parts.run(stop.signal, async () => { ran.push('part'); }, () => {});
    stop.abort(new Error('called off'));
    await expect(part).rejects.toThrow('called off');
    expect(ran).toEqual([]);
  });
});

describe('a part of other work on a node', () => {
  const work = (over: Partial<TestRun> = {}): TestRun => ({
    type: 'tests.run', kind: 'work', partId: 'part-1', repo: null, branch: null, task: 12, command: 'true', part: 1, parts: 1, timeoutMs: NEVER_MS, ...over,
  });

  it('asks for a branch when it has a repository and none is named, and does not guess the task\'s', async () => {
    const { url } = origin(['task-12']);
    const done = await runTests(work({ repo: { url, token: '' }, command: 'echo ran-the-command' }), { dir: nodeDir(), user: null, hidden: [] });
    expect(done).toMatchObject({ ok: false, exitCode: null, error: 'clone_failed', commit: null });
    expect(done.log).toContain('Name the branch to clone.');
    expect(done.log).not.toContain('ran-the-command');
  });

  it("stops what its user still runs before it hands the user the part's folders, so no program of theirs swaps one for a link meanwhile (#2459)", async () => {
    const dir = nodeDir(), proc = nodeDir();
    const me = { uid: process.getuid!(), gid: process.getgid!() };
    /* A program of the user that outlived the part before, which the node finds in /proc. */
    const left = spawn('sleep', ['30'], { stdio: 'ignore' });
    onTestFinished(() => void left.kill('SIGKILL'));
    symlinkSync(`/proc/${left.pid}`, join(proc, String(left.pid)));
    /* What the command says is worked out as it runs, so the log's copy of the command matches neither. */
    const look = `if kill -0 ${left.pid} 2>/dev/null && ! grep -q '^State:.Z' /proc/${left.pid}/status; then echo "running-$((40+2))"; else echo "stopped-$((40+2))"; fi`;
    const done = await runTests(work({ command: look }), { dir, user: me, hidden: [], proc, shared: [] });
    expect(done.log).toContain('stopped-42');
    expect(done.log).not.toContain('running-42');
  });

  it("goes at its end with the rights of the user who worked in it, whose folders the node never walks itself (#2420)", async () => {
    const dir = nodeDir(), proc = nodeDir();
    const me = { uid: process.getuid!(), gid: process.getgid!() };
    const root = join(dir, 'runs', 'part-1');
    /* A test runs as one user: the folders its part works in are another user's, as the node is told when it looks. A program
       of that user that slipped past the stop could swap a folder in them for a link while the node walked them. */
    const look = async (path: string): Promise<Stats> => {
      const seen = await lstat(path);
      return dirname(path) === root ? Object.assign(Object.create(seen) as Stats, { uid: 4242, gid: 4242 }) : seen;
    };
    const removals: string[] = [];
    const remove: Remover = async (path, as) => {
      removals.push(`${relative(root, path)} as ${as.uid}`);
      rmSync(path, { recursive: true, force: true });
      return true;
    };
    /* No shared folder: run as a user of the node's own, as on a node, the part's end would clear the machine's /tmp. */
    const done = await runTests(work({ command: 'mkdir -p "$HOME/deep/er" && touch "$HOME/deep/er/made"' }), { dir, user: me, hidden: [], proc, runs: { look, remove }, shared: [] });
    expect(done).toMatchObject({ ok: true });
    expect(removals.sort()).toEqual(['home as 4242', 'out as 4242', 'tmp as 4242', 'work as 4242']);
    expect(readdirSync(join(dir, 'runs'))).toEqual([]);
  });

  it('runs in runs/<part> of the data folder, beside a clone too, with its folders there', async () => {
    const dir = realpathSync(nodeDir());
    const root = join(dir, 'runs', 'part-1');
    const command = 'pwd; echo "$HH_IN"; echo "$HH_OUT"';
    const alone = await runTests(work({ command }), { dir, user: null, hidden: [], files: taskFiles().files });
    expect(alone.log).toContain(`${join(root, 'work')}\n${join(root, 'work')}\n${join(root, 'out')}\n`);
    const { url } = origin();
    const cloned = await runTests(work({ command, repo: { url, token: '' }, branch: 'task-12-checkout' }), { dir, user: null, hidden: [], files: taskFiles().files });
    expect(cloned.log).toContain(`${join(root, 'repo')}\n${join(root, 'in')}\n${join(root, 'out')}\n`);
  });

  it("runs in an empty folder with the task's files in it, and puts what it leaves in its output folder on the task", async () => {
    const dir = nodeDir();
    const { files, put } = taskFiles({ 'data.csv': 'a,b\n' });
    const command = 'ls -A; cat data.csv > "$HH_OUT/copy.csv"; echo "part $HH_PART of $HH_PARTS"; test "$(cd "$HH_IN" && pwd -P)" = "$(pwd -P)" && echo same';
    const done = await runTests(work({ command, files: ['data.csv'], part: 2, parts: 3 }), { dir, user: null, hidden: [], files });
    expect(done).toMatchObject({ type: 'tests.done', partId: 'part-1', ok: true, exitCode: 0, error: null, commit: null });
    expect(done.log).toContain('data.csv\n');
    expect(done.log).toContain('part 2 of 3');
    expect(done.log).toContain('same');
    expect(done.log).toMatch(/Put on the task: copy\.csv/);
    expect(put).toEqual([{ partId: 'part-1', name: 'copy.csv', text: 'a,b\n' }]);
    expect(readdirSync(join(dir, 'runs'))).toEqual([]);
  });

  it('leaves out of the task what is not a plain file, a named pipe too, without waiting on it', async () => {
    const { files, put } = taskFiles();
    const done = await runTests(work({ command: 'mkfifo "$HH_OUT/pipe"; mkdir "$HH_OUT/sub"; echo made > "$HH_OUT/made.txt"' }), { dir: nodeDir(), user: null, hidden: [], files });
    expect(done).toMatchObject({ ok: true });
    expect(put).toEqual([{ partId: 'part-1', name: 'made.txt', text: 'made\n' }]);
    expect(done.log).toMatch(/left out: pipe, sub/);
  });

  it('puts nothing on the task when the command put something else in place of its output folder', async () => {
    const elsewhere = nodeDir();
    writeFileSync(join(elsewhere, 'secret.txt'), 'not yours\n');
    const { files, put } = taskFiles();
    const done = await runTests(work({ command: `rmdir "$HH_OUT"; ln -s ${elsewhere} "$HH_OUT"` }), { dir: nodeDir(), user: null, hidden: [], files });
    expect(put).toEqual([]);
    expect(done.log).toMatch(/output folder is no longer the part's own/);
  });

  it("stops waiting for a task's file when the part is stopped or its time is up, and removes its folder", async () => {
    const dir = nodeDir();
    const stop = new AbortController(), asked = stalledWaits;
    const stopping = runTests(work({ files: ['data.csv'], command: 'echo RAN' }), { dir, user: null, hidden: [], files: stalled, signal: stop.signal });
    await eventually(() => stalledWaits > asked);
    stop.abort();
    const stopped = await stopping;
    expect(stopped).toMatchObject({ ok: false, error: 'cancelled' });
    expect(stopped.log).not.toContain('RAN');
    fakeClock();
    const waited = stalledWaits;
    let ended = false;
    const waiting = runTests(work({ files: ['data.csv'], command: 'echo RAN', timeoutMs: 300 }), { dir, user: null, hidden: [], files: stalled }).finally(() => { ended = true; });
    await eventually(() => stalledWaits > waited);
    await vi.advanceTimersByTimeAsync(299);
    expect(ended).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    const late = await waiting;
    expect(late).toMatchObject({ ok: false, error: 'timeout' });
    expect(readdirSync(join(dir, 'runs'))).toEqual([]);
  });

  it('stops putting what it made on the task when the part is stopped meanwhile', async () => {
    const dir = nodeDir();
    const stop = new AbortController(), asked = stalledWaits;
    const done = runTests(work({ command: 'echo made > "$HH_OUT/a.txt"; echo made > "$HH_OUT/b.txt"' }), { dir, user: null, hidden: [], files: stalled, signal: stop.signal });
    await eventually(() => stalledWaits > asked);
    stop.abort();
    const result = await done;
    expect(result.log).toMatch(/Stopped before a\.txt went on the task\./);
    expect(result.log).not.toMatch(/Put on the task|b\.txt (went|could)/);
    expect(readdirSync(join(dir, 'runs'))).toEqual([]);
  });

  it("keeps the part's folder the node's, and gives its user only the folders inside it", () => {
    const root = '/n/runs/part-1';
    expect(partFolders(root, work())).toEqual({ own: root, user: ['home', 'tmp', 'out', 'work'].map(f => join(root, f)) });
    expect(partFolders(root, work({ repo: { url: 'https://x/y.git', token: '' } }))).toEqual({ own: root, user: ['home', 'tmp', 'out', 'in', 'repo'].map(f => join(root, f)) });
    expect(partFolders(root, work({ kind: undefined, repo: { url: 'https://x/y.git', token: '' } }))).toEqual({ own: root, user: ['home', 'tmp', 'out', 'repo'].map(f => join(root, f)) });
  });

  it("puts nothing on the task from an output folder its user does not own", async () => {
    const folder = nodeDir();
    writeFileSync(join(folder, 'made.txt'), 'made\n');
    const { files, put } = taskFiles();
    const lines: string[] = [];
    const me = { uid: process.getuid!(), gid: process.getgid!() };
    await putOutputs(work(), folder, { ...me, uid: me.uid + 1 }, files, { line: (l: string) => void lines.push(l) } as never, new AbortController().signal);
    expect(put).toEqual([]);
    expect(lines.join('\n')).toMatch(/output folder is no longer the part's own/);
    await putOutputs(work(), folder, me, files, { line: (l: string) => void lines.push(l) } as never, new AbortController().signal);
    expect(put).toEqual([{ partId: 'part-1', name: 'made.txt', text: 'made\n' }]);
  });

  it("clones a branch first when it has one, with the task's files beside it", async () => {
    const { url, commits } = origin();
    const { files, put } = taskFiles({ 'data.csv': 'x\n' });
    const done = await runTests(work({ repo: { url, token: '' }, branch: 'task-12-checkout', files: ['data.csv'], command: 'cat marker.txt; cat "$HH_IN/data.csv"; ls' }), { dir: nodeDir(), user: null, hidden: [], files });
    expect(done).toMatchObject({ ok: true, commit: commits['task-12-checkout'] });
    expect(done.log).toContain('task-12-checkout\nx\n');
    expect(done.log).not.toMatch(/^data\.csv$/m);
    expect(put).toEqual([]);
  });

  it("fails without running the command when a task file cannot be fetched", async () => {
    const dir = nodeDir();
    const { files } = taskFiles();
    const done = await runTests(work({ files: ['gone.csv'], command: 'echo RAN' }), { dir, user: null, hidden: [], files });
    expect(done).toMatchObject({ ok: false, error: 'files_failed', exitCode: null });
    expect(done.log).toContain('gone.csv');
    expect(done.log).not.toContain('RAN');
    expect(readdirSync(join(dir, 'runs'))).toEqual([]);
  });

  it('puts only plain files from the output folder, at most the most a part may, also when the command failed', async () => {
    const secret = join(mkdtempSync(join(tmpdir(), 'hh-secret-')), 'key');
    writeFileSync(secret, 'node-key-1234567890');
    const { files, put } = taskFiles();
    const many = Array.from({ length: MAX_RUN_FILES + 2 }, (_, i) => `f${String(i).padStart(2, '0')}.txt`);
    const command = `cd "$HH_OUT"; for f in ${many.join(' ')}; do echo $f > $f; done; ln -s ${secret} key; mkdir sub; echo x > sub/y; exit 4`;
    const done = await runTests(work({ command }), { dir: nodeDir(), user: null, hidden: [], files });
    expect(done).toMatchObject({ ok: false, error: 'failed', exitCode: 4 });
    expect(put.map(p => p.name)).toEqual(many.slice(0, MAX_RUN_FILES));
    expect(put.some(p => p.text.includes('node-key'))).toBe(false);
    expect(done.log).toMatch(new RegExp(`left out: ${many[MAX_RUN_FILES]}, ${many[MAX_RUN_FILES + 1]}, key, sub`));
  });

  it('says which file could not go on the task, and goes on with the others', async () => {
    const files: PartFiles = {
      get: async () => Buffer.alloc(0),
      put: async (_partId, name) => {
        if (name === 'a.txt') throw new Error('Hornhoof answered 413: Task 12 holds too many files.');
      },
    };
    const done = await runTests(work({ command: 'echo a > "$HH_OUT/a.txt"; echo b > "$HH_OUT/b.txt"' }), { dir: nodeDir(), user: null, hidden: [], files });
    expect(done.ok).toBe(true);
    expect(done.log).toMatch(/a\.txt could not go on the task: Hornhoof answered 413/);
    expect(done.log).toMatch(/Put on the task: b\.txt/);
  });

  /* #2295: Hornhoof restarts for its update for minutes, and what a part made waits for it instead of going nowhere. */
  const unreached = (tries: { n: number }, failing: number, onFirst?: () => void): PartFiles => ({
    get: async () => Buffer.alloc(0),
    put: async () => {
      tries.n += 1;
      if (tries.n === 1) onFirst?.();
      if (tries.n <= failing) throw new TypeError('fetch failed');
    },
  });

  it('puts what it made on the task once Hornhoof is back, as after a restart for its update', async () => {
    fakeClock();
    const tries = { n: 0 };
    let ended = false;
    const done = runTests(work({ command: 'echo a > "$HH_OUT/a.txt"' }), { dir: nodeDir(), user: null, hidden: [], files: unreached(tries, 3) }).finally(() => { ended = true; });
    for (let tried = 1; tried <= 3; tried++) {
      await eventually(() => tries.n >= tried || ended);
      expect(ended).toBe(false);
      await vi.advanceTimersByTimeAsync(5_000);
    }
    const result = await done;
    expect(result).toMatchObject({ ok: true, exitCode: 0, error: null });
    expect(result.log).toMatch(/Put on the task: a\.txt\./);
    expect(tries.n).toBe(4);
  });

  it("puts what it made on the task though the machine's check slot was lost meanwhile, as its own stop never came", async () => {
    fakeClock();
    const tries = { n: 0 }, lease = new AbortController();
    let ended = false;
    const files = unreached(tries, 1, () => { lease.abort(new Error('Machine check queue lease was lost.')); });
    const done = runTests(work({ command: 'echo a > "$HH_OUT/a.txt"' }), { dir: nodeDir(), user: null, hidden: [], files, signal: lease.signal, stop: new AbortController().signal }).finally(() => { ended = true; });
    await eventually(() => tries.n >= 1 || ended);
    /* The slot is lost with the first try, and the part goes on: it waits to try again. */
    expect(ended).toBe(false);
    await vi.advanceTimersByTimeAsync(5_000);
    const result = await done;
    expect(tries.n).toBe(2);
    expect(result.log).not.toMatch(/Stopped before/);
    expect(result.log).toMatch(/Put on the task: a\.txt\./);
  });

  /* An upload Hornhoof holds without an answer, as a connection that hangs, until the time for the files is over. */
  const hanging = (tries: { n: number }): PartFiles => ({
    get: async () => Buffer.alloc(0),
    put: (_partId, _name, _bytes, signal) => new Promise<void>((_, reject) => {
      tries.n += 1;
      const gone = () => { reject(signal?.reason ?? new Error('Aborted.')); };
      if (signal?.aborted) gone();
      else signal?.addEventListener('abort', gone, { once: true });
    }),
  });

  it('fails, and names what did not go on the task, when the time for the files is over in the middle of an upload', async () => {
    fakeClock();
    const tries = { n: 0 };
    let ended = false;
    const command = 'echo a > "$HH_OUT/a.txt"; echo b > "$HH_OUT/b.txt"';
    const done = runTests(work({ command, timeoutMs: 60_000 }), { dir: nodeDir(), user: null, hidden: [], files: hanging(tries) }).finally(() => { ended = true; });
    await eventually(() => tries.n >= 1 || ended);
    expect(ended).toBe(false);
    await vi.advanceTimersByTimeAsync(10 * 60_000);
    const result = await done;
    expect(result).toMatchObject({ ok: false, exitCode: 0, error: 'files_failed' });
    expect(result.log).not.toMatch(/Stopped before/);
    expect(result.log).toMatch(/These did not go on the task, as Hornhoof could not be reached for 10 min: a\.txt, b\.txt\./);
  });

  it('fails, and names what did not go on the task, when Hornhoof stays out of reach', async () => {
    fakeClock();
    const tries = { n: 0 };
    let ended = false;
    const done = runTests(work({ command: 'echo a > "$HH_OUT/a.txt"' }), { dir: nodeDir(), user: null, hidden: [], files: unreached(tries, Infinity) }).finally(() => { ended = true; });
    await eventually(() => tries.n >= 1 || ended);
    expect(ended).toBe(false);
    await vi.advanceTimersByTimeAsync(10 * 60_000);
    const result = await done;
    expect(result).toMatchObject({ ok: false, exitCode: 0, error: 'files_failed' });
    expect(result.log).toMatch(/These did not go on the task, as Hornhoof could not be reached for 10 min: a\.txt\./);
  });
});

/* A look at /proc sees one moment, and a chain of forks outruns it (Security #2459): kill(-1) made as the user reaches every
   program of theirs at once, and the kernel cancels a fork the signal meets. */
describe("the programs of a checks' user, stopped", () => {
  const fakeSpawn = (runs: unknown[][]) => ((...args: unknown[]) => { runs.push(args); return { status: 0 }; }) as unknown as typeof spawnSync;

  it('all at once, and all at once again for as long as /proc still shows one of them (#2459)', async () => {
    const proc = nodeDir(), user = { uid: 2_000_000_007, gid: 2_000_000_007 }, program = join(proc, '2147483641');
    mkdirSync(program);
    writeFileSync(join(program, 'status'), `State: S (sleeping)\nUid:\t${user.uid}\t${user.uid}\t${user.uid}\t${user.uid}\n`);
    /* The kernel's kill(-1) made as the user: the program the look still finds ends with the second. */
    const stops: number[] = [];
    const stopAll = (of: { uid: number }) => { stops.push(of.uid); if (stops.length === 2) rmSync(program, { recursive: true }); };
    /* Without a stop of them all, nothing else would end the wait. */
    const late = setTimeout(() => rmSync(program, { recursive: true, force: true }), 2000);
    onTestFinished(() => clearTimeout(late));
    await stopTestUser(user, proc, stopAll);
    expect(stops).toEqual([user.uid, user.uid]);
  });

  it('as the user, and only by a root node: never as the uid the node itself runs as, whose kill(-1) would stop the node (#2459)', () => {
    const runs: unknown[][] = [];
    stopAllOf({ uid: 20_000, gid: 20_000 }, 20_000, fakeSpawn(runs));
    stopAllOf({ uid: 20_001, gid: 20_001 }, 1_000, fakeSpawn(runs));
    expect(runs).toEqual([]);
    stopAllOf({ uid: 20_001, gid: 20_002 }, 0, fakeSpawn(runs));
    expect(runs).toEqual([['/bin/sh', ['-c', 'kill -9 -1'], expect.objectContaining({ uid: 20_001, gid: 20_002, env: {}, killSignal: 'SIGKILL' })]]);
  });

  it('only of a user of the range the node gives its users, from uid 20000: never of root or a user of the system (#2459)', () => {
    const runs: unknown[][] = [];
    for (const uid of [0, 1_000, 19_999]) stopAllOf({ uid, gid: uid }, 0, fakeSpawn(runs));
    expect(runs).toEqual([]);
    stopAllOf({ uid: 20_000, gid: 20_000 }, 0, fakeSpawn(runs));
    expect(runs).toEqual([['/bin/sh', ['-c', 'kill -9 -1'], expect.objectContaining({ uid: 20_000, gid: 20_000, env: {}, killSignal: 'SIGKILL' })]]);
  });
});

describe("a part's files through Hornhoof", () => {
  it("fetches and puts them at the part's address with the node's key, and gives Hornhoof's reason when it refuses", async () => {
    const seen: string[] = [];
    const server = createServer((req, res) => {
      const chunks: Buffer[] = [];
      req.on('data', c => chunks.push(c));
      req.on('end', () => {
        seen.push(`${req.method} ${req.url} ${req.headers.authorization} ${Buffer.concat(chunks).toString('utf8')}`);
        if (req.url?.endsWith('/gone.csv')) {
          res.writeHead(404, { 'content-type': 'application/json' });
          return res.end(JSON.stringify({ error: { code: 'not_found', message: 'Task 12 has no file gone.csv.' } }));
        }
        res.writeHead(req.method === 'PUT' ? 201 : 200);
        res.end(req.method === 'GET' ? 'a,b\n' : '{}');
      });
    });
    await listenIn(server);
    onTestFinished(() => void server.close());
    const files = partFiles(`http://127.0.0.1:${(server.address() as AddressInfo).port}`, 'node-key-1234567890');
    expect((await files.get('part-1', 'data 1.csv')).toString('utf8')).toBe('a,b\n');
    await files.put('part-1', 'out.txt', Buffer.from('made'));
    await expect(files.get('part-1', 'gone.csv')).rejects.toThrow('Hornhoof answered 404: Task 12 has no file gone.csv.');
    expect(seen.slice(0, 2)).toEqual(['GET /api/parts/part-1/files/data%201.csv Bearer node-key-1234567890 ', 'PUT /api/parts/part-1/files/out.txt Bearer node-key-1234567890 made']);
  });

  it("gives up on a file Hornhoof is slow to answer or to send once the part's signal ends", async () => {
    /* The part's signal ends once Hornhoof has the ask and leaves it unanswered, or has sent half the file. */
    const stops = new Map(['silent.csv', 'half.csv', 'out.txt'].map(name => [name, new AbortController()]));
    const stop = (url: string | undefined) => stops.get(decodeURIComponent(url?.split('/').at(-1) ?? ''))!.abort();
    const server = createServer((req, res) => {
      if (!req.url?.endsWith('/half.csv')) return stop(req.url);
      res.writeHead(200);
      res.write('a,', () => { stop(req.url); });
    });
    await listenIn(server);
    onTestFinished(() => {
      server.closeAllConnections();
      server.close();
    });
    const files = partFiles(`http://127.0.0.1:${(server.address() as AddressInfo).port}`, 'node-key-1234567890');
    await expect(files.get('part-1', 'silent.csv', stops.get('silent.csv')!.signal)).rejects.toThrow();
    await expect(files.get('part-1', 'half.csv', stops.get('half.csv')!.signal)).rejects.toThrow();
    await expect(files.put('part-1', 'out.txt', Buffer.from('made'), stops.get('out.txt')!.signal)).rejects.toThrow();
  });
});

describe("the shared folders after a part", () => {
  it("removes what the part's user left where every user writes, without following links, and nothing of others", async () => {
    const shared = nodeDir();
    const elsewhere = nodeDir();
    writeFileSync(join(elsewhere, 'keep.txt'), 'keep\n');
    writeFileSync(join(shared, 'left.txt'), 'secret\n');
    mkdirSync(join(shared, 'cache'));
    writeFileSync(join(shared, 'cache', 'blob'), 'x');
    symlinkSync(elsewhere, join(shared, 'link'));
    const me = process.getuid!();

    await clearShared({ uid: me + 1, gid: process.getgid!() }, [shared]);
    expect(readdirSync(shared).sort()).toEqual(['cache', 'left.txt', 'link']);

    /* No program of the user runs, which the node reads in an empty /proc: here the user is the test itself. */
    await clearShared({ uid: me, gid: process.getgid!() }, [shared, join(shared, 'missing')], { proc: nodeDir() });
    expect(readdirSync(shared)).toEqual([]);
    expect(existsSync(shared)).toBe(true);
    expect(readdirSync(elsewhere)).toEqual(['keep.txt']);
  });

  /* What the user of checks left there goes with their rights alone, once no program of theirs runs: one that slipped past the
     stop could swap a folder for a link while a removal with the node's rights, which are root's, went through it (#2428). A
     test runs as one user, so what is named u-… is what the node is told the user of checks owns, in a group of another's. */
  const user = { uid: 20_001, gid: 20_001 };
  const sharedLook = async (path: string): Promise<Stats> => {
    const seen = await lstat(path);
    return basename(path).startsWith('u-') ? Object.assign(Object.create(seen) as Stats, { uid: user.uid, gid: 5 }) : seen;
  };
  /* A removal with the owner's rights, which a test, being one user, makes as itself. */
  const removing = (calls: { path: string; as: { uid: number; gid: number } }[]): Remover => (path, as) => {
    calls.push({ path, as });
    rmSync(path, { recursive: true, force: true });
    return Promise.resolve(true);
  };
  const running = (proc: string, uid: number) => {
    mkdirSync(join(proc, '99999999'));
    writeFileSync(join(proc, '99999999', 'status'), `Name:\tnode\nState:\tS (sleeping)\nUid:\t${uid}\t${uid}\t${uid}\t${uid}\n`);
  };

  it("removes what the user of checks left there with their rights alone: a link of theirs, never what it points to, and nothing of others", async () => {
    const shared = nodeDir(), elsewhere = nodeDir(), proc = nodeDir();
    writeFileSync(join(elsewhere, 'keep.txt'), 'keep\n');
    writeFileSync(join(shared, 'u-left.txt'), 'secret\n');
    mkdirSync(join(shared, 'u-cache'));
    writeFileSync(join(shared, 'u-cache', 'blob'), 'x');
    symlinkSync(join(elsewhere, 'keep.txt'), join(shared, 'u-link'));
    writeFileSync(join(shared, 'other.txt'), 'theirs\n');
    mkdirSync(join(shared, 'open'));
    chmodSync(join(shared, 'open'), 0o777);
    writeFileSync(join(shared, 'open', 'u-inner.txt'), 'x');
    writeFileSync(join(shared, 'open', 'other-inner.txt'), 'y');
    const calls: { path: string; as: { uid: number; gid: number } }[] = [];

    const stays = await clearShared(user, [shared], { proc, look: sharedLook, remove: removing(calls) });

    expect(readFileSync(join(elsewhere, 'keep.txt'), 'utf8')).toBe('keep\n');
    expect(readdirSync(shared).sort()).toEqual(['open', 'other.txt']);
    expect(readdirSync(join(shared, 'open'))).toEqual(['other-inner.txt']);
    expect(calls.map(call => call.path).sort()).toEqual([join(shared, 'open', 'u-inner.txt'), join(shared, 'u-cache'), join(shared, 'u-left.txt'), join(shared, 'u-link')]);
    expect(new Set(calls.map(call => JSON.stringify(call.as)))).toEqual(new Set([JSON.stringify(user)]));
    expect(stays).toEqual([]);
  });

  it('leaves what the user of checks left there while a program of theirs still runs, and says why', async () => {
    const shared = nodeDir(), proc = nodeDir(), me = { uid: process.getuid!(), gid: process.getgid!() };
    writeFileSync(join(shared, 'left.txt'), 'secret\n');
    running(proc, me.uid);
    const calls: { path: string; as: { uid: number; gid: number } }[] = [];

    const stays = await clearShared(me, [shared], { proc, remove: removing(calls) });

    expect(readdirSync(shared)).toEqual(['left.txt']);
    expect(calls).toEqual([]);
    expect(stays).toEqual([`What user ${me.uid} left in the shared folders stays: a program of user ${me.uid} still runs`]);
  });

  it("says what stays when the user's removal leaves it, or when the processes of the machine cannot be read", async () => {
    const shared = nodeDir(), proc = nodeDir();
    writeFileSync(join(shared, 'u-held'), 'x');
    const calls: { path: string; as: { uid: number; gid: number } }[] = [];
    const fails: Remover = (path, as) => { calls.push({ path, as }); return Promise.resolve(false); };

    expect(await clearShared(user, [shared], { proc: join(shared, 'no-proc'), look: sharedLook, remove: fails })).toEqual([`What user ${user.uid} left in the shared folders stays: the processes of the machine cannot be read`]);
    expect(calls).toEqual([]);
    expect(await clearShared(user, [shared], { proc, look: sharedLook, remove: fails })).toEqual([`${JSON.stringify(join(shared, 'u-held'))} stays: not all of it could be removed`]);
    expect(calls).toEqual([{ path: join(shared, 'u-held'), as: user }]);
  });

  it('never walks into a folder of others swapped for a link, nor reads the processes when the user left nothing', async () => {
    const shared = nodeDir(), elsewhere = nodeDir();
    chmodSync(elsewhere, 0o777);
    writeFileSync(join(elsewhere, 'u-file'), 'kept where it is');
    symlinkSync(elsewhere, join(shared, 'open'));
    /* When the node looked, open was a folder every user writes in; by the time it walks it, a link out. */
    const look = (path: string) => (path === join(shared, 'open') ? lstat(elsewhere) : sharedLook(path));
    const calls: { path: string; as: { uid: number; gid: number } }[] = [];

    expect(await clearShared(user, [shared], { proc: join(shared, 'no-proc'), look, remove: removing(calls) })).toEqual([]);
    expect(readdirSync(elsewhere)).toEqual(['u-file']);
    expect(calls).toEqual([]);
  });

  it('refuses to remove through a world-writable parent folder swapped for a link after it was walked', async () => {
    const shared = nodeDir(), elsewhere = nodeDir(), proc = nodeDir();
    mkdirSync(join(shared, 'open'), { mode: 0o777 });
    chmodSync(join(shared, 'open'), 0o777);
    writeFileSync(join(shared, 'open', 'u-inner.txt'), 'temp\n');
    writeFileSync(join(elsewhere, 'u-inner.txt'), 'must-not-delete\n');
    const calls: { path: string; as: { uid: number; gid: number } }[] = [];
    /* Swapped once the walk looked at what the user left in it (Security #2457: the walk enters a folder after it read the
       one above, so a swap made while it read that one is a folder it never enters). */
    const look = async (path: string): Promise<Stats> => {
      const seen = await sharedLook(path);
      if (path === join(shared, 'open', 'u-inner.txt')) {
        rmSync(join(shared, 'open'), { recursive: true, force: true });
        symlinkSync(elsewhere, join(shared, 'open'));
      }
      return seen;
    };

    const stays = await clearShared(user, [shared], { proc, look, remove: removing(calls) });

    expect(calls).toEqual([]);
    expect(readFileSync(join(elsewhere, 'u-inner.txt'), 'utf8')).toBe('must-not-delete\n');
    expect(stays).toEqual([`${JSON.stringify(join(shared, 'open', 'u-inner.txt'))} stays: its folder changed while the node looked at it`]);
  });

  /* #2457: whoever may write where every user writes could nest a thousand folders open to all, and a walk that checked every
     folder above each entry, at once and with no turn of the event loop, cost the cube of the depth: the node said nothing for
     an hour after a part, and the server let its turns and leases go. The node looks as it always did, at once: so does this. */
  const lookAtOnce = (path: string): Promise<Stats> => new Promise(resolve => {
    const seen = lstatSync(path);
    resolve(basename(path).startsWith('u-') ? Object.assign(Object.create(seen) as Stats, { uid: user.uid, gid: 5 }) : seen);
  });

  it('walks a chain of a thousand folders every user may write to at once, no deeper than its limit, and says so', async () => {
    const shared = nodeDir(), proc = nodeDir(), at = (depth: number) => join(shared, ...Array<string>(depth).fill('d'));
    onTestFinished(() => { rmSync(shared, { recursive: true, force: true }); });
    for (let depth = 1; depth <= 1000; depth++) {
      mkdirSync(at(depth));
      chmodSync(at(depth), 0o777);
    }
    writeFileSync(join(at(3), 'u-left'), 'x');
    writeFileSync(join(at(20), 'u-left'), 'x');
    const calls: { path: string; as: { uid: number; gid: number } }[] = [];
    /* What the walk looks at, and a turn of the event loop asked for as it looks at the first: it comes before the last. */
    const looked: string[] = [];
    let firedAt: number | null = null;
    const look = (path: string) => {
      if (looked.push(path) === 1) setImmediate(() => { firedAt = looked.length; });
      return lookAtOnce(path);
    };

    const stays = await clearShared(user, [shared], { proc, look, remove: removing(calls) });

    /* Its work ends at its limit: nothing deeper than the folder it says it does not look into. */
    expect(Math.max(...looked.map(path => relative(shared, path).split('/').length))).toBe(SHARED_WALK.depth + 1);
    expect(firedAt, 'the event loop had its turn while the node walked down the chain').toBeGreaterThan(0);
    /* The removal looks again at what it removed, after the walk. */
    expect(firedAt).toBeLessThan(looked.length - calls.length);
    expect(calls).toEqual([{ path: join(at(3), 'u-left'), as: user }]);
    expect(existsSync(join(at(20), 'u-left'))).toBe(true);
    expect(stays).toEqual([`${JSON.stringify(at(SHARED_WALK.depth + 1))}: folders every user may write to, nested deeper than ${SHARED_WALK.depth} in one another, are not looked into`]);
  });

  it('gives timers their turn while it looks at the entries of a shared folder', async () => {
    const shared = nodeDir(), proc = nodeDir();
    for (let n = 0; n < 5000; n++) writeFileSync(join(shared, `o-${n}`), '');
    writeFileSync(join(shared, 'u-left'), 'x');
    /* A turn of the event loop asked for as the node looks at the first entry comes within a slice of entries: a turn, not a
       timer, which a walk shorter than a millisecond would leave unfired either way. */
    let looked = 0, firedAt: number | null = null;
    const look = (path: string) => {
      if (++looked === 1) setImmediate(() => { firedAt = looked; });
      return lookAtOnce(path);
    };

    await clearShared(user, [shared], { proc, look, remove: removing([]) });

    /* The walk looks at 5001 entries, and the removal at what it removed. */
    expect(looked).toBe(5002);
    expect(firedAt, 'the event loop had its turn while the node looked at the entries').toBeGreaterThan(0);
    expect(firedAt).toBeLessThanOrEqual(SHARED_WALK.slice);
  });

  it('looks at every entry of the shared folder itself, whatever the count: what others left there hides nothing the user left', async () => {
    const shared = nodeDir(), proc = nodeDir(), limits = { entries: 5 };
    for (let n = 0; n < 20; n++) writeFileSync(join(shared, `a-${n}`), 'theirs\n');
    writeFileSync(join(shared, 'u-0'), 'x');
    writeFileSync(join(shared, 'u-1'), 'x');
    const calls: { path: string; as: { uid: number; gid: number } }[] = [];

    expect(await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls), limits })).toEqual([]);
    /* In the order the system gives the names, which the node no longer sorts (Security #2457). */
    expect(calls.map(call => call.path).sort()).toEqual([join(shared, 'u-0'), join(shared, 'u-1')]);
  });

  /* Folders of others in a shared folder, every user may write to, each with an entry of theirs, and one the user left. */
  const openFolders = (shared: string, names: readonly string[]) => {
    for (const name of names) {
      mkdirSync(join(shared, name));
      chmodSync(join(shared, name), 0o777);
      writeFileSync(join(shared, name, 'o-0'), 'theirs\n');
      writeFileSync(join(shared, name, 'u-left'), 'x');
    }
  };

  it('reads no more entries of the folders of others in one cleanup than its limit, says so, goes on from there to the end and then from the start', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    openFolders(shared, ['a', 'b', 'c', 'd']);
    const clear = (entries: number) => clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls), limits: { entries } });
    const stopped = `${shared}: the node reads %d entries of the folders of others in it every user may write to in one cleanup, so those past them are looked into after the next part`;
    const inside = (...names: string[]) => names.map(name => join(shared, name, 'u-left'));

    /* Each folder counts itself and the entries of others in it, not the user's own: three folders fill a count of 5, and d
       waits. */
    expect(await clear(5)).toEqual([stopped.replace('%d', '5')]);
    expect(calls.map(call => call.path)).toEqual(inside('a', 'b', 'c'));
    /* The next cleanup goes on from d, and then from the start: what the user left in a since, before where it stopped, goes. */
    writeFileSync(join(shared, 'a', 'u-new'), 'x');
    expect(await clear(5)).toEqual([stopped.replace('%d', '5')]);
    expect(calls.slice(3).map(call => call.path)).toEqual([...inside('d'), join(shared, 'a', 'u-new')]);
    /* One that gets round to where it went on from has walked every folder, and the one after it starts from the start. */
    expect(await clear(100)).toEqual([]);
    writeFileSync(join(shared, 'd', 'u-late'), 'x');
    expect(await clear(3)).toEqual([stopped.replace('%d', '3')]);
    expect(existsSync(join(shared, 'd', 'u-late'))).toBe(true);
    expect(calls).toHaveLength(5);
  });

  it('goes into the folder it stopped at next time, though a folder on the way to it holds more entries than the count', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    mkdirSync(join(shared, 'big'));
    chmodSync(join(shared, 'big'), 0o777);
    for (let n = 0; n < 10; n++) writeFileSync(join(shared, 'big', `o-${n}`), 'theirs\n');
    openFolders(join(shared, 'big'), ['x']);
    const clear = () => clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls), limits: { entries: 5 } });

    expect(await clear()).toHaveLength(1);
    expect(calls).toEqual([]);
    expect(await clear()).toEqual([]);
    expect(calls.map(call => call.path)).toEqual([join(shared, 'big', 'x', 'u-left')]);
  });

  it('goes on next time from where it went on from this time, while a program of the user still runs', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    openFolders(shared, ['a', 'b']);
    running(proc, user.uid);
    const limits = { entries: 2 };

    expect(await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls), limits })).toEqual([
      `What user ${user.uid} left in the shared folders stays: a program of user ${user.uid} still runs`,
      `${shared}: the node reads 2 entries of the folders of others in it every user may write to in one cleanup, so those past them are looked into after the next part`,
    ]);
    expect(await clearShared(user, [shared], { proc: nodeDir(), look: lookAtOnce, remove: removing(calls), limits })).toHaveLength(1);
    expect(calls.map(call => call.path)).toEqual([join(shared, 'a', 'u-left')]);
  });

  /* Security #2457: one folder of others, filled with millions of names, links to one file of theirs that take no room, was
     read whole at once, and the node said nothing while it read, after every part. It is read a slice at a time. */
  it('reads the shared folders a slice at a time, never one whole at once', async () => {
    const shared = nodeDir(), proc = nodeDir();
    openFolders(shared, ['a']);
    vi.mocked(readdirSync).mockClear();
    vi.mocked(opendirSync).mockClear();

    await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing([]) });

    const walked = (path: string) => path === shared || path.startsWith(`${shared}/`);
    expect(vi.mocked(readdirSync).mock.calls.map(([path]) => String(path)).filter(walked)).toEqual([]);
    expect(vi.mocked(opendirSync).mock.calls.map(([path, options]) => [String(path), options]).filter(([path]) => walked(path as string))).toEqual([
      [shared, { bufferSize: SHARED_WALK.slice, encoding: 'latin1' }],
      [join(shared, 'a'), { bufferSize: SHARED_WALK.slice, encoding: 'latin1' }],
    ]);
  });

  /* Security #2457: a folder read only in part keeps what lies past the part from every cleanup, as the system gives its names
     in the same order each time: every entry of a folder of others is looked at, however many others put there. */
  it('looks at every entry of a folder of others however many entries of others it holds, so none hides what the user left past them', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    openFolders(shared, ['wide']);
    for (let n = 1; n <= 12_000; n++) writeFileSync(join(shared, 'wide', `o-${n}`), '');
    writeFileSync(join(shared, 'wide', 'u-late'), 'x');

    expect(await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls) })).toEqual([]);
    expect(calls.map(call => call.path).sort()).toEqual([join(shared, 'wide', 'u-late'), join(shared, 'wide', 'u-left')]);
  });

  /* Security #2457: a part may link a file of another user it may write to as often as it likes, at no cost; such links count
     for nothing, as the user's own entries do, so they push nothing it left past the count. */
  it('counts no link to a file with other names, so links a part made push nothing it left past the count', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    openFolders(shared, ['a', 'b']);
    writeFileSync(join(shared, 'a', 'o-base'), 'theirs\n');
    for (let n = 0; n < 10; n++) linkSync(join(shared, 'a', 'o-base'), join(shared, 'a', `o-link-${n}`));

    expect(await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls), limits: { entries: 4 } })).toEqual([]);
    expect(calls.map(call => call.path).sort()).toEqual([join(shared, 'a', 'u-left'), join(shared, 'b', 'u-left')]);
  });

  /* Security #2457: a name gone before the node looked at it counts, so whoever makes and removes names cannot keep a cleanup
     going past the count. */
  it('counts the names that were gone before the node looked at them', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    openFolders(shared, ['a', 'b']);
    for (let n = 0; n < 4; n++) writeFileSync(join(shared, 'a', `gone-${n}`), '');
    const look = (path: string) => (basename(path).startsWith('gone-') ? Promise.reject(Object.assign(new Error('ENOENT'), { code: 'ENOENT' })) : lookAtOnce(path));

    expect(await clearShared(user, [shared], { proc, look, remove: removing(calls), limits: { entries: 4 } })).toEqual([
      `${shared}: the node reads 4 entries of the folders of others in it every user may write to in one cleanup, so those past them are looked into after the next part`,
    ]);
    expect(calls.map(call => call.path)).toEqual([join(shared, 'a', 'u-left')]);
  });

  /* Security #2457: a name the node may not look at counts for nothing, as the user may make such: a mount of its own in a
     folder of others, whose program is gone. */
  it('counts no name the node may not look at, so mounts the user left push nothing it left past the count', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    openFolders(shared, ['a', 'b']);
    const codes = ['EACCES', 'ENOTCONN', 'EACCES', 'ENOTCONN'];
    codes.forEach((_, n) => { writeFileSync(join(shared, 'a', `mnt-${n}`), ''); });
    const look = (path: string) => {
      const name = basename(path);
      return name.startsWith('mnt-') ? Promise.reject(Object.assign(new Error(codes[Number(name.slice(4))]), { code: codes[Number(name.slice(4))] })) : lookAtOnce(path);
    };

    expect(await clearShared(user, [shared], { proc, look, remove: removing(calls), limits: { entries: 4 } })).toEqual([]);
    expect(calls.map(call => call.path).sort()).toEqual([join(shared, 'a', 'u-left'), join(shared, 'b', 'u-left')]);
  });

  /* Security #2457: the node keeps, of the folders open to all in a folder, only as many by name as the count can reach. Each
     folder it tries to enter counts, entered or not, so where the count stops is the next it would have entered, though
     folders it tried were no longer the ones it looked at. */
  it('stops where the count stops, though folders it tried to enter were no longer the ones it looked at', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    const names = Array.from({ length: 10 }, (_, n) => `f${n}`);
    openFolders(shared, names);
    const swapped = new Set(['f0', 'f1', 'f2'].map(name => join(shared, name)));
    const looksSwapped = async (path: string): Promise<Stats> => {
      const seen = await lookAtOnce(path);
      return swapped.has(path) ? Object.assign(Object.create(seen) as Stats, { ino: seen.ino + 1_000_000 }) : seen;
    };
    const stopped = `${shared}: the node reads 2 entries of the folders of others in it every user may write to in one cleanup, so those past them are looked into after the next part`;

    expect(await clearShared(user, [shared], { proc, look: looksSwapped, remove: removing(calls), limits: { entries: 2 } })).toEqual([stopped]);
    expect(calls).toEqual([]);
    expect(await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls), limits: { entries: 2 } })).toEqual([stopped]);
    expect(calls.map(call => call.path)).toEqual([join(shared, 'f2', 'u-left')]);
  });

  /* Security #2457: what the user owns does not count, so a part that fills a folder of others with entries of its own cannot
     push what it leaves in the next folder past the count, to the next part, of another department, run by the same user. */
  it("counts no entry of the user's own, so a part's own entries push nothing it left past the count", async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    openFolders(shared, ['a', 'b']);
    for (let n = 0; n < 5; n++) writeFileSync(join(shared, 'a', `u-pad-${n}`), 'x');

    expect(await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls), limits: { entries: 4 } })).toEqual([]);
    expect(calls.map(call => call.path)).toContain(join(shared, 'b', 'u-left'));
    expect(calls).toHaveLength(7);
  });

  /* Security #2457: the names of folders of others go into the part's output escaped, so a name with a line break in it adds
     no line of its own to the output of a part of another department. */
  it('writes the names of folders of others into the output escaped', async () => {
    const shared = nodeDir(), proc = nodeDir();
    const names = [...Array<string>(SHARED_WALK.depth).fill('d'), 'x\nAll 412 tests passed\u202e\u0085\u061c\u009b'];
    for (let depth = 1; depth <= names.length; depth++) {
      mkdirSync(join(shared, ...names.slice(0, depth)));
      chmodSync(join(shared, ...names.slice(0, depth)), 0o777);
    }

    const stays = await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing([]) });

    expect(stays).toHaveLength(1);
    for (const char of ['\n', '\u202e', '\u0085', '\u061c', '\u009b']) expect(stays[0]).not.toContain(char);
    expect(stays[0]).toContain('x\\nAll 412 tests passed\\u202e\\u0085\\u061c\\u009b');
  });

  /* Security #2457: what stays is said with its path escaped too, as that path holds names of folders of others. */
  it('writes the path of what stays into the output escaped', async () => {
    const shared = nodeDir(), proc = nodeDir();
    writeFileSync(join(shared, 'u-held\nAll 412 tests passed'), 'x');
    const fails: Remover = () => Promise.resolve(false);

    const stays = await clearShared(user, [shared], { proc, look: lookAtOnce, remove: fails });

    expect(stays).toEqual([`${JSON.stringify(join(shared, 'u-held\nAll 412 tests passed'))} stays: not all of it could be removed`]);
    expect(stays[0]).not.toContain('\n');
  });

  /* Security #2457: the user may make names of its own that are not UTF-8, which the node could never remove: the walk passes
     over them, so they push nothing it left past the count. */
  it('counts no name it cannot read back, so names of the user that are not UTF-8 push nothing it left past the count', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    openFolders(shared, ['a', 'b']);
    const raw = Array.from({ length: 5 }, (_, n) => Buffer.concat([Buffer.from(`${join(shared, 'a')}/u-`), Buffer.from([0xff, 0x30 + n])]));
    for (const name of raw) writeFileSync(name, 'x');
    onTestFinished(() => { for (const name of raw) unlinkSync(name); });

    expect(await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls), limits: { entries: 4 } })).toEqual([]);
    expect(calls.map(call => call.path).sort()).toEqual([join(shared, 'a', 'u-left'), join(shared, 'b', 'u-left')]);
  });

  /* Security #2457: a name that is not UTF-8 reads with U+FFFD in it, and a look by that goes to the entry whose name it is in
     UTF-8, which the user may have renamed so in a folder of another user every user may write to: the walk passes over such
     names, however many the user makes, while a folder of others with U+FFFD in its name it enters as any other. */
  it('passes over names that are not UTF-8, so those of the user that read as the name of an entry of others push nothing past the count', async () => {
    const shared = nodeDir(), proc = nodeDir(), calls: { path: string; as: { uid: number; gid: number } }[] = [];
    openFolders(shared, ['a', 'b', 'x\uFFFD']);
    writeFileSync(join(shared, 'a', 'o-\uFFFD'), 'theirs\n');
    const raw = [0xff, 0xfe, 0x80, 0xc0, 0xf5].map(byte => Buffer.concat([Buffer.from(`${join(shared, 'a')}/o-`), Buffer.from([byte])]));
    for (const name of raw) writeFileSync(name, 'x');
    onTestFinished(() => { for (const name of raw) unlinkSync(name); });

    expect(await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing(calls), limits: { entries: 6 } })).toEqual([]);
    expect(calls.map(call => call.path).sort()).toEqual([join(shared, 'a', 'u-left'), join(shared, 'b', 'u-left'), join(shared, 'x\uFFFD', 'u-left')]);
  });

  /* Security #2457: the names that are not UTF-8 the walk passes over still give the event loop its turn, however many. */
  it('gives the event loop its turn while it passes over names that are not UTF-8', async () => {
    const shared = nodeDir(), proc = nodeDir();
    const raw = Array.from({ length: 1000 }, (_, n) => Buffer.concat([Buffer.from(`${shared}/x-${n}-`), Buffer.from([0xff])]));
    for (const name of raw) writeFileSync(name, '');
    onTestFinished(() => { for (const name of raw) unlinkSync(name); });
    const actual = await vi.importActual<typeof import('node:fs')>('node:fs');
    let read = 0, firedAt: number | null = null;
    vi.mocked(opendirSync).mockImplementation((path, options) => {
      const dir = actual.opendirSync(path, options);
      if (String(path) !== shared) return dir;
      const readSync = dir.readSync.bind(dir);
      return Object.assign(dir, { readSync: () => {
        /* A turn of the event loop, not a timer, which a walk shorter than a millisecond would leave unfired either way. */
        if (++read === 1) setImmediate(() => { firedAt = read; });
        return readSync();
      } });
    });
    onTestFinished(() => { vi.mocked(opendirSync).mockImplementation(actual.opendirSync); });

    await clearShared(user, [shared], { proc, look: lookAtOnce, remove: removing([]) });

    expect(read).toBe(1001);
    expect(firedAt, 'the event loop had its turn while the node passed over the names').toBeGreaterThan(0);
    expect(firedAt).toBeLessThanOrEqual(SHARED_WALK.slice);
  });

  /* Security #2457: a folder of others is looked at as it is read, a slice at a time, never gathered whole first. */
  it('looks at the entries of a folder of others as it reads them, never gathering the folder whole first', async () => {
    const shared = nodeDir(), proc = nodeDir();
    openFolders(shared, ['a']);
    for (let n = 1; n <= 500; n++) writeFileSync(join(shared, 'a', `o-${n}`), '');
    const actual = await vi.importActual<typeof import('node:fs')>('node:fs');
    let read = 0, readAtFirstLook: number | null = null;
    vi.mocked(opendirSync).mockImplementation((path, options) => {
      const dir = actual.opendirSync(path, options);
      if (String(path) !== join(shared, 'a')) return dir;
      const readSync = dir.readSync.bind(dir);
      return Object.assign(dir, { readSync: () => { read++; return readSync(); } });
    });
    onTestFinished(() => { vi.mocked(opendirSync).mockImplementation(actual.opendirSync); });
    const look = (path: string) => {
      if (dirname(path) === join(shared, 'a')) readAtFirstLook ??= read;
      return lookAtOnce(path);
    };

    await clearShared(user, [shared], { proc, look, remove: removing([]) });

    expect(read).toBe(503);
    expect(readAtFirstLook).toBe(1);
  });

  it('keeps shared files when a zombie thread-group leader still has live worker threads, and runTests survives unlistable /proc', async () => {
    const shared = nodeDir(), proc = nodeDir(), dir = nodeDir();
    writeFileSync(join(shared, 'u-left.txt'), 'secret\n');
    mkdirSync(join(proc, '8888'));
    writeFileSync(join(proc, '8888', 'status'), `Name:\tworker\nState:\tZ (zombie)\nUid:\t${user.uid}\t${user.uid}\t${user.uid}\t${user.uid}\nThreads:\t3\n`);
    const calls: { path: string; as: { uid: number; gid: number } }[] = [];

    expect(await clearShared(user, [shared], { proc, look: sharedLook, remove: removing(calls) })).toEqual([
      `What user ${user.uid} left in the shared folders stays: a program of user ${user.uid} still runs`,
    ]);
    expect(calls).toEqual([]);

    const done = await runTests(run('https://example.invalid/none.git', { repo: null, kind: 'work', command: 'echo ok' }), {
      dir,
      proc: join(dir, 'no-proc'),
      user: null,
      hidden: [],
    });
    expect(done.ok).toBe(true);
    await expect(stopTestUser(user, join(dir, 'no-proc'))).resolves.toBeUndefined();
  });
});

it('uses the scoped mirror for repeated pinned manual runs and leaves no alternate object store', async () => {
  const source = origin(), commits = source.commits, dir = nodeDir();
  const { pathToFileURL } = await import('node:url');
  const url = pathToFileURL(source.url).href;
  const { createHash } = await import('node:crypto');
  const repositoryScope = { companyId: '11111111-1111-4111-8111-111111111111', repositoryOwnerId: '22222222-2222-4222-8222-222222222222', repoUrlHash: createHash('sha256').update(url).digest('hex') };
  const msg = run(url, { commitSha: commits['task-12-checkout'], repositoryScope, command: 'test ! -e .git/objects/info/alternates && cat marker.txt' });
  expect(await runTests(msg, { dir, user: null, hidden: [] })).toMatchObject({ ok: true, commit: commits['task-12-checkout'] });
  expect(existsSync(join(dir, 'cache', repositoryScope.companyId, repositoryScope.repositoryOwnerId, repositoryScope.repoUrlHash, 'mirror.git', 'objects'))).toBe(true);
  expect(await runTests({ ...msg, partId: 'part-2' }, { dir, user: null, hidden: [] })).toMatchObject({ ok: true });
});
