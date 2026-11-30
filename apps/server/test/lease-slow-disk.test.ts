import { describe, expect, it, onTestFinished } from 'vitest';
import { lateTickMs, LEASE_MS, queryTimeoutMs, RENEWAL_MAX_MS, renewalTimeoutMs, TICK_MS } from '../src/modules/keeper/lease.js';
import { LeaseHolder } from '../src/modules/keeper/lease-holder.js';
import { leaseSql, leaseStore } from '../src/modules/keeper/lease-store.js';
import { slowPostgres } from './slow-postgres.js';

/* The lease on a busy disk, as on a-host on 29.11 while a dump ran: a renewal's commit waited for the disk longer than the
   2 s a statement of the lease had, the keeper gave it up and started over, and after 10 s the lease was fenced. */

/* What each statement of the lease returns here. */
const rowFor = (text: string): Record<string, string> => {
  if (/AS number$/.test(text.trim())) return { number: '7' };
  if (/current_database\(\) AS name/.test(text)) return { name: 'company' };
  if (/AS ended/.test(text)) return { ended: '0' };
  return { '?column?': '1' };
};
const RENEW = /UPDATE net_local\.lease SET kind/;
const pause = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

describe('the lease on a disk that commits slowly', () => {
  it('keeps the lease through a renewal whose commit waits 3 s for the disk', async () => {
    const pg = await slowPostgres({ answer: text => ({ ms: RENEW.test(text) ? 3000 : 0, row: rowFor(text) }) });
    const [sql, background] = [leaseSql(pg.url, () => null), leaseSql(pg.url, () => null)];
    onTestFinished(async () => {
      await sql.close();
      await background.close();
    });
    const lines: string[] = [];
    const holder = new LeaseHolder({ lease: leaseStore(sql, { machineId: 'machine-a', backgroundSql: background }), updaterBusy: () => false, log: line => lines.push(line) });
    await holder.tick();
    const taken = holder.standing()!;
    expect(taken.term.number).toBe(7);
    await pause(TICK_MS);
    const began = Date.now();
    await holder.tick();
    expect(lines.filter(line => line.startsWith('Could not renew'))).toEqual([]);
    expect(Date.now() - began).toBeGreaterThanOrEqual(2900);
    expect(holder.standing()!.until).toBeGreaterThanOrEqual(taken.until + TICK_MS);
    expect(pg.statements.filter(text => RENEW.test(text))).toHaveLength(1);
  }, 20_000);

  it('gives a renewal that has to connect again one deadline for the connect and the commit, so the tick after it is never late', async () => {
    const term = { number: 7, machine: 'machine-a', split: false };
    const until = new Date(Date.now() + LEASE_MS);
    const within = renewalTimeoutMs(null);
    const late = await slowPostgres({ connectMs: 2500, answer: () => ({ ms: 2500, row: { '?column?': '1' } }) });
    const lateSql = leaseSql(late.url, () => null);
    onTestFinished(() => lateSql.close());
    const began = Date.now();
    await expect(leaseStore(lateSql, { machineId: 'machine-a' }).renew(term, 'normal', until, false, 'alone', within)).rejects.toThrow(/timeout/i);
    expect(Date.now() - began).toBeLessThan(within + 300);

    const inTime = await slowPostgres({ connectMs: 2500, answer: () => ({ ms: 1500, row: { '?column?': '1' } }) });
    const inTimeSql = leaseSql(inTime.url, () => null);
    onTestFinished(() => inTimeSql.close());
    expect(await leaseStore(inTimeSql, { machineId: 'machine-a' }).renew(term, 'normal', until, false, 'alone', within)).toBe(true);
  }, 20_000);

  it('counts the sessions a renewal ends, and a statement it waits behind, in the renewal\'s time', async () => {
    const term = { number: 7, machine: 'machine-a', split: false };
    const until = new Date(Date.now() + LEASE_MS);
    const within = renewalTimeoutMs(null);
    const slow = await slowPostgres({ answer: text => ({ ms: /current_database\(\) AS name/.test(text) ? 0 : 3000, row: rowFor(text) }) });
    const sql = leaseSql(slow.url, () => null);
    onTestFinished(() => sql.close());
    const store = leaseStore(sql, { machineId: 'machine-a' });
    const ending = Date.now();
    await expect(store.renew(term, 'maintenance', until, true, 'alone', within)).rejects.toThrow(/timeout/i);
    expect(Date.now() - ending).toBeLessThan(within + 300);

    const ahead = store.commitOn().catch(() => undefined);
    const behind = Date.now();
    await expect(store.renew(term, 'normal', until, false, 'alone', 1000)).rejects.toThrow(/timeout/i);
    expect(Date.now() - behind).toBeLessThan(1300);
    await ahead;
    expect(slow.statements.filter(text => RENEW.test(text))).toHaveLength(1);
  }, 30_000);

  it('lets a statement of the lease wait as long as the next tick can still come in time, and no less than before', () => {
    for (const p99 of [null, 0, 10, 500, 1000, 1500, 2500, 5000, 60_000]) {
      const ms = renewalTimeoutMs(p99);
      expect(ms + TICK_MS, String(p99)).toBeLessThan(lateTickMs(p99));
      expect(ms, String(p99)).toBeGreaterThanOrEqual(queryTimeoutMs(p99));
      expect(ms, String(p99)).toBeLessThanOrEqual(RENEWAL_MAX_MS);
    }
    expect([renewalTimeoutMs(null), renewalTimeoutMs(2000), renewalTimeoutMs(60_000)]).toEqual([4500, 7500, RENEWAL_MAX_MS]);
  });
});
