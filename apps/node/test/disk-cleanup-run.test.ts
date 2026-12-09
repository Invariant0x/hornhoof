import { execFileSync } from 'node:child_process';
import { chmodSync, existsSync, linkSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { open, rename, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { planCleanup, type CleanupPlan } from '../src/disk/cleanup-plan.js';
import { CLEANUP_FOLDER, finishCleanup, gitGuard, lookAt, occupiedBytes, putAside, runCleanup, type CleanupArea, type CleanupEntry, type CleanupLive } from '../src/disk/cleanup-run.js';
import { agentGit, processPaths } from '../src/task-copies.js';

const DAY = 24 * 3600_000;
const KIB = 1024;
const made: string[] = [];
afterEach(() => {
  for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true });
});

/* A machine of synthetic data: two companies' areas side by side on one disk. */
function machine() {
  const top = realpathSync(mkdtempSync(join(tmpdir(), 'hh-cleanup-')));
  made.push(top);
  const areas: CleanupArea[] = [
    { name: 'a', root: join(top, 'company-a') },
    { name: 'b', root: join(top, 'company-b') },
  ];
  for (const area of areas) mkdirSync(area.root);
  return { top, areas, a: areas[0]!.root, b: areas[1]!.root };
}

/* A file of some bytes, last changed some days ago. */
const fill = (path: string, bytes: number, daysOld = 30) => {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, Buffer.alloc(bytes, 7));
  const at = new Date(Date.now() - daysOld * DAY);
  utimesSync(path, at, at);
};
const blocksOf = (path: string) => lstatSync(path).blocks * 512;
/* Every file under a folder last changed some days ago, as a copy left alone for that long would be. */
const age = (path: string, daysOld: number) => {
  const at = new Date(Date.now() - daysOld * DAY);
  for (const name of readdirSync(path, { recursive: true }) as string[]) {
    const file = join(path, name);
    if (lstatSync(file).isFile()) utimesSync(file, at, at);
  }
};
const entry = (area: string, path: string, over: Partial<CleanupEntry> = {}): CleanupEntry => ({ area, path, kind: 'cache', owner: `company-${area}`, ...over });

/* git as a test runs it, with none of the machine's own settings. */
const GIT_ENV = { ...process.env, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_NOSYSTEM: '1' };
const git = (cwd: string, ...args: string[]) => execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8', env: GIT_ENV });
/* A remote with one commit on main, and a clone of it to start from. */
function published(top: string): { remote: string; seed: string } {
  const remote = join(top, 'remote.git');
  git(top, 'init', '-q', '--bare', remote);
  const seed = join(top, 'seed');
  git(top, 'clone', '-q', remote, seed);
  writeFileSync(join(seed, 'README'), 'synthetic\n');
  git(seed, 'add', 'README');
  git(seed, 'commit', '-q', '-m', 'first');
  git(seed, 'push', '-q', 'origin', 'HEAD:refs/heads/main');
  return { remote, seed };
}

/* Nobody holds a file and no job runs, unless a test says so. */
const quiet: CleanupLive = { holders: async () => [], activeJobs: () => [] };

async function planned(areas: CleanupArea[], entries: CleanupEntry[], live: CleanupLive = quiet, allowed = ['a', 'b']): Promise<CleanupPlan> {
  return planCleanup(await lookAt(areas, entries, live), { now: Date.now(), areas: new Set(allowed) });
}

const run = (plan: CleanupPlan, areas: CleanupArea[], entries: CleanupEntry[], over: Partial<Parameters<typeof runCleanup>[1]> = {}) =>
  runCleanup(plan, { areas, entries, live: quiet, scope: 'dockerVm', ...over });

const reasons = (skips: { id: string; reason: string }[]) => Object.fromEntries(skips.map(skip => [skip.id, skip.reason]));

