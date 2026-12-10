import { existsSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Admission } from '@hornhoof/protocol';
import { afterEach, describe, expect, it } from 'vitest';
import { z } from 'zod';
import { DISK_BUDGETS_FILE, DISK_LEDGER_FILE, DiskLedger, groupOf, type Book, type PassBook } from '../src/disk/ledger.js';

const GB = 1_000_000_000;
/* Whole bytes of a figure with a decimal: the book keeps nothing else. */
const gb = (n: number) => Math.round(n * GB);
const AT = new Date('2026-12-06T12:00:00.000Z');
const later = (minutes: number) => () => new Date(AT.getTime() + minutes * 60_000);

const folders: string[] = [];
const folder = () => {
  const made = mkdtempSync(join(tmpdir(), 'disk-ledger-'));
  folders.push(made);
  return made;
};
afterEach(() => {
  for (const made of folders.splice(0)) rmSync(made, { recursive: true, force: true });
});

/* Admission by the budget alone, as admitWrite gives it for heavy work, with what the disk already holds. */
const byBudget = (usedBytes: number) => (book: Book, bytes: number): Admission =>
  usedBytes + book.reservedBytes + bytes > book.limitBytes
    ? { status: 'stopped', reasons: [{ code: 'budget_exhausted', scope: 'budget', effect: 'stop', actualBytes: usedBytes + book.reservedBytes + bytes, thresholdBytes: book.limitBytes, resume: { usedAtMostBytes: book.limitBytes * 0.9 } }] }
    : { status: 'allowed', reasons: [] };
const ask = (installation: string, bytes: number, companyId: string | null = 'company-a') => ({ installation, companyId, kind: 'workingCopies', bytes, weight: 'heavy' as const });
const ALLOWED: Admission = { status: 'allowed', reasons: [] };
/* What a pass decides in the nodes' care: heavy work by the budget, with what the last pass held. */
const heavyByBudget = (book: PassBook) => ({ turn: ALLOWED, light: ALLOWED, heavy: book.usedBytes + book.reservedBytes > book.limitBytes ? byBudget(book.usedBytes)({ ...book, held: book.held.heavy }, 0) : ALLOWED });
const A = { node: 'node-a', company: 'company-a' };
const B = { node: 'node-b', company: 'company-b' };

