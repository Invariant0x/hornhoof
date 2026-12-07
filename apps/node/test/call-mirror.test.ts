import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { ServerMessage } from '@hornhoof/protocol';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { callsWaiting, expireMirrors, MIRROR_IDLE_MS, mirrorsFolder } from '../src/call-mirror.js';
import { runJob, type ProviderAdapter, type RunInput, type RunResult } from '../src/runner.js';
import { gitPreparationFailure, realGit, type Git } from '../src/workspace.js';
import { deferred } from '../../../test-support/deferred.mjs';
import { eventually } from '../../../test-support/eventually.mjs';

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

/* The repository on its host: a bare one reached by its address, with the branch the batches take. */
function hosted() {
  const root = folder('hosted');
  const bare = join(root, 'shop.git'), seed = join(root, 'seed');
  git(root, 'init', '-q', '--bare', '-b', 'main', bare);
  git(root, 'clone', '-q', bare, seed);
  const push = (branch: string, file: string, content = `${file}\n`) => {
    writeFileSync(join(seed, file), content);
    git(seed, 'add', '.');
    git(seed, 'commit', '-q', '-m', file);
    git(seed, 'push', '-q', 'origin', `HEAD:${branch}`);
    return git(seed, 'rev-parse', 'HEAD');
  };
  push('main', 'start.txt');
  const head = push('feature', 'feature.txt');
  return { url: `file://${bare}`, head, push };
}

/* The real git, which notes what was asked of the host and may be made to fail there. */
function watched(url: string, fail: (attempt: number, args: string[]) => Error | null = () => null, change: (args: string[]) => string[] = args => args) {
  const remote: string[][] = [], all: string[][] = [];
  const run: Git = async (args, opts) => {
    all.push(args);
    if (args.includes(url) && (args.includes('clone') || args.includes('fetch'))) {
      remote.push(args);
      const failure = fail(remote.length, args);
      if (failure) throw failure;
    }
    return realGit(change(args), opts);
  };
  return { run, remote, all };
}

const killed = () => gitPreparationFailure({ kind: 'child', exitCode: null, signal: 'SIGKILL', osCode: null, stderr: '', stderrTruncated: false }, true, [], 'fetch');

type Seen = { jobId: string; head: string; origin: string; branch: string; files: string[] };

/* A program that answers once, and notes what its folder held when it ran. */
function program(owner?: ProviderAdapter['owner']) {
  const seen: Seen[] = [];
  const adapter: ProviderAdapter = {
    owner,
    install: async () => {},
    loggedIn: async () => true,
    login: async () => {},
    secrets: async () => [],
    run: async () => { throw new Error('not a turn'); },
    oneCall: async (input: RunInput): Promise<RunResult> => {
      const clone = join(input.workDir, 'shop');
      seen.push({ jobId: input.jobId!, head: git(clone, 'rev-parse', 'HEAD'), origin: git(clone, 'remote', 'get-url', 'origin'), branch: git(clone, 'status', '--short', '--branch'), files: readdirSync(clone).sort() });
      return { ok: true, sessionId: null, result: 'done', output: '', error: null, limits: null };
    },
  };
  return { adapter, seen };
}

const call = (jobId: string, url: string, over: Partial<JobRun> = {}, branch = 'feature'): JobRun => ({
  type: 'job.run', jobId, subscriptionId: 's1', provider: 'claude', prompt: 'hi', sessionId: null, model: null, timeoutMs: 0, secret: null, instructions: null, toolToken: null, call: true,
  workspace: { key: jobId, repo: { url, branch, token: '' } }, ...over,
});

const FIVE = ['call-1', 'call-2', 'call-3', 'call-4', 'call-5'];

function node() {
  const dir = folder('node');
  const lines: string[] = [];
  const quiet = { prepareRepoBrowser: async () => {}, log: (line: string) => void lines.push(line), retryPauseMs: 0 };
  const batch = (jobs: string[], adapter: ProviderAdapter, url: string, run: Git, over: Partial<JobRun> = {}, branch?: string) =>
    Promise.all(jobs.map(id => runJob(adapter, call(id, url, over, branch), dir, { ...quiet, git: run })));
  return { dir, lines, quiet, batch };
}