describe('a cleaning on synthetic data: it checks again, removes, and says what came back', () => {
  it('removes what the plan takes, and the bytes it says came back are what the area lost, measured before and after', async () => {
    const { areas, a } = machine();
    fill(join(a, 'cache', 'old', 'one.bin'), 64 * KIB);
    fill(join(a, 'cache', 'old', 'deep', 'two.bin'), 32 * KIB);
    fill(join(a, 'cache', 'fresh', 'three.bin'), 16 * KIB, 1);
    const entries = [entry('a', 'cache/old'), entry('a', 'cache/fresh')];
    const plan = await planned(areas, entries);
    expect(plan.take.map(t => t.id)).toEqual(['a/cache/old']);
    const before = await occupiedBytes([a]);

    const result = await run(plan, areas, entries);

    const after = await occupiedBytes([a]);
    expect(result).toMatchObject({ state: 'complete', scope: 'dockerVm', expectedBytes: plan.expectedBytes });
    expect(result.actualBytes).toBe(before - after);
    expect(result.actualBytes).toBe(plan.expectedBytes);
    expect(result.released).toEqual([{ id: 'a/cache/old', bytes: result.actualBytes }]);
    expect(reasons(result.skips)).toEqual({ 'a/cache/fresh': 'not_due' });
    expect(existsSync(join(a, 'cache', 'old'))).toBe(false);
    expect(existsSync(join(a, 'cache', 'fresh', 'three.bin'))).toBe(true);
    expect(readdirSync(a)).toEqual(['cache']);
    for (const measure of [result.before, result.after]) {
      expect(measure).toMatchObject({ scope: 'dockerVm', source: 'node', state: 'measured', why: null });
      expect(measure!.totalBytes).toBeGreaterThan(0);
      expect(Date.parse(measure!.validUntil!) - Date.parse(measure!.measuredAt!)).toBe(15 * 60_000);
    }
  });

  it('counts a block that two caches share once, and only when both go', async () => {
    const { areas, a } = machine();
    fill(join(a, 'one', 'layer.bin'), 128 * KIB);
    mkdirSync(join(a, 'two'));
    linkSync(join(a, 'one', 'layer.bin'), join(a, 'two', 'layer.bin'));
    fill(join(a, 'one', 'own.bin'), 8 * KIB);
    fill(join(a, 'two', 'own.bin'), 4 * KIB);
    const layer = blocksOf(join(a, 'one', 'layer.bin'));
    const entries = [entry('a', 'one'), entry('a', 'two')];
    const plan = await planned(areas, entries);
    const before = await occupiedBytes([a]);

    const result = await run(plan, areas, entries);

    expect(result.state).toBe('complete');
    expect(result.actualBytes).toBe(before - (await occupiedBytes([a])));
    expect(result.actualBytes).toBe(plan.expectedBytes);
    expect(plan.expectedBytes).toBeGreaterThan(layer);
    expect(plan.expectedBytes).toBeLessThan(2 * layer);
  });

  it('frees only its own bytes when a shared block stays with a cache still in use, whose reader goes on reading', async () => {
    const { areas, a } = machine();
    fill(join(a, 'one', 'layer.bin'), 128 * KIB);
    mkdirSync(join(a, 'two'));
    linkSync(join(a, 'one', 'layer.bin'), join(a, 'two', 'layer.bin'));
    fill(join(a, 'one', 'own.bin'), 8 * KIB);
    const own = blocksOf(join(a, 'one', 'own.bin'));
    const entries = [entry('a', 'one'), entry('a', 'two')];
    const reader = await open(join(a, 'two', 'layer.bin'), 'r');
    try {
      const live: CleanupLive = { ...quiet, holders: async () => [{ path: join(a, 'two', 'layer.bin'), pid: '1', name: 'reader' }] };
      const plan = await planned(areas, entries, live);
      expect(reasons(plan.skips)).toEqual({ 'a/two': 'in_use' });
      const result = await run(plan, areas, entries, { live });
      expect(result.state).toBe('complete');
      expect(result.actualBytes).toBeGreaterThanOrEqual(own);
      expect(result.actualBytes).toBeLessThan(own + blocksOf(join(a, 'two', 'layer.bin')));
      expect(lstatSync(join(a, 'two', 'layer.bin')).nlink).toBe(1);
      const { bytesRead } = await reader.read(Buffer.alloc(16), 0, 16, 0);
      expect(bytesRead).toBe(16);
    } finally {
      await reader.close();
    }
  });

  it('skips a cache that a process opened after the plan, and says the cleaning was partial', async () => {
    const { areas, a } = machine();
    fill(join(a, 'cache', 'data.bin'), 64 * KIB);
    fill(join(a, 'other', 'data.bin'), 64 * KIB);
    const entries = [entry('a', 'cache'), entry('a', 'other')];
    const plan = await planned(areas, entries);
    expect(plan.take).toHaveLength(2);
    const handle = await open(join(a, 'cache', 'data.bin'), 'r');
    try {
      const result = await run(plan, areas, entries, { live: { activeJobs: () => [], holders: () => processPaths() } });
      expect(result.state).toBe('partial');
      expect(reasons(result.skips)).toEqual({ 'a/cache': 'in_use' });
      expect(result.released.map(r => r.id)).toEqual(['a/other']);
      expect(existsSync(join(a, 'cache', 'data.bin'))).toBe(true);
    } finally {
      await handle.close();
    }
  });

  it('keeps a copy with uncommitted or unpushed work, and takes one that is all on its remote', async () => {
    const { top, areas, a } = machine();
    const { remote } = published(top);
    for (const name of ['clean', 'dirty', 'ahead']) git(a, 'clone', '-q', '--branch', 'main', remote, join('copies', name));
    writeFileSync(join(a, 'copies', 'dirty', 'notes.txt'), 'not committed\n');
    writeFileSync(join(a, 'copies', 'ahead', 'more.txt'), 'committed here only\n');
    git(join(a, 'copies', 'ahead'), 'add', 'more.txt');
    git(join(a, 'copies', 'ahead'), 'commit', '-q', '-m', 'local');
    for (const name of ['clean', 'dirty', 'ahead']) age(join(a, 'copies', name), 3);
    const runGit = agentGit(a, { user: null, home: null })!;
    const live: CleanupLive = { ...quiet, unpublished: gitGuard(runGit) };
    const entries = ['clean', 'dirty', 'ahead'].map(name => entry('a', `copies/${name}`, { kind: 'temporaryCopy' }));

    const plan = await planned(areas, entries, live);

    expect(plan.take.map(t => t.id)).toEqual(['a/copies/clean']);
    expect(reasons(plan.skips)).toEqual({ 'a/copies/dirty': 'uncommitted', 'a/copies/ahead': 'unpushed' });
    expect((await planned(areas, entries, live)).take.map(t => t.id)).toEqual(['a/copies/clean']);
    const result = await run(plan, areas, entries, { live });
    expect(reasons(result.skips)).toEqual(reasons(plan.skips));
    expect(result.state).toBe('complete');
    expect(existsSync(join(a, 'copies', 'dirty', 'notes.txt'))).toBe(true);
    expect(existsSync(join(a, 'copies', 'ahead', 'more.txt'))).toBe(true);
    expect(existsSync(join(a, 'copies', 'clean'))).toBe(false);
  });

  it('keeps a copy whose work git holds beyond its checked-out branch, one git works in or another worktree needs, and a folder git does not know', async () => {
    const { top, areas, a } = machine();
    const { remote, seed } = published(top);
    const copies = ['stashed', 'branched', 'busy', 'host'];
    for (const name of copies) git(a, 'clone', '-q', '--branch', 'main', remote, join('copies', name));
    writeFileSync(join(a, 'copies', 'stashed', 'README'), 'changed, then stashed\n');
    git(join(a, 'copies', 'stashed'), 'stash', '-q');
    git(join(a, 'copies', 'branched'), 'checkout', '-q', '-b', 'wip');
    writeFileSync(join(a, 'copies', 'branched', 'wip.txt'), 'on a branch of its own\n');
    git(join(a, 'copies', 'branched'), 'add', 'wip.txt');
    git(join(a, 'copies', 'branched'), 'commit', '-q', '-m', 'wip');
    git(join(a, 'copies', 'branched'), 'checkout', '-q', 'main');
    writeFileSync(join(a, 'copies', 'busy', '.git', 'index.lock'), '');
    git(join(a, 'copies', 'host'), 'worktree', 'add', '-q', '-b', 'elsewhere', join(top, 'elsewhere'));
    git(seed, 'worktree', 'add', '-q', '-b', 'side', join(a, 'copies', 'locked'), 'origin/main');
    git(seed, 'worktree', 'lock', join(a, 'copies', 'locked'));
    fill(join(a, 'copies', 'plain', 'file.txt'), KIB);
    const names = [...copies, 'locked', 'plain'];
    for (const name of names) age(join(a, 'copies', name), 3);
    const live: CleanupLive = { ...quiet, unpublished: gitGuard(agentGit(a, { user: null, home: null })!) };
    const entries = names.map(name => entry('a', `copies/${name}`, { kind: 'temporaryCopy' }));

    const plan = await planned(areas, entries, live);

    expect(plan.take).toEqual([]);
    expect(reasons(plan.skips)).toEqual({
      'a/copies/stashed': 'uncommitted',
      'a/copies/branched': 'unpushed',
      'a/copies/busy': 'in_use',
      'a/copies/host': 'in_use',
      'a/copies/locked': 'in_use',
      'a/copies/plain': 'unreadable',
    });
  });

  it('keeps a temporary copy whose work cannot be told to be published', async () => {
    const { areas, a } = machine();
    fill(join(a, 'copies', 'x', 'file.txt'), 4 * KIB, 3);
    const plan = await planned(areas, [entry('a', 'copies/x', { kind: 'temporaryCopy' })]);
    expect(reasons(plan.skips)).toEqual({ 'a/copies/x': 'unreadable' });
  });

  it('keeps verified restore points, the only copy and databases, and rotates the rest of the backups', async () => {
    const { areas, a } = machine();
    const ages = [40, 35, 30, 25, 3, 2, 1];
    ages.forEach((days, i) => fill(join(a, 'backups', `b${i}.dump`), 16 * KIB, days));
    fill(join(a, 'db', 'data.bin'), 16 * KIB, 90);
    const entries = [
      ...ages.map((_, i) => entry('a', `backups/b${i}.dump`, { kind: 'backup', ...(i === 0 ? { restorePoint: true } : {}), ...(i === 1 ? { onlyCopy: true } : {}) })),
      entry('a', 'db', { kind: 'database' }),
    ];
    const plan = await planned(areas, entries);
    expect(plan.take.map(t => t.id).sort()).toEqual(['a/backups/b2.dump', 'a/backups/b3.dump']);
    expect(reasons(plan.skips)).toEqual({
      'a/backups/b0.dump': 'restore_point',
      'a/backups/b1.dump': 'only_copy',
      'a/backups/b4.dump': 'not_due',
      'a/backups/b5.dump': 'not_due',
      'a/backups/b6.dump': 'not_due',
      'a/db': 'database',
    });
    await run(plan, areas, entries);
    expect(readdirSync(join(a, 'backups')).sort()).toEqual(['b0.dump', 'b1.dump', 'b4.dump', 'b5.dump', 'b6.dump']);
    expect(existsSync(join(a, 'db', 'data.bin'))).toBe(true);
  });

  it('takes from the store what it knows of an object: a referenced one stays at the plan and at the cleaning, and backups rotate by series', async () => {
    const { areas, a } = machine();
    fill(join(a, 'store', 'ab', 'aa11'), 8 * KIB);
    fill(join(a, 'store', 'cd', 'cc22'), 8 * KIB);
    [9, 8, 7, 6].forEach((days, i) => fill(join(a, 'backups', `db-${i}.dump`), 4 * KIB, days));
    [9, 8, 7, 6].forEach((days, i) => fill(join(a, 'backups', `files-${i}.tar`), 4 * KIB, days));
    const free = entry('a', 'store/cd/cc22', { stored: { sha256: 'cc22', copies: 3, referenced: false } });
    const entries = [
      entry('a', 'store/ab/aa11', { stored: { sha256: 'aa11', copies: 3, referenced: true } }),
      free,
      ...[0, 1, 2, 3].map(i => entry('a', `backups/db-${i}.dump`, { kind: 'backup', series: 'database' })),
      ...[0, 1, 2, 3].map(i => entry('a', `backups/files-${i}.tar`, { kind: 'backup', series: 'files' })),
    ];
    const plan = await planned(areas, entries);
    expect(plan.take.map(t => t.id)).toEqual(['a/store/cd/cc22', 'a/backups/db-0.dump', 'a/backups/files-0.tar']);
    expect(reasons(plan.skips)['a/store/ab/aa11']).toBe('referenced');

    const now = [{ ...free, stored: { sha256: 'cc22', copies: 3, referenced: true } }, ...entries.slice(2)];
    const result = await run(plan, areas, now);

    expect(reasons(result.skips)['a/store/cd/cc22']).toBe('referenced');
    expect(existsSync(join(a, 'store', 'cd', 'cc22'))).toBe(true);
    expect(result.released.map(r => r.id)).toEqual(['a/backups/db-0.dump', 'a/backups/files-0.tar']);
  });

  it('keeps a database at the cleaning whatever the plan said of it, and an object the node names otherwise since the plan', async () => {
    const { areas, a } = machine();
    for (const name of ['db', 'dump', 'theirs', 'listed']) fill(join(a, name, 'x.bin'), 8 * KIB);
    const entries = ['db', 'dump', 'theirs', 'listed'].map(name => entry('a', name));
    const plan = await planned(areas, entries);
    expect(plan.take).toHaveLength(4);
    const listed = plan.take.find(t => t.id === 'a/listed')!;
    const told = { ...plan, take: [...plan.take.filter(t => t !== listed), { ...listed, kind: 'database' as const }] };
    const now = [entry('a', 'db', { kind: 'database' }), entry('a', 'dump', { kind: 'backup' }), entry('a', 'theirs', { owner: 'company-b' }), entry('a', 'listed')];

    const result = await run(told, areas, now);

    expect(reasons(result.skips)).toEqual({ 'a/db': 'database', 'a/dump': 'changed', 'a/theirs': 'changed', 'a/listed': 'database' });
    expect(result.released).toEqual([]);
    for (const name of ['db', 'dump', 'theirs', 'listed']) expect(existsSync(join(a, name, 'x.bin'))).toBe(true);
  });

  it('keeps the floor of copies of a file through one cleaning, as each copy that goes leaves one fewer', async () => {
    const { areas, a } = machine();
    for (const name of ['one', 'two', 'three']) fill(join(a, 'store', name, 'ff44'), 8 * KIB);
    const copy = (name: string, copies: number) => entry('a', `store/${name}/ff44`, { stored: { sha256: 'ff44', copies, referenced: false } });
    const plan = await planned(areas, ['one', 'two', 'three'].map(name => copy(name, 5)));
    expect(plan.take).toHaveLength(3);

    const result = await run(plan, areas, [copy('one', 3), copy('two', 3), copy('three', 3)]);

    expect(result.released.map(r => r.id)).toEqual(['a/store/one/ff44']);
    expect(reasons(result.skips)).toEqual({ 'a/store/two/ff44': 'too_few_copies', 'a/store/three/ff44': 'too_few_copies' });
    const fewest = await run(plan, areas, [copy('two', 3), copy('three', 2)]);
    expect(reasons(fewest.skips)).toEqual({ 'a/store/one/ff44': 'gone', 'a/store/two/ff44': 'too_few_copies', 'a/store/three/ff44': 'too_few_copies' });
    expect(existsSync(join(a, 'store', 'two', 'ff44')) && existsSync(join(a, 'store', 'three', 'ff44'))).toBe(true);
  });

  it('keeps a copy at the cleaning once other copies of the file went since the plan', async () => {
    const { areas, a } = machine();
    fill(join(a, 'store', 'ee33'), 8 * KIB);
    const plan = await planned(areas, [entry('a', 'store/ee33', { stored: { sha256: 'ee33', copies: 3, referenced: false } })]);
    expect(plan.take).toHaveLength(1);
    const result = await run(plan, areas, [entry('a', 'store/ee33', { stored: { sha256: 'ee33', copies: 2, referenced: false } })]);
    expect(reasons(result.skips)).toEqual({ 'a/store/ee33': 'too_few_copies' });
    expect(existsSync(join(a, 'store', 'ee33'))).toBe(true);
  });

  it("keeps an object of one area that holds another area, and does not free a block another area's link holds", async () => {
    const { top, a, b } = machine();
    const inner = join(a, 'shared', 'inner');
    const areas: CleanupArea[] = [{ name: 'a', root: a }, { name: 'b', root: b }, { name: 'c', root: inner }];
    fill(join(inner, 'c-data.bin'), 16 * KIB);
    fill(join(a, 'mine', 'own.bin'), 8 * KIB);
    fill(join(a, 'mine', 'both.bin'), 64 * KIB);
    linkSync(join(a, 'mine', 'both.bin'), join(b, 'both.bin'));
    const entries = [entry('a', 'shared'), entry('a', 'mine'), entry('b', 'both.bin'), entry('c', 'c-data.bin')];
    const plan = await planned(areas, entries, quiet, ['a']);
    expect(reasons(plan.skips)).toEqual({ 'a/shared': 'other_area', 'b/both.bin': 'no_right', 'c/c-data.bin': 'no_right' });
    expect(plan.expectedBytes).toBeLessThan(blocksOf(join(a, 'mine', 'both.bin')));

    const result = await run(plan, areas, entries, { mayClean: area => area === 'a' });

    expect(result.released.map(r => r.id)).toEqual(['a/mine']);
    expect(readFileSync(join(b, 'both.bin')).length).toBe(64 * KIB);
    expect(existsSync(join(inner, 'c-data.bin'))).toBe(true);
    expect(existsSync(top)).toBe(true);
  });

  it('checks the right to an area again when it acts, and keeps all of it once the right is gone', async () => {
    const { areas, a } = machine();
    fill(join(a, 'cache', 'x.bin'), 8 * KIB);
    const entries = [entry('a', 'cache')];
    const plan = await planned(areas, entries);
    const result = await run(plan, areas, entries, { mayClean: async () => false });
    expect(result.state).toBe('partial');
    expect(reasons(result.skips)).toEqual({ 'a/cache': 'no_right' });
    expect(existsSync(join(a, 'cache', 'x.bin'))).toBe(true);
  });

  it('never follows a link out of an area, nor a path that climbs out of it', async () => {
    const { top, areas, a } = machine();
    const outside = join(top, 'outside');
    fill(join(outside, 'precious.bin'), 8 * KIB);
    symlinkSync(outside, join(a, 'through'));
    symlinkSync(join(outside, 'precious.bin'), join(a, 'link.bin'));
    const entries = [entry('a', 'through/precious.bin'), entry('a', '../outside'), entry('a', `${CLEANUP_FOLDER}/x`), entry('a', 'link.bin')];
    const plan = await planned(areas, entries);
    /* A link that leads out of the area stays with its reason, as the object it is (#2393). */
    expect(reasons(plan.skips)).toEqual({ 'a/through/precious.bin': 'no_right', 'a/../outside': 'no_right', [`a/${CLEANUP_FOLDER}/x`]: 'no_right', 'a/link.bin': 'no_right' });
    expect(plan.take.map(t => t.id)).toEqual([]);
    const forced: CleanupPlan = { at: new Date().toISOString(), expectedBytes: 0, take: [{ id: 'a/link.bin', area: 'a', kind: 'cache', owner: 'company-a', bytes: 0, fingerprint: '' }], skips: [] };
    await run(forced, areas, entries);
    expect(lstatSync(join(a, 'link.bin')).isSymbolicLink()).toBe(true);
    expect(readFileSync(join(outside, 'precious.bin')).length).toBe(8 * KIB);
  });

  it('leaves a cache that is a link out of its area where it is, at the plan and at the cleaning, and what it points to (#2393)', async () => {
    const { top, areas, a } = machine();
    const outside = join(top, 'outside');
    fill(join(outside, 'keep.bin'), 8 * KIB);
    mkdirSync(join(a, 'cache'));
    symlinkSync(outside, join(a, 'cache', 'dependencies'));
    symlinkSync(join(top, 'nowhere'), join(a, 'cache', 'dangling'));
    const entries = [entry('a', 'cache/dependencies'), entry('a', 'cache/dangling')];
    const plan = await planned(areas, entries);
    expect(reasons(plan.skips)).toEqual({ 'a/cache/dependencies': 'no_right', 'a/cache/dangling': 'no_right' });
    const old: CleanupPlan = { at: new Date().toISOString(), expectedBytes: 0, take: entries.map(e => ({ id: `a/${e.path}`, area: 'a', kind: 'cache', owner: 'company-a', bytes: 0, fingerprint: '' })), skips: [] };
    const result = await run(old, areas, entries);
    expect(reasons(result.skips)).toEqual({ 'a/cache/dependencies': 'no_right', 'a/cache/dangling': 'no_right' });
    expect(lstatSync(join(a, 'cache', 'dependencies')).isSymbolicLink()).toBe(true);
    expect(readFileSync(join(outside, 'keep.bin')).length).toBe(8 * KIB);
  });

  it('keeps an object a job works in, and one whose files belong to another user', async () => {
    const { areas, a } = machine();
    fill(join(a, 'job', 'x.bin'), 8 * KIB);
    fill(join(a, 'theirs', 'x.bin'), 8 * KIB);
    const entries = [entry('a', 'job'), entry('a', 'theirs')];
    const uid = lstatSync(a).uid;
    const live: CleanupLive = { ...quiet, activeJobs: () => [join(a, 'job', 'run-1')], uids: [uid + 1] };
    const plan = await planned(areas, entries, live);
    expect(reasons(plan.skips)).toEqual({ 'a/job': 'active_job', 'a/theirs': 'no_right' });
  });

  it('keeps an object that changed after the plan, for a new plan to judge', async () => {
    const { areas, a } = machine();
    fill(join(a, 'cache', 'x.bin'), 8 * KIB);
    const entries = [entry('a', 'cache')];
    const plan = await planned(areas, entries);
    writeFileSync(join(a, 'cache', 'new.bin'), Buffer.alloc(KIB, 1));
    const result = await run(plan, areas, entries);
    expect(result.state).toBe('partial');
    expect(reasons(result.skips)).toEqual({ 'a/cache': 'changed' });
    expect(existsSync(join(a, 'cache', 'new.bin'))).toBe(true);
  });

  it('is safe to run again: what went is gone, nothing else is touched, and no byte is counted twice', async () => {
    const { areas, a } = machine();
    fill(join(a, 'cache', 'x.bin'), 32 * KIB);
    fill(join(a, 'keep', 'y.bin'), 32 * KIB, 1);
    const entries = [entry('a', 'cache'), entry('a', 'keep')];
    const plan = await planned(areas, entries);
    const first = await run(plan, areas, entries);
    const between = await occupiedBytes([a]);

    const second = await run(plan, areas, entries);

    expect(first.actualBytes ?? 0).toBeGreaterThan(0);
    expect(second).toMatchObject({ state: 'complete', actualBytes: 0, released: [] });
    expect(reasons(second.skips)).toEqual({ 'a/cache': 'gone', 'a/keep': 'not_due' });
    expect(await occupiedBytes([a])).toBe(between);
    expect((await planned(areas, entries)).take).toEqual([]);
  });

  it('stops between objects when asked, leaving the rest whole for the next cleaning', async () => {
    const { areas, a } = machine();
    for (const name of ['one', 'two', 'three']) fill(join(a, name, 'x.bin'), 16 * KIB);
    const entries = ['one', 'two', 'three'].map(name => entry('a', name));
    const plan = await planned(areas, entries);
    const stop = new AbortController();
    const result = await run(plan, areas, entries, {
      remove: async path => {
        await rm(path, { recursive: true, force: true });
        stop.abort();
      },
      signal: stop.signal,
    });
    expect(result.state).toBe('interrupted');
    expect(result.released.map(r => r.id)).toEqual(['a/one']);
    expect(existsSync(join(a, 'two', 'x.bin')) && existsSync(join(a, 'three', 'x.bin'))).toBe(true);
    const next = await run(await planned(areas, entries), areas, entries);
    expect(next.state).toBe('complete');
    expect(next.released.map(r => r.id)).toEqual(['a/two', 'a/three']);
  });

  it('finishes an object a cleaning moved aside but did not remove when it was cut off, and counts its bytes then', async () => {
    const { areas, a } = machine();
    fill(join(a, 'one', 'x.bin'), 48 * KIB);
    fill(join(a, 'two', 'x.bin'), 48 * KIB);
    const entries = [entry('a', 'one'), entry('a', 'two')];
    const plan = await planned(areas, entries);
    const before = await occupiedBytes([a]);
    await expect(run(plan, areas, entries, { remove: () => Promise.reject(new Error('the machine went down')) })).rejects.toThrow('the machine went down');
    expect(existsSync(join(a, 'one'))).toBe(false);
    expect(existsSync(join(a, 'two', 'x.bin'))).toBe(true);
    expect(await occupiedBytes([a])).toBeGreaterThanOrEqual(before);

    const [run1] = readdirSync(join(a, CLEANUP_FOLDER));
    const holder: CleanupLive = { ...quiet, holders: async () => [{ path: join(a, CLEANUP_FOLDER, run1!, '0', 'x.bin'), pid: '1', name: 'reader' }] };
    expect(await finishCleanup(areas, holder)).toEqual({ released: [], skips: [{ id: 'a/one', reason: 'in_use' }], actualBytes: 0 });
    expect(existsSync(join(a, CLEANUP_FOLDER, run1!, '0', 'x.bin'))).toBe(true);

    const finished = await finishCleanup(areas, quiet);

    expect(finished.released.map(r => r.id)).toEqual(['a/one']);
    expect(finished.actualBytes).toBe(before - (await occupiedBytes([a])));
    expect(existsSync(join(a, CLEANUP_FOLDER))).toBe(false);
    expect(existsSync(join(a, 'two', 'x.bin'))).toBe(true);
    const again = await run(plan, areas, entries);
    expect(reasons(again.skips)).toEqual({ 'a/one': 'gone' });
    expect(again.released.map(r => r.id)).toEqual(['a/two']);
  });

  it('never works through a cleaning folder that is a link, and leaves what it points to', async () => {
    const { top, areas, a } = machine();
    const outside = join(top, 'outside');
    fill(join(outside, 'run', '0', 'precious.bin'), 8 * KIB);
    writeFileSync(join(outside, 'run', '0.json'), JSON.stringify({ id: 'a/planted' }));
    symlinkSync(outside, join(a, CLEANUP_FOLDER));
    fill(join(a, 'cache', 'x.bin'), 8 * KIB);
    const entries = [entry('a', 'cache')];
    const plan = await planned(areas, entries);

    const finished = await finishCleanup(areas, quiet);
    const result = await run(plan, areas, entries);

    expect(finished).toEqual({ released: [], skips: [], actualBytes: 0 });
    expect(reasons(result.skips)).toEqual({ 'a/cache': 'no_right' });
    expect(existsSync(join(a, 'cache', 'x.bin'))).toBe(true);
    expect(readFileSync(join(outside, 'run', '0', 'precious.bin')).length).toBe(8 * KIB);
    expect(readdirSync(join(outside, 'run')).sort()).toEqual(['0', '0.json']);
  });

  it('goes on past an object it cannot finish, and finishes it the next time', async () => {
    const { areas, a } = machine();
    for (const name of ['one', 'two']) fill(join(a, name, 'x.bin'), 16 * KIB);
    const entries = ['one', 'two'].map(name => entry('a', name));
    const down = () => Promise.reject(new Error('the machine went down'));
    for (const name of ['one', 'two']) {
      const plan = await planned(areas, [entry('a', name)]);
      await expect(run(plan, areas, entries, { remove: down })).rejects.toThrow('the machine went down');
    }
    let calls = 0;
    const once = async (path: string) => {
      if (calls++ === 0) throw new Error('busy');
      await rm(path, { recursive: true, force: true });
    };

    const first = await finishCleanup(areas, quiet, once);
    const second = await finishCleanup(areas, quiet);

    expect(first.released).toHaveLength(1);
    expect(first.skips).toEqual([{ id: expect.stringMatching(/^a\/(one|two)$/), reason: 'unreadable' }]);
    expect(second.released.map(r => r.id)).toEqual([first.skips[0]!.id]);
    expect(existsSync(join(a, CLEANUP_FOLDER))).toBe(false);
    expect(readdirSync(a)).toEqual([]);
  });

  it('finishes only the object it put aside, by its inode: another in its place stays, as does what a note it cannot read names', async () => {
    const { top, areas, a } = machine();
    for (const name of ['one', 'two']) fill(join(a, name, 'x.bin'), 16 * KIB);
    const entries = ['one', 'two'].map(name => entry('a', name));
    const down = () => Promise.reject(new Error('the machine went down'));
    for (const name of ['one', 'two']) await expect(run(await planned(areas, [entry('a', name)]), areas, entries, { remove: down })).rejects.toThrow('the machine went down');
    const runOf = (id: string) => readdirSync(join(a, CLEANUP_FOLDER)).find(name => readFileSync(join(a, CLEANUP_FOLDER, name, '0.json'), 'utf8').includes(`"${id}"`))!;
    const [one, two] = ['a/one', 'a/two'].map(id => join(CLEANUP_FOLDER, runOf(id)));
    const swapped = join(a, one!, '0');
    fill(join(top, 'not-the-one', 'x.bin'), 4 * KIB);
    rmSync(swapped, { recursive: true });
    renameSync(join(top, 'not-the-one'), swapped);
    const cut = join(a, two!, '0.json');
    writeFileSync(cut, readFileSync(cut, 'utf8').slice(0, 5));
    const outside = join(top, 'outside.json');
    writeFileSync(outside, JSON.stringify({ id: 'a/planted', root: '0:0' }));
    fill(join(a, two!, '1', 'planted.bin'), KIB);
    symlinkSync(outside, join(a, two!, '1.json'));

    const finished = await finishCleanup(areas, quiet);

    expect(finished.released).toEqual([]);
    expect(reasons(finished.skips)).toEqual({ 'a/one': 'changed', [`a/${two}/0`]: 'unreadable' });
    expect(readFileSync(join(swapped, 'x.bin')).length).toBe(4 * KIB);
    expect(existsSync(join(a, two!, '0', 'x.bin'))).toBe(true);
    expect(existsSync(join(a, two!, '1', 'planted.bin'))).toBe(true);
    expect(readFileSync(outside, 'utf8')).toContain('a/planted');
  });

  it("keeps an object of an area another area names too, by another path to the same folder", async () => {
    const { top, a } = machine();
    const alias = join(top, 'alias');
    symlinkSync(a, alias);
    const areas: CleanupArea[] = [{ name: 'a', root: a }, { name: 'twin', root: alias }];
    fill(join(a, 'cache', 'x.bin'), 8 * KIB);
    const entries = [entry('a', 'cache')];
    const plan = await planned(areas, entries, quiet, ['a']);
    expect(reasons(plan.skips)).toEqual({ 'a/cache': 'other_area' });
    const forced = planCleanup([{ ...(await lookAt([areas[0]!], entries, quiet))[0]!, changedAt: 0 }], { now: Date.now(), areas: new Set(['a']) });
    expect(forced.take).toHaveLength(1);
    const result = await run(forced, areas, entries, { mayClean: area => area === 'a' });
    expect(reasons(result.skips)).toEqual({ 'a/cache': 'other_area' });
    expect(existsSync(join(a, 'cache', 'x.bin'))).toBe(true);
  });

  it('keeps an object a job works in when the job names its folder through a link, or one not made yet', async () => {
    const { top, areas, a } = machine();
    const through = join(top, 'through');
    symlinkSync(a, through);
    for (const name of ['job', 'later']) fill(join(a, name, 'x.bin'), 8 * KIB);
    const live: CleanupLive = { ...quiet, activeJobs: () => [join(through, 'job', 'run-1'), `${join(through, 'later', 'run-2')}/`] };
    const plan = await planned(areas, [entry('a', 'job'), entry('a', 'later')], live);
    expect(reasons(plan.skips)).toEqual({ 'a/job': 'active_job', 'a/later': 'active_job' });
  });

  it('says an object whose folder went is gone, and the cleaning complete', async () => {
    const { areas, a } = machine();
    fill(join(a, 'store', 'cd', 'cc22'), 8 * KIB);
    const entries = [entry('a', 'store/cd/cc22')];
    const plan = await planned(areas, entries);
    rmSync(join(a, 'store'), { recursive: true });
    const result = await run(plan, areas, entries);
    expect(result.state).toBe('complete');
    expect(reasons(result.skips)).toEqual({ 'a/store/cd/cc22': 'gone' });
    expect(await lookAt(areas, entries, quiet)).toEqual([]);
  });

  it('says the disk could not be measured, and still names what went and the bytes it freed', async () => {
    const { areas, a } = machine();
    fill(join(a, 'cache', 'x.bin'), 8 * KIB);
    const entries = [entry('a', 'cache')];
    const plan = await planned(areas, entries);
    const result = await run(plan, areas, entries, { measure: async () => Promise.reject(new Error('statfs failed')) });
    expect(result.before).toMatchObject({ scope: 'dockerVm', state: 'unavailable', totalBytes: null, freeBytes: null, measuredAt: null, why: 'statfs failed' });
    expect(result.after).toMatchObject({ state: 'unavailable' });
    expect(result.released).toEqual([{ id: 'a/cache', bytes: plan.expectedBytes }]);
  });
});