describe("a machine's book of disk allocations (#2374)", () => {
  it('starts with the 20 GB budget and the reserve worked out from the host, and nothing let in', async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    expect(await ledger.read()).toEqual({ limitBytes: 20 * GB, hostReserveBytes: null, entries: [], held: { turn: [], light: [], heavy: [] }, usage: {}, pass: null, passes: {}, limits: {}, heldBy: {} });
    expect(readdirSync(dir), 'a book nobody wrote leaves no file, so the budgets file of this build never makes a 0.47.0 node see one it did not have').toEqual([]);
  });

  it('keeps what it let in until it is written, under a lease, and counts it for the next write', async () => {
    const ledger = new DiskLedger({ dir: folder(), now: () => AT });
    const seen: number[] = [];
    const admit = (book: Book, bytes: number) => {
      seen.push(book.reservedBytes);
      return byBudget(0)(book, bytes);
    };
    const first = await ledger.allocate(ask('install-a', 3 * GB), admit);
    await ledger.allocate(ask('install-a', 2 * GB), admit);
    expect(seen).toEqual([0, 3 * GB]);
    expect(first.id).toEqual(expect.any(String));
    expect((await ledger.read()).entries[0]).toEqual({
      id: first.id, installation: 'install-a', companyId: 'company-a', kind: 'workingCopies', bytes: 3 * GB, weight: 'heavy',
      at: AT.toISOString(), leaseUntil: later(30)().toISOString(),
    });
  });

  it('lets nothing in that admission stops, and leaves what holds the machine to its passes', async () => {
    const ledger = new DiskLedger({ dir: folder(), now: () => AT });
    const refused = await ledger.allocate(ask('install-a', 21 * GB), byBudget(0));
    expect(refused).toMatchObject({ id: null, admission: { status: 'stopped' } });
    expect(await ledger.read(), 'one write that does not fit waits; it does not hold all heavy work').toMatchObject({ entries: [], held: { turn: [], light: [], heavy: [] } });
    await ledger.pass(A, { ownBytes: 21 * GB }, book => ({ turn: ALLOWED, light: ALLOWED, heavy: byBudget(book.usedBytes)({ ...book, held: book.held.heavy }, 0) }));
    const seen: string[][] = [];
    await ledger.allocate(ask('install-a', GB), (book, bytes) => {
      seen.push(book.held);
      return byBudget(0)(book, bytes);
    });
    expect(seen, 'a write asks with what the last pass held').toEqual([['budget_exhausted']]);
    expect((await ledger.read()).heldBy['company-a']?.heavy).toEqual(['budget_exhausted']);
  });

  it('is one book for two installations on the same machine', async () => {
    const dir = folder();
    const one = new DiskLedger({ dir, now: () => AT });
    const other = new DiskLedger({ dir, now: () => AT });
    await one.allocate(ask('install-a', 15 * GB), byBudget(0));
    expect(await other.allocate(ask('install-b', 6 * GB), byBudget(0))).toMatchObject({ id: null, admission: { status: 'stopped' } });
    expect((await other.read()).entries.map(e => e.installation)).toEqual(['install-a']);
  });

  it('never lets two installations writing at once past the budget', async () => {
    const dir = folder();
    const ledgers = [new DiskLedger({ dir, now: () => AT }), new DiskLedger({ dir, now: () => AT })];
    /* An admission that waits on the way, as one that reads a measure does: without the lock, every write would see room. */
    const slow = async (book: Book, bytes: number) => {
      await new Promise(resolve => setImmediate(resolve));
      return byBudget(0)(book, bytes);
    };
    const granted = await Promise.all(Array.from({ length: 20 }, (_, i) => ledgers[i % 2]!.allocate(ask(`install-${i % 2}`, GB), slow)));
    expect(granted.filter(g => g.id !== null)).toHaveLength(20);
    const over = await Promise.all(Array.from({ length: 6 }, (_, i) => ledgers[i % 2]!.allocate(ask(`install-${i % 2}`, GB), slow)));
    expect(over.filter(g => g.id !== null)).toHaveLength(0);
    expect((await ledgers[0]!.read()).entries.reduce((sum, e) => sum + e.bytes, 0)).toBe(20 * GB);
  });

  it('lets go of what was written or given up, and of what a stopped or restarted installation left once its lease ran out', async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    const written = await ledger.allocate(ask('install-a', 4 * GB), byBudget(0));
    const renewed = await ledger.allocate(ask('install-a', 5 * GB), byBudget(0));
    await ledger.allocate(ask('install-a', 6 * GB), byBudget(0));
    await ledger.release(written.id!);
    expect(await new DiskLedger({ dir, now: later(20) }).renew(renewed.id!)).toBe(true);
    /* After a restart 40 minutes on, only the lease renewed at 20 minutes still holds. */
    const restarted = new DiskLedger({ dir, now: later(40) });
    expect((await restarted.read()).entries.map(e => e.bytes)).toEqual([5 * GB]);
    expect(await restarted.renew(written.id!)).toBe(false);
  });

  it('takes over a lock that a stopped process left behind, and waits for one that is held', async () => {
    const dir = folder();
    const lock = join(dir, `${DISK_LEDGER_FILE}.lock`);
    writeFileSync(lock, 'held');
    const old = new Date(Date.now() - 60_000);
    utimesSync(lock, old, old);
    expect((await new DiskLedger({ dir, now: () => AT }).allocate(ask('install-a', GB), byBudget(0))).id).not.toBeNull();
    expect(existsSync(lock)).toBe(false);
    writeFileSync(lock, 'held');
    await expect(new DiskLedger({ dir, now: () => AT, waitMs: 50 }).allocate(ask('install-a', GB), byBudget(0))).rejects.toThrow('The disk book is locked');
  });

  it('starts a broken book again with nothing let in, keeping the broken one aside', async () => {
    const dir = folder();
    writeFileSync(join(dir, DISK_LEDGER_FILE), '{"limitBytes": 10000000000, "entries": [');
    const logged: string[] = [];
    const ledger = new DiskLedger({ dir, now: () => AT, log: line => logged.push(line) });
    expect((await ledger.read()).entries).toEqual([]);
    expect(readdirSync(dir).filter(name => name.startsWith(`${DISK_LEDGER_FILE}.broken-`))).toHaveLength(1);
    expect(logged).toEqual([expect.stringContaining('could not be read')]);
  });

  it('takes a budget of any whole bytes from 10 GB, keeps it for its company in every installation, and the reserve for all', async () => {
    const dir = folder();
    await new DiskLedger({ dir, now: () => AT }).setBudget({ group: 'company-a', limitBytes: 10 * GB, hostReserveBytes: 30 * GB });
    expect(await new DiskLedger({ dir, now: () => AT }).read()).toMatchObject({ limits: { 'company-a': 10 * GB }, hostReserveBytes: 30 * GB });
    await new DiskLedger({ dir, now: () => AT }).setBudget({ group: 'company-a', limitBytes: 55 * GB });
    expect(await new DiskLedger({ dir, now: () => AT }).read()).toMatchObject({ limitBytes: 20 * GB, limits: { 'company-a': 55 * GB }, hostReserveBytes: 30 * GB });
    for (const limitBytes of [9 * GB, 10 * GB - 1, 15.5 * GB + 0.5, Number.MAX_SAFE_INTEGER + 1]) {
      await expect(new DiskLedger({ dir, now: () => AT }).setBudget({ group: 'company-a', limitBytes }), `${limitBytes}`).rejects.toThrow('whole number of bytes, at least 10 GB');
    }
    expect((await new DiskLedger({ dir, now: () => AT }).read()).limits, 'a budget refused changes nothing').toEqual({ 'company-a': 55 * GB });
  });

  it("refuses a budget above what the node's disk allows, judged for the reserve the machine will keep, and changes nothing", async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    await ledger.setBudget({ group: 'company-a', limitBytes: 40 * GB, hostReserveBytes: 30 * GB });
    const asked: (number | null)[] = [];
    const ceiling = (reserve: number | null) => {
      asked.push(reserve);
      return (reserve === null ? 475 : 470) * GB;
    };
    await ledger.setBudget({ group: 'company-a', limitBytes: 470 * GB }, ceiling);
    await expect(ledger.setBudget({ group: 'company-a', limitBytes: 471 * GB }, ceiling)).rejects.toThrow('at most 470 GB');
    await expect(ledger.setBudget({ group: 'company-a', limitBytes: 100 * GB, hostReserveBytes: 450 * GB }, () => 50 * GB), 'with the reserve it is set together with').rejects.toThrow('at most 50 GB');
    await ledger.setBudget({ group: 'company-a', limitBytes: 472 * GB, hostReserveBytes: null }, ceiling);
    expect(asked, 'the reserve named in the word, else the one kept').toEqual([30 * GB, 30 * GB, null]);
    expect(await ledger.read()).toMatchObject({ limits: { 'company-a': 472 * GB }, hostReserveBytes: null });
  });

  it("changes only what the owner names, and puts a company's default back for a null", async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    await ledger.setBudget({ group: 'company-a', limitBytes: 10 * GB, hostReserveBytes: 30 * GB });
    await ledger.setBudget({ group: 'company-a', limitBytes: 20 * GB });
    expect(await ledger.read(), 'a budget alone keeps the reserve').toMatchObject({ limits: { 'company-a': 20 * GB }, hostReserveBytes: 30 * GB });
    await ledger.setBudget({ group: 'company-a', limitBytes: 10 * GB });
    await ledger.setBudget({ group: 'company-a', hostReserveBytes: 40 * GB });
    expect(await ledger.read(), 'a reserve alone keeps the budget').toMatchObject({ limits: { 'company-a': 10 * GB }, hostReserveBytes: 40 * GB });
    await ledger.setBudget({ group: 'company-a', hostReserveBytes: null });
    expect(await ledger.read()).toMatchObject({ limits: { 'company-a': 10 * GB }, hostReserveBytes: null });
    await ledger.setBudget({ group: 'company-a', limitBytes: null });
    expect(await ledger.read()).toMatchObject({ limitBytes: 20 * GB, limits: {}, hostReserveBytes: null });
  });

  it('keeps a budget for the company that chose it alone, the others keeping the default', async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    await ledger.setBudget({ group: 'company-a', limitBytes: 60 * GB });
    const seen: Record<string, number> = {};
    for (const who of [A, B, { node: 'node-c', company: null }]) {
      await ledger.pass(who, { ownBytes: GB }, book => {
        seen[groupOf(who.company, who.node)] = book.limitBytes;
        return heavyByBudget(book);
      });
    }
    expect(seen).toEqual({ 'company-a': 60 * GB, 'company-b': 20 * GB, 'node:node-c': 20 * GB });
    expect((await ledger.allocate(ask('install-a', 30 * GB), (book, bytes) => byBudget(0)(book, bytes))).id, 'a write of 30 GB fits the budget of 60').not.toBeNull();
    expect((await ledger.allocate(ask('install-b', 30 * GB, 'company-b'), (book, bytes) => byBudget(0)(book, bytes))).id, 'and not the 20 of another company').toBeNull();
  });

  it('never takes the name of an object for a company that chose nothing', async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    const seen: number[] = [];
    await ledger.pass({ node: 'node-a', company: 'constructor' }, { ownBytes: GB }, book => {
      seen.push(book.limitBytes);
      return heavyByBudget(book);
    });
    await ledger.allocate(ask('install-a', GB, 'constructor'), (book, bytes) => {
      seen.push(book.limitBytes);
      return byBudget(0)(book, bytes);
    });
    expect(seen).toEqual([20 * GB, 20 * GB]);
  });
});

