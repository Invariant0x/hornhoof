/* The cleaning of a node's own folder (#2393): its caches, mirrors, folders old test runs left and recordings, each by its
   term from its last use, or from when a pass first saw it where nothing says when it was used; never past its area, never
   while the right is not there or the area is busy; safe to run again, and finished after a stop cut it off. Synthetic
   folders only, by a clock the test moves. */
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { afterEach, describe, expect, it, onTestFinished } from 'vitest';
import { CleanupPlanWire, CleanupResultWire, type NodeMessage } from '@hornhoof/protocol';
import type { CheckClient } from '../src/check-client.js';
import { setCheckClient } from '../src/check-queue.js';
import { startDiskCare, takeNodeDiskWord, type CleanupWord } from '../src/disk/care.js';
import { NodeCleanup, SEEN_FILE } from '../src/disk/cleanup-care.js';
import { CLEANUP_FOLDER, type CleanupLive } from '../src/disk/cleanup-run.js';
import { HOST_DISK_FILE } from '../src/disk/host.js';
import { eventually } from '../../../test-support/eventually.mjs';

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
const KIB = 1024;
const STORED_AT = new Date('2001-01-01T00:00:00.000Z');
const KEY = (n: number) => n.toString(16).padStart(64, '0');
const REQUEST = '6f1c2a10-0000-4000-8000-000000000002';

const cares: { stop(): void }[] = [];
afterEach(() => {
  for (const care of cares.splice(0)) care.stop();
  setCheckClient(null);
});
function folder(): string {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'hh-node-cleanup-')));
  onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

/* A file of some bytes with the time given. */
const fill = (path: string, at: Date, bytes = 16 * KIB) => {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, Buffer.alloc(bytes, 3));
  utimesSync(path, at, at);
};
const daysBefore = (now: number, days: number) => new Date(now - days * DAY);

/* A cache as the node stores it: its files with the time of 2001, and its marks of use where given. */
function cache(dir: string, kind: 'dependencies' | 'environments', key: string, marks: { used?: Date; ready?: Date } = {}) {
  const path = join(dir, 'cache', kind, key);
  fill(join(path, 'payload', 'lib.js'), STORED_AT);
  if (marks.ready) fill(join(path, 'READY.json'), marks.ready, 10);
  if (marks.used) fill(join(path, 'USED'), marks.used, 0);
  utimesSync(path, STORED_AT, STORED_AT);
  return path;
}

/* Nobody holds a file now. */
const quiet: CleanupLive = { holders: async () => [] };

function cleanup(dir: string, clock: { at: number }, over: Partial<ConstructorParameters<typeof NodeCleanup>[0]> = {}) {
  return new NodeCleanup({ dir, now: () => clock.at, live: quiet, ...over });
}

const reasons = (skips: { id: string; reason: string }[]) => Object.fromEntries(skips.map(skip => [skip.id, skip.reason]));

