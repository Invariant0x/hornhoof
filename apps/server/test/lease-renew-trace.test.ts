import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import type { Heard } from '../src/modules/keeper/beats.js';
import { LeaseHolder } from '../src/modules/keeper/lease-holder.js';
import type { Clocks } from '../src/modules/keeper/lease.js';
import { keeperSql, leaseStore } from '../src/modules/keeper/lease-store.js';
import { LeaseProofs } from '../src/modules/keeper/proofs.js';

type Statement = { text: string; query_timeout: number };
const driver = vi.hoisted(() => ({
  connect: vi.fn<() => Promise<void>>(),
  query: vi.fn<(statement: Statement) => Promise<{ rows: object[] }>>(),
}));

vi.mock('pg', () => ({
  default: {
    Client: class {
      readonly processID = 7001;
      on(): void {}
      connect(): Promise<void> { return driver.connect(); }
      async end(): Promise<void> {}
      query(statement: Statement): Promise<{ rows: object[] }> {
        return driver.query(statement);
      }
    },
  },
}));

const machine = 'fixture-keeper';
const term = { number: 7, machine, split: false };
const update = 'UPDATE net_local.lease SET kind';
const fence = "UPDATE net_local.lease SET until = '-infinity'";
const prefix = 'lease.trace ';

type Event = {
  event: string;
  keeper_run_id: string;
  term: typeof term;
  attempt_id: number;
};

function after<T>(ms: number, value: T): Promise<T> {
  return new Promise(resolve => setTimeout(() => resolve(value), ms));
}

const clocks = (): Clocks => ({ wall: Date.now(), mono: performance.now() });

/* Moves the fake clock on by ms and gives what the work came to by then. Nothing moves the clock after, so work still
   running then fails the test here with what it waited for, instead of keeping the run waiting. */
async function settledAfter<T>(work: Promise<T>, ms: number): Promise<T> {
  let settled = false;
  work.then(() => { settled = true; }, () => { settled = true; });
  await vi.advanceTimersByTimeAsync(ms);
  await new Promise<void>(resolve => setImmediate(resolve));
  if (!settled) throw new Error(`the work still runs ${ms} ms on, and the fake clock moves no further`);
  return work;
}

async function stand(renewTraceTerm?: number) {
  const sql = keeperSql('postgres://fixture.invalid/db');
  onTestFinished(() => sql.close());
  const lines: string[] = [];
  const statements: string[] = [];
  const order: string[] = [];
  const state = {
    needed: false, proof: null as Clocks | null, ended: null as string | null, responseMs: 0, queueMs: 50,
    maintenance: false, sessionMs: 0, sessionFailure: false, cancelUpdate: false, enforceDriverTimeout: false,
  };
  driver.connect.mockReset().mockResolvedValue(undefined);
  driver.query.mockImplementation(async ({ text, query_timeout }) => {
    statements.push(text);
    if (text.startsWith(update)) {
      order.push('driver');
      if (state.cancelUpdate) throw Object.assign(new Error('fixture-only cancel'), { code: '57014' });
      if (state.enforceDriverTimeout && state.responseMs > query_timeout) {
        await after(query_timeout, undefined);
        throw new Error('Query read timeout');
      }
      const reply = { rows: [{ one: 1 }] };
      return state.responseMs > 0 ? after(state.responseMs, reply) : reply;
    }
    if (text === 'SELECT 42') return after(state.queueMs, { rows: [] });
    if (text.startsWith('WITH seen')) return { rows: [{ number: 7 }] };
    if (text.startsWith('SELECT current_database()')) return { rows: [{ name: 'fixture' }] };
    if (text.includes('AS ended')) {
      if (state.sessionMs) await after(state.sessionMs, undefined);
      if (state.sessionFailure) throw Object.assign(new Error('fixture-only message'), { code: 'XX000' });
      return { rows: [{ ended: 0 }] };
    }
    if (text.includes('synchronous_commit')) return { rows: [{ setting: 'on', source: 'default' }] };
    return { rows: [] };
  });
  const options = {
    lease: leaseStore(sql, { machineId: machine }),
    updaterBusy: () => state.maintenance,
    now: clocks,
    log: (line: string) => {
      lines.push(line);
      if (line.startsWith(prefix)) order.push('trace');
    },
    renewTraceTerm,
    proofs: {
      needed: () => state.needed,
      proof: (observe?: (source: 'all_holders') => void) => {
        if (state.proof) observe?.('all_holders');
        return state.proof;
      },
      ended: () => state.ended,
      entry: () => null,
      clear: () => undefined,
    },
  };
  const holder = new LeaseHolder(options);
  await holder.tick();
  await holder.look();
  expect(holder.mode()).toBe('lead');
  return {
    sql, holder, lines, statements, order, state,
    async events(): Promise<Event[]> {
      await new Promise<void>(resolve => setImmediate(resolve));
      return lines.filter(line => line.startsWith(prefix)).map(line => JSON.parse(line.slice(prefix.length)) as Event);
    },
    async prove() {
      await vi.advanceTimersByTimeAsync(1000);
      state.needed = true;
      state.proof = { wall: Date.now() - 250, mono: performance.now() - 250 };
    },
  };
}