/* A node of 0.47.0 (a6521444) reads the book's file the way this replica does, and writes it whole: a budget but 10 or 20 GB
   makes the book a broken one for it, which it puts aside, losing what was let in and the owner's reserve, and any key it does
   not know goes with its next write. */
const LegacyBytes = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER);
const LegacyCodes = z.array(z.string().max(40)).max(10);
const LegacyBook = z.object({
  limitBytes: LegacyBytes.refine(bytes => bytes === 10 * GB || bytes === 20 * GB),
  hostReserveBytes: LegacyBytes.nullable(),
  entries: z.array(z.object({ id: z.string().min(1).max(64), installation: z.string().min(1).max(128), companyId: z.string().max(64).nullable(), kind: z.string().min(1).max(64), bytes: LegacyBytes, weight: z.enum(['turn', 'light', 'heavy']), at: z.iso.datetime(), leaseUntil: z.iso.datetime() })).max(10_000),
  held: z.object({ turn: LegacyCodes, light: LegacyCodes, heavy: LegacyCodes }),
  usage: z.record(z.string().min(1).max(160), z.object({ bytes: LegacyBytes, until: z.iso.datetime() })).refine(parts => Object.keys(parts).length <= 1_000).default({}),
});
function legacyNodeWrites(dir: string): { book: z.infer<typeof LegacyBook> | null; broken: string[] } {
  const file = join(dir, DISK_LEDGER_FILE);
  const parsed = LegacyBook.safeParse(JSON.parse(readFileSync(file, 'utf8')));
  if (!parsed.success) {
    renameSync(file, `${file}.broken-0`);
    return { book: null, broken: [`${DISK_LEDGER_FILE}.broken-0`] };
  }
  writeFileSync(file, JSON.stringify(parsed.data));
  return { book: parsed.data, broken: [] };
}

