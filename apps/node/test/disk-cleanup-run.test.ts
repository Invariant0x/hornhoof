import { execFileSync } from 'node:child_process';
import { existsSync, linkSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { open, rename, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { planCleanup, type CleanupPlan } from '../src/disk/cleanup-plan.js';
import { CLEANUP_FOLDER, finishCleanup, gitGuard, lookAt, occupiedBytes, putAside, runCleanup, type CleanupArea, type CleanupEntry, type CleanupLive } from '../src/disk/cleanup-run.js';
import { agentGit } from '../src/task-copies.js';

const DAY = 24 * 3600_000;
const KIB = 1024;
const made: string[] = [];
afterEach(() => {
  for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true });
});

/* A machine of synthetic data: two companies' areas side by side on one disk. */
function machine() {
  const top = mkdtempSync(join(tmpdir(), 'hh-cleanup-'));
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
      const result = await run(plan, areas, entries, { live: { activeJobs: () => [] } });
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
    const git = (cwd: string, ...args: string[]) => execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8' });
    const remote = join(top, 'remote.git');
    git(top, 'init', '-q', '--bare', remote);
    const seed = join(top, 'seed');
    git(top, 'clone', '-q', remote, seed);
    writeFileSync(join(seed, 'README'), 'synthetic\n');
    git(seed, 'add', 'README');
    git(seed, 'commit', '-q', '-m', 'first');
    git(seed, 'push', '-q', 'origin', 'HEAD:refs/heads/main');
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
    expect(reasons(plan.skips)).toEqual({ 'a/through/precious.bin': 'no_right', 'a/../outside': 'no_right', [`a/${CLEANUP_FOLDER}/x`]: 'no_right', 'a/link.bin': 'not_due' });
    expect(plan.take.map(t => t.id)).toEqual([]);
    const linkObject = (await lookAt(areas, [entry('a', 'link.bin')], quiet))[0]!;
    expect(linkObject.blocks).toHaveLength(1);
    await run(planCleanup([{ ...linkObject, changedAt: 0 }], { now: Date.now(), areas: new Set(['a']) }), areas, entries);
    expect(existsSync(join(a, 'link.bin'))).toBe(false);
    expect(readFileSync(join(outside, 'precious.bin')).length).toBe(8 * KIB);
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
