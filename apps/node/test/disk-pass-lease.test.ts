/* One walk of the disk on a machine in each interval (#2393): the nodes of every installation on it take turns through a
   lease in the machine's book, taken and renewed only under the book's lock, by the clock of the machine they share; the
   others read the book meanwhile. A node that stopped holds the queue no longer than one interval, and a lease that cannot
   be read is free without the book going. Made-up nodes on synthetic folders. */
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DISK_BUDGETS, type TaskStates } from '@hornhoof/protocol';
import { afterEach, describe, expect, it, onTestFinished } from 'vitest';
import { z } from 'zod';
import { startDiskCare } from '../src/disk/care.js';
import type { Disk } from '../src/disk/keeper.js';
import { DOCKER_DISK_FILE } from '../src/disk/docker.js';
import { HOST_DISK_FILE } from '../src/disk/host.js';
import { DISK_LEDGER_FILE, DiskLedger } from '../src/disk/ledger.js';
import { eventually } from '../../../test-support/eventually.mjs';

const GB = 1_000_000_000;
const MIN = 60_000;
const DAY = 24 * 60 * MIN;
const EVERY = 10 * MIN;
const AT = new Date('2026-12-07T09:00:00.000Z').getTime();

const stops: (() => void)[] = [];
const folder = (): string => {
  const dir = mkdtempSync(join(tmpdir(), 'disk-pass-lease-'));
  const resolved = realpathSync(dir);
  onTestFinished(() => rmSync(resolved, { recursive: true, force: true }));
  return resolved;
};
afterEach(() => {
  for (const stop of stops.splice(0)) stop();
});

/* A clock the test moves, as every node on one machine reads the same one. */
function clock() {
  let now = AT;
  return { now: () => new Date(now), move: (ms: number) => void (now += ms), at: () => now };
}

const book = (dir: string, time: ReturnType<typeof clock>) => new DiskLedger({ dir, now: time.now });
const walk = (dir: string, time: ReturnType<typeof clock>, node: string, force = false) => book(dir, time).claimPass(node, { everyMs: EVERY, force });

