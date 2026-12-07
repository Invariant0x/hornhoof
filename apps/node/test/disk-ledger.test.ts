import { existsSync, mkdtempSync, readdirSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Admission } from '@hornhoof/protocol';
import { afterEach, describe, expect, it } from 'vitest';
import { DISK_LEDGER_FILE, DiskLedger, type Book, type PassBook, type Write } from '../src/disk/ledger.js';

const GB = 1_000_000_000;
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
const ask = (installation: string, bytes: number) => ({ installation, companyId: 'company-a', kind: 'workingCopies', bytes, weight: 'heavy' as const });

describe("a machine's book of disk allocations (#2374)", () => {
  it('starts with the 20 GB budget and the reserve worked out from the host, and nothing let in', async () => {
    const ledger = new DiskLedger({ dir: folder(), now: () => AT });
    expect(await ledger.read()).toEqual({ limitBytes: 20 * GB, hostReserveBytes: null, entries: [], held: { turn: [], light: [], heavy: [] }, usage: {}, pass: null, passes: {}, ended: [] });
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
    const ALLOWED: Admission = { status: 'allowed', reasons: [] };
    await ledger.pass('node-a', { ownBytes: 21 * GB }, book => ({ turn: ALLOWED, light: ALLOWED, heavy: byBudget(book.usedBytes)({ ...book, held: book.held.heavy }, 0) }));
    const seen: string[][] = [];
    await ledger.allocate(ask('install-a', GB), (book, bytes) => {
      seen.push(book.held);
      return byBudget(0)(book, bytes);
    });
    expect(seen, 'a write asks with what the last pass held').toEqual([['budget_exhausted']]);
    expect((await ledger.read()).held.heavy).toEqual(['budget_exhausted']);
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

  it('takes a budget of 10 or 20 GB only, and keeps it for every installation', async () => {
    const dir = folder();
    await new DiskLedger({ dir, now: () => AT }).setBudget({ limitBytes: 10 * GB, hostReserveBytes: 30 * GB });
    expect(await new DiskLedger({ dir, now: () => AT }).read()).toMatchObject({ limitBytes: 10 * GB, hostReserveBytes: 30 * GB });
    await expect(new DiskLedger({ dir, now: () => AT }).setBudget({ limitBytes: 15 * GB })).rejects.toThrow('10 or 20 GB');
  });

  it('changes only what the owner names, and puts the default back for a null', async () => {
    const dir = folder();
    const ledger = new DiskLedger({ dir, now: () => AT });
    await ledger.setBudget({ limitBytes: 10 * GB, hostReserveBytes: 30 * GB });
    await ledger.setBudget({ limitBytes: 20 * GB });
    expect(await ledger.read(), 'a budget alone keeps the reserve').toMatchObject({ limitBytes: 20 * GB, hostReserveBytes: 30 * GB });
    await ledger.setBudget({ limitBytes: 10 * GB });
    await ledger.setBudget({ hostReserveBytes: 40 * GB });
    expect(await ledger.read(), 'a reserve alone keeps the budget').toMatchObject({ limitBytes: 10 * GB, hostReserveBytes: 40 * GB });
    await ledger.setBudget({ hostReserveBytes: null });
    expect(await ledger.read()).toMatchObject({ limitBytes: 10 * GB, hostReserveBytes: null });
    await ledger.setBudget({ limitBytes: null });
    expect(await ledger.read()).toMatchObject({ limitBytes: 20 * GB, hostReserveBytes: null });
  });
});

describe("a pass of a node's disk care through the book (#2374)", () => {
  const stopAll = (book: PassBook) => {
    const over = book.usedBytes + book.reservedBytes > book.limitBytes;
    const heavy: Admission = over ? byBudget(book.usedBytes)({ ...book, held: book.held.heavy }, 0) : { status: 'allowed', reasons: [] };
    return { turn: { status: 'allowed', reasons: [] } as Admission, light: { status: 'allowed', reasons: [] } as Admission, heavy };
  };

  it('adds up what every node of every installation on the machine takes, the Docker part once, and what is let in', async () => {
    const dir = folder();
    const seen: number[] = [];
    const decide = (book: Parameters<typeof stopAll>[0]) => {
      seen.push(book.usedBytes);
      return stopAll(book);
    };
    await new DiskLedger({ dir, now: () => AT }).pass('node-a', { ownBytes: 4 * GB, dockerBytes: 6 * GB }, decide);
    await new DiskLedger({ dir, now: () => AT }).pass('node-b', { ownBytes: 3 * GB, dockerBytes: 6 * GB }, decide);
    await new DiskLedger({ dir, now: () => AT }).allocate(ask('install-b', 2 * GB), byBudget(13 * GB));
    const last = await new DiskLedger({ dir, now: () => AT }).pass('node-a', { ownBytes: 5 * GB, dockerBytes: 7 * GB }, decide);
    expect(seen).toEqual([10 * GB, 13 * GB, 15 * GB]);
    expect(last.book).toMatchObject({ limitBytes: 20 * GB, usedBytes: 15 * GB, reservedBytes: 2 * GB });
  });

  it('forgets what a node that stopped said once its lease ran out', async () => {
    const dir = folder();
    await new DiskLedger({ dir, now: () => AT }).pass('node-a', { ownBytes: 4 * GB }, stopAll);
    const after = await new DiskLedger({ dir, now: later(31) }).pass('node-b', { ownBytes: 3 * GB }, stopAll);
    expect(after.book.usedBytes).toBe(3 * GB);
  });

  it('keeps what stopped each weight for the next pass, so a held weight waits for the margin', async () => {
    const dir = folder();
    const first = await new DiskLedger({ dir, now: () => AT }).pass('node-a', { ownBytes: 21 * GB }, stopAll);
    expect(first.admission.heavy.status).toBe('stopped');
    expect((await new DiskLedger({ dir, now: () => AT }).read()).held).toEqual({ turn: [], light: [], heavy: ['budget_exhausted'] });
    const held: string[][] = [];
    await new DiskLedger({ dir, now: () => AT }).pass('node-a', { ownBytes: 19 * GB }, book => {
      held.push(book.held.heavy);
      return stopAll(book);
    });
    expect(held).toEqual([['budget_exhausted']]);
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
    await at(dir, 0).setBudget({ limitBytes: 10 * GB });
    await at(dir, 0).pass('node-a', { ownBytes: 6 * GB, measuredFrom: later(0)() }, allowAll);
    const first = await at(dir, 1).allocate(ask('node-a', 3 * GB), admit);
    expect(first.admission.status).toBe('allowed');
    /* The check writes its 3 GB and ends before node-a's next pass. */
    await at(dir, 2).release(first.id!);
    const second = await at(dir, 3).allocate(ask('node-b', 2 * GB), admit);
    expect(second.admission.status, 'the 3 GB written is on the disk, though no pass has measured it yet').toBe('stopped');

    /* A look of node-a that measured nothing new, as a glance from before the write ended, keeps the hold. */
    const glanced = await at(dir, 4).pass('node-a', { ownBytes: 6 * GB, measuredFrom: later(0)() }, allowAll);
    expect(glanced.book).toMatchObject({ usedBytes: 6 * GB, reservedBytes: 3 * GB });
    /* Nor does a pass of another node, which measures none of node-a's folders. */
    const other = await at(dir, 5).pass('node-b', { ownBytes: 0, measuredFrom: later(5)() }, allowAll);
    expect(other.book.reservedBytes).toBe(3 * GB);

    /* node-a's walk, begun after the write ended, finds the 3 GB in its folders: the hold goes. */
    const measured = await at(dir, 7).pass('node-a', { ownBytes: 9 * GB, measuredFrom: later(6)() }, allowAll);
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
    await at(dir, 25).pass('node-a', { ownBytes: 0, measuredFrom: later(0)() }, allowAll);
    expect((await at(dir, 40).read()).entries.map(entry => entry.bytes)).toEqual([2 * GB]);
    /* Then it stops: half an hour after its last pass, the book holds none of it. */
    expect((await at(dir, 56).read()).entries).toEqual([]);
  });
});

describe("the writes a measure of a disk may not see yet (#2429)", () => {
  const ALLOWED: Admission = { status: 'allowed', reasons: [] };
  const allowAll = () => ({ turn: ALLOWED, light: ALLOWED, heavy: ALLOWED });
  const at = (dir: string, minutes: number) => new DiskLedger({ dir, now: later(minutes) });
  /* The writes a request is asked with, as the book hands them to admission. */
  const writesAt = async (dir: string, minutes: number) => {
    let seen: Write[] | undefined;
    await at(dir, minutes).allocate(ask('node-b', 0), (_book, _bytes, writes) => {
      seen = writes;
      return { status: 'stopped', reasons: [] };
    });
    return seen!;
  };

  it("names every write of every installation, going or ended, and one its node measured until no measure from before it counts", async () => {
    const dir = folder();
    const going = await at(dir, 0).allocate(ask('node-a', 2 * GB), () => ALLOWED);
    const ended = await at(dir, 0).allocate(ask('node-c', 3 * GB), () => ALLOWED);
    await at(dir, 1).release(ended.id!);
    expect(going.id).not.toBeNull();
    expect(await writesAt(dir, 2)).toEqual([{ bytes: 2 * GB, doneAt: null }, { bytes: 3 * GB, doneAt: later(1)().toISOString() }]);

    /* node-c measures its folders: the budget counts its 3 GB in its share, no more as let in, and a measure of a disk taken
       before the write ended still does not see them. */
    const measured = await at(dir, 3).pass('node-c', { ownBytes: 3 * GB, measuredFrom: later(2)() }, allowAll);
    expect(measured.book).toMatchObject({ usedBytes: 3 * GB, reservedBytes: 2 * GB });
    expect((await at(dir, 3).read()).entries.map(entry => entry.installation)).toEqual(['node-a']);
    expect(await writesAt(dir, 4)).toEqual([{ bytes: 2 * GB, doneAt: null }, { bytes: 3 * GB, doneAt: later(1)().toISOString() }]);

    /* A measure counts for 15 minutes: one from before the write ended counts no more by then, and the write leaves. */
    expect(await writesAt(dir, 15.9)).toContainEqual({ bytes: 3 * GB, doneAt: later(1)().toISOString() });
    expect(await writesAt(dir, 16.1)).toEqual([{ bytes: 2 * GB, doneAt: null }]);
  });
});

