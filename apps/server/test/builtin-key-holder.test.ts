import { randomUUID } from 'node:crypto';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { eq } from 'drizzle-orm';
import { describe, expect, it, vi } from 'vitest';
import { companies, jobs, machines, oneShotCalls, people, subscriptions } from '../src/db/schema.js';
import { callEnded } from '../src/modules/calls/calls.js';
import { dispatchJob } from '../src/modules/jobs/dispatch.js';
import { pickBuiltin } from '../src/modules/nodes/builtin.js';
import { nodeHeld } from '../src/modules/updates/drain.js';
import { requestNodeDrain } from '../src/modules/updates/node-drain.js';
import { setUpCompany, TEST_API_KEY, testApp } from './helpers.js';
import { company as withTasks } from './test-runs-company.js';

/* An API key travels in clear with each turn to the built-in node that takes it. A machine whose owner came to see less
   than the whole company keeps its node key, so its node still signs in: it takes no key's turn, whether the agent's
   program is there, or it is the only ready node besides a server's own that is down. Made-up machines and people. */
const OWN = 'a0'.repeat(16);
const DESK = 'b0'.repeat(16);

async function company(ready: string[]) {
  const { app, db } = await testApp({ HORNHOOF_MACHINE_ID: OWN });
  await setUpCompany(app);
  const [acme] = await db.select().from(companies);
  const [anna] = await db.insert(people).values({ companyId: acme!.id, name: 'Anna', email: 'anna@example.com', status: 'active', scopeKind: 'company' }).returning();
  await db.insert(machines).values({ companyId: acme!.id, personId: anna!.id, machineKey: 'anna-desk-key', hostname: 'anna-desk', role: 'data', networkId: DESK });
  vi.spyOn(app.ctx.hub, 'isReady').mockImplementation(id => id.kind === 'builtin' && ready.includes(id.machine));
  vi.spyOn(app.ctx.hub, 'builtins').mockImplementation(() => [...ready]);
  const sees = (scopeKind: 'company' | 'listed', status: 'active' | 'disabled' = 'active') => db.update(people).set({ scopeKind, status }).where(eq(people.id, anna!.id));
  return { ctx: app.ctx, db, sees };
}

describe('the built-in node an API key goes to', () => {
  it('stays on a machine whose owner sees the whole company, and leaves one whose owner came to see less', async () => {
    const c = await company([OWN, DESK]);
    expect(await pickBuiltin(c.ctx, c.db, DESK)).toBe(DESK);
    await c.sees('listed');
    expect(await pickBuiltin(c.ctx, c.db, DESK)).toBe(OWN);
    await c.sees('company', 'disabled');
    expect(await pickBuiltin(c.ctx, c.db, DESK)).toBe(OWN);
  });

  it("takes no other machine's node whose owner sees less while the server's own is down", async () => {
    const c = await company([DESK]);
    expect(await pickBuiltin(c.ctx, c.db, null)).toBe(DESK);
    await c.sees('listed');
    expect(await pickBuiltin(c.ctx, c.db, null)).toBeNull();
    expect(await pickBuiltin(c.ctx, c.db, DESK)).toBeNull();
  });

  it("takes none of them as the machine of the agent's department either", async () => {
    const c = await company([OWN, DESK]);
    await c.sees('listed');
    expect(await pickBuiltin(c.ctx, c.db, DESK, undefined, { machines: [DESK], stays: true })).toBe(OWN);
    expect(await pickBuiltin(c.ctx, c.db, null, undefined, { machines: [DESK], stays: false })).toBe(OWN);
  });
});

/* The same rule wherever a key's job comes from: a one-shot call of a turn that runs on such a machine, the judge of calls
   that ran there, and any job sent to it (#2231). The company's plan is an API key; Anna's desk is another machine, whose
   built-in node is online. */