describe('keeper renewal trace', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date', 'performance', 'setTimeout', 'clearTimeout'] });
  });
  afterEach(() => vi.useRealTimers());

  it('hands the UPDATE to the driver before writing diagnostic output', async () => {
    const s = await stand(7);
    await s.prove();
    await s.holder.tick();
    await new Promise<void>(resolve => setImmediate(resolve));
    expect(s.order).toEqual(['driver', 'trace', 'trace', 'trace']);
  });

  it('keeps the sync-copy priority when it and all holders share the same proof clock', () => {
    const copy = 'fixture-copy';
    const sent = clocks();
    const answer: Heard = {
      sent, at: sent.mono,
      beat: { machine: copy, number: 1, host: 'fixture', stance: { kind: 'follow', term }, reach: null, ready: true, full: false },
    };
    const proofs = new LeaseProofs({
      probe: async () => null, beats: { answer: () => answer, all: () => new Map([[copy, answer]]) },
      self: machine, term: () => term, b: () => copy, others: () => [copy], now: clocks,
    });
    const source = vi.fn();
    expect(proofs.proof(source)).toBe(sent);
    expect(source.mock.calls).toEqual([['sync_copy']]);
  });

  it('keeps the rival reason when its display name begins like a clock diagnostic', async () => {
    const s = await stand(7);
    await s.prove();
    s.state.ended = 'a tick came fixture leads under term 8';
    await s.holder.tick();
    expect(await s.events()).toMatchObject([{ decision: 'fence', reason: 'another_leader' }]);
    expect(s.holder.term()).toBeNull();
    expect(s.statements.filter(q => q.startsWith(update))).toEqual([]);
    expect(s.lines.filter(line => line.startsWith(prefix)).join('\n')).not.toContain('fixture leads');
  });

  it('records a missing proof as a skip with no UPDATE, and still fences the expired lease', async () => {
    const s = await stand(7);
    s.state.needed = true;
    for (let sec = 0; sec < 10; sec++) {
      await vi.advanceTimersByTimeAsync(1000);
      await s.holder.tick();
    }
    expect(s.statements.filter(q => q.startsWith(update))).toEqual([]);
    expect(s.statements.filter(q => q === fence)).toHaveLength(2);
    expect(s.holder.term()).toBeNull();
    const events = await s.events();
    expect(events).toHaveLength(10);
    expect(events[0]).toMatchObject({ event: 'lease.renew_decision', term, decision: 'skip', reason: 'proof_missing' });
    expect(events.at(-1)).toMatchObject({ event: 'lease.renew_decision', term, decision: 'fence', reason: 'lease_expired' });
    expect(events.every(e => e.event === 'lease.renew_decision')).toBe(true);
  });

  it('separates the time in the queue from the UPDATE response and renews under the held term', async () => {
    const s = await stand(7);
    await s.prove();
    s.state.responseMs = 400;
    const queued = s.sql.query('SELECT 42');
    const renewal = s.holder.tick();
    await vi.advanceTimersByTimeAsync(450);
    await Promise.all([queued, renewal]);
    const events = await s.events();
    expect(events).toMatchObject([
      { event: 'lease.renew_decision', term, decision: 'renew', mono_ms: 1000, proof: { source: 'all_holders', age_wall_ms: 250, age_mono_ms: 250, newer: true } },
      { event: 'lease.renew_sql_sent', term, mono_ms: 1050, backend_pid: 7001 },
      { event: 'lease.renew_result', term, mono_ms: 1450, outcome: 'renewed', db_outcome: 'updated', sql_elapsed_ms: 400, rows: 1 },
    ]);
    expect(events.every(e => e.attempt_id === events[0]!.attempt_id && e.keeper_run_id === events[0]!.keeper_run_id)).toBe(true);
    expect(events[0]!.keeper_run_id).toEqual(expect.any(String));
    expect(s.holder.standing()).toEqual({ term, kind: 'normal', until: s.state.proof!.wall + 10000 });
    const traced = s.lines.filter(line => line.startsWith(prefix)).join('\n');
    for (const leak of ['UPDATE', 'net_local', 'fixture.invalid', 'postgres:', new Date(s.state.proof!.wall + 10000).toISOString()]) {
      expect(traced).not.toContain(leak);
    }
  });

  it('keeps the DB outcome unknown at a timeout and correlates a later driver acknowledgement without renewing the holder', async () => {
    const s = await stand(7);
    await s.prove();
    s.state.responseMs = 9500;
    const before = s.holder.standing()!;
    await settledAfter(s.holder.tick(), 9000);
    const events = await s.events();
    const atTimeout = [s.holder.standing(), Date.now()];
    await vi.advanceTimersByTimeAsync(500);
    expect(events).toMatchObject([
      { event: 'lease.renew_decision', decision: 'renew' },
      { event: 'lease.renew_sql_sent', backend_pid: 7001 },
      { event: 'lease.renew_result', stage: 'update', outcome: 'timeout', timeout_source: 'keeper_deadline', sql_outcome: 'unanswered', db_outcome: 'unknown', sql_elapsed_ms: 9000 },
    ]);
    /* The keeper's deadline is the end of the lease it renews: unrenewed, that lease ends with it. */
    expect(atTimeout).toEqual([null, before.until]);
    expect((await s.events()).at(-1)).toMatchObject({
      event: 'lease.renew_result', attempt_id: events[0]!.attempt_id, scope: 'sql', sql_outcome: 'ack', db_outcome: 'updated', rows: 1, sql_elapsed_ms: 9500,
    });
    expect(s.holder.standing()).toBeNull();
  });

  it('keeps the outcome unknown after the driver promise has timed out', async () => {
    const s = await stand(7);
    await s.prove();
    s.state.enforceDriverTimeout = true;
    s.state.responseMs = 9500;
    await settledAfter(s.holder.tick(), 9500);
    const events = await s.events();
    expect(events).toHaveLength(4);
    expect(events[2]).toMatchObject({
      scope: 'attempt', timeout_source: 'keeper_deadline', sql_outcome: 'unanswered', db_outcome: 'unknown',
    });
    expect(events[3]).toMatchObject({
      scope: 'sql', sql_timeout_source: 'driver', sql_outcome: 'error', db_outcome: 'unknown', sql_elapsed_ms: 9000,
    });
    expect(events[3]?.attempt_id).toBe(events[2]?.attempt_id);
    expect(s.holder.standing()).toBeNull();
  });

  it('attributes a PostgreSQL cancellation to UPDATE', async () => {
    const s = await stand(7);
    await s.prove();
    s.state.cancelUpdate = true;
    await s.holder.tick();
    const events = await s.events();
    expect(events.at(-1)).toMatchObject({
      stage: 'update', outcome: 'timeout', timeout_source: 'postgres_cancel', sql_timeout_source: 'postgres_cancel',
      sql_outcome: 'error', sqlstate: '57014', db_outcome: 'unknown',
    });
    expect(JSON.stringify(events)).not.toContain('fixture-only cancel');
  });

  it('correlates the driver result when a pending connection completes after the keeper deadline', async () => {
    const s = await stand(7);
    await s.prove();
    await s.sql.close();
    driver.connect.mockImplementationOnce(() => after(9001, undefined));
    await settledAfter(s.holder.tick(), 9001);
    expect(await s.events()).toMatchObject([
      { event: 'lease.renew_decision', attempt_id: 1 },
      { event: 'lease.renew_result', attempt_id: 1, stage: 'connect', timeout_source: 'keeper_deadline', db_outcome: 'unknown' },
      { event: 'lease.renew_sql_sent', attempt_id: 1, mono_ms: 10001, budget_ms: 1, backend_pid: 7001 },
      { event: 'lease.renew_result', attempt_id: 1, scope: 'sql', sql_outcome: 'ack', db_outcome: 'updated' },
    ]);
    expect(s.holder.standing()).toBeNull();
  });

  it('keeps the UPDATE acknowledgement when ending sessions fails, with only the SQLSTATE in the trace', async () => {
    const s = await stand(7);
    await s.prove();
    s.state.maintenance = true;
    s.state.sessionFailure = true;
    s.state.sessionMs = 123;
    const dispatchedUtc = new Date().toISOString();
    const before = s.holder.standing();
    const renewal = s.holder.tick();
    await vi.advanceTimersByTimeAsync(123);
    await renewal;
    const events = await s.events();
    expect(events.at(-1)).toMatchObject({
      event: 'lease.renew_result', stage: 'end_sessions', outcome: 'error', sql_outcome: 'ack', db_outcome: 'updated',
      rows: 1, error_sqlstate: 'XX000', sql_utc: dispatchedUtc, sql_mono_ms: 1000, mono_ms: 1123, utc: new Date().toISOString(),
    });
    expect(JSON.stringify(events)).not.toContain('fixture-only message');
    expect(s.holder.standing()).toEqual(before);
  });

  it('keeps the acknowledged UPDATE distinct from a deadline in session cleanup', async () => {
    const s = await stand(7);
    await s.prove();
    s.state.maintenance = true;
    s.state.responseMs = 100;
    s.state.sessionMs = 9000;
    await settledAfter(s.holder.tick(), 9100);
    expect((await s.events()).at(-1)).toMatchObject({
      stage: 'end_sessions', outcome: 'timeout', timeout_source: 'keeper_deadline',
      sql_outcome: 'ack', db_outcome: 'updated', sql_elapsed_ms: 100, sql_mono_ms: 1100, mono_ms: 10000,
    });
    expect(s.holder.standing()).toBeNull();
  });

  it('keeps queue timeouts separate from connection errors and sends neither UPDATE', async () => {
    const queued = await stand(7);
    await queued.prove();
    queued.state.queueMs = 9500;
    const ahead = queued.sql.query('SELECT 42');
    await settledAfter(Promise.all([ahead, queued.holder.tick()]), 9500);
    expect(await queued.events()).toMatchObject([
      { event: 'lease.renew_decision', decision: 'renew' },
      { event: 'lease.renew_result', stage: 'queue', outcome: 'timeout', db_outcome: 'unknown' },
    ]);
    expect(queued.statements.filter(q => q.startsWith(update))).toEqual([]);

    const disconnected = await stand(7);
    await disconnected.prove();
    await disconnected.sql.close();
    driver.connect.mockRejectedValueOnce(Object.assign(new Error('fixture connection failed'), { code: '08006' }));
    await disconnected.holder.tick();
    expect(await disconnected.events()).toMatchObject([
      { event: 'lease.renew_decision', decision: 'renew' },
      { event: 'lease.renew_result', stage: 'connect', outcome: 'error', db_outcome: 'unknown', error_sqlstate: '08006' },
    ]);
    expect(disconnected.statements.filter(q => q.startsWith(update))).toEqual([]);
  });

  it('reports a repeated tick as not newer when proof is not required', async () => {
    const s = await stand(7);
    await s.holder.tick();
    expect(await s.events()).toMatchObject([
      { event: 'lease.renew_decision', decision: 'skip', reason: 'proof_not_newer', proof: { source: 'not_required' } },
    ]);
  });

  it.each([undefined, 8])('emits no trace when the configured term is %s', async configured => {
    const s = await stand(configured);
    await s.prove();
    const renewal = s.holder.tick();
    await vi.advanceTimersByTimeAsync(0);
    await renewal;
    expect(await s.events()).toEqual([]);
    expect(s.statements.filter(q => q.startsWith(update))).toHaveLength(1);
  });

  it('validates trace configuration and caps the number of attempts', async () => {
    const { configuredRenewTraceTerm } = await import('../src/modules/keeper/renew-trace.js');
    for (const value of [undefined, '0', '-1', '7.5', 'invalid', '9007199254740992']) {
      expect(configuredRenewTraceTerm(value)).toBeUndefined();
    }
    const s = await stand(configuredRenewTraceTerm('7'));
    for (let tick = 0; tick < 301; tick++) await s.holder.tick();
    const events = await s.events();
    expect(events).toHaveLength(300);
    expect(events.at(-1)).toMatchObject({ attempt_id: 300, term });
  });

  it('caps and correlates runs independently when every recorded attempt has four events', async () => {
    const { RenewalTrace } = await import('../src/modules/keeper/renew-trace.js');
    const lines: string[] = [];
    const log = (line: string): void => { lines.push(line); };
    const trace = new RenewalTrace(7, clocks, log);
    const anotherRun = new RenewalTrace(7, clocks, log);
    const tick = clocks();
    const held = { term, sent: tick, kind: 'normal' } as const;
    for (let i = 0; i < 300; i++) {
      const attempt = trace.begin(held, tick)!;
      attempt.renew(1, false);
      attempt.dispatch(() => undefined, 7001, 1);
      attempt.finish('timeout', new Error('fixture-only driver timeout'));
      attempt.acknowledged(1);
    }
    expect(trace.begin(held, tick)).toBeUndefined();
    anotherRun.begin(held, tick)!.skip('proof_missing');
    await new Promise<void>(resolve => setImmediate(resolve));
    const events = lines.map(line => JSON.parse(line.slice(prefix.length)) as Event);
    expect(events).toHaveLength(1201);
    expect(events[1199]).toMatchObject({ attempt_id: 300, keeper_run_id: events[0]!.keeper_run_id });
    expect(events[1200]).toMatchObject({ attempt_id: 1 });
    expect(events[1200]?.keeper_run_id).not.toBe(events[0]?.keeper_run_id);
    expect(lines.join('\n')).not.toContain('fixture-only driver timeout');
  });
});
