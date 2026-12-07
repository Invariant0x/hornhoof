/* The cleaning of a node's own folder (#2393): its caches, mirrors, folders old test runs left and recordings, each by its
   term from its last use, or from when a pass first saw it where nothing says when it was used; never past its area, never
   while the right is not there or the area is busy; safe to run again, and finished after a stop cut it off. Synthetic
   folders only, by a clock the test moves. */
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { NodeCleanup, SEEN_FILE } from '../src/disk/cleanup-care.js';
import { CLEANUP_FOLDER, type CleanupLive } from '../src/disk/cleanup-run.js';

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
const KIB = 1024;
const STORED_AT = new Date('2001-01-01T00:00:00.000Z');
const KEY = (n: number) => n.toString(16).padStart(64, '0');

const made: string[] = [];
afterEach(() => {
  for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true });
});
const folder = () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'hh-node-cleanup-')));
  made.push(dir);
  return dir;
};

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

  it('never goes past a cache folder that is a link out of the cache, and keeps what it leads to', async () => {
    const dir = folder(), outside = folder(), clock = { at: Date.now() };
    fill(join(outside, KEY(5), 'payload', 'precious.bin'), STORED_AT);
    mkdirSync(join(dir, 'cache'), { recursive: true });
    symlinkSync(outside, join(dir, 'cache', 'dependencies'));
    await cleanup(dir, clock).plan();
    clock.at += 30 * DAY;
    const result = await cleanup(dir, clock).pass();
    expect(result.released).toEqual([]);
    expect(reasons(result.skips)).toEqual({ [`cache/dependencies/${KEY(5)}`]: 'no_right' });
    expect(existsSync(join(outside, KEY(5), 'payload', 'precious.bin'))).toBe(true);
    expect(lstatSync(join(dir, 'cache', 'dependencies')).isSymbolicLink()).toBe(true);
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