async function desk(env: NodeJS.ProcessEnv = {}) {
  const c = await withTasks(env);
  const [acme] = await c.db.select().from(companies);
  const [sub] = await c.db.select().from(subscriptions).where(eq(subscriptions.kind, 'api_key'));
  const [anna] = await c.db.insert(people).values({ companyId: acme!.id, name: 'Anna', email: 'anna@example.com', status: 'active', scopeKind: 'company' }).returning();
  await c.db.insert(machines).values({ companyId: acme!.id, personId: anna!.id, machineKey: 'anna-desk-key', hostname: 'anna-desk', role: 'data', networkId: DESK });
  const hub = c.app.ctx.hub, online = hub.isOnline.bind(hub), send = hub.send.bind(hub);
  const there = (id: Parameters<typeof hub.isOnline>[0]) => id.kind === 'builtin' && id.machine === DESK;
  vi.spyOn(hub, 'isOnline').mockImplementation(id => there(id) || online(id));
  /* What the desk's node got: each job and the key that came with it. */
  const runs: { jobId: string; secret: string | null }[] = [];
  vi.spyOn(hub, 'send').mockImplementation((id, frame, written) => {
    if (!there(id)) return send(id, frame, written);
    if (frame.type === 'job.run') runs.push({ jobId: frame.jobId, secret: frame.secret });
    return true;
  });
  const sees = (scopeKind: 'company' | 'listed') => c.db.update(people).set({ scopeKind }).where(eq(people.id, anna!.id));
  /* A turn of Bruno's on #1 on the desk's node, and its tools. */
  const onDesk = async () => {
    const turn = await c.turn(c.bruno);
    await c.db.update(jobs).set({ builtinMachine: DESK }).where(eq(jobs.id, turn.job.id));
    return turn.call;
  };
  return { ...c, sub: sub!, runs, sees, onDesk };
}

describe('an API key on its way to a machine whose owner came to see less', () => {
  it('goes with no job sent there, as a turn or a check of the plan', async () => {
    const c = await desk();
    const job = { subscriptionId: c.sub.id, nodeId: null, builtinMachine: DESK, prompt: 'go', sessionId: null, timeoutMs: 60_000, instructions: null, toolToken: null };
    expect(await dispatchJob(c.app.ctx, { ...job, id: randomUUID() })).toBe(true);
    expect(c.runs).toEqual([{ jobId: expect.any(String), secret: TEST_API_KEY }]);
    await c.sees('listed');
    expect(await dispatchJob(c.app.ctx, { ...job, id: randomUUID() })).toBe(false);
    expect(c.runs).toHaveLength(1);
  });

  it("is refused to one-shot calls of a turn that runs there, and says why", async () => {
    const c = await desk();
    const call = await c.onDesk();
    expect((await call('start_calls', { brief: 'Check the status.' })).error).toBe(false);
    expect(c.runs).toEqual([{ jobId: expect.any(String), secret: TEST_API_KEY }]);
    await c.sees('listed');
    const refused = await call('start_calls', { brief: 'Check the status.' });
    expect(refused).toMatchObject({ error: true, text: expect.stringMatching(/may not hold the plan's API key/) });
    expect(c.runs).toHaveLength(1);
  });

  it('does not go to the judge of calls that ran there, which ends saying why', async () => {
    const c = await desk();
    const call = await c.onDesk();
    await call('start_calls', { brief: 'Review the change.', verdict: true, judge: 'Keep what is real.' });
    const [ran] = c.runs;
    await c.sees('listed');
    await c.db.update(jobs).set({ status: 'done', result: 'Fine.\nVERDICT: {"pass": true, "reason": "nothing found"}', finishedAt: new Date() }).where(eq(jobs.id, ran!.jobId));
    await callEnded(c.app.ctx, ran!.jobId);
    expect(c.runs).toHaveLength(1);
    const [judge] = await c.db.select({ job: jobs }).from(oneShotCalls).innerJoin(jobs, eq(jobs.id, oneShotCalls.jobId)).where(eq(oneShotCalls.judge, true));
    expect(judge!.job).toMatchObject({ status: 'failed', tail: expect.stringMatching(/may not hold the plan's API key/) });
  });

  it('does not keep that judge waiting while the machine waits for an update either, as no update mends it (#2295)', async () => {
    const c = await desk({ HORNHOOF_CONTROL_DIR: mkdtempSync(join(tmpdir(), 'hh-key-holder-')) });
    const call = await c.onDesk();
    await call('start_calls', { brief: 'Review the change.', verdict: true, judge: 'Keep what is real.' });
    const [ran] = c.runs;
    await c.sees('listed');
    await requestNodeDrain(c.app.ctx, { kind: 'builtin', machine: DESK });
    expect(nodeHeld(c.app.ctx, { kind: 'builtin', machine: DESK })).toBe(true);
    await c.db.update(jobs).set({ status: 'done', result: 'Fine.\nVERDICT: {"pass": true, "reason": "nothing found"}', finishedAt: new Date() }).where(eq(jobs.id, ran!.jobId));
    await callEnded(c.app.ctx, ran!.jobId);
    expect(c.runs).toHaveLength(1);
    const [judge] = await c.db.select({ job: jobs }).from(oneShotCalls).innerJoin(jobs, eq(jobs.id, oneShotCalls.jobId)).where(eq(oneShotCalls.judge, true));
    expect(judge!.job).toMatchObject({ status: 'failed', waitsForMachine: null, tail: expect.stringMatching(/may not hold the plan's API key/) });
  });
});