describe('a node of 0.47.0 on the same machine (#2488)', () => {
  const stopAll = heavyByBudget;

  it('finds the book as it knows it, with the 20 GB it has, when a company chose a bigger budget; its entries and the reserve stay', async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    await ledger.setBudget({ group: 'company-a', limitBytes: 55 * GB, hostReserveBytes: 30 * GB });
    await ledger.allocate(ask('install-a', 2 * GB), byBudget(0));
    await ledger.pass(A, { ownBytes: 30 * GB, dockerBytes: GB }, stopAll);
    await ledger.pass(B, { ownBytes: 4 * GB }, stopAll);
    const { book, broken } = legacyNodeWrites(dir);
    expect(broken, 'a book that is not a broken one for it').toEqual([]);
    expect(book).toMatchObject({ limitBytes: 20 * GB, hostReserveBytes: 30 * GB });
    expect(book?.entries.map(e => e.bytes)).toEqual([2 * GB]);
    expect(Object.keys(book?.usage ?? {}).toSorted()).toEqual(['company:company-a/node:node-a', 'company:company-b/node:node-b', 'docker']);
    expect(readdirSync(dir).filter(name => name.includes('.broken-'))).toEqual([]);
  });

  it('does not take a company budget back by writing the book whole, and the budgets file is not one it reads', async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    await ledger.setBudget({ group: 'company-a', limitBytes: 55 * GB });
    await ledger.pass(A, { ownBytes: 30 * GB }, stopAll);
    const before = readFileSync(join(dir, DISK_BUDGETS_FILE), 'utf8');
    legacyNodeWrites(dir);
    legacyNodeWrites(dir);
    expect(readFileSync(join(dir, DISK_BUDGETS_FILE), 'utf8'), "0.47.0 never opens it").toBe(before);
    const again = await new DiskLedger({ dir, now: () => AT }).pass(A, { ownBytes: 30 * GB }, stopAll);
    expect(again.book, 'the company still has the budget it chose after 0.47.0 wrote the book').toMatchObject({ limitBytes: 55 * GB, usedBytes: 30 * GB });
    expect(again.admission.heavy.status).toBe('allowed');
  });

  it("reads the book 0.47.0 wrote: its 10 GB is the budget of a company that chose none, and what it let in counts for its node", async () => {
    const dir = folder();
    writeFileSync(join(dir, DISK_LEDGER_FILE), JSON.stringify({
      limitBytes: 10 * GB, hostReserveBytes: 40 * GB,
      entries: [{ id: 'old-entry', installation: 'node-old', companyId: null, kind: 'checkTemp', bytes: 2 * GB, weight: 'heavy', at: AT.toISOString(), leaseUntil: later(20)().toISOString() }],
      held: { turn: [], light: [], heavy: ['budget_exhausted'] },
      usage: { 'node:node-old': { bytes: 8 * GB, until: later(20)().toISOString() }, docker: { bytes: GB, until: later(20)().toISOString() } },
    }));
    const ledger = new DiskLedger({ dir, now: () => AT });
    const seen: PassBook[] = [];
    const note = (book: PassBook) => {
      seen.push(book);
      return stopAll(book);
    };
    await ledger.pass(A, { ownBytes: 3 * GB }, note);
    await ledger.pass({ node: 'node-old', company: null }, { ownBytes: 8 * GB }, note);
    expect(seen).toMatchObject([
      { limitBytes: 10 * GB, hostReserveBytes: 40 * GB, usedBytes: 3 * GB + GB, reservedBytes: 0 },
      { limitBytes: 10 * GB, usedBytes: 8 * GB + GB, reservedBytes: 2 * GB },
    ]);
  });

  it('starts the companies at their default when the budgets file is broken, keeping it aside and the book itself', async () => {
    const dir = folder();
    const logged: string[] = [];
    const ledger = new DiskLedger({ dir, now: () => AT, log: line => logged.push(line) });
    await ledger.setBudget({ group: 'company-a', limitBytes: 55 * GB });
    await ledger.allocate(ask('install-a', 2 * GB), byBudget(0));
    writeFileSync(join(dir, DISK_BUDGETS_FILE), '{"limits": {"company-a": 5');
    const read = await ledger.read();
    expect(read).toMatchObject({ limits: {}, limitBytes: 20 * GB });
    expect(read.entries, 'the book is not lost with it').toHaveLength(1);
    expect(readdirSync(dir).filter(name => name.startsWith(`${DISK_BUDGETS_FILE}.broken-`))).toHaveLength(1);
    expect(readdirSync(dir).filter(name => name.startsWith(`${DISK_LEDGER_FILE}.broken-`))).toEqual([]);
    expect(logged).toEqual([expect.stringContaining("companies' disk budgets could not be read")]);
    await ledger.setBudget({ group: 'company-a', limitBytes: 60 * GB });
    expect((await ledger.read()).limits).toEqual({ 'company-a': 60 * GB });
  });
});