describe('the turn to walk the disk in the machine book', () => {
  it('goes to one node of two in an interval, and to the other in the next, the one that walked longest ago first', async () => {
    const dir = folder(), time = clock();
    expect(await walk(dir, time, 'node-a')).toBe('walk');
    await book(dir, time).finishPass('node-a');
    expect(await walk(dir, time, 'node-b')).toBe('read');
    time.move(MIN);
    expect(await walk(dir, time, 'node-b')).toBe('read');
    time.move(EVERY - MIN);
    expect(await walk(dir, time, 'node-a'), 'node-b has not walked yet: its turn').toBe('read');
    time.move(MIN);
    expect(await walk(dir, time, 'node-b')).toBe('walk');
    await book(dir, time).finishPass('node-b');
    expect(await walk(dir, time, 'node-a')).toBe('read');
    time.move(EVERY);
    expect(await walk(dir, time, 'node-b')).toBe('read');
    expect(await walk(dir, time, 'node-a')).toBe('walk');
  });

  it('passes on from a node that stopped once its lease ran out, and leaves it out of the queue within one interval', async () => {
    const dir = folder(), time = clock();
    await walk(dir, time, 'node-b');
    await book(dir, time).finishPass('node-b');
    time.move(EVERY);
    expect(await walk(dir, time, 'node-a'), 'node-a never walked').toBe('walk');
    /* node-a stops in the middle of its walk: it never finishes, and never comes again. */
    time.move(EVERY / 2);
    expect(await walk(dir, time, 'node-b'), 'its lease still stands').toBe('read');
    time.move(EVERY / 2);
    expect(await walk(dir, time, 'node-b'), 'one interval on, the lease of a stopped node is over and it is out of the queue').toBe('walk');
  });

  it('never lets a stopped node that only came to read stall the queue past one interval, nor a future seen timestamp pin it', async () => {
    const dir = folder(), time = clock();
    expect(await walk(dir, time, 'node-b')).toBe('walk');
    await book(dir, time).finishPass('node-b');
    time.move(EVERY / 2);
    expect(await walk(dir, time, 'node-a'), 'node-a checks in mid-interval and then dies before ever walking').toBe('read');
    time.move(EVERY / 2);
    /* At t = 10m (5m after node-a was seen), node-a is still within one interval; by t = 20m (15m > 1 interval after 5m), node-b must walk. */
    await walk(dir, time, 'node-b');
    time.move(EVERY);
    expect(await walk(dir, time, 'node-b'), 'dead node-a expired within 1 interval').toBe('walk');
    await book(dir, time).finishPass('node-b');

    const file = join(dir, DISK_LEDGER_FILE);
    const raw = JSON.parse(readFileSync(file, 'utf8')) as { passes: Record<string, { seen: string; walked: string | null }> };
    raw.passes['node-future'] = { seen: new Date(time.at() + 10 * EVERY).toISOString(), walked: null };
    writeFileSync(file, JSON.stringify(raw));
    time.move(EVERY);
    expect(await walk(dir, time, 'node-b'), 'far-future seen timestamp cannot starve live nodes').toBe('walk');
  });

  it('takes a lease no one can read for a free one, and keeps the rest of the book', async () => {
    const dir = folder(), time = clock();
    await book(dir, time).setBudget({ group: 'company-a', limitBytes: DISK_BUDGETS[0] });
    const file = join(dir, DISK_LEDGER_FILE);
    const state = JSON.parse(readFileSync(file, 'utf8')) as Record<string, unknown>;
    writeFileSync(file, JSON.stringify({ ...state, pass: { node: 42, until: 'soon' }, passes: 'all of them' }));
    expect(await walk(dir, time, 'node-a')).toBe('walk');
    expect(readdirSync(dir).filter(name => name.includes('broken'))).toEqual([]);
    expect((await book(dir, time).read()).limits['company-a']).toBe(DISK_BUDGETS[0]);
  });

  it('takes a lease that ends further off than an interval for none, as no walk by the machine clock writes one, so it holds no node without end', async () => {
    const dir = folder(), time = clock();
    await book(dir, time).setBudget({ group: 'company-a', limitBytes: DISK_BUDGETS[0] });
    const file = join(dir, DISK_LEDGER_FILE);
    /* What a node of another installation, or a clock that went back, leaves in the book. */
    const farOff = () => {
      const state = JSON.parse(readFileSync(file, 'utf8')) as Record<string, unknown>;
      writeFileSync(file, JSON.stringify({ ...state, pass: { node: 'node-far', until: new Date(time.at() + 100 * EVERY).toISOString(), done: false } }));
    };
    farOff();
    expect(await walk(dir, time, 'node-a'), 'in its turn').toBe('walk');
    farOff();
    expect(await walk(dir, time, 'node-b', true), 'out of turn').toBe('walk');
    farOff();
    expect(await book(dir, time).claimMeasure('node-c', EVERY), 'a measure out of turn').toBe('walk');
  });

  it('lets a walk out of turn go once the walk that runs is over, and not before, nor past the lease of one that stopped', async () => {
    const dir = folder(), time = clock();
    expect(await walk(dir, time, 'node-a')).toBe('walk');
    expect(await walk(dir, time, 'node-b', true), 'node-a still walks').toBe('busy');
    await book(dir, time).finishPass('node-a');
    expect(await walk(dir, time, 'node-b', true), 'the walk of the interval is over').toBe('walk');
    expect(await walk(dir, time, 'node-a', true), 'node-b walks now, and stops without finishing').toBe('busy');
    time.move(EVERY);
    expect(await walk(dir, time, 'node-a', true)).toBe('walk');
  });
});

/* The book as the release that brings it first reads it: the schema of #2374 at e2bbd47c, frozen here. */
const Bytes = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER);
const Released = z.object({
  limitBytes: Bytes.refine(bytes => (DISK_BUDGETS as readonly number[]).includes(bytes)),
  hostReserveBytes: Bytes.nullable(),
  entries: z.array(z.object({ id: z.string().min(1).max(64), installation: z.string().min(1).max(128), companyId: z.string().max(64).nullable(), kind: z.string().min(1).max(64), bytes: Bytes, weight: z.enum(['turn', 'light', 'heavy']), at: z.iso.datetime(), leaseUntil: z.iso.datetime() })).max(10_000),
  held: z.object({ turn: z.array(z.string().max(40)).max(10), light: z.array(z.string().max(40)).max(10), heavy: z.array(z.string().max(40)).max(10) }),
  usage: z.record(z.string().min(1).max(160), z.object({ bytes: Bytes, until: z.iso.datetime() })).refine(parts => Object.keys(parts).length <= 1_000).default({}),
});