const mirrorOf = (dir: string) => {
  const names = readdirSync(mirrorsFolder(dir));
  expect(names).toHaveLength(1);
  return join(mirrorsFolder(dir), names[0]!);
};
const packs = (objects: string) => readdirSync(join(objects, 'pack')).filter(name => name.endsWith('.pack')).sort();

describe("the clones of a batch of one-shot calls", () => {
  it('prepares 5 clones of one branch at once, from one mirror of the node that asked the host twice at most', async () => {
    const host = hosted(), { dir, lines, batch } = node(), { adapter, seen } = program();
    const links: boolean[] = [];
    const watching = watched(host.url), { remote } = watching;
    /* The host answers the first download once all five calls wait: those that came after it began share the next one. */
    const run: Git = async (args, opts) => {
      if (remote.length === 0 && args.includes(host.url)) await eventually(() => callsWaiting(mirrorsFolder(dir), host.url) === 5);
      return watching.run(args, opts);
    };
    const done = await batch(FIVE, {
      ...adapter,
      oneCall: async input => {
        const objects = join(input.workDir, 'shop', '.git', 'objects'), mirror = join(mirrorOf(dir), 'objects');
        links.push(packs(objects).length > 0 && packs(objects).every(name => statSync(join(objects, 'pack', name)).ino === statSync(join(mirror, 'pack', name)).ino));
        return adapter.oneCall!(input);
      },
    }, host.url, run);
    expect(done.map(d => [d.jobId, d.ok, d.tail])).toEqual(FIVE.map(id => [id, true, '']));
    expect(seen.map(s => s.jobId).sort()).toEqual(FIVE);
    for (const one of seen) expect(one).toMatchObject({ head: host.head, origin: host.url, branch: '## feature...origin/feature', files: ['.git', 'feature.txt', 'start.txt'] });
    expect(remote.length).toBeLessThanOrEqual(2);
    expect(remote[0]).toContain('--bare');
    /* Each call has a repository of its own, whose objects take no room of their own. */
    expect(links).toEqual([true, true, true, true, true]);
    expect(lines).toEqual([]);
    expect(existsSync(mirrorOf(dir))).toBe(true);
    expect(readdirSync(join(dir, 'work', 'calls'))).toEqual([]);
  });

  it('brings what was pushed since the batch before', async () => {
    const host = hosted(), { batch } = node(), { adapter, seen } = program();
    const { run, remote } = watched(host.url);
    await batch(['call-1'], adapter, host.url, run);
    /* Also the branch the mirror's own HEAD names. */
    host.push('main', 'main.txt');
    const later = host.push('feature', 'later.txt');
    await batch(['call-2'], adapter, host.url, run);
    expect(seen.map(s => s.head)).toEqual([host.head, later]);
    expect(remote.map(args => args.includes('fetch'))).toEqual([false, true]);
  });

  it('tries once more after a failure that may pass', async () => {
    const host = hosted(), { lines, batch } = node(), { adapter, seen } = program();
    const { run, remote } = watched(host.url, attempt => (attempt === 1 ? killed() : null));
    const done = await batch(['call-1'], adapter, host.url, run);
    expect(done[0]).toMatchObject({ ok: true });
    expect(seen).toHaveLength(1);
    expect(remote).toHaveLength(2);
    expect(lines).toEqual([expect.stringMatching(/killed by SIGKILL.*Trying once more\./)]);
  });

  it('starts none of the calls when the failure stays, after two tries in all', async () => {
    const host = hosted(), { dir, batch } = node(), { adapter, seen } = program();
    const { run, remote } = watched(host.url, () => killed());
    const done = await batch(FIVE, adapter, host.url, run);
    expect(seen).toEqual([]);
    expect(remote).toHaveLength(2);
    for (const one of done) {
      expect(one).toMatchObject({ ok: false, error: 'agent_failed', unstarted: true });
      expect(one.tail).toMatch(/Tried twice\. Git fetch preparation failed \(killed by SIGKILL/);
    }
    expect(readdirSync(join(dir, 'work', 'calls'))).toEqual([]);
    expect(readdirSync(mirrorsFolder(dir))).toEqual([]);
  });

  it('does not try again what will fail the same way, and gives the exit code and what git said', async () => {
    const host = hosted(), { dir, batch } = node(), { adapter, seen } = program();
    const missing = `${host.url}-missing`;
    const { run, remote } = watched(missing);
    const done = await batch(FIVE, adapter, missing, run);
    expect(seen).toEqual([]);
    expect(remote).toHaveLength(1);
    for (const one of done) expect(one.tail).toMatch(/^Git clone preparation failed \(exit code 128 after \d+ s\): [^]*does not appear to be a git repository/);
    expect(readdirSync(join(dir, 'work', 'calls'))).toEqual([]);
  });

  it('starts none of the calls for a branch the repository does not have', async () => {
    const host = hosted(), { batch } = node(), { adapter, seen } = program();
    const { run, all } = watched(host.url);
    const done = await batch(FIVE, adapter, host.url, run, {}, 'nope');
    expect(seen).toEqual([]);
    for (const one of done) expect(one.tail).toContain('Remote branch nope not found');
    expect(all.filter(args => args.includes('--no-checkout'))).toHaveLength(5);
  });

  it("names in the node's log objects git had to copy instead of linking", async () => {
    const host = hosted(), { lines, batch } = node(), { adapter, seen } = program();
    const { run } = watched(host.url, undefined, args => (args.includes('--no-checkout') ? [args[0]!, '--no-hardlinks', ...args.slice(1)] : args));
    await batch(['call-1'], adapter, host.url, run);
    expect(seen).toHaveLength(1);
    expect(lines).toEqual([`The clone of one-shot call call-1 holds copies of the objects of the node's mirror, not links to them: the filesystem did not take the links.`]);
  });

  it('makes a mirror anew when a lock a killed git left stands in its way', async () => {
    const host = hosted(), { dir, lines, batch } = node(), { adapter, seen } = program();
    const { run, remote } = watched(host.url);
    await batch(['call-1'], adapter, host.url, run);
    writeFileSync(join(mirrorOf(dir), 'refs', 'heads', 'feature.lock'), '');
    const later = host.push('feature', 'later.txt');
    const done = await batch(['call-2'], adapter, host.url, run);
    expect(done[0]).toMatchObject({ ok: true });
    expect(seen[1]!.head).toBe(later);
    expect(remote.map(args => (args.includes('--bare') ? 'clone' : 'fetch'))).toEqual(['clone', 'fetch', 'clone']);
    expect(lines).toHaveLength(1);
  });

  it('takes away what a killed git left half downloaded', async () => {
    const host = hosted(), { dir, batch } = node(), { adapter } = program();
    await batch(['call-1'], adapter, host.url, realGit);
    const left = join(mirrorOf(dir), 'objects', 'pack', 'tmp_pack_abc123');
    writeFileSync(left, 'half');
    await batch(['call-2'], adapter, host.url, realGit);
    expect(existsSync(left)).toBe(false);
  });

  /* git whose downloads wait until the test lets them end, and which notes a download called off. */
  function slowHost(url: string) {
    const held = deferred(), calledOff: boolean[] = [];
    let asked = 0;
    const run: Git = async (args, opts) => {
      if (args.includes(url) && (args.includes('clone') || args.includes('fetch'))) {
        asked += 1;
        await Promise.race([held.promise, new Promise((_, reject) => opts.signal!.addEventListener('abort', () => { calledOff.push(true); reject(new Error('called off')); }, { once: true }))]);
      }
      return realGit(args, opts);
    };
    return { run, release: () => held.resolve(), calledOff, asked: () => asked };
  }

  it('ends a stopped call at once, while the others of its batch get their clones', async () => {
    const host = hosted(), { dir, quiet } = node(), { adapter, seen } = program();
    const slow = slowHost(host.url), stops = [new AbortController(), new AbortController()];
    const running = ['call-1', 'call-2'].map((id, i) => runJob(adapter, call(id, host.url), dir, { ...quiet, git: slow.run, signal: stops[i]!.signal }));
    await eventually(() => slow.asked() === 1 && callsWaiting(mirrorsFolder(dir), host.url) === 2);
    stops[0]!.abort();
    expect(await running[0]).toMatchObject({ ok: false, error: 'cancelled' });
    expect(slow.calledOff).toEqual([]);
    slow.release();
    expect(await running[1]).toMatchObject({ ok: true });
    expect(seen.map(s => s.jobId)).toEqual(['call-2']);
  });

  it('calls the download off once every call that waits for it has stopped, and the next batch starts a new one', async () => {
    const host = hosted(), { dir, quiet, batch } = node(), { adapter, seen } = program();
    const slow = slowHost(host.url), stop = new AbortController();
    const running = ['call-1', 'call-2'].map(id => runJob(adapter, call(id, host.url), dir, { ...quiet, git: slow.run, signal: stop.signal }));
    await eventually(() => slow.asked() === 1 && callsWaiting(mirrorsFolder(dir), host.url) === 2);
    stop.abort();
    for (const one of await Promise.all(running)) expect(one).toMatchObject({ ok: false, error: 'cancelled' });
    await eventually(() => slow.calledOff.length === 1);
    expect(slow.asked()).toBe(1);
    expect((await batch(['call-3'], adapter, host.url, realGit))[0]).toMatchObject({ ok: true });
    expect(seen.map(s => s.jobId)).toEqual(['call-3']);
  });

  it("ends a call whose own time runs out before its repository is there, and says what it waited for", async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    onTestFinished(() => { vi.useRealTimers(); });
    const host = hosted(), { dir, quiet } = node(), { adapter, seen } = program();
    const slow = slowHost(host.url);
    const running = runJob(adapter, call('call-1', host.url, { timeoutMs: 20 * 60_000 }), dir, { ...quiet, git: slow.run });
    await eventually(() => slow.asked() === 1);
    await vi.advanceTimersByTimeAsync(20 * 60_000);
    const done = await running;
    expect(done).toMatchObject({ ok: false, error: 'timeout', unstarted: true });
    expect(done.tail).toMatch(/^The repository was not ready within the call's 20 min\./);
    expect(seen).toEqual([]);
  });

  it("gives a call's program what is left of the call's time once its repository is there, and no more", async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
    onTestFinished(() => { vi.useRealTimers(); });
    const host = hosted(), { dir, quiet } = node(), { adapter } = program();
    const slow = slowHost(host.url), limits: number[] = [];
    /* A program that does not stop at its limit by itself. */
    const hanging: ProviderAdapter = { ...adapter, oneCall: input => { limits.push(input.timeoutMs); return new Promise<RunResult>(() => {}); } };
    const running = runJob(hanging, call('call-1', host.url, { timeoutMs: 20 * 60_000 }), dir, { ...quiet, git: slow.run });
    await eventually(() => slow.asked() === 1);
    await vi.advanceTimersByTimeAsync(15 * 60_000);
    slow.release();
    await eventually(() => limits.length === 1);
    expect(limits).toEqual([5 * 60_000]);
    /* The node ends a program that overran its limit half a minute later. */
    await vi.advanceTimersByTimeAsync(5 * 60_000 + 30_000);
    expect(await running).toMatchObject({ ok: false, error: 'timeout' });
  });

  it('checks files out of a clone already pointed at its host, as a filter that gets files from there needs', async () => {
    const host = hosted(), { dir, quiet } = node(), { adapter } = program(), home = folder('home');
    host.push('feature', '.gitattributes', '*.big filter=fetched\n');
    host.push('feature', 'model.big');
    /* In place of a large file's content, the filter writes where it would get it from and with which token. */
    writeFileSync(join(home, 'smudge.sh'), 'cat >/dev/null\necho "$(git config remote.origin.url) $HH_GIT_PASSWORD"\n');
    writeFileSync(join(home, '.gitconfig'), `[filter "fetched"]\n\tsmudge = sh ${join(home, 'smudge.sh')}\n`);
    const read: string[] = [];
    const reading: ProviderAdapter = {
      ...adapter,
      owner: { user: null, home, prepare: () => {} },
      oneCall: async input => {
        read.push(readFileSync(join(input.workDir, 'shop', 'model.big'), 'utf8'));
        return { ok: true, sessionId: null, result: 'done', output: '', error: null, limits: null };
      },
    };
    const job = call('call-1', host.url, { workspace: { key: 'call-1', repo: { url: host.url, branch: 'feature', token: 'secret' } } });
    expect(await runJob(reading, job, dir, quiet)).toMatchObject({ ok: true });
    expect(read).toEqual([`${host.url} secret\n`]);
  });

  it('keeps no mirror where each call runs as a user of its own, and still tries once more', async () => {
    const host = hosted(), { dir, batch } = node(), { adapter, seen } = program({ user: null, home: folder('home'), prepare: () => {}, perJobUser: true });
    const { run, remote } = watched(host.url, attempt => (attempt === 1 ? killed() : null));
    const done = await batch(['call-1'], adapter, host.url, run);
    expect(done[0]).toMatchObject({ ok: true });
    expect(seen[0]).toMatchObject({ head: host.head, origin: host.url });
    expect(remote).toHaveLength(2);
    expect(existsSync(mirrorsFolder(dir))).toBe(false);
  });

  it('sets the commit author Hornhoof names in the clone', async () => {
    const host = hosted(), { batch } = node(), { adapter } = program();
    const authors: string[] = [];
    const repo = { url: host.url, branch: 'feature', token: '', author: { name: 'Alex Rivera', email: 'alex@acme.example' } };
    await batch(['call-1'], { ...adapter, oneCall: async input => { authors.push(git(join(input.workDir, 'shop'), 'config', '--local', 'user.name')); return adapter.oneCall!(input); } }, host.url, realGit, { workspace: { key: 'call-1', repo } });
    expect(authors).toEqual(['Alex Rivera']);
  });
});