describe("the cleaning of a node's own folder", () => {
  it('counts the term of a cache that says nothing of its use from when a pass first saw it, not from the time of 2001 its files keep', async () => {
    const dir = folder(), clock = { at: Date.now() };
    const unmarked = cache(dir, 'dependencies', KEY(1));
    const first = await cleanup(dir, clock).pass();
    expect(first.released).toEqual([]);
    expect(existsSync(unmarked)).toBe(true);
    expect(JSON.parse(readFileSync(join(dir, SEEN_FILE), 'utf8'))).toEqual({ [`cache/dependencies/${KEY(1)}`]: clock.at });
    clock.at += 6 * DAY;
    expect(reasons((await cleanup(dir, clock).plan()).plan.skips)).toEqual({ [`cache/dependencies/${KEY(1)}`]: 'not_due' });
    clock.at += 2 * DAY;
    const later = await cleanup(dir, clock).pass();
    expect(later.released.map(r => r.id)).toEqual([`cache/dependencies/${KEY(1)}`]);
    expect(existsSync(unmarked)).toBe(false);
  });

  it('takes a cache unused for 7 days by its mark, and keeps one used since, or made since', async () => {
    const dir = folder(), clock = { at: Date.now() };
    await cleanup(dir, clock).plan();
    clock.at += 8 * DAY;
    const old = cache(dir, 'dependencies', KEY(2), { used: daysBefore(clock.at, 8), ready: daysBefore(clock.at, 30) });
    const used = cache(dir, 'environments', KEY(3), { used: daysBefore(clock.at, 2), ready: daysBefore(clock.at, 30) });
    const fresh = cache(dir, 'environments', KEY(4), { ready: daysBefore(clock.at, 1) });
    /* A cache with a mark counts by it, though no pass saw it before. */
    const { plan } = await cleanup(dir, clock).plan();
    expect(plan.take.map(t => t.id)).toEqual([`cache/dependencies/${KEY(2)}`]);
    expect(plan.expectedBytes).toBeGreaterThan(0);
    expect(reasons(plan.skips)).toEqual({ [`cache/environments/${KEY(3)}`]: 'not_due', [`cache/environments/${KEY(4)}`]: 'not_due' });
    const result = await cleanup(dir, clock).pass();
    expect(result.released.map(r => r.id)).toEqual([`cache/dependencies/${KEY(2)}`]);
    expect(result.actualBytes).toBeGreaterThan(0);
    expect([existsSync(old), existsSync(used), existsSync(fresh)]).toEqual([false, true, true]);
  });

  it('takes a mirror and a folder of an old test run after a day, and a recording after two weeks', async () => {
    const dir = folder(), clock = { at: Date.now() };
    const mirror = join(dir, 'work', '.git-mirrors', 'repo-a');
    fill(join(mirror, 'objects', 'pack.pack'), daysBefore(clock.at, 5));
    fill(join(mirror, 'hh-used'), daysBefore(clock.at, 2), 0);
    const recentMirror = join(dir, 'work', '.git-mirrors', 'repo-b');
    fill(join(recentMirror, 'objects', 'pack.pack'), daysBefore(clock.at, 5));
    fill(join(recentMirror, 'hh-used'), daysBefore(clock.at + DAY, 0.5), 0);
    const run = join(dir, 'tests', 'part-1');
    fill(join(run, 'out.log'), daysBefore(clock.at, 2));
    const oldRecording = join(dir, '.hh-recordings', 'socket-a');
    fill(join(oldRecording, 'cast.log'), daysBefore(clock.at, 15));
    const newRecording = join(dir, '.hh-recordings', 'socket-b');
    fill(join(newRecording, 'cast.log'), daysBefore(clock.at, 12));
    clock.at += DAY + MINUTE;
    const result = await cleanup(dir, clock).pass();
    expect(result.released.map(r => r.id).sort()).toEqual(['mirrors/repo-a', 'recordings/socket-a', 'tests/part-1']);
    expect([existsSync(mirror), existsSync(recentMirror), existsSync(run), existsSync(oldRecording), existsSync(newRecording)]).toEqual([false, true, false, false, true]);
  });

  it('never goes past a cache folder or cache entry that is a link out of the cache, reports no_right at once without recording seenSince, and ignores a linked mirror root', async () => {
    const dir = folder(), outside = folder(), rootTarget = folder(), clock = { at: Date.now() };
    fill(join(outside, KEY(5), 'payload', 'precious.bin'), STORED_AT);
    fill(join(outside, 'linked-entry', 'USED'), new Date(clock.at), 0);
    fill(join(outside, 'linked-entry', 'payload', 'secret.bin'), STORED_AT);
    fill(join(rootTarget, 'node.json'), daysBefore(clock.at, 10), 1024);
    mkdirSync(join(dir, 'cache', 'environments'), { recursive: true });
    symlinkSync(outside, join(dir, 'cache', 'dependencies'));
    symlinkSync(join(outside, 'linked-entry'), join(dir, 'cache', 'environments', KEY(6)));
    mkdirSync(join(dir, 'work'), { recursive: true });
    symlinkSync(rootTarget, join(dir, 'work', '.git-mirrors'));

    const firstPlan = (await cleanup(dir, clock).plan()).plan;
    expect(firstPlan.take).toEqual([]);
    expect(reasons(firstPlan.skips)).toEqual({
      [`cache/dependencies/${KEY(5)}`]: 'no_right',
      [`cache/environments/${KEY(6)}`]: 'no_right',
    });
    expect(JSON.parse(readFileSync(join(dir, SEEN_FILE), 'utf8'))).toEqual({});

    clock.at += 30 * DAY;
    const result = await cleanup(dir, clock).pass();
    expect(result.released).toEqual([]);
    expect(reasons(result.skips)).toEqual({
      [`cache/dependencies/${KEY(5)}`]: 'no_right',
      [`cache/environments/${KEY(6)}`]: 'no_right',
    });
    expect(existsSync(join(outside, KEY(5), 'payload', 'precious.bin'))).toBe(true);
    expect(existsSync(join(outside, 'linked-entry', 'payload', 'secret.bin'))).toBe(true);
    expect(existsSync(join(rootTarget, 'node.json'))).toBe(true);
    expect(lstatSync(join(dir, 'cache', 'dependencies')).isSymbolicLink()).toBe(true);
  });

  it('measures the node folder before and after cleaning even when the cache folder was never created', async () => {
    const dir = folder(), clock = { at: Date.now() };
    fill(join(dir, 'tests', 'part-only', 'out.log'), daysBefore(clock.at, 3), 16 * KIB);
    const result = await cleanup(dir, clock).pass();
    expect(result.released.map(r => r.id)).toEqual(['tests/part-only']);
    expect(result.before.state).toBe('measured');
    expect(result.after.state).toBe('measured');
  });

  it('takes nothing from an area the word does not let it clean, or that the node uses now', async () => {
    const dir = folder(), clock = { at: Date.now() };
    fill(join(dir, 'tests', 'part-1', 'out.log'), daysBefore(clock.at, 3));
    fill(join(dir, '.hh-recordings', 'socket-a', 'cast.log'), daysBefore(clock.at, 20));
    const node = cleanup(dir, clock, { busy: area => area === 'tests' });
    const planned = await node.plan();
    expect(planned.plan.take.map(t => t.id).sort()).toEqual(['recordings/socket-a', 'tests/part-1']);
    const refused = await node.clean(planned, () => false);
    expect(refused.released).toEqual([]);
    expect(reasons(refused.skips)).toEqual({ 'recordings/socket-a': 'no_right', 'tests/part-1': 'no_right' });
    const busy = await node.clean(await node.plan(), area => area === 'recordings' || area === 'tests');
    expect(busy.released.map(r => r.id)).toEqual(['recordings/socket-a']);
    expect(reasons(busy.skips)).toEqual({ 'tests/part-1': 'no_right' });
    expect(existsSync(join(dir, 'tests', 'part-1', 'out.log'))).toBe(true);
  });

  it('is safe to run again: what went is gone, and nothing more goes', async () => {
    const dir = folder(), clock = { at: Date.now() };
    fill(join(dir, 'tests', 'part-1', 'out.log'), daysBefore(clock.at, 3));
    fill(join(dir, 'tests', 'part-2', 'out.log'), daysBefore(clock.at, 3));
    await cleanup(dir, clock).plan();
    clock.at += 2 * DAY;
    const node = cleanup(dir, clock);
    const planned = await node.plan();
    const first = await node.clean(planned);
    expect(first.released).toHaveLength(2);
    const again = await node.clean(planned);
    expect(again.released).toEqual([]);
    expect(again.actualBytes).toBe(0);
    expect(reasons(again.skips)).toEqual({ 'tests/part-1': 'gone', 'tests/part-2': 'gone' });
    expect((await node.pass()).released).toEqual([]);
  });

  it('finishes a cleaning a stop cut off when the node starts again, and finds nothing more the next time', async () => {
    const dir = folder(), clock = { at: Date.now() };
    fill(join(dir, 'tests', 'part-1', 'out.log'), daysBefore(clock.at, 3), 64 * KIB);
    await cleanup(dir, clock).plan();
    clock.at += 2 * DAY;
    const cut = cleanup(dir, clock, { remove: () => Promise.reject(new Error('the node stopped')) });
    await expect(cut.pass()).rejects.toThrow('the node stopped');
    expect(existsSync(join(dir, 'tests', 'part-1'))).toBe(false);
    expect(readdirSync(join(dir, 'tests', CLEANUP_FOLDER))).toHaveLength(1);

    const restarted = cleanup(dir, clock);
    const finished = await restarted.finish();
    expect(finished.actualBytes).toBeGreaterThanOrEqual(64 * KIB);
    expect(existsSync(join(dir, 'tests', CLEANUP_FOLDER))).toBe(false);
    expect(await restarted.finish()).toMatchObject({ actualBytes: 0, released: [] });
  });
});