describe('putting an object aside before it goes', () => {
  const inodeOf = (path: string) => {
    const st = lstatSync(path, { bigint: true });
    return `${st.dev}:${st.ino}`;
  };

  it('moves the object looked at and says nothing stays', async () => {
    const { a } = machine();
    fill(join(a, 'x', 'f.bin'), KIB);
    const root = inodeOf(join(a, 'x'));
    expect(await putAside(join(a, 'x'), join(a, 'aside'), root)).toBeNull();
    expect(existsSync(join(a, 'aside', 'f.bin'))).toBe(true);
  });

  it('moves back what is not the inode looked at, as a folder on its way may have become a link', async () => {
    const { a } = machine();
    fill(join(a, 'x', 'f.bin'), KIB);
    expect(await putAside(join(a, 'x'), join(a, 'aside'), '0:0')).toBe('changed');
    expect(existsSync(join(a, 'x', 'f.bin'))).toBe(true);
    expect(existsSync(join(a, 'aside'))).toBe(false);
  });

  it('says an object that went meanwhile is gone, and one on another disk stays there', async () => {
    const { a } = machine();
    fill(join(a, 'x', 'f.bin'), KIB);
    const crossing = (async () => Promise.reject(Object.assign(new Error('cross-device link'), { code: 'EXDEV' }))) as unknown as typeof rename;
    expect(await putAside(join(a, 'none'), join(a, 'aside'), '0:0')).toBe('gone');
    expect(await putAside(join(a, 'x'), join(a, 'aside'), inodeOf(join(a, 'x')), crossing)).toBe('other_disk');
    expect(existsSync(join(a, 'x', 'f.bin'))).toBe(true);
  });

  it('stops on any other failure of the move', async () => {
    const { a } = machine();
    fill(join(a, 'x', 'f.bin'), KIB);
    fill(join(a, 'full', 'g.bin'), KIB);
    await expect(putAside(join(a, 'x'), join(a, 'full'), inodeOf(join(a, 'x')))).rejects.toMatchObject({ code: expect.stringMatching(/^(ENOTEMPTY|EEXIST)$/) });
    expect(existsSync(join(a, 'x', 'f.bin'))).toBe(true);
  });
});

