import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { LeaseKind, LeaseSync, Term } from '../src/db/net.js';
import { LEASE_MS, TICK_MS } from '../src/modules/keeper/lease.js';
import { LeaseHolder } from '../src/modules/keeper/lease-holder.js';
import type { LeaseStore } from '../src/modules/keeper/lease-store.js';

/* The lease on a database whose disk may stand still, as on a leading machine on 06.12 with its NVMe hot and the IO
   pressure high (#2196): a commit waited for the disk, the keeper gave its renewal up and started over, and the lease
   ended. The database here is a model of what Postgres does with the lease row, on a clock only the test moves:
   - a statement takes the row once the one sent before it committed, and checks its condition then;
   - it commits when the disk lets it, never before the one before it;
   - its answer comes at the commit, unless the test says the answer is lost, and a client that gave up before hears
     nothing: the commit lands all the same, so the outcome is unknown to the keeper, never to the database. */

const QUICK_MS = 50;
/* What one of the keeper's other statements may take, on a disk that writes quickly. */
const STATEMENT_MS = 2_000;
const STEP_MS = 100;

/* How the disk treats a statement sent ms after the test began: when it commits, counted from its send, and whether its
   answer is lost on the way back. */
type Disk = (ms: number) => { commitMs: number; lost?: boolean };
const quick: Disk = () => ({ commitMs: QUICK_MS });

type Sent = { what: 'take' | 'renew' | 'fence'; ms: number };

function database(disk: Disk, began: number) {
  const row = { term: 0, until: Number.NEGATIVE_INFINITY };
  const sent: Sent[] = [];
  let lastCommit = Number.NEGATIVE_INFINITY;
  const statement = <T>(what: Sent['what'], timeoutMs: number, check: (at: number) => boolean, apply: () => T, refused: () => T): Promise<T> => {
    const at = Date.now();
    sent.push({ what, ms: at - began });
    const { commitMs, lost } = disk(at - began);
    const lockAt = Math.max(at, lastCommit);
    const commitAt = Math.max(at + commitMs, lastCommit + QUICK_MS);
    lastCommit = commitAt;
    let holds = false;
    setTimeout(() => void (holds = check(lockAt)), lockAt - at);
    return new Promise<T>((resolve, reject) => {
      const giveUp = setTimeout(() => reject(new Error('Query read timeout')), timeoutMs);
      setTimeout(() => {
        const answer = holds ? apply() : refused();
        clearTimeout(giveUp);
        if (lost) reject(new Error('Connection terminated unexpectedly'));
        else resolve(answer);
      }, commitAt - at);
    });
  };
  const store: LeaseStore = {
    take: (_kind: LeaseKind, until: Date, _sync?: LeaseSync, term?: Term) =>
      statement('take', STATEMENT_MS, () => true, () => {
        row.term = term?.number ?? row.term + 1;
        row.until = until.getTime();
        return { number: row.term, machine: 'machine-a', split: false };
      }, () => ({ number: row.term, machine: 'machine-a', split: false })),
    renew: (term, _kind, until, _endSessions, _sync, timeoutMs, kept) =>
      statement('renew', timeoutMs ?? STATEMENT_MS, at => row.term === term.number && (kept ? row.until > Number.NEGATIVE_INFINITY : row.until > at), () => {
        row.until = until.getTime();
        return true;
      }, () => false),
    fence: () => statement('fence', STATEMENT_MS, () => true, () => void (row.until = Number.NEGATIVE_INFINITY), () => undefined),
    endSessions: async () => 0,
    problems: async () => [],
    commitSetting: async () => ({ setting: 'on', source: 'default' }),
    commitOn: async () => {},
    prune: async () => 0,
    othersHoldData: async () => false,
    close: async () => {},
  };
  return { row, sent, store };
}

/* A keeper on that database, ticking each second as keeper.ts ticks it: a tick that still runs is not started again. At
   every step of the clock it is held to what one leader means. The database never counts the lease shorter than its
   holder does, so another machine, which goes by the database, can never lead while this one does; and where another
   could, this one leads only while the database's lease stands. */
async function keeperOn(disk: Disk, { rival = true } = {}) {
  const began = Date.now();
  const db = database(disk, began);
  const lines: string[] = [];
  const holder = new LeaseHolder({ lease: db.store, updaterBusy: () => false, log: line => lines.push(line), ...(rival ? {} : { noRival: () => 'no other machine could lead' }) });
  /* The first tick takes the lease as the keeper's start does, on the clock that runs only when the test moves it. */
  let started = false;
  const first = holder.tick().finally(() => void (started = true));
  for (let step = 0; !started; step++) {
    if (step === LEASE_MS / STEP_MS) throw new Error('the first tick still runs a lease on');
    await vi.advanceTimersByTimeAsync(STEP_MS);
  }
  await first;
  await holder.look();
  let busy = false;
  const timer = setInterval(() => {
    if (busy) return;
    busy = true;
    void holder.tick().finally(() => { busy = false; });
  }, TICK_MS);
  /* What the holder said at each step: whether it led, and under which term. */
  const seen: { ms: number; mode: string; term: number | null }[] = [];
  const oneLeader = (): void => {
    const standing = holder.standing();
    const now = Date.now();
    if (standing) expect(db.row.until, `at ${now - began} ms the database ends the lease before its holder does`).toBeGreaterThanOrEqual(standing.until);
    /* Without a rival a lease is kept past its time on purpose (#2335): nothing commits under it until a renewal does. */
    if (rival && holder.mode() === 'lead') expect(now, `at ${now - began} ms the holder leads on a lease the database ended`).toBeLessThan(db.row.until);
    seen.push({ ms: now - began, mode: holder.mode(), term: holder.term()?.number ?? null });
  };
  return {
    db, lines, holder, seen,
    /* Runs the clock on to ms after the test began, a step at a time, holding the holder to one leader at each. */
    async until(ms: number): Promise<void> {
      while (Date.now() - began < ms) {
        await vi.advanceTimersByTimeAsync(STEP_MS);
        oneLeader();
      }
    },
    stop: () => clearInterval(timer),
    renewals: (from: number, to: number) => db.sent.filter(s => s.what === 'renew' && s.ms >= from && s.ms < to).length,
    failed: () => lines.filter(line => line.startsWith('Could not renew')),
  };
}

