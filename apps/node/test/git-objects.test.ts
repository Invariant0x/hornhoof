import { execFileSync, spawnSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { RepositoryScope, ServerMessage } from '@hornhoof/protocol';
import { afterEach, describe, expect, it } from 'vitest';
import { ownFs } from '../src/agent-fs.js';
import { expireStores, gitObjectsMode, STORE_FRESH_MS, STORE_IDLE_MS, storesFolder, type GitObjectsMode, type SharedObjects } from '../src/git-objects.js';
import { runJob, type ProviderAdapter, type RunResult } from '../src/runner.js';
import { prepareRepo, realGit, type Git } from '../src/workspace.js';

/* #2327: the clones of agents who run as one user on a node take the Git objects they share from one store of the node, for
   one repository within one access boundary, and keep everything else of their own. */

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

const GIT_ENV = { ...process.env, GIT_CONFIG_NOSYSTEM: '1', GIT_TERMINAL_PROMPT: '0' };
const git = (cwd: string, ...args: string[]) =>
  execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8', env: GIT_ENV, stdio: ['ignore', 'pipe', 'pipe'] }).trim();
const fails = (cwd: string, ...args: string[]) => spawnSync('git', args, { cwd, env: GIT_ENV, encoding: 'utf8' }).status !== 0;
/* git as time goes on: its expiry dates count from then. */
const later = (cwd: string, days: number, ...args: string[]) =>
  execFileSync('git', args, { cwd, env: { ...GIT_ENV, GIT_TEST_DATE_NOW: String(Math.floor(Date.now() / 1000) + days * 86_400) }, stdio: 'ignore' });

const COMPANY = '11111111-1111-4111-8111-111111111111';
const DEVELOPMENT = '22222222-2222-4222-8222-222222222222';
const MARKETING = '33333333-3333-4333-8333-333333333333';
const hashOf = (url: string) => createHash('sha256').update(url).digest('hex');
const scopeOf = (url: string, owner = DEVELOPMENT): RepositoryScope => ({ companyId: COMPANY, repositoryOwnerId: owner, repoUrlHash: hashOf(url) });

/* A repository on its host, with files that do not pack small, so a copy of its objects shows. */
function hosted(name = 'shop') {
  const root = folder('hosted');
  const bare = join(root, `${name}.git`), seed = join(root, 'seed');
  git(root, 'init', '-q', '--bare', '-b', 'main', bare);
  git(root, 'clone', '-q', bare, seed);
  git(seed, 'symbolic-ref', 'HEAD', 'refs/heads/main');
  let n = 0;
  const commit = (branch: string) => {
    writeFileSync(join(seed, `${branch}-${++n}.bin`), randomBytes(100_000));
    git(seed, 'add', '.');
    git(seed, 'commit', '-q', '-m', `${branch} ${n}`);
    git(seed, 'push', '-q', '-f', 'origin', `HEAD:${branch}`);
    return git(seed, 'rev-parse', 'HEAD');
  };
  commit('main');
  commit('main');
  git(seed, 'checkout', '-q', '-b', 'feature');
  const feature = commit('feature');
  git(seed, 'checkout', '-q', 'main');
  const push = (branch: string) => {
    git(seed, 'checkout', '-q', branch);
    return commit(branch);
  };
  return { url: `file://${bare}`, bare, seed, push, feature, main: () => git(bare, 'rev-parse', 'main') };
}

const NO_USER = { user: null, home: null };
/* Where the stores of the node's one user are, as the runner names them. */
const rootOf = (dir: string) => join(storesFolder(dir), 'node');
const repoAt = (url: string, branch = 'main') => ({ url, branch, token: '' });

function node(mode: GitObjectsMode = 'shared') {
  const dir = folder('node');
  const lines: string[] = [];
  const objects = (scope: RepositoryScope | null, over: Partial<SharedObjects> = {}): SharedObjects | undefined =>
    scope ? { mode, root: rootOf(dir), scope, fs: ownFs, log: line => void lines.push(line), ...over } : undefined;
  /* The repository in an agent's folder, as a turn gets it ready. */
  const prepare = async (agent: string, url: string, branch = 'main', scope: RepositoryScope | null = scopeOf(url), over: Partial<SharedObjects> = {}, run: Git = realGit) => {
    const workDir = join(dir, 'work', 'agents', agent);
    mkdirSync(workDir, { recursive: true });
    await prepareRepo(workDir, repoAt(url, branch), NO_USER, run, undefined, objects(scope, over));
    return join(workDir, 'shop');
  };
  return { dir, lines, prepare, objects };
}

const alternatesOf = (clone: string) => {
  const file = join(clone, '.git', 'objects', 'info', 'alternates');
  return existsSync(file) ? readFileSync(file, 'utf8').trim() : null;
};
const storeOf = (dir: string, url: string, owner = DEVELOPMENT) => join(rootOf(dir), COMPANY, owner, `${hashOf(url)}.git`);
function bytes(path: string): number {
  const st = lstatSync(path);
  return st.isDirectory() ? readdirSync(path).reduce((sum, name) => sum + bytes(join(path, name)), 0) : st.isFile() ? st.size : 0;
}
const objectBytes = (clone: string) => bytes(join(clone, '.git', 'objects'));
const whole = (clone: string) => !fails(clone, 'fsck', '--connectivity-only', '--no-dangling');

describe('the node setting', () => {
  it('shares only when the machine owner says shared, and separates when they say separate', () => {
    expect([undefined, '', 'off', 'yes', 'SHARED', 'shared', 'separate'].map(value => gitObjectsMode({ HORNHOOF_GIT_OBJECTS: value }))).toEqual(['off', 'off', 'off', 'off', 'off', 'shared', 'separate']);
  });
});

describe('copies of one repository within one access boundary', () => {
  it('share one store of objects, and each checks out and builds its own revision', async () => {
    const host = hosted(), { dir, lines, prepare } = node();
    const a = await prepare('agent-a', host.url, 'main'), b = await prepare('agent-b', host.url, 'feature');
    const store = storeOf(dir, host.url);
    expect([alternatesOf(a), alternatesOf(b)]).toEqual([join(store, 'objects'), join(store, 'objects')]);
    expect([git(a, 'rev-parse', 'HEAD'), git(b, 'rev-parse', 'HEAD')]).toEqual([host.main(), host.feature]);
    expect([git(a, 'status', '--short', '--branch'), git(b, 'status', '--short', '--branch')]).toEqual(['## main...origin/main', '## feature...origin/feature']);
    expect(readdirSync(b).filter(name => name.endsWith('.bin')).sort()).toEqual(['feature-3.bin', 'main-1.bin', 'main-2.bin']);
    expect(git(a, 'archive', '--format=tar', 'HEAD').length).toBeGreaterThan(0);
    expect([whole(a), whole(b)]).toEqual([true, true]);
    /* The objects are in the store once; the copies hold none of them. */
    expect(objectBytes(a)).toBeLessThan(bytes(join(store, 'objects')) / 10);
    expect(objectBytes(b)).toBeLessThan(bytes(join(store, 'objects')) / 10);
    expect(lines).toEqual([]);
  });

  it("keep a change, a commit, a branch and the settings of one out of the other", async () => {
    const host = hosted(), { prepare } = node();
    const a = await prepare('agent-a', host.url), b = await prepare('agent-b', host.url);
    writeFileSync(join(a, 'main-1.bin'), 'changed');
    writeFileSync(join(a, 'mine.txt'), 'mine');
    git(a, 'add', 'mine.txt');
    git(a, 'commit', '-q', '-m', 'mine');
    git(a, 'branch', 'work');
    git(a, 'config', 'hornhoof.note', 'a');
    writeFileSync(join(a, 'main-2.bin'), 'not committed');
    const commit = git(a, 'rev-parse', 'HEAD');
    expect(fails(b, 'cat-file', '-e', commit)).toBe(true);
    expect(fails(host.bare, 'cat-file', '-e', commit)).toBe(true);
    expect(git(b, 'rev-parse', 'HEAD')).toBe(host.main());
    expect(git(b, 'status', '--short')).toBe('');
    expect(existsSync(join(b, 'mine.txt'))).toBe(false);
    expect(git(b, 'branch', '--list', 'work')).toBe('');
    expect(fails(b, 'config', '--get', 'hornhoof.note')).toBe(true);
    /* A's turn after that keeps all of it. */
    await prepare('agent-a', host.url);
    expect(git(a, 'rev-parse', 'HEAD')).toBe(commit);
    expect(git(a, 'status', '--short')).toBe('M main-1.bin\n M main-2.bin');
  });

  it('get a store apart for each repository and each access boundary', async () => {
    const shop = hosted('shop'), site = hosted('site'), { dir, prepare } = node();
    const dev = await prepare('agent-a', shop.url), market = await prepare('agent-b', shop.url, 'main', scopeOf(shop.url, MARKETING));
    const other = join(dir, 'work', 'agents', 'agent-c');
    mkdirSync(other, { recursive: true });
    await prepareRepo(other, repoAt(site.url), NO_USER, realGit, undefined, { mode: 'shared', root: rootOf(dir), scope: scopeOf(site.url), fs: ownFs, log: () => {} });
    expect(alternatesOf(dev)).toBe(join(storeOf(dir, shop.url), 'objects'));
    expect(alternatesOf(market)).toBe(join(storeOf(dir, shop.url, MARKETING), 'objects'));
    expect(alternatesOf(join(other, 'site'))).toBe(join(storeOf(dir, site.url), 'objects'));
    expect(fails(storeOf(dir, shop.url), 'cat-file', '-e', site.main())).toBe(true);
  });
});

describe('a plain clone of its own', () => {
  it('where the turn names no access boundary, or one of another repository', async () => {
    const host = hosted(), { dir, lines, prepare } = node();
    const none = await prepare('agent-a', host.url, 'main', null);
    const wrong = await prepare('agent-b', host.url, 'main', { ...scopeOf(host.url), repoUrlHash: hashOf('https://example.com/other.git') });
    expect([alternatesOf(none), alternatesOf(wrong)]).toEqual([null, null]);
    expect([whole(none), whole(wrong)]).toEqual([true, true]);
    expect(existsSync(storesFolder(dir))).toBe(false);
    expect(lines).toEqual([expect.stringContaining('the access boundary the turn names is not that of')]);
  });

  it('where the store cannot be had, and the turn goes on', async () => {
    const host = hosted(), { dir, lines, prepare } = node();
    const store = storeOf(dir, host.url);
    mkdirSync(join(store, '..'), { recursive: true });
    writeFileSync(store, 'not a store');
    const a = await prepare('agent-a', host.url);
    rmSync(store);
    const refused: Git = async (args, opts) => {
      if (opts.cwd === store && args.includes('fetch')) throw new Error('fatal: could not read from remote repository');
      return realGit(args, opts);
    };
    const b = await prepare('agent-b', host.url, 'main', scopeOf(host.url), {}, refused);
    expect([alternatesOf(a), alternatesOf(b)]).toEqual([null, null]);
    expect([git(a, 'rev-parse', 'HEAD'), git(b, 'rev-parse', 'HEAD')]).toEqual([host.main(), host.main()]);
    expect(lines).toEqual([
      expect.stringMatching(/^Cloned \.\/shop for agent-a with objects of its own, not from the node's store: .*not a folder/),
      expect.stringMatching(/^Cloned \.\/shop for agent-b with objects of its own, not from the node's store: .*could not read from remote repository/),
    ]);
  });

  it('while the node shares nothing, or gives the objects back', async () => {
    const host = hosted();
    for (const mode of ['off', 'separate'] as const) {
      const { dir, prepare } = node(mode);
      expect(alternatesOf(await prepare('agent-a', host.url))).toBe(null);
      expect(existsSync(storesFolder(dir))).toBe(false);
    }
  });
});

describe('the store as time goes on', () => {
  it("keeps every object a copy uses through updates and the store's own clean-up, where the usual clean-up loses them", async () => {
    const host = hosted(), { dir, prepare } = node();
    const a = await prepare('agent-a', host.url), b = await prepare('agent-b', host.url, 'feature');
    const used = host.feature, store = storeOf(dir, host.url);
    /* The branch B stands on goes on the host and main is pushed over; B's commit is now only in the store. */
    git(host.seed, 'push', '-q', 'origin', ':feature');
    git(host.seed, 'checkout', '-q', 'main');
    git(host.seed, 'reset', '-q', '--hard', 'HEAD~1');
    host.push('main');
    utimesSync(join(store, 'hh-fetched'), new Date(Date.now() - STORE_FRESH_MS - 1000), new Date(Date.now() - STORE_FRESH_MS - 1000));
    await prepare('agent-a', host.url);
    expect(git(store, 'for-each-ref', '--format=%(refname)')).toBe('refs/heads/main');
    expect(git(store, 'rev-parse', 'main')).toBe(host.main());
    /* A year on, the store's clean-up and each copy's own leave B whole. */
    later(store, 400, 'gc', '-q');
    later(b, 400, 'gc', '-q');
    later(a, 400, 'gc', '-q');
    expect([whole(a), whole(b)]).toEqual([true, true]);
    expect(git(b, 'rev-parse', 'HEAD')).toBe(used);
    git(b, 'checkout', '-q', '--detach', 'HEAD~1');
    git(b, 'checkout', '-q', 'feature');
    /* The same store with git's usual clean-up loses B's commit: the check above can fail. */
    const usual = join(folder('usual'), 'store.git');
    execFileSync('cp', ['-a', store, usual]);
    git(usual, 'config', '--unset', 'gc.pruneExpire');
    git(usual, 'config', '--unset', 'gc.cruftPacks');
    later(usual, 400, 'gc', '-q');
    expect(fails(usual, 'cat-file', '-e', used)).toBe(true);
  });

  it('is brought up to date at most once an hour by the turns of linked copies', async () => {
    const host = hosted(), { dir, prepare } = node();
    const asked: string[][] = [];
    const counting: Git = async (args, opts) => {
      if (args.includes('fetch')) asked.push(args);
      return realGit(args, opts);
    };
    await prepare('agent-a', host.url, 'main', scopeOf(host.url), {}, counting);
    const fresh = host.push('main');
    await prepare('agent-a', host.url, 'main', scopeOf(host.url), {}, counting);
    expect(asked).toHaveLength(1);
    const store = storeOf(dir, host.url), past = new Date(Date.now() - STORE_FRESH_MS - 1000);
    utimesSync(join(store, 'hh-fetched'), past, past);
    await prepare('agent-a', host.url, 'main', scopeOf(host.url), {}, counting);
    expect(asked).toHaveLength(2);
    expect(git(store, 'rev-parse', 'main')).toBe(fresh);
  });
});

describe('the way in and the way back', () => {
  it('links a plain clone at its next turn, keeping its own commit and the change it has not committed', async () => {
    const host = hosted(), plain = node('off');
    const a = await plain.prepare('agent-a', host.url);
    writeFileSync(join(a, 'mine.txt'), 'mine');
    git(a, 'add', 'mine.txt');
    git(a, 'commit', '-q', '-m', 'mine');
    writeFileSync(join(a, 'main-1.bin'), 'not committed');
    const commit = git(a, 'rev-parse', 'HEAD'), before = objectBytes(a);
    const shared = { mode: 'shared' as const, root: rootOf(plain.dir), scope: scopeOf(host.url), fs: ownFs, log: (line: string) => void plain.lines.push(line) };
    await prepareRepo(join(a, '..'), repoAt(host.url), NO_USER, realGit, undefined, shared);
    expect(alternatesOf(a)).toBe(join(storeOf(plain.dir, host.url), 'objects'));
    expect(objectBytes(a)).toBeLessThan(before / 10);
    expect(git(a, 'rev-parse', 'HEAD')).toBe(commit);
    expect(git(a, 'status', '--short')).toBe('M main-1.bin');
    expect(whole(a)).toBe(true);
    expect(plain.lines).toEqual([expect.stringMatching(/^Linked \.\/shop for agent-a to the node's store of its objects/)]);
  });

  it('gives a linked clone all its objects back, so it stays whole without the store', async () => {
    const host = hosted(), { dir, prepare } = node();
    const a = await prepare('agent-a', host.url);
    writeFileSync(join(a, 'main-1.bin'), 'not committed');
    const separate = node('separate');
    await prepareRepo(join(a, '..'), repoAt(host.url), NO_USER, realGit, undefined, separate.objects(scopeOf(host.url), { root: rootOf(dir) }));
    expect(alternatesOf(a)).toBe(null);
    rmSync(storesFolder(dir), { recursive: true });
    expect(whole(a)).toBe(true);
    expect(git(a, 'rev-parse', 'HEAD')).toBe(host.main());
    expect(git(a, 'status', '--short')).toBe('M main-1.bin');
    expect(separate.lines).toEqual([expect.stringMatching(/^Gave \.\/shop for agent-a all its objects back/)]);
  });
});

describe("the node's disk care", () => {
  it('takes a store away once no copy links it and no turn used it for a week, and keeps one a copy links', async () => {
    const shop = hosted('shop'), site = hosted('site'), { dir, prepare } = node();
    await prepare('agent-a', shop.url);
    const other = join(dir, 'work', 'agents', 'agent-b');
    mkdirSync(other, { recursive: true });
    await prepareRepo(other, repoAt(site.url), NO_USER, realGit, undefined, { mode: 'shared', root: rootOf(dir), scope: scopeOf(site.url), fs: ownFs, log: () => {} });
    rmSync(join(other, 'site'), { recursive: true });
    const stores = [storeOf(dir, shop.url), storeOf(dir, site.url)];
    expect(await expireStores(dir, ownFs.remove, Date.now())).toBe(0);
    const freed = await expireStores(dir, ownFs.remove, Date.now() + STORE_IDLE_MS + 60_000);
    expect(freed).toBeGreaterThan(0);
    expect(stores.map(existsSync)).toEqual([true, false]);
  });
});

describe('a node folder reached through a link', () => {
  it('links, keeps and separates clones by the real path git writes', async () => {
    const host = hosted(), { dir } = node();
    const through = join(folder('links'), 'node');
    symlinkSync(dir, through);
    const objects = (mode: GitObjectsMode, lines: string[]): SharedObjects => ({ mode, root: rootOf(through), scope: scopeOf(host.url), fs: ownFs, log: line => void lines.push(line) });
    const agent = join(through, 'work', 'agents', 'agent-a'), lines: string[] = [];
    mkdirSync(agent, { recursive: true });
    await prepareRepo(agent, repoAt(host.url), NO_USER, realGit, undefined, objects('shared', lines));
    const clone = join(dir, 'work', 'agents', 'agent-a', 'shop');
    expect(alternatesOf(clone)).toBe(join(storeOf(dir, host.url), 'objects'));
    /* A turn within the hour leaves the linked clone as it is, and disk care keeps its store a year on. */
    await prepareRepo(agent, repoAt(host.url), NO_USER, realGit, undefined, objects('shared', lines));
    expect(await expireStores(through, ownFs.remove, Date.now() + 365 * 86_400_000)).toBe(0);
    expect(existsSync(storeOf(dir, host.url))).toBe(true);
    await prepareRepo(agent, repoAt(host.url), NO_USER, realGit, undefined, objects('separate', lines));
    expect(alternatesOf(clone)).toBe(null);
    expect(lines).toEqual([expect.stringMatching(/^Gave \.\/shop for agent-a all its objects back/)]);
  });
});

describe("a turn's repository", () => {
  const AGENT = '7d3c2a10-0000-4000-8000-000000000001';
  const turn = (url: string, over: Partial<JobRun> = {}): JobRun => ({
    type: 'job.run', jobId: 'job-1', subscriptionId: 's1', provider: 'claude', prompt: 'hi', sessionId: null, model: null, timeoutMs: 0, secret: null, instructions: null, toolToken: null,
    workspace: { key: AGENT, repo: repoAt(url), repositoryScope: scopeOf(url) }, ...over,
  });
  const program = (owner?: ProviderAdapter['owner']): ProviderAdapter => ({
    owner,
    install: async () => {},
    loggedIn: async () => true,
    login: async () => {},
    secrets: async () => [],
    run: async (): Promise<RunResult> => ({ ok: true, sessionId: 'sess-1', result: 'done', output: '', error: null, limits: null }),
  });
  const options = (gitObjects: GitObjectsMode, lines: string[] = []) => ({ prepareRepoBrowser: async () => {}, log: (line: string) => void lines.push(line), git: realGit, gitObjects });
  const cloneOf = (dir: string) => join(dir, 'work', 'agents', AGENT, 'shop');
  const me = { uid: process.getuid!(), gid: process.getgid!() };
  const owner = (over: Partial<NonNullable<ProviderAdapter['owner']>> = {}) => ({ user: me, home: folder('home'), prepare: () => {}, fs: ownFs, ...over });

  it("takes the store where the turn's user runs agents of one access boundary only, as the setting says", async () => {
    const host = hosted();
    const dir = folder('node'), off = folder('node');
    await runJob(program(owner({ oneBoundary: true })), turn(host.url), dir, options('shared'));
    await runJob(program(owner({ oneBoundary: true })), turn(host.url), off, options('off'));
    expect(alternatesOf(cloneOf(dir))).toBe(join(storesFolder(dir), String(me.uid), COMPANY, DEVELOPMENT, `${hashOf(host.url)}.git`, 'objects'));
    expect(alternatesOf(cloneOf(off))).toBe(null);
    expect(existsSync(storesFolder(off))).toBe(false);
  });

  it('keeps a plain clone where agents of other access run as the same user, and says why once', async () => {
    const host = hosted();
    for (const adapter of [program(), program(owner()), program(owner({ perJobUser: true }))]) {
      const dir = folder('node'), lines: string[] = [];
      await runJob(adapter, turn(host.url), dir, options('shared', lines));
      await runJob(adapter, turn(host.url, { jobId: 'job-2' }), dir, options('shared', lines));
      expect(alternatesOf(cloneOf(dir))).toBe(null);
      expect(existsSync(storesFolder(dir))).toBe(false);
      expect(lines).toEqual([expect.stringContaining('agents of other access run as the same user here, and could read a store')]);
    }
  });

  it('gives a linked clone its objects back wherever the setting says separate', async () => {
    const host = hosted(), dir = folder('node');
    await runJob(program(owner({ oneBoundary: true })), turn(host.url), dir, options('shared'));
    await runJob(program(owner()), turn(host.url, { jobId: 'job-2' }), dir, options('separate'));
    expect(alternatesOf(cloneOf(dir))).toBe(null);
    rmSync(storesFolder(dir), { recursive: true });
    expect(whole(cloneOf(dir))).toBe(true);
  });
});