describe("a pass of a node's disk care through the book (#2374)", () => {
  const stopAll = heavyByBudget;
  const ofA = (node: string) => ({ node, company: 'company-a' });

  it("adds up what every node of a company on the machine takes, in every installation, the Docker part once, and what is let in", async () => {
    const dir = folder();
    const seen: number[] = [];
    const decide = (book: PassBook) => {
      seen.push(book.usedBytes);
      return stopAll(book);
    };
    await new DiskLedger({ dir, now: () => AT }).pass(ofA('node-a'), { ownBytes: 4 * GB, dockerBytes: 6 * GB }, decide);
    await new DiskLedger({ dir, now: () => AT }).pass(ofA('node-b'), { ownBytes: 3 * GB, dockerBytes: 6 * GB }, decide);
    await new DiskLedger({ dir, now: () => AT }).allocate(ask('install-b', 2 * GB), byBudget(13 * GB));
    const last = await new DiskLedger({ dir, now: () => AT }).pass(ofA('node-a'), { ownBytes: 5 * GB, dockerBytes: 7 * GB }, decide);
    expect(seen).toEqual([10 * GB, 13 * GB, 15 * GB]);
    expect(last.book).toMatchObject({ limitBytes: 20 * GB, usedBytes: 15 * GB, reservedBytes: 2 * GB });
  });

  it("counts a company's share against its own budget alone: what another company takes never holds it back, though both take the Docker part", async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    /* One company with 25.8 GB of working copies, over the 20 GB a company has by default, beside another with 14 GB, on one machine. */
    await ledger.setBudget({ group: 'company-a', limitBytes: 40 * GB });
    const first = await ledger.pass(A, { ownBytes: gb(25.8), dockerBytes: 2 * GB }, stopAll);
    const second = await ledger.pass(B, { ownBytes: 14 * GB, dockerBytes: 2 * GB }, stopAll);
    expect(first.book).toMatchObject({ limitBytes: 40 * GB, usedBytes: gb(27.8) });
    expect(first.admission.heavy.status, 'under the 40 GB it chose').toBe('allowed');
    expect(second.book, "the other company's 25.8 GB is not in it").toMatchObject({ limitBytes: 20 * GB, usedBytes: 16 * GB, reservedBytes: 0 });
    expect(second.admission.heavy.status).toBe('allowed');
    const third = await ledger.pass(B, { ownBytes: 19 * GB, dockerBytes: 2 * GB }, stopAll);
    expect(third.admission.heavy.status, 'its own 21 GB of 20 stops it, and only it').toBe('stopped');
    expect((await ledger.pass(A, { ownBytes: gb(25.8), dockerBytes: 2 * GB }, stopAll)).admission.heavy.status).toBe('allowed');
    expect((await ledger.read()).heldBy).toMatchObject({ 'company-a': { heavy: [] }, 'company-b': { heavy: ['budget_exhausted'] } });
  });

  it("counts what is let in for a company against it alone, and a node that knows no company by itself", async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    await ledger.allocate(ask('install-a', 15 * GB, 'company-a'), byBudget(0));
    const seen: Record<string, number> = {};
    for (const who of [A, B, { node: 'node-c', company: null }]) {
      await ledger.pass(who, { ownBytes: GB }, book => {
        seen[groupOf(who.company, who.node)] = book.reservedBytes;
        return stopAll(book);
      });
    }
    expect(seen).toEqual({ 'company-a': 15 * GB, 'company-b': 0, 'node:node-c': 0 });
    /* A write let in before there were companies in the book names none: it is its node's. */
    await ledger.allocate(ask('node-c', 3 * GB, null), byBudget(0));
    expect((await ledger.pass({ node: 'node-c', company: null }, { ownBytes: GB }, stopAll)).book.reservedBytes).toBe(3 * GB);
  });

  it('keeps a node that learns its company under the company, and no longer under its own name', async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    await ledger.pass({ node: 'node-a', company: null }, { ownBytes: 4 * GB }, stopAll);
    const known = await ledger.pass(A, { ownBytes: 4 * GB }, stopAll);
    expect(known.book.usedBytes).toBe(4 * GB);
    expect(Object.keys((await ledger.read()).usage)).toEqual(['company:company-a/node:node-a']);
  });

  it('forgets what a node that stopped said once its lease ran out', async () => {
    const dir = folder();
    await new DiskLedger({ dir, now: () => AT }).pass(ofA('node-a'), { ownBytes: 4 * GB }, stopAll);
    const after = await new DiskLedger({ dir, now: later(31) }).pass(ofA('node-b'), { ownBytes: 3 * GB }, stopAll);
    expect(after.book.usedBytes).toBe(3 * GB);
  });

  it('keeps what stopped each weight of a company for its next pass, so a held weight waits for the margin', async () => {
    const dir = folder();
    const first = await new DiskLedger({ dir, now: () => AT }).pass(A, { ownBytes: 21 * GB }, stopAll);
    expect(first.admission.heavy.status).toBe('stopped');
    expect((await new DiskLedger({ dir, now: () => AT }).read()).heldBy).toEqual({ 'company-a': { turn: [], light: [], heavy: ['budget_exhausted'] } });
    const held: string[][] = [];
    await new DiskLedger({ dir, now: () => AT }).pass(A, { ownBytes: 19 * GB }, book => {
      held.push(book.held.heavy);
      return stopAll(book);
    });
    expect(held).toEqual([['budget_exhausted']]);
  });

  it("drops what stopped a company that no node or write of the book is of any more, so the file does not grow", async () => {
    const dir = folder();
    await new DiskLedger({ dir, now: () => AT }).pass(A, { ownBytes: 21 * GB }, stopAll);
    await new DiskLedger({ dir, now: later(31) }).pass(B, { ownBytes: GB }, stopAll);
    expect(Object.keys((await new DiskLedger({ dir, now: later(31) }).read()).heldBy)).toEqual(['company-b']);
  });
});