describe('the book between releases (#86)', () => {
  it('reads as the book of the release before, with its turn and walks, and a book that release wrote back reads with the turn free', async () => {
    const dir = folder(), time = clock();
    await book(dir, time).setBudget({ group: 'company-a', limitBytes: DISK_BUDGETS[0] });
    await walk(dir, time, 'node-a');
    await book(dir, time).finishPass('node-a');
    const file = join(dir, DISK_LEDGER_FILE);
    const before = Released.safeParse(JSON.parse(readFileSync(file, 'utf8')));
    expect(before.success).toBe(true);
    /* A node of that release writes the book back: what it does not know goes. */
    writeFileSync(file, JSON.stringify(before.data));
    expect(await walk(dir, time, 'node-b'), 'the lease went with the fields that release does not know').toBe('walk');
    expect((await book(dir, time).read()).limits['company-a']).toBe(DISK_BUDGETS[0]);
  });
});

/* A node's disk care on the machine's shared volume, with the computer measured, by the clock of the test. */
function care(shared: string, node: string, time: ReturnType<typeof clock>, disk: () => Disk | null = () => ({ total: 500 * GB, free: 300 * GB }), passWaitMs?: number) {
  const dir = folder();
  const started = startDiskCare({
    dir,
    shared,
    node,
    now: time.now,
    owner: { user: null, home: null },
    env: { HORNHOOF_DISK_SHARE: '0', HORNHOOF_DISK_GB: '20' },
    checking: () => false,
    log: () => {},
    disk,
    readTasks: async (): Promise<TaskStates | null> => null,
    cleanupLive: { holders: async () => [] },
    /* The interval the turns count by; the test moves the clock itself and calls each tick, long before a timer would. */
    everyMs: EVERY,
    firstMs: EVERY,
    ...(passWaitMs === undefined ? {} : { passWaitMs }),
  });
  stops.push(() => started.stop());
  return Object.assign(started, { dir });
}