/* The node's disk care with the cleaning in it: a node of its own, alone on its machine. */
function careOf(dir: string) {
  const started = startDiskCare({
    dir,
    owner: { user: null, home: null },
    env: { HORNHOOF_DISK_SHARE: '0', HORNHOOF_DISK_GB: '20' },
    checking: () => false,
    log: () => {},
    disk: () => ({ total: 500 * 1e9, free: 300 * 1e9 }),
    firstMs: 3600_000,
    cleanupLive: quiet,
  });
  cares.push(started);
  return started;
}

/* What a cleaning a stop cut off leaves aside in the tests area of a node. */
async function cutOff(dir: string) {
  fill(join(dir, 'tests', 'part-9', 'out.log'), daysBefore(Date.now(), 3), 32 * KIB);
  const cut = new NodeCleanup({ dir, live: quiet, remove: () => Promise.reject(new Error('the node stopped')) });
  await expect(cut.pass()).rejects.toThrow('the node stopped');
  expect(readdirSync(join(dir, 'tests', CLEANUP_FOLDER))).toHaveLength(1);
}

describe("the node's disk care with its cleaning", () => {
  it('finishes what a cleaning a stop cut off left aside as soon as the node starts, before any walk', async () => {
    const dir = folder();
    await cutOff(dir);
    careOf(dir);
    await eventually(() => !existsSync(join(dir, 'tests', CLEANUP_FOLDER)));
  });

  it('cleans what is due in its walk', async () => {
    const dir = folder();
    fill(join(dir, 'tests', 'part-1', 'out.log'), daysBefore(Date.now(), 3));
    await careOf(dir).pass();
    expect(existsSync(join(dir, 'tests', 'part-1'))).toBe(false);
  });

  it("shows the owner the plan first, and carries out that plan alone, in the areas the owner may clean", async () => {
    const dir = folder();
    fill(join(dir, 'tests', 'part-1', 'out.log'), daysBefore(Date.now(), 3), 32 * KIB);
    fill(join(dir, '.hh-recordings', 'socket-a', 'cast.log'), daysBefore(Date.now(), 20), 8 * KIB);
    const care = careOf(dir), said: NodeMessage[] = [];
    const say = (m: NodeMessage) => void said.push(m);
    const word = async (m: CleanupWord) => {
      await takeNodeDiskWord(care, m, () => {}, say);
      return said.at(-1)!;
    };
    const planned = await word({ type: 'disk.cleanup.plan', requestId: REQUEST });
    expect(planned).toMatchObject({ type: 'disk.cleanup.planned', requestId: REQUEST, plan: { take: [{ id: 'tests/part-1', area: 'tests', kind: 'temporaryCopy' }, { id: 'recordings/socket-a', area: 'recordings', kind: 'log' }] } });
    const plan = (planned as Extract<NodeMessage, { type: 'disk.cleanup.planned' }>).plan!;
    expect(plan.expectedBytes).toBeGreaterThanOrEqual(32 * KIB);
    expect(CleanupPlanWire.safeParse(plan).success).toBe(true);

    expect(await word({ type: 'disk.cleanup.run', requestId: REQUEST, planAt: new Date(0).toISOString(), areas: ['tests'] })).toEqual({ type: 'disk.cleanup.done', requestId: REQUEST, error: 'stale_plan' });
    const refused = await word({ type: 'disk.cleanup.run', requestId: REQUEST, planAt: plan.at, areas: ['cache'] });
    const kept = (refused as Extract<NodeMessage, { type: 'disk.cleanup.done' }>).result!;
    expect(kept.released).toEqual([]);
    expect(reasons(kept.skips)).toEqual({ 'tests/part-1': 'no_right', 'recordings/socket-a': 'no_right' });
    expect(existsSync(join(dir, 'tests', 'part-1'))).toBe(true);

    const done = await word({ type: 'disk.cleanup.run', requestId: REQUEST, planAt: plan.at, areas: ['tests', 'recordings'] });
    const result = (done as Extract<NodeMessage, { type: 'disk.cleanup.done' }>).result!;
    expect(CleanupResultWire.safeParse(result).success).toBe(true);
    expect(result.released.map(r => ({ id: r.id, kind: r.kind })), 'the biggest first, with kinds').toEqual([
      { id: 'tests/part-1', kind: 'temporaryCopy' },
      { id: 'recordings/socket-a', kind: 'log' },
    ]);
    expect(result.actualBytes).toBeGreaterThanOrEqual(32 * KIB);
    expect(existsSync(join(dir, 'tests', 'part-1'))).toBe(false);
  });

  it('skips caches and tests while a check runs and mirrors while a call runs, recalculates machine admission weights, and leaves no check-slot holds after stop()', async () => {
    const dir = folder(), shared = folder();
    const now = Date.now();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date(now).toISOString(), total: 1000 * 1e9, free: 500 * 1e9 }));
    const oldCache = cache(dir, 'dependencies', KEY(7), { used: daysBefore(now, 10) });
    fill(join(dir, 'tests', 'part-active', 'out.log'), daysBefore(now, 3), 16 * KIB);
    fill(join(dir, 'work', '.git-mirrors', 'repo-active', 'objects', 'pack.pack'), daysBefore(now, 5), 16 * KIB);
    fill(join(dir, 'work', '.git-mirrors', 'repo-active', 'hh-used'), daysBefore(now, 3), 0);
    fill(join(dir, '.hh-recordings', 'socket-old', 'cast.log'), daysBefore(now, 20), 16 * KIB);

    let checkingNow = true;
    const calls = new Set<string>(['call-1']);
    let refused: { all: string | null; heavy: string | null } = { all: null, heavy: null };
    setCheckClient({
      refuse: (all: string | null, heavy: string | null) => {
        refused = { all, heavy };
      },
      isOnline: () => false,
      waiting: () => false,
      acquire: () => Promise.reject(new Error('offline')),
    } as unknown as CheckClient);

    let diskFree = 300 * 1e9;
    const care = startDiskCare({
      dir,
      shared,
      node: 'node-active',
      owner: { user: null, home: null },
      env: { HORNHOOF_DISK_SHARE: '0', HORNHOOF_DISK_GB: '20' },
      checking: () => checkingNow,
      runningCalls: () => calls,
      log: () => {},
      disk: () => ({ total: 500 * 1e9, free: diskFree }),
      firstMs: 3600_000,
      cleanupLive: quiet,
    });
    cares.push(care);

    await care.pass();
    expect(existsSync(oldCache)).toBe(true);
    expect(existsSync(join(dir, 'tests', 'part-active'))).toBe(true);
    expect(existsSync(join(dir, 'work', '.git-mirrors', 'repo-active'))).toBe(true);
    expect(existsSync(join(dir, '.hh-recordings', 'socket-old'))).toBe(false);
    expect(care.report()?.machine?.budget.limitBytes).toBe(20 * 1e9);
    expect(care.report()?.machine?.admission.heavy.status).toBe('allowed');

    checkingNow = false;
    calls.clear();
    diskFree = 5 * 1e9;
    const planned = await care.planCleanup();
    await care.cleanNow(planned.at, ['cache', 'tests', 'mirrors']);
    expect(care.report()?.low).not.toBeNull();
    care.stop();
    expect(refused).toEqual({ all: null, heavy: null });
  });
});
