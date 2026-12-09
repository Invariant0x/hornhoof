import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { lateTickMs, LEASE_MS, queryTimeoutMs, RENEWAL_MAX_MS, renewalTimeoutMs, TICK_MS } from '../src/modules/keeper/lease.js';
import { LeaseHolder } from '../src/modules/keeper/lease-holder.js';
import { keeperSql, leaseOfMachine, leaseStore } from '../src/modules/keeper/lease-store.js';
import { pgCatalog } from '../src/modules/keeper/sync.js';
import { slowPostgres, type SlowPostgres, type Waiting } from './slow-postgres.js';

/* The lease on a busy disk, as on a leading machine on 29.11 while a dump ran: a renewal's commit waited for the disk longer than the
   2 s a statement of the lease had, the keeper gave it up and started over, and after 10 s the lease was fenced.
   The clock is fake and the fake Postgres answers only when the test lets it, so what comes first is decided here and
   never by how fast the machine runs. */

/* What a renewal may take on a disk that writes quickly, none measured yet, and on one whose fsync p99 is 2 s. */
const FAST = 4_500;
const SLOW_P99 = 2_000;
const SLOW = 7_500;
/* The pause between two ticks of the keeper. */
const A_TICK = 1_000;

/* What each statement of the lease returns here. */
const rowFor = (text: string): Record<string, string> => {
  if (/AS number$/.test(text.trim())) return { number: '7' };
  if (/current_database\(\) AS name/.test(text)) return { name: 'company' };
  if (/AS ended/.test(text)) return { ended: '0' };
  return { '?column?': '1' };
};
const RENEW = /UPDATE net_local\.lease SET kind/;
const ENDING = /AS ended/;
/* The first statement of the keeper's look at the copies. */
const LOOK = /information_schema\.columns/;
const TERM = { number: 7, machine: 'machine-a', split: false };

/* The keeper's lease session: each statement may take what the disk's fsync p99 gives it, as keeper.ts opens it. */
const session = (url: string, p99: number | null) => keeperSql(url, { timeoutMs: () => queryTimeoutMs(p99) });

/* Ends the fake server's sessions before the keeper's own, so a statement it still holds fails and close() does not wait for it. */
function closing(pg: SlowPostgres, ...sessions: { close(): Promise<void> }[]): void {
  onTestFinished(async () => {
    pg.close();
    for (const sql of sessions) await sql.close();
  });
}

/* A promise, and whether it has ended yet. */
function watched<T>(work: Promise<T>): { work: Promise<T>; ended: () => boolean } {
  let ended = false;
  work.then(() => { ended = true; }, () => { ended = true; });
  return { work, ended: () => ended };
}

/* Moves the fake clock on by ms, then gives what that set going one real turn of the event loop. */
async function after(ms: number): Promise<void> {
  await vi.advanceTimersByTimeAsync(ms);
  await new Promise<void>(resolve => setImmediate(resolve));
}

/* What the fake server holds next, or null once the work ended without it: work that went wrong ends the test instead of
   keeping it waiting. */
const heldBefore = (pg: SlowPostgres, work: Promise<unknown>): Promise<Waiting | null> => Promise.race([pg.next(), work.then(() => null, () => null)]);

const renewLines = (lines: string[]): string[] => lines.filter(line => line.startsWith('Could not renew'));