/* What a cleaning leaves where another user may change the way to an object, or names it otherwise, as the security gate
   of #2373 found: by path, as Node has no renameat, a folder another user may rename could lead a move or a removal out of
   the area, past every guard. */
describe('a cleaning on a way only the node may change', () => {
  const inodeAt = (path: string) => {
    const st = lstatSync(path, { bigint: true });
    return `${st.dev}:${st.ino}`;
  };

  it('takes nothing on a way another user may change, and says what it leaves there and its size', async () => {
    const { areas, a } = machine();
    fill(join(a, 'shared', 'old', 'x.bin'), 16 * KIB);
    fill(join(a, 'mine', 'x.bin'), 16 * KIB);
    const entries = [entry('a', 'shared/old'), entry('a', 'mine')];
    const plan = await planned(areas, entries);
    expect(plan.take.map(t => t.id).sort()).toEqual(['a/mine', 'a/shared/old']);
    chmodSync(join(a, 'shared'), 0o777);

    const later = await planned(areas, entries);
    const result = await run(plan, areas, entries);

    expect(later.skips).toEqual([{ id: 'a/shared/old', reason: 'no_right', bytes: blocksOf(join(a, 'shared', 'old', 'x.bin')) + blocksOf(join(a, 'shared', 'old')) }]);
    expect(result.skips).toEqual([{ id: 'a/shared/old', reason: 'no_right', bytes: plan.take.find(t => t.id === 'a/shared/old')!.bytes }]);
    expect(result.released.map(r => r.id)).toEqual(['a/mine']);
    expect(existsSync(join(a, 'shared', 'old', 'x.bin'))).toBe(true);
  });

  it('takes nothing from an area whose root is a link inside a folder another user may change, even when the target folder itself is steady', async () => {
    const { top, a } = machine();
    fill(join(a, 'precious', 'x.bin'), 16 * KIB);
    const work = join(top, 'work');
    mkdirSync(work, { mode: 0o700 });
    const linked = join(work, '.git-mirrors');
    symlinkSync(a, linked);
    const areas: CleanupArea[] = [{ name: 'mirrors', root: linked }];
    const entries = [entry('mirrors', 'precious', { kind: 'temporaryCopy' })];
    const live: CleanupLive = { ...quiet, unpublished: async () => null };
    const before = await planned(areas, entries, live, ['mirrors']);
    expect(before.take.map(t => t.id)).toEqual(['mirrors/precious']);
    chmodSync(work, 0o777);

    const plan = await planned(areas, entries, live, ['mirrors']);
    const result = await run(before, areas, entries, { live, mayClean: () => true });

    expect(reasons(plan.skips)).toEqual({ 'mirrors/precious': 'no_right' });
    expect(plan.take).toEqual([]);
    expect(reasons(result.skips)).toEqual({ 'mirrors/precious': 'no_right' });
    expect(result.released).toEqual([]);
    expect(existsSync(join(a, 'precious', 'x.bin'))).toBe(true);
    expect(existsSync(join(a, CLEANUP_FOLDER))).toBe(false);
  });

  it("puts nothing aside in a folder aside another user may change, and finishes nothing from it or from a run folder that is not the node's own", async () => {
    const { areas, a, b } = machine();
    fill(join(a, 'cache', 'x.bin'), 8 * KIB);
    const entries = [entry('a', 'cache')];
    const plan = await planned(areas, entries);
    /* Cut-off cleanings by the look of them, each an object with a note naming its very inode. */
    const planted = (aside: string) => {
      fill(join(aside, 'r', '0', 'kept.bin'), 4 * KIB);
      writeFileSync(join(aside, 'r', '0.json'), JSON.stringify({ id: 'a/planted', root: inodeAt(join(aside, 'r', '0')) }));
    };
    planted(join(a, CLEANUP_FOLDER));
    chmodSync(join(a, CLEANUP_FOLDER), 0o777);
    planted(join(b, CLEANUP_FOLDER));
    chmodSync(join(b, CLEANUP_FOLDER, 'r'), 0o777);

    const result = await run(plan, areas, entries);
    const finished = await finishCleanup(areas, quiet);

    expect(reasons(result.skips)).toEqual({ 'a/cache': 'no_right' });
    expect(existsSync(join(a, 'cache', 'x.bin'))).toBe(true);
    expect(finished).toEqual({ released: [], skips: [], actualBytes: 0 });
    expect(existsSync(join(a, CLEANUP_FOLDER, 'r', '0', 'kept.bin'))).toBe(true);
    expect(existsSync(join(b, CLEANUP_FOLDER, 'r', '0', 'kept.bin'))).toBe(true);
  });

  it('leaves aside, with its note, an object a process holds once it is moved, and finishes it once it is free', async () => {
    const { areas, a } = machine();
    fill(join(a, 'cache', 'x.bin'), 8 * KIB);
    const entries = [entry('a', 'cache')];
    const plan = await planned(areas, entries);
    let looks = 0;
    const holding: CleanupLive = {
      ...quiet,
      holders: async () => (looks++ === 0 ? [] : readdirSync(join(a, CLEANUP_FOLDER)).map(folder => ({ path: join(a, CLEANUP_FOLDER, folder, '0', 'x.bin'), pid: '7', name: 'reader' }))),
    };

    const result = await run(plan, areas, entries, { live: holding });

    expect(result.skips).toEqual([{ id: 'a/cache', reason: 'in_use', bytes: plan.take[0]!.bytes }]);
    expect(result.released).toEqual([]);
    expect((await finishCleanup(areas, quiet)).released.map(r => r.id)).toEqual(['a/cache']);
  });

  it('says an object that went between its look and its move is gone, and leaves no note of it aside', async () => {
    const { areas, a } = machine();
    fill(join(a, 'copy', 'x.bin'), 8 * KIB, 3);
    const entries = [entry('a', 'copy', { kind: 'temporaryCopy' })];
    const plan = await planned(areas, entries, { ...quiet, unpublished: async () => null });
    const vanishing: CleanupLive = { ...quiet, unpublished: async path => (rmSync(path, { recursive: true }), null) };

    const result = await run(plan, areas, entries, { live: vanishing });

    expect(reasons(result.skips)).toEqual({ 'a/copy': 'gone' });
    expect(result.state).toBe('complete');
    expect(existsSync(join(a, CLEANUP_FOLDER))).toBe(false);
  });

  it('keeps what holds a database, a restore point or the only copy, or lies in one, whatever kind the node names it', async () => {
    const { areas, a } = machine();
    fill(join(a, 'data', 'db', 'main.bin'), 16 * KIB, 90);
    fill(join(a, 'data', 'db', 'cache', 'x.bin'), 8 * KIB, 90);
    fill(join(a, 'data', 'tmp', 'x.bin'), 8 * KIB, 90);
    fill(join(a, 'kept', 'b0.dump'), 8 * KIB, 90);
    const entries = [
      entry('a', 'data'),
      entry('a', 'data/db', { kind: 'database' }),
      entry('a', 'data/db/cache'),
      entry('a', 'data/tmp'),
      entry('a', 'kept', { kind: 'artifact' }),
      entry('a', 'kept/b0.dump', { kind: 'backup', restorePoint: true }),
    ];

    const plan = await planned(areas, entries);
    const blind = await planned(areas, [entry('a', 'data'), entry('a', 'kept', { kind: 'artifact' })]);
    const result = await run(blind, areas, entries);

    expect(plan.take.map(t => t.id)).toEqual(['a/data/tmp']);
    expect(reasons(plan.skips)).toEqual({ 'a/data': 'database', 'a/data/db': 'database', 'a/data/db/cache': 'database', 'a/kept': 'restore_point', 'a/kept/b0.dump': 'restore_point' });
    expect(reasons(result.skips)).toEqual({ 'a/data': 'database', 'a/kept': 'restore_point' });
    expect(existsSync(join(a, 'data', 'db', 'main.bin'))).toBe(true);
    expect(existsSync(join(a, 'kept', 'b0.dump'))).toBe(true);
  });

  it('keeps an object the node names twice by the stronger name at the cleaning, whichever name comes last', async () => {
    const { areas, a } = machine();
    fill(join(a, 'x', 'x.bin'), 8 * KIB);
    const plan = await planned(areas, [entry('a', 'x')]);

    const result = await run(plan, areas, [entry('a', 'x', { kind: 'database' }), entry('a', 'x')]);

    expect(reasons(result.skips)).toEqual({ 'a/x': 'database' });
    expect(existsSync(join(a, 'x', 'x.bin'))).toBe(true);
  });

  it('counts the newest backups again before one goes: an older one stays once the newer ones went since the plan', async () => {
    const { areas, a } = machine();
    const ages = [50, 40, 30, 20, 10];
    ages.forEach((days, i) => fill(join(a, 'backups', `b${i}.dump`), 8 * KIB, days));
    const entries = ages.map((_, i) => entry('a', `backups/b${i}.dump`, { kind: 'backup' }));
    const plan = await planned(areas, entries);
    expect(plan.take.map(t => t.id).sort()).toEqual(['a/backups/b0.dump', 'a/backups/b1.dump']);
    for (const i of [2, 3, 4]) rmSync(join(a, 'backups', `b${i}.dump`));

    const result = await run(plan, areas, entries);

    expect(reasons(result.skips)).toEqual({ 'a/backups/b0.dump': 'not_due', 'a/backups/b1.dump': 'not_due', 'a/backups/b2.dump': 'not_due', 'a/backups/b3.dump': 'not_due', 'a/backups/b4.dump': 'not_due' });
    expect(readdirSync(join(a, 'backups')).sort()).toEqual(['b0.dump', 'b1.dump']);
  });

  it.skipIf(process.geteuid?.() === 0)('keeps everything where it cannot read what other users hold open, as the node cannot without root', async () => {
    const { areas, a } = machine();
    fill(join(a, 'cache', 'x.bin'), 8 * KIB);

    const plan = await planned(areas, [entry('a', 'cache')], { activeJobs: () => [] });

    expect(reasons(plan.skips)).toEqual({ 'a/cache': 'unreadable' });
  });
});
