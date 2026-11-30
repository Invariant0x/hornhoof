import { asc, eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import type { Ctx } from '../src/app.js';
import { agents, departments, jobs, machines } from '../src/db/schema.js';
import { minuteRound } from '../src/modules/agents/timers.js';
import { hostIdOf } from '../src/modules/network/join-proof.js';
import { SERVER_KEY } from '../src/modules/nodes/nodes.js';
import { aclCompany } from './agent-view-company.js';
import { as } from './helpers.js';

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
const OWN_ID = 'a1b2c3d4'.repeat(4);
/* A machine's own keeper, as it asks through the company's link. */
const from = (id: string) => ({ remoteAddress: '127.0.0.1', headers: { 'x-hornhoof-via': id, 'x-hornhoof-keeper': '1' } });

type Screen = { machines: { hostname: string; silentSince: string | null }[]; builtin: { silentSince: string | null } | null };

/* A company with an employee of Operations, on a clock the test sets, in minutes since it began. */
async function world(env: NodeJS.ProcessEnv = {}) {
  const c = await aclCompany({ TUNNEL_HOST: 'localhost', HORNHOOF_MACHINE_ID: OWN_ID, ...env });
  const start = Date.now();
  let now = start;
  c.app.ctx.clock = () => now;
  const [ops] = await c.db.insert(departments).values({ companyId: c.companyId, templateKey: 'operations', roleCode: 'OPS', position: 4 }).returning();
  const [rob] = await c.db.insert(agents).values({ companyId: c.companyId, kind: 'worker', name: 'Rob', roleKey: 'OPS-FIX', departmentId: ops!.id, model: '', subscriptionId: c.plans.wes.id }).returning();
  const at = (minutes: number) => new Date(start + minutes * MINUTE);
  const screen = async () => {
    const answer = await c.app.inject({ url: '/api/machines', ...as(c.tokens.ceo) });
    expect(answer.statusCode).toBe(200);
    return answer.json<Screen>();
  };
  return {
    ...c,
    rob: rob!,
    at,
    to: (minutes: number) => { now = at(minutes).getTime(); },
    worker: async (hostname: string, row: Partial<typeof machines.$inferInsert> = {}) =>
      (await c.db.insert(machines).values({ companyId: c.companyId, personId: c.ids.bob, machineKey: `${hostname}-key-12345`, hostname, role: 'worker', ...row }).returning())[0]!,
    report: async (machine: { id: string }) => {
      const answer = await c.app.inject({ method: 'POST', url: '/api/network/report', payload: {}, ...from(machine.id) });
      expect(answer.statusCode).toBe(204);
    },
    round: (ctx: Ctx = c.app.ctx) => minuteRound(ctx, new Date(now), what => err => { throw new Error(`${what}: ${String(err)}`); }),
    screen,
    markOf: async (hostname: string) => (await screen()).machines.find(m => m.hostname === hostname)?.silentSince,
    signals: async () => (await c.db.select().from(jobs).where(eq(jobs.agentId, rob!.id)).orderBy(asc(jobs.createdAt))).map(job => job.prompt),
  };
}

describe('a machine of the company whose reports stopped', () => {
  it('is marked on the screen and signalled to Operations once after 15 minutes, while one that reports is neither', async () => {
    const w = await world();
    const quiet = await w.worker('quiet');
    const live = await w.worker('live');
    await w.worker('no-keeper', { role: null, reportAt: w.at(0) });
    await w.report(quiet);

    w.to(15);
    await w.report(live);
    await w.round();
    expect(await w.signals()).toEqual([]);
    expect(await w.markOf('quiet')).toBeNull();

    for (const minutes of [16, 17, 40]) {
      w.to(minutes);
      await w.report(live);
      await w.round();
    }
    const signals = await w.signals();
    expect(signals).toHaveLength(1);
    expect(signals[0]).toContain(`quiet (${quiet.id}) has sent no report since ${w.at(0).toISOString()}`);
    expect(await w.markOf('quiet')).toBe(w.at(0).toISOString());
    expect(await w.markOf('live')).toBeNull();
    expect(await w.markOf('no-keeper')).toBeNull();
  });

  it('loses the mark once it reports again, and its next silence is signalled anew', async () => {
    const w = await world();
    const quiet = await w.worker('quiet');
    await w.report(quiet);
    w.to(20);
    await w.round();
    expect(await w.signals()).toHaveLength(1);

    w.to(21);
    await w.report(quiet);
    expect(await w.markOf('quiet')).toBeNull();
    await w.round();
    expect(await w.signals()).toHaveLength(1);

    w.to(40);
    await w.round();
    await w.round();
    const signals = await w.signals();
    expect(signals).toHaveLength(2);
    expect(signals[1]).toContain(`since ${w.at(21).toISOString()}`);
    expect(await w.markOf('quiet')).toBe(w.at(21).toISOString());
  });

  it('is neither marked nor signalled once it was removed on purpose, by itself or with its person', async () => {
    const w = await world();
    const unplugged = await w.worker('unplugged', { reportAt: w.at(0) });
    await w.worker('of-ann', { personId: w.ids.ann, reportAt: w.at(0) });
    const disconnected = await w.app.inject({ method: 'POST', url: `/api/machines/${unplugged.id}/disconnect`, ...as(w.tokens.ceo) });
    expect(disconnected.statusCode).toBe(204);
    const disabled = await w.app.inject({ method: 'PATCH', url: `/api/people/${w.ids.ann}`, payload: { status: 'disabled' }, ...as(w.tokens.ceo) });
    expect(disabled.statusCode).toBe(200);

    w.to(20);
    await w.round();
    expect(await w.signals()).toEqual([]);
    expect((await w.screen()).machines).toEqual([]);
  });

  it('is not blamed for the time before this server started', async () => {
    const w = await world();
    const last = new Date(w.at(0).getTime() - 6 * DAY);
    await w.worker('quiet', { reportAt: last });
    w.app.ctx.startedAt = w.at(0);

    w.to(15);
    await w.round();
    expect(await w.signals()).toEqual([]);
    expect(await w.markOf('quiet')).toBeNull();

    w.to(16);
    await w.round();
    expect(await w.signals()).toHaveLength(1);
    expect(await w.markOf('quiet')).toBe(last.toISOString());
  });

  it('is not signalled again after the server restarts, though the first signal has gone out', async () => {
    const w = await world();
    await w.worker('quiet', { reportAt: w.at(0) });
    w.to(20);
    await w.round();
    const [sent] = await w.signals();
    /* As the queue keeps a turn it sent: what it was asked aside from the prompt it wrote for the program. */
    await w.db.update(jobs).set({ requestedPrompt: sent, prompt: 'as sent to the program', status: 'done' }).where(eq(jobs.agentId, w.rob.id));

    const restarted: Ctx = { ...w.app.ctx, startedAt: w.at(25) };
    w.to(45);
    await w.round(restarted);
    expect(await w.signals()).toEqual(['as sent to the program']);
  });

  it('is signalled as soon as an employee of Operations can hear it', async () => {
    const w = await world();
    await w.worker('quiet', { reportAt: w.at(0) });
    await w.db.update(agents).set({ switchedOffAt: w.at(0) }).where(eq(agents.id, w.rob.id));
    w.to(20);
    await w.round();
    expect(await w.signals()).toEqual([]);

    await w.db.update(agents).set({ switchedOffAt: null }).where(eq(agents.id, w.rob.id));
    await w.round();
    expect(await w.signals()).toHaveLength(1);
  });

  it("is marked on the server's own card when it is the computer the server runs on", async () => {
    const w = await world();
    await w.worker('home', { machineKey: `${SERVER_KEY}${OWN_ID}`, networkId: OWN_ID, role: 'data', reportAt: w.at(0) });
    expect((await w.screen()).builtin?.silentSince).toBeNull();

    w.to(20);
    await w.round();
    expect((await w.screen()).builtin?.silentSince).toBe(w.at(0).toISOString());
    expect((await w.signals())[0]).toContain('home');
  });

  it('is marked on the card of the computer the server runs on from the row its keeper reports to, not beside it', async () => {
    const w = await world({ HORNHOOF_HOST_ID: hostIdOf('mac-key-12345') });
    await w.worker('mac', { role: null });
    await w.worker('server', { machineKey: `${SERVER_KEY}${OWN_ID}`, networkId: OWN_ID, role: 'data', reportAt: w.at(0) });

    w.to(20);
    expect(await w.markOf('mac')).toBe(w.at(0).toISOString());
    expect((await w.screen()).builtin?.silentSince).toBeNull();
  });
});