const stillFrom = (from: number, to: number): Disk => ms => (ms >= from && ms < to ? { commitMs: to - ms } : { commitMs: QUICK_MS });

describe('the lease on a database that answers slowly', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
    vi.setSystemTime(new Date('2026-12-06T16:52:00Z'));
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('keeps the lead through a renewal whose commit waits 8.5 s, shorter than the lease, and sends no other UPDATE while it waits', async () => {
    /* The renewal sent just after 1 s commits 8.5 s later; every other commit is quick. */
    const k = await keeperOn(ms => (ms >= 1_000 && ms < 1_200 ? { commitMs: 8_500 } : { commitMs: QUICK_MS }));
    await k.until(20_000);
    k.stop();
    expect(k.seen.filter(s => s.mode !== 'lead'), 'the lead is never lost').toEqual([]);
    expect(k.renewals(1_000, 9_500), 'one renewal waits for the disk, and no other goes behind it').toBe(1);
    expect(k.failed()).toEqual([]);
    expect(k.db.sent.filter(s => s.what === 'fence')).toEqual([]);
    expect(new Set(k.seen.map(s => s.term))).toEqual(new Set([1]));
  });

  it('ends the lead cleanly at the lease\'s end when the database answers nothing for longer, with one fence and the next term after', async () => {
    /* The disk stands still from 1 s to 16 s: the renewal sent just after 1 s commits only then, long after the lease ran out. */
    const k = await keeperOn(stillFrom(1_000, 16_000));
    await k.until(30_000);
    k.stop();
    const before = k.seen.filter(s => s.ms < LEASE_MS);
    expect(before.every(s => s.mode === 'lead' && s.term === 1), 'the lead stands to the end of the lease').toBe(true);
    expect(k.renewals(1_000, LEASE_MS), 'the one renewal is waited for until the lease ends, and no other is sent').toBe(1);
    const lapsed = k.seen.find(s => s.ms >= LEASE_MS)!;
    expect(lapsed).toEqual({ ms: LEASE_MS, mode: 'read', term: null });
    expect(k.seen.filter(s => s.ms >= LEASE_MS && s.term === 1), 'the late commit never brings the old term back').toEqual([]);
    expect(k.db.sent.filter(s => s.what === 'fence'), 'the lease is fenced once').toHaveLength(1);
    expect(k.lines).toContain('The lease ended (no renewal for 10 s): the sessions of the app and the agents were ended, and Hornhoof only reads here until it takes a new term.');
    const next = k.seen.at(-1)!;
    expect(next.mode).toBe('lead');
    expect(next.term).toBeGreaterThan(1);
  });

  it('does not count a renewal whose answer was lost, though the database committed it', async () => {
    /* The renewal sent just after 1 s commits at once, but its answer never comes back. */
    const k = await keeperOn(ms => (ms >= 1_000 && ms < 1_200 ? { commitMs: QUICK_MS, lost: true } : { commitMs: QUICK_MS }));
    const taken = k.holder.standing()!.until;
    await k.until(1_300);
    const lost = k.db.sent.find(s => s.what === 'renew')!;
    expect(k.db.row.until, 'the database holds the renewal').toBe(taken + lost.ms);
    expect(k.holder.standing()!.until, 'its holder does not count it').toBe(taken);
    expect(k.failed()).toEqual([expect.stringMatching(/Connection terminated unexpectedly/)]);
    await k.until(5_000);
    k.stop();
    expect(k.seen.filter(s => s.mode !== 'lead')).toEqual([]);
    expect(k.holder.standing()!.until).toBe(k.db.row.until);
  });

  it('never lets the database end the lease before its holder does, nor its holder lead on a lease the database ended, whatever the disk does', async () => {
    /* A disk whose commits take from 50 ms to 12 s, a few answers lost on the way back, in an order fixed by the seed. */
    let seed = 2196;
    const next = (): number => (seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648) / 2_147_483_648;
    const waits = [QUICK_MS, QUICK_MS, QUICK_MS, 300, 1_500, 4_000, 6_000, 8_500, 9_500, 12_000];
    const k = await keeperOn(() => ({ commitMs: waits[Math.floor(next() * waits.length)]!, lost: next() < 0.1 }));
    await k.until(300_000);
    k.stop();
    /* The clock ran on while the database was slow, so this held through leads lost and taken again. */
    expect(new Set(k.seen.map(s => s.mode))).toEqual(new Set(['lead', 'read']));
    expect(Math.max(...k.seen.map(s => s.term ?? 0))).toBeGreaterThan(1);
  });

  it('keeps the term without a rival through a database that stands still longer than a lease, after waiting for its renewal until the lease ends', async () => {
    const k = await keeperOn(stillFrom(1_000, 25_000), { rival: false });
    await k.until(9_900);
    expect(k.failed(), 'the renewal is waited for until the lease ends').toEqual([]);
    await k.until(30_000);
    k.stop();
    expect(k.seen.filter(s => s.term !== 1), 'the term stands throughout, kept past its time').toEqual([]);
    expect(k.db.sent.filter(s => s.what === 'fence')).toEqual([]);
    expect(k.renewals(1_000, LEASE_MS)).toBe(1);
  });
});