describe('a mirror no call used for a week', () => {
  it('goes, while one used since stays', async () => {
    const old = hosted(), fresh = hosted(), { dir, batch } = node(), { adapter } = program();
    await batch(['call-1'], adapter, old.url, realGit);
    const first = mirrorOf(dir);
    await batch(['call-2'], adapter, fresh.url, realGit);
    mkdirSync(`${first}.new`);
    const week = new Date(Date.now() - MIRROR_IDLE_MS - 60_000);
    utimesSync(join(first, 'hh-used'), week, week);
    expect(await expireMirrors(dir)).toBeGreaterThan(0);
    expect(existsSync(first)).toBe(false);
    expect(existsSync(`${first}.new`)).toBe(false);
    const left = mirrorOf(dir);
    expect(readFileSync(join(left, 'config'), 'utf8')).toContain(fresh.url);
  });
});

/* #2332: a call that only reads the code and the diff of its branch. */
describe('a reading call', () => {
  /* A repository with folders, and a branch that changes one of them. */
  function foldered() {
    const root = folder('foldered');
    const bare = join(root, 'shop.git'), seed = join(root, 'seed');
    git(root, 'init', '-q', '--bare', '-b', 'main', bare);
    git(root, 'clone', '-q', bare, seed);
    git(seed, 'symbolic-ref', 'HEAD', 'refs/heads/main');
    const put = (path: string, content: string) => {
      mkdirSync(join(seed, path, '..'), { recursive: true });
      writeFileSync(join(seed, path), content);
    };
    put('README.md', 'shop\n');
    put('web/app.ts', 'x'.repeat(200_000));
    put('docs/guide.md', 'y'.repeat(200_000));
    put('api/server.ts', 'export const port = 1;\n');
    git(seed, 'add', '.');
    git(seed, 'commit', '-q', '-m', 'start');
    git(seed, 'push', '-q', 'origin', 'HEAD:main');
    const base = git(seed, 'rev-parse', 'HEAD');
    git(seed, 'checkout', '-q', '-b', 'task-7');
    put('api/server.ts', 'export const port = 2;\n');
    put('api/routes/new.ts', 'export {};\n');
    git(seed, 'add', '.');
    git(seed, 'commit', '-q', '-m', 'change');
    git(seed, 'push', '-q', 'origin', 'task-7');
    const head = git(seed, 'rev-parse', 'HEAD');
    /* A branch that changes a folder whose name reads as a pattern, and one with no history in common with main. */
    git(seed, 'checkout', '-q', '-b', 'task-8', 'main');
    put('web/[slug]/page.ts', 'export {};\n');
    git(seed, 'add', '.');
    git(seed, 'commit', '-q', '-m', 'slug');
    git(seed, 'push', '-q', 'origin', 'task-8');
    git(seed, 'checkout', '-q', '--orphan', 'task-9');
    git(seed, 'rm', '-q', '-r', '--cached', '.');
    for (const path of ['web/app.ts', 'docs/guide.md', 'api/server.ts', 'web/[slug]/page.ts']) rmSync(join(seed, path), { force: true });
    put('notes/a.md', 'a\n');
    git(seed, 'add', 'README.md', 'notes');
    git(seed, 'commit', '-q', '-m', 'apart');
    git(seed, 'push', '-q', 'origin', 'task-9');
    return { url: `file://${bare}`, base, head };
  }

  const files = (path: string): string[] =>
    readdirSync(path, { withFileTypes: true }).flatMap(entry => (entry.name === '.git' ? [] : entry.isDirectory() ? files(join(path, entry.name)).map(name => `${entry.name}/${name}`) : [entry.name])).sort();
  const bytes = (path: string): number =>
    readdirSync(path, { withFileTypes: true }).reduce((sum, entry) => sum + (entry.name === 'objects' ? 0 : entry.isDirectory() ? bytes(join(path, entry.name)) : statSync(join(path, entry.name)).size), 0);

  it('has only the folders its branch changed, reads the diff and every revision through git, and goes after its answer', async () => {
    const host = foldered(), { dir, quiet } = node(), { adapter } = program();
    const looked: { files: string[]; diff: string; other: string; base: string; bytes: number }[] = [];
    const reading: ProviderAdapter = {
      ...adapter,
      oneCall: async input => {
        const clone = join(input.workDir, 'shop');
        const base = git(clone, 'merge-base', 'origin/main', 'HEAD');
        looked.push({ files: files(clone), diff: git(clone, 'diff', '--name-only', `${base}..HEAD`), other: git(clone, 'show', 'HEAD:web/app.ts').slice(0, 3), base, bytes: bytes(clone) });
        return { ok: true, sessionId: null, result: 'done', output: '', error: null, limits: null };
      },
    };
    const job = (id: string, read: boolean) => call(id, host.url, { workspace: { key: id, repo: { url: host.url, branch: 'task-7', token: '' }, ...(read ? { read: true } : {}) } });
    expect(await runJob(reading, job('call-1', true), dir, quiet)).toMatchObject({ ok: true });
    expect(await runJob(reading, job('call-2', false), dir, quiet)).toMatchObject({ ok: true });
    const [light, whole] = looked;
    expect(light).toMatchObject({ files: ['README.md', 'api/routes/new.ts', 'api/server.ts'], diff: 'api/routes/new.ts\napi/server.ts', other: 'xxx', base: host.base });
    expect(whole!.files).toEqual(['README.md', 'api/routes/new.ts', 'api/server.ts', 'docs/guide.md', 'web/app.ts']);
    expect(light!.bytes).toBeLessThan(whole!.bytes - 300_000);
    expect(readdirSync(join(dir, 'work', 'calls'))).toEqual([]);
  });

  it('narrows to a folder whose name reads as a pattern, holds every file where what its branch changed cannot be told, and prepares no browser', async () => {
    const host = foldered(), { dir, quiet } = node(), { adapter } = program();
    const looked: string[][] = [];
    let browsers = 0;
    const reading: ProviderAdapter = {
      ...adapter,
      oneCall: async input => {
        looked.push(files(join(input.workDir, 'shop')));
        return { ok: true, sessionId: null, result: 'done', output: '', error: null, limits: null };
      },
    };
    const options = { ...quiet, prepareRepoBrowser: async () => void (browsers += 1) };
    const job = (id: string, branch: string, read = true) => call(id, host.url, { workspace: { key: id, repo: { url: host.url, branch, token: '' }, ...(read ? { read: true } : {}) } });
    expect(await runJob(reading, job('call-1', 'task-8'), dir, options)).toMatchObject({ ok: true });
    expect(await runJob(reading, job('call-2', 'task-9'), dir, options)).toMatchObject({ ok: true });
    expect(looked).toEqual([['README.md', 'web/[slug]/page.ts', 'web/app.ts'], ['README.md', 'notes/a.md']]);
    expect(browsers).toBe(0);
    /* A call that may run the repository's tests gets its browser, as before. */
    expect(await runJob(reading, job('call-3', 'task-7', false), dir, options)).toMatchObject({ ok: true });
    expect(browsers).toBe(1);
  });
});