describe('the lease on a disk that commits slowly', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date', 'performance'] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('keeps the lease through a renewal whose commit waits 3 s for the disk, longer than a statement had', async () => {
    const pg = await slowPostgres({ hold: what => RENEW.test(what), row: rowFor });
    const [sql, background] = [session(pg.url, null), session(pg.url, null)];
    closing(pg, sql, background);
    const lines: string[] = [];
    const holder = new LeaseHolder({ lease: leaseStore(sql, { machineId: 'machine-a', backgroundSql: background }), updaterBusy: () => false, log: line => lines.push(line) });
    await holder.tick();
    const taken = holder.standing()!;
    expect(taken.term.number).toBe(7);

    await after(A_TICK);
    const tick = watched(holder.tick());
    const commit = await heldBefore(pg, tick.work);
    expect(commit?.what ?? 'nothing: the work ended first').toMatch(RENEW);
    await after(3_000);
    expect(tick.ended(), 'a commit 3 s long is waited for').toBe(false);
    commit!.go();
    await tick.work;
    expect(renewLines(lines)).toEqual([]);
    expect(holder.standing()!.until).toBe(taken.until + A_TICK);
    expect(pg.statements.filter(text => RENEW.test(text))).toHaveLength(1);
  });

  it('waits for a renewal on a slow disk as long as its lease stands, and gives it up just then', async () => {
    const pg = await slowPostgres({ hold: what => RENEW.test(what), row: rowFor });
    const [sql, background] = [session(pg.url, SLOW_P99), session(pg.url, SLOW_P99)];
    closing(pg, sql, background);
    const lines: string[] = [];
    const holder = new LeaseHolder({
      lease: leaseStore(sql, { machineId: 'machine-a', backgroundSql: background }), updaterBusy: () => false, log: line => lines.push(line), fsyncP99: () => SLOW_P99,
    });
    await holder.tick();
    const taken = holder.standing()!;

    await after(A_TICK);
    const kept = watched(holder.tick());
    const first = await heldBefore(pg, kept.work);
    expect(first?.what ?? 'nothing: the work ended first').toMatch(RENEW);
    await after(SLOW - 500);
    expect(kept.ended(), 'a commit shorter than the renewal\'s time is waited for').toBe(false);
    first!.go();
    await kept.work;
    expect(renewLines(lines)).toEqual([]);
    expect(holder.standing()!.until).toBe(taken.until + A_TICK);

    await after(A_TICK);
    /* What the lease the first renewal gave has left: the second gets no more, though the disk would give it SLOW, since
       a renewal that lands after the lease ran out keeps nothing. */
    const left = holder.standing()!.until - Date.now();
    expect(left).toBeLessThan(SLOW);
    const given = watched(holder.tick());
    const second = await heldBefore(pg, given.work);
    expect(second?.what ?? 'nothing: the work ended first').toMatch(RENEW);
    await after(left - 1);
    expect(given.ended(), 'a renewal is not given up before its time').toBe(false);
    await after(1);
    expect(given.ended(), 'a renewal is given up once its time is up').toBe(true);
    expect(renewLines(lines)).toEqual([expect.stringMatching(/timeout/i)]);
    expect(pg.statements.filter(text => RENEW.test(text))).toHaveLength(2);
  });

  it('gives a renewal that has to connect again one time for the connect and the commit', async () => {
    const until = new Date(Date.now() + LEASE_MS);
    const holding = (what: string): boolean => what === 'connect' || RENEW.test(what);

    const inTime = await slowPostgres({ hold: holding, row: rowFor });
    const inTimeSql = session(inTime.url, null);
    closing(inTime, inTimeSql);
    const kept = watched(leaseStore(inTimeSql, { machineId: 'machine-a' }).renew(TERM, 'normal', until, false, 'alone', FAST));
    const connect = await heldBefore(inTime, kept.work);
    expect(connect?.what ?? 'nothing: the work ended first').toBe('connect');
    await after(2_500);
    expect(kept.ended(), 'a connect longer than a statement had is waited for').toBe(false);
    connect!.go();
    const commit = await heldBefore(inTime, kept.work);
    expect(commit?.what ?? 'nothing: the work ended first').toMatch(RENEW);
    await after(1_500);
    commit!.go();
    await expect(kept.work).resolves.toBe(true);

    const late = await slowPostgres({ hold: holding, row: rowFor });
    const lateSql = session(late.url, null);
    closing(late, lateSql);
    const given = watched(leaseStore(lateSql, { machineId: 'machine-a' }).renew(TERM, 'normal', until, false, 'alone', FAST));
    const lateConnect = await heldBefore(late, given.work);
    expect(lateConnect?.what ?? 'nothing: the work ended first').toBe('connect');
    await after(2_500);
    lateConnect!.go();
    expect((await heldBefore(late, given.work))?.what ?? 'nothing: the work ended first').toMatch(RENEW);
    await after(FAST - 2_500 - 1);
    expect(given.ended(), 'a renewal is not given up before its time').toBe(false);
    await after(1);
    expect(given.ended(), 'the connect and the commit share the renewal\'s time').toBe(true);
    await expect(given.work).rejects.toThrow(/timeout/i);
  });

  it('renews while the look at the copies waits on the same database, each on sessions of its own', async () => {
    const pg = await slowPostgres({ hold: what => LOOK.test(what), row: rowFor });
    /* As keeper.ts opens them: whoever asks for a session of the database gets one of its own. */
    const opened: ReturnType<typeof session>[] = [];
    const own = (url: string): ReturnType<typeof session> => {
      const sql = session(url, null);
      opened.push(sql);
      return sql;
    };
    const lease = leaseOfMachine({ databaseUrl: pg.url, machineId: 'machine-a' }, () => {}, own, own)!;
    const catalog = pgCatalog(own(pg.url), own(pg.url), 'machine-a');
    closing(pg, ...opened);
    const look = watched(catalog.machines());
    expect((await heldBefore(pg, look.work))?.what ?? 'nothing: the work ended first').toMatch(LOOK);
    await expect(lease.renew(TERM, 'normal', new Date(Date.now() + LEASE_MS), false, 'alone', FAST)).resolves.toBe(true);
    expect(look.ended()).toBe(false);
  });

  it('counts the sessions a renewal ends in the renewal\'s time', async () => {
    const until = new Date(Date.now() + LEASE_MS);
    const pg = await slowPostgres({ hold: what => RENEW.test(what) || ENDING.test(what), row: rowFor });
    const sql = session(pg.url, null);
    closing(pg, sql);
    const ending = watched(leaseStore(sql, { machineId: 'machine-a' }).renew(TERM, 'maintenance', until, true, 'alone', FAST));
    const commit = await heldBefore(pg, ending.work);
    expect(commit?.what ?? 'nothing: the work ended first').toMatch(RENEW);
    await after(3_000);
    commit!.go();
    expect((await heldBefore(pg, ending.work))?.what ?? 'nothing: the work ended first').toMatch(ENDING);
    await after(FAST - 3_000 - 1);
    expect(ending.ended(), 'a renewal is not given up before its time').toBe(false);
    await after(1);
    expect(ending.ended(), 'ending the sessions has only what is left of the renewal\'s time').toBe(true);
    await expect(ending.work).rejects.toThrow(/timeout/i);
  });

  it('refuses a renewal whose time runs out while it waits behind another statement, and never sends it', async () => {
    const until = new Date(Date.now() + LEASE_MS);
    const pg = await slowPostgres({ hold: what => /ALTER SYSTEM/.test(what), row: rowFor });
    const sql = session(pg.url, null);
    closing(pg, sql);
    const store = leaseStore(sql, { machineId: 'machine-a' });
    const ahead = watched(store.commitOn());
    expect((await heldBefore(pg, ahead.work))?.what ?? 'nothing: the work ended first').toMatch(/ALTER SYSTEM/);
    const behind = watched(store.renew(TERM, 'normal', until, false, 'alone', 1_000));
    await after(999);
    expect(behind.ended(), 'a renewal is not refused before its time').toBe(false);
    await after(1);
    expect(behind.ended(), 'a renewal is refused once its time is up, though the statement ahead of it still runs').toBe(true);
    expect(ahead.ended()).toBe(false);
    await expect(behind.work).rejects.toThrow(/the time this statement was given ran out/);
    expect(pg.statements.filter(text => RENEW.test(text))).toEqual([]);
  });

  it('waits for a renewal until its lease ends and sends no other meanwhile, and with another machine that could lead the lease then ends at its time, fenced once', async () => {
    const pg = await slowPostgres({ hold: what => RENEW.test(what), row: rowFor });
    const [sql, background] = [session(pg.url, null), session(pg.url, null)];
    closing(pg, sql, background);
    const lines: string[] = [];
    const holder = new LeaseHolder({ lease: leaseStore(sql, { machineId: 'machine-a', backgroundSql: background }), updaterBusy: () => false, log: line => lines.push(line) });
    await holder.tick();
    const taken = holder.standing()!;
    const fences = (): number => pg.statements.filter(text => /SET until = '-infinity'/.test(text)).length;
    const fencedAtTake = fences();

    await after(A_TICK);
    const tick = watched(holder.tick());
    expect((await heldBefore(pg, tick.work))?.what ?? 'nothing: the work ended first').toMatch(RENEW);
    await after(taken.until - Date.now() - 1);
    expect(tick.ended(), 'a renewal is waited for while its lease stands, longer than the disk would give it').toBe(false);
    expect(holder.standing()?.term.number).toBe(7);
    await after(1);
    expect(tick.ended(), 'a renewal is given up once its lease ends').toBe(true);
    expect(holder.standing(), 'a renewal whose outcome is unknown renews nothing').toBeNull();
    expect(renewLines(lines)).toEqual([expect.stringMatching(/timeout/i)]);
    expect(pg.statements.filter(text => RENEW.test(text)), 'no other UPDATE goes while the first waits').toHaveLength(1);

    await after(A_TICK);
    await holder.tick();
    expect(fences(), 'the lease is fenced once, at the tick after it ended').toBe(fencedAtTake + 1);
    expect(lines).toContain('The lease ended (no renewal for 10 s): the sessions of the app and the agents were ended, and Hornhoof only reads here until it takes a new term.');
  });

  it('keeps the term of a database that stands still for longer than a lease while no other machine can lead, and renews it once the database answers', async () => {
    const still = { now: true };
    const pg = await slowPostgres({ hold: what => still.now && RENEW.test(what), row: rowFor });
    const [sql, background] = [session(pg.url, null), session(pg.url, null)];
    closing(pg, sql, background);
    const lines: string[] = [];
    const holder = new LeaseHolder({
      lease: leaseStore(sql, { machineId: 'machine-a', backgroundSql: background }), updaterBusy: () => false, log: line => lines.push(line),
      noRival: () => 'no other machine could lead',
    });
    await holder.tick();
    const taken = holder.standing()!;
    const fences = (): number => pg.statements.filter(text => /SET until = '-infinity'/.test(text)).length;
    const fencedAtTake = fences();
    /* The first renewal goes while the lease stands: it is waited for until the lease ends, and no other goes meanwhile. */
    await after(A_TICK);
    const first = watched(holder.tick());
    expect((await heldBefore(pg, first.work))?.what ?? 'nothing: the work ended first').toMatch(RENEW);
    await after(taken.until - Date.now() - 1);
    expect(first.ended(), 'a renewal is waited for while its lease stands').toBe(false);
    await after(1);
    expect(first.ended(), 'a renewal is given up once its lease ends').toBe(true);
    await first.work;
    expect(pg.statements.filter(text => RENEW.test(text))).toHaveLength(1);
    expect(holder.standing()?.term.number, 'the lease is kept past its time').toBe(7);
    /* Two more leases in which the database answers no renewal, each kept one given up by the keeper's own time for the disk. */
    const from = Date.now();
    while (Date.now() - from < 2 * LEASE_MS) {
      await after(A_TICK);
      const tick = watched(holder.tick());
      expect((await heldBefore(pg, tick.work))?.what ?? 'nothing: the work ended first').toMatch(RENEW);
      await after(FAST);
      expect(tick.ended(), 'a renewal of a lease kept past its time is given up after the disk\'s time').toBe(true);
      await tick.work;
      expect([Date.now() - from, holder.standing()?.term.number]).toEqual([Date.now() - from, 7]);
    }
    expect(fences()).toBe(fencedAtTake);
    expect(lines.filter(line => line.startsWith('The lease'))).toEqual([expect.stringMatching(/^The lease is kept past its time, since .*timeout.*no other machine could lead/)]);

    still.now = false;
    await after(A_TICK);
    const sent = Date.now();
    await holder.tick();
    expect(holder.standing()).toMatchObject({ term: { number: 7 }, until: sent + LEASE_MS });
    expect(pg.statements.filter(text => RENEW.test(text)).at(-1)).toMatch(/until > '-infinity'/);
    await after(A_TICK);
    await holder.tick();
    expect(pg.statements.filter(text => RENEW.test(text)).at(-1)).toMatch(/until > clock_timestamp\(\)/);
  });

  it('lets a statement of the lease wait as long as the next tick can still come in time, and no less than before', () => {
    for (const p99 of [null, 0, 10, 500, 1000, 1500, 2500, 5000, 60_000]) {
      const ms = renewalTimeoutMs(p99);
      expect(ms + TICK_MS, String(p99)).toBeLessThan(lateTickMs(p99));
      expect(ms, String(p99)).toBeGreaterThanOrEqual(queryTimeoutMs(p99));
      expect(ms, String(p99)).toBeLessThanOrEqual(RENEWAL_MAX_MS);
    }
    expect([TICK_MS, renewalTimeoutMs(null), renewalTimeoutMs(SLOW_P99), renewalTimeoutMs(60_000)]).toEqual([A_TICK, FAST, SLOW, RENEWAL_MAX_MS]);
  });
});
