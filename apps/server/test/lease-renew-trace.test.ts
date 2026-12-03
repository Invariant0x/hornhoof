import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { LeaseHolder } from '../src/modules/keeper/lease-holder.js';
import type { Clocks } from '../src/modules/keeper/lease.js';
import { keeperSql, leaseStore } from '../src/modules/keeper/lease-store.js';

const driver = vi.hoisted(() => ({
  connect: vi.fn<() => Promise<void>>(),
  query: vi.fn<(statement: { text: string }) => Promise<{ rows: object[] }>>(),
}));

vi.mock('pg', () => ({
  default: {
    Client: class {
      readonly processID = 7001;
      on(): void {}
      connect(): Promise<void> { return driver.connect(); }
      async end(): Promise<void> {}
      query(statement: { text: string }): Promise<{ rows: object[] }> {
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

async function stand(renewTraceTerm?: number) {
  const sql = keeperSql('postgres://fixture.invalid/db');
  onTestFinished(() => sql.close());
  const lines: string[] = [];
  const statements: string[] = [];
  const state = { needed: false, proof: null as Clocks | null, responseMs: 0, queueMs: 50, maintenance: false, sessionFailure: false };
  driver.connect.mockReset().mockResolvedValue(undefined);
  driver.query.mockImplementation(async ({ text }: { text: string }) => {
    statements.push(text);
    if (text.startsWith(update)) {
      const reply = { rows: [{ one: 1 }] };
      return state.responseMs > 0 ? after(state.responseMs, reply) : reply;
    }
    if (text === 'SELECT 42') return after(state.queueMs, { rows: [] });
    if (text.startsWith('WITH seen')) return { rows: [{ number: 7 }] };
    if (text.startsWith('SELECT current_database()')) return { rows: [{ name: 'fixture' }] };
    if (text.includes('AS ended')) {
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
    log: (line: string) => lines.push(line),
    renewTraceTerm,
    proofs: {
      needed: () => state.needed,
      proof: (observe?: (source: 'all_holders') => void) => {
        if (state.proof) observe?.('all_holders');
        return state.proof;
      },
      ended: () => null,
      entry: () => null,
      clear: () => undefined,
    },
  };
  const holder = new LeaseHolder(options);
  await holder.tick();
  await holder.look();
  expect(holder.mode()).toBe('lead');
  return {
    sql, holder, lines, statements, state,
    events: (): Event[] => lines.filter(line => line.startsWith(prefix)).map(line => JSON.parse(line.slice(prefix.length)) as Event),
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
    const events = s.events();
    expect(events).toHaveLength(10);
    expect(events[0]).toMatchObject({ event: 'lease.renew_decision', term, decision: 'skip', reason: 'proof_missing' });
    expect(events.at(-1)).toMatchObject({ event: 'lease.renew_decision', term, decision: 'fence' });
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
    const events = s.events();
    expect(events).toMatchObject([
      { event: 'lease.renew_decision', term, decision: 'renew', mono_ms: 1000, proof: { source: 'all_holders', age_wall_ms: 250, age_mono_ms: 250, newer: true } },
      { event: 'lease.renew_sql_sent', term, mono_ms: 1050, backend_pid: 7001 },
      { event: 'lease.renew_result', term, mono_ms: 1450, outcome: 'renewed', db_outcome: 'updated', sql_elapsed_ms: 400, rows: 1 },
    ]);
    expect(events.every(e => e.attempt_id === events[0]!.attempt_id && e.keeper_run_id === events[0]!.keeper_run_id)).toBe(true);
    expect(events[0]!.keeper_run_id).toEqual(expect.any(String));
    expect(s.holder.standing()).toEqual({ term, kind: 'normal', until: s.state.proof!.wall + 10000 });
  });

  it('keeps the DB outcome unknown at a timeout and correlates a later driver acknowledgement without renewing the holder', async () => {
    const s = await stand(7);
    await s.prove();
    s.state.responseMs = 5000;
    const before = s.holder.standing();
    const renewal = s.holder.tick();
    await vi.advanceTimersByTimeAsync(4500);
    await renewal;
    const events = s.events();
    const atTimeout = s.holder.standing();
    await vi.advanceTimersByTimeAsync(500);
    expect(events).toMatchObject([
      { event: 'lease.renew_decision', decision: 'renew' },
      { event: 'lease.renew_sql_sent', backend_pid: 7001 },
      { event: 'lease.renew_result', stage: 'update', outcome: 'timeout', sql_outcome: 'unanswered', db_outcome: 'unknown', sql_elapsed_ms: 4500 },
    ]);
    expect(atTimeout).toEqual(before);
    expect(s.events().at(-1)).toMatchObject({
      event: 'lease.renew_result', attempt_id: events[0]!.attempt_id, scope: 'sql', sql_outcome: 'ack', db_outcome: 'updated', rows: 1, sql_elapsed_ms: 5000,
    });
    expect(s.holder.standing()).toEqual(before);
  });

  it('keeps the UPDATE acknowledgement when ending sessions fails, with only the SQLSTATE in the trace', async () => {
    const s = await stand(7);
    await s.prove();
    s.state.maintenance = true;
    s.state.sessionFailure = true;
    const before = s.holder.standing();
    const renewal = s.holder.tick();
    await vi.advanceTimersByTimeAsync(0);
    await renewal;
    expect(s.events().at(-1)).toMatchObject({
      event: 'lease.renew_result', stage: 'end_sessions', outcome: 'error', db_outcome: 'updated', rows: 1, sqlstate: 'XX000',
    });
    expect(JSON.stringify(s.events())).not.toContain('fixture-only message');
    expect(s.holder.standing()).toEqual(before);
  });

  it('keeps queue timeouts separate from connection errors and sends neither UPDATE', async () => {
    const queued = await stand(7);
    await queued.prove();
    queued.state.queueMs = 5000;
    const ahead = queued.sql.query('SELECT 42');
    const renewal = queued.holder.tick();
    await vi.advanceTimersByTimeAsync(5000);
    await Promise.all([ahead, renewal]);
    expect(queued.events()).toMatchObject([
      { event: 'lease.renew_decision', decision: 'renew' },
      { event: 'lease.renew_result', stage: 'queue', outcome: 'timeout', db_outcome: 'unknown' },
    ]);
    expect(queued.statements.filter(q => q.startsWith(update))).toEqual([]);

    const disconnected = await stand(7);
    await disconnected.prove();
    await disconnected.sql.close();
    driver.connect.mockRejectedValueOnce(Object.assign(new Error('fixture connection failed'), { code: '08006' }));
    await disconnected.holder.tick();
    expect(disconnected.events()).toMatchObject([
      { event: 'lease.renew_decision', decision: 'renew' },
      { event: 'lease.renew_result', stage: 'connect', outcome: 'error', db_outcome: 'unknown', sqlstate: '08006' },
    ]);
    expect(disconnected.statements.filter(q => q.startsWith(update))).toEqual([]);
  });

  it('reports a repeated tick as not newer when proof is not required', async () => {
    const s = await stand(7);
    await s.holder.tick();
    expect(s.events()).toMatchObject([
      { event: 'lease.renew_decision', decision: 'skip', reason: 'proof_not_newer', proof: { source: 'not_required' } },
    ]);
  });

  it.each([undefined, 8])('emits no trace when the configured term is %s', async configured => {
    const s = await stand(configured);
    await s.prove();
    const renewal = s.holder.tick();
    await vi.advanceTimersByTimeAsync(0);
    await renewal;
    expect(s.events()).toEqual([]);
    expect(s.statements.filter(q => q.startsWith(update))).toHaveLength(1);
  });

  it('validates trace configuration and caps the number of attempts', async () => {
    const { configuredRenewTraceTerm } = await import('../src/modules/keeper/renew-trace.js');
    for (const value of [undefined, '0', '-1', '7.5', 'invalid', '9007199254740992']) {
      expect(configuredRenewTraceTerm(value)).toBeUndefined();
    }
    const s = await stand(configuredRenewTraceTerm('7'));
    for (let tick = 0; tick < 301; tick++) await s.holder.tick();
    expect(s.events()).toHaveLength(300);
    expect(s.events().at(-1)).toMatchObject({ attempt_id: 300, term });
  });
});