describe('the disk care of two nodes on one machine', () => {
  it('walks once in an interval, by one of them, and the other reads the book meanwhile', async () => {
    const shared = folder(), time = clock();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date(AT).toISOString(), total: 1000 * GB, free: 500 * GB }));
    const a = care(shared, 'node-a', time), b = care(shared, 'node-b', time);
    await a.pass();
    time.move(MIN);
    await b.pass();
    const walked = async () => (await new DiskLedger({ dir: shared, now: time.now }).read()).passes;
    const first = await walked();
    expect(Object.keys(first).sort()).toEqual(['node-a', 'node-b']);
    time.move(EVERY);
    await a.tick();
    await b.tick();
    const second = await walked();
    const moved = ['node-a', 'node-b'].filter(node => second[node]!.walked !== first[node]!.walked);
    expect(moved, 'one walk in the interval, by the node that walked longest ago').toEqual(['node-a']);
    expect(b.report()?.machine?.budget, 'node-b still reads the machine from the book').toBeDefined();
    time.move(EVERY);
    await a.tick();
    await b.tick();
    const third = await walked();
    expect(['node-a', 'node-b'].filter(node => third[node]!.walked !== second[node]!.walked)).toEqual(['node-b']);
    expect(existsSync(join(shared, DISK_LEDGER_FILE))).toBe(true);
  });

  it("answers its owner's cleaning while another node walks, and looks at its disk once that walk is over", async () => {
    const shared = folder(), time = clock();
    writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: new Date(AT).toISOString(), total: 1000 * GB, free: 500 * GB }));
    const a = care(shared, 'node-a', time, undefined, 5);
    const run = join(a.dir, 'tests', 'part-1');
    mkdirSync(run, { recursive: true });
    writeFileSync(join(run, 'out.log'), Buffer.alloc(4096, 1));
    for (const path of [join(run, 'out.log'), run]) utimesSync(path, new Date(AT - 3 * DAY), new Date(AT - 3 * DAY));
    const walked = async () => (await new DiskLedger({ dir: shared, now: time.now }).read()).passes['node-a']?.walked ?? null;
    /* node-b walks, and its lease outlasts the owner's wait for the answer. */
    expect(await walk(shared, time, 'node-b')).toBe('walk');
    const planned = await a.planCleanup();
    expect(planned.take.map(object => object.id)).toEqual(['tests/part-1']);
    const result = await a.cleanNow(planned.at, ['tests']);
    expect(result === 'stale_plan' ? result : result.released.map(object => object.id)).toEqual(['tests/part-1']);
    expect(existsSync(run)).toBe(false);
    expect(await walked(), 'the look after the cleaning waits for the walk of node-b').toBeNull();
    await book(shared, time).finishPass('node-b');
    await eventually(async () => (await walked()) !== null);
  });

  it('skips cleaning and drops stale Docker buildCache on a non-holder glance, then escalates out of turn on low or unreadable disk without wedging hysteresis', async () => {
    const shared = folder(), time = clock();
    const keepHostFresh = () => writeFileSync(join(shared, HOST_DISK_FILE), JSON.stringify({ at: time.now().toISOString(), total: 1000 * GB, free: 500 * GB }));
    keepHostFresh();

    let freeBytes: number | null = 100 * GB;
    const a = care(shared, 'node-a', time, () => (freeBytes === null ? null : { total: 100 * GB, free: freeBytes }));
    const b = care(shared, 'node-b', time, () => ({ total: 100 * GB, free: 100 * GB }));

    writeFileSync(join(b.dir, DOCKER_DISK_FILE), JSON.stringify({ at: time.now().toISOString(), parts: { buildCache: 3 * GB }, cleaned: [] }));
    await a.pass();
    time.move(MIN);
    await b.pass();
    expect(b.report()?.parts.buildCache).toBe(3 * GB);
    const initialDockerUntil = (await new DiskLedger({ dir: shared, now: time.now }).read()).usage.docker?.until;
    expect(initialDockerUntil).toBeDefined();

    /* Next interval: node-a wins the periodic walk; node-b only glances (does not clean runs/ and drops pruned buildCache). */
    time.move(EVERY);
    keepHostFresh();
    mkdirSync(join(b.dir, 'runs', 'leftover'), { recursive: true });
    writeFileSync(join(b.dir, 'runs', 'leftover', 'out.txt'), 'temp');
    writeFileSync(join(b.dir, DOCKER_DISK_FILE), JSON.stringify({ at: time.now().toISOString(), parts: {}, cleaned: [] }));
    await a.tick();
    await b.tick();
    expect(existsSync(join(b.dir, 'runs', 'leftover')), 'glance runs no rm or du').toBe(true);
    expect(b.report()?.parts.buildCache, 'glance drops absent Docker buildCache').toBeUndefined();
    expect((await new DiskLedger({ dir: shared, now: time.now }).read()).usage.docker?.until, 'glance does not renew stale docker lease').toBe(initialDockerUntil);

    /* Next interval: node-b holds the walk lease; node-e sees low disk (19.5 GB < 20 GB threshold), escalates out of turn, cleans runs/ recovering to 21 GB (< 22 GB resume), and must NOT stay wedged in low. */
    time.move(EVERY);
    keepHostFresh();
    await b.tick();
    let started = false;
    const e = care(shared, 'node-e', time, () => {
      if (!started) return { total: 100 * GB, free: 30 * GB };
      return { total: 100 * GB, free: existsSync(join(e.dir, 'runs', 'reclaim')) ? 19.5 * GB : 21 * GB };
    });
    await e.pass();
    expect(e.report()?.low).toBeNull();
    mkdirSync(join(e.dir, 'runs', 'reclaim'), { recursive: true });
    writeFileSync(join(e.dir, 'runs', 'reclaim', 'big.bin'), Buffer.alloc(4096, 1));
    started = true;
    await e.tick();
    expect(existsSync(join(e.dir, 'runs', 'reclaim'))).toBe(false);
    expect(e.report()?.free).toBe(21 * GB);
    expect(e.report()?.low, 'not wedged in low when cleanup restores free space above 20 GB threshold').toBeNull();

    /* Unreadable disk (null) on glance also escalates to an out-of-turn walk. */
    let unreadable = false;
    const u = care(shared, 'node-u', time, () => (unreadable ? null : { total: 100 * GB, free: 30 * GB }));
    await u.pass();
    mkdirSync(join(u.dir, 'runs', 'unreadable-clean'), { recursive: true });
    writeFileSync(join(u.dir, 'runs', 'unreadable-clean', 'x'), '1');
    unreadable = true;
    await u.tick();
    expect(existsSync(join(u.dir, 'runs', 'unreadable-clean')), 'unreadable glance escalated to walk and cleaned runs').toBe(false);
  });
});