/* A write that is over holds what it took in the book until a pass of its node measures its folders (#2393, the test bench's
   finding F2): what is on the disk counts once, and no other write is let in on room that is gone in between. */
describe('a finished write until its node measures it', () => {
  const ALLOWED: Admission = { status: 'allowed', reasons: [] };
  const allowAll = () => ({ turn: ALLOWED, light: ALLOWED, heavy: ALLOWED });
  const admit = (book: Book, bytes: number) => byBudget(book.usedBytes)(book, bytes);
  const at = (dir: string, minutes: number) => new DiskLedger({ dir, now: later(minutes) });

  it('lets no write in on the room a finished write took before a pass of its node measured it, and counts it once after (PAR-GAP)', async () => {
    const dir = folder();
    await at(dir, 0).setBudget({ group: 'company-a', limitBytes: 10 * GB });
    await at(dir, 0).pass({ node: 'node-a', company: 'company-a' }, { ownBytes: 6 * GB, measuredFrom: later(0)() }, allowAll);
    const first = await at(dir, 1).allocate(ask('node-a', 3 * GB), admit);
    expect(first.admission.status).toBe('allowed');
    /* The check writes its 3 GB and ends before node-a's next pass. */
    await at(dir, 2).release(first.id!);
    const second = await at(dir, 3).allocate(ask('node-b', 2 * GB), admit);
    expect(second.admission.status, 'the 3 GB written is on the disk, though no pass has measured it yet').toBe('stopped');

    /* A look of node-a that measured nothing new, as a glance from before the write ended, keeps the hold. */
    const glanced = await at(dir, 4).pass({ node: 'node-a', company: 'company-a' }, { ownBytes: 6 * GB, measuredFrom: later(0)() }, allowAll);
    expect(glanced.book).toMatchObject({ usedBytes: 6 * GB, reservedBytes: 3 * GB });
    /* Nor does a pass of another node, which measures none of node-a's folders. */
    const other = await at(dir, 5).pass({ node: 'node-b', company: 'company-a' }, { ownBytes: 0, measuredFrom: later(5)() }, allowAll);
    expect(other.book.reservedBytes).toBe(3 * GB);

    /* node-a's walk, begun after the write ended, finds the 3 GB in its folders: the hold goes. */
    const measured = await at(dir, 7).pass({ node: 'node-a', company: 'company-a' }, { ownBytes: 9 * GB, measuredFrom: later(6)() }, allowAll);
    expect(measured.book).toMatchObject({ usedBytes: 9 * GB, reservedBytes: 0 });
    expect((await at(dir, 7).read()).entries).toEqual([]);
    expect((await at(dir, 8).allocate(ask('node-b', 1 * GB), admit)).admission.status, '9 GB used and 1 GB let in fill the budget, no more').toBe('allowed');
  });

  it('holds what was written where the write knows it, in place of what it was let in for', async () => {
    const dir = folder();
    const first = await at(dir, 0).allocate(ask('node-a', 2 * GB), admit);
    await at(dir, 1).release(first.id!, 5 * GB);
    expect((await at(dir, 1).read()).entries.map(entry => entry.bytes)).toEqual([5 * GB]);
  });

  it('keeps the hold of a node that goes on passing, and lets the hold of a node that stopped go with its lease', async () => {
    const dir = folder();
    const first = await at(dir, 0).allocate(ask('node-a', 2 * GB), admit);
    await at(dir, 1).release(first.id!);
    /* node-a goes on glancing at its disk while others walk: its hold stays past the lease it had when the write ended. */
    await at(dir, 25).pass({ node: 'node-a', company: 'company-a' }, { ownBytes: 0, measuredFrom: later(0)() }, allowAll);
    expect((await at(dir, 40).read()).entries.map(entry => entry.bytes)).toEqual([2 * GB]);
    /* Then it stops: half an hour after its last pass, the book holds none of it. */
    expect((await at(dir, 56).read()).entries).toEqual([]);
  });
});
