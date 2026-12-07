/* One walk of the disk on a machine in each interval (#2393): the nodes of every installation on it take turns through a
   lease in the machine's book, taken and renewed only under the book's lock, by the clock of the machine they share; the
   others read the book meanwhile. A node that stopped holds the queue no longer than one interval, and a lease that cannot
   be read is free without the book going. Made-up nodes on synthetic folders. */
import { existsSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DISK_BUDGETS, type TaskStates } from '@hornhoof/protocol';
import { afterEach, describe, expect, it } from 'vitest';
import { z } from 'zod';
import { startDiskCare } from '../src/disk/care.js';
import { HOST_DISK_FILE } from '../src/disk/host.js';
import { DISK_LEDGER_FILE, DiskLedger } from '../src/disk/ledger.js';

const GB = 1_000_000_000;
const MIN = 60_000;
const EVERY = 10 * MIN;
const AT = new Date('2026-12-07T09:00:00.000Z').getTime();

const folders: string[] = [];
const stops: (() => void)[] = [];
const folder = () => {
  const made = realpathSync(mkdtempSync(join(tmpdir(), 'disk-pass-lease-')));
  folders.push(made);
  return made;
};
afterEach(() => {
  for (const stop of stops.splice(0)) stop();
  for (const made of folders.splice(0)) rmSync(made, { recursive: true, force: true });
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

  it('takes a lease no one can read for a free one, and keeps the rest of the book', async () => {
    const dir = folder(), time = clock();
    await book(dir, time).setBudget({ limitBytes: DISK_BUDGETS[0] });
    const file = join(dir, DISK_LEDGER_FILE);
    const state = JSON.parse(readFileSync(file, 'utf8')) as Record<string, unknown>;
    writeFileSync(file, JSON.stringify({ ...state, pass: { node: 42, until: 'soon' }, passes: 'all of them' }));
    expect(await walk(dir, time, 'node-a')).toBe('walk');
    expect(readdirSync(dir).filter(name => name.includes('broken'))).toEqual([]);
    expect((await book(dir, time).read()).limitBytes).toBe(DISK_BUDGETS[0]);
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
    await book(dir, time).setBudget({ limitBytes: DISK_BUDGETS[0] });
    await walk(dir, time, 'node-a');
    await book(dir, time).finishPass('node-a');
    const file = join(dir, DISK_LEDGER_FILE);
    const before = Released.safeParse(JSON.parse(readFileSync(file, 'utf8')));
    expect(before.success).toBe(true);
    /* A node of that release writes the book back: what it does not know goes. */
    writeFileSync(file, JSON.stringify(before.data));
    expect(await walk(dir, time, 'node-b'), 'the lease went with the fields that release does not know').toBe('walk');
    expect((await book(dir, time).read()).limitBytes).toBe(DISK_BUDGETS[0]);
  });
});

/* A node's disk care on the machine's shared volume, with the computer measured, by the clock of the test. */
function care(shared: string, node: string, time: ReturnType<typeof clock>) {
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
    disk: () => ({ total: 500 * GB, free: 300 * GB }),
    readTasks: async (): Promise<TaskStates | null> => null,
    /* The interval the turns count by; the test moves the clock itself and calls each tick, long before a timer would. */
    everyMs: EVERY,
    firstMs: EVERY,
  });
  stops.push(() => started.stop());
  return started;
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
});
