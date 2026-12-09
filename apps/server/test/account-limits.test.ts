import { UNKNOWN_WINDOW, type Failure, type Limits } from '@hornhoof/protocol';
import { eq } from 'drizzle-orm';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import type { SqlMode } from '../src/db/agent-sql.js';
import { agents, nodes, machines, planAccountLimits, subscriptions } from '../src/db/schema.js';
import { freestQuota, planQuotas } from '../src/modules/conversation/account-limits.js';
import { LIMIT_PROBE_MS } from '../src/modules/conversation/limits.js';
import { enqueueTurn, pump } from '../src/modules/conversation/queue.js';
import { agentState } from '../src/modules/conversation/state.js';
import { placement } from '../src/modules/conversation/placement.js';
import { nodeIdentity, type NodeIdentity } from '../src/modules/nodes/hub.js';
import { handleNodeMessage } from '../src/modules/nodes/messages.js';
import { onlineIn, subView } from '../src/modules/subscriptions/views.js';
import { failureCompany } from './failure-company.js';
import { agentSqlOn } from './helpers.js';
import { createTestDb } from './helpers-db.js';

/* #2149: a Codex plan's quota counts by the account each node runs on, as the provider confirmed it in its answer to a
   reading of the limits. Nodes on one confirmed account share its quota; another account's is its own; a node whose account
   nobody confirmed shares its quota with no other. The plan holds turns back only while every account does. Synthetic
   accounts and names; the server's clock stands still. */
const ACCOUNT_A = 'a1'.repeat(32);
const ACCOUNT_B = 'b2'.repeat(32);
const WORDS = "You've hit your usage limit. Try again later.";

function stillClock(): number {
  vi.useFakeTimers({ toFake: ['Date'] });
  onTestFinished(() => { vi.useRealTimers(); });
  return Date.now();
}

async function plan(provider: 'codex' | 'claude' = 'codex') {
  const c = await failureCompany();
  const now = stillClock();
  const at = (hours: number) => new Date(now + hours * 3_600_000).toISOString();
  const [plan] = await c.db.insert(subscriptions).values({ companyId: c.companyId, provider, kind: 'personal', label: 'Team plan', status: 'ready', ownerPersonId: c.sub.ownerPersonId }).returning();
  const node = async (name: string) => {
    const [box] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.sub.ownerPersonId, machineKey: `machine-of-${name}`, hostname: `${name}-box` }).returning();
    return (await c.db.insert(nodes).values({ companyId: c.companyId, machineId: box!.id, subscriptionId: plan!.id, status: 'ready', version: '0.46.4', keyHash: `key-of-${name}` }).returning())[0]!;
  };
  const alpha = await node('alpha');
  const beta = await node('beta');
  /* A node's reading of its limits, with the account its provider said the reading is for; left out, as a node from before. */
  const reads = (n: { id: string }, accountKey: string | null | undefined, limits: Limits | null) =>
    handleNodeMessage(c.ctx, nodeIdentity(n.id), { type: 'status', loggedIn: true, limits, ...(accountKey === undefined ? {} : { accountKey }) }, new Date());
  const used = (utilization: number, resetsAt = at(3)): Limits => ({ status: 'allowed', windows: [{ name: 'five_hour', utilization, resetsAt }], complete: true });
  const hire = async (name: string) => (await c.db.insert(agents).values({ companyId: c.companyId, name, kind: 'worker', roleKey: 'DEV-BE', departmentId: c.dev.id, subscriptionId: plan!.id, model: '' }).returning())[0]!;
  const turn = (agentId: string) => enqueueTurn(c.ctx, { companyId: c.companyId, agentId, prompt: 'Start work.', createdBy: null });
  /* The node a job went out to; none while it waits. */
  const sentTo = (jobId: string) => c.sent.mock.calls.flatMap(([to, message]) => (message.type === 'job.run' && message.jobId === jobId && to.kind === 'node' ? [to.nodeId] : []));
  /* The program on the node the turn ran on refused it for the plan's usage limit. */
  const refuses = async (jobId: string, words = WORDS, said: Partial<Failure> = {}) => {
    const job = await c.jobOf(jobId);
    const failure: Failure = { kind: 'usage_limit', text: words, retryable: false, ...said };
    await handleNodeMessage(c.ctx, nodeIdentity(job.nodeId!), { type: 'job.done', jobId, ok: false, sessionId: 'session', result: '', tail: words, error: 'agent_failed', failure }, new Date());
  };
  const planRow = async () => (await c.db.select().from(subscriptions).where(eq(subscriptions.id, plan!.id)))[0]!;
  const quotaOf = async (n: { id: string }) => (await planQuotas(c.db, plan!.id)).find(q => q.nodeIds.includes(n.id))!;
  const other = (nodeId: string) => (nodeId === alpha.id ? beta : alpha);
  return { ...c, now, at, plan: plan!, alpha, beta, reads, used, hire, turn, sentTo, refuses, planRow, quotaOf, other };
}

describe('the quota of each account of a Codex plan (#2149)', () => {
  it('holds both nodes of one confirmed account at a refusal on either, and the plan with them', async () => {
    const c = await plan();
    await c.reads(c.alpha, ACCOUNT_A, c.used(0.5));
    await c.reads(c.beta, ACCOUNT_A, c.used(0.5));
    const ana = await c.hire('Ana');
    const first = await c.turn(ana.id);
    const [ran] = c.sentTo(first);
    await c.refuses(first);
    const probe = new Date(c.now + LIMIT_PROBE_MS).toISOString();
    expect((await c.quotaOf(c.alpha)).nodeIds.sort()).toEqual([c.alpha.id, c.beta.id].sort());
    expect((await c.quotaOf(c.other(ran!))).limits).toMatchObject({ status: 'rejected', windows: [c.used(0.5).windows[0], { name: UNKNOWN_WINDOW, utilization: 1, resetsAt: null }], probeAt: probe });
    /* The only account is at its limit: the turn waits, and says until when, as a probe and no reset. */
    const ben = await c.hire('Ben');
    const waiting = await c.turn(ben.id);
    expect(c.sentTo(waiting)).toEqual([]);
    expect(await agentState(c.ctx, ben.id)).toMatchObject({ queued: 1, limitUntil: probe, limitProbe: true });
    expect((await c.planRow()).limits).toMatchObject({ status: 'rejected', probeAt: probe });
  });

  it('keeps a refusal to its own account, and the queued work starts on the ready node of the other', async () => {
    const c = await plan();
    await c.reads(c.alpha, ACCOUNT_A, c.used(0.5));
    await c.reads(c.beta, ACCOUNT_B, c.used(0.5));
    const ana = await c.hire('Ana');
    const first = await c.turn(ana.id);
    const [ran] = c.sentTo(first);
    await c.refuses(first);
    expect((await c.quotaOf(c.other(ran!))).limits).toEqual(c.used(0.5));
    expect(await agentState(c.ctx, ana.id)).toMatchObject({ limitUntil: null });
    /* Ana's retry and Ben's turn go to the node whose account has room, not to the one at its limit. */
    const ben = await c.hire('Ben');
    const next = await c.turn(ben.id);
    expect(c.sentTo(next)).toEqual([c.other(ran!).id]);
    expect((await c.planRow()).limits).toEqual(c.used(0.5));
  });

  it("shares no quota of a node whose account nobody confirmed, as a node from before or a reading with no account says", async () => {
    const c = await plan();
    await c.reads(c.alpha, undefined, c.used(0.5));
    await c.reads(c.beta, null, c.used(0.5));
    const ana = await c.hire('Ana');
    const first = await c.turn(ana.id);
    const [ran] = c.sentTo(first);
    await c.refuses(first, "You've hit your usage limit. Try again in 2h.");
    expect((await c.quotaOf({ id: ran! })).limits).toMatchObject({ status: 'rejected', windows: [c.used(0.5).windows[0], { name: UNKNOWN_WINDOW, utilization: 1, resetsAt: c.at(2) }] });
    expect((await c.quotaOf(c.other(ran!))).account).toBe(`node:${c.other(ran!).id}`);
    const ben = await c.hire('Ben');
    expect(c.sentTo(await c.turn(ben.id))).toEqual([c.other(ran!).id]);
  });

  it('keeps the readings of two accounts apart as they come in turn, and the plan speaks for the one with room', async () => {
    const c = await plan();
    const fuller = c.used(0.9), emptier = c.used(0.1);
    for (let round = 0; round < 3; round++) {
      await c.reads(c.alpha, ACCOUNT_A, fuller);
      /* Before beta's first reading its account is unknown, and a plan with an account of unknown quota is held by none. */
      expect((await c.planRow()).limits).toEqual(round ? emptier : null);
      await c.reads(c.beta, ACCOUNT_B, emptier);
      expect((await c.planRow()).limits).toEqual(emptier);
    }
    expect((await c.quotaOf(c.alpha)).limits).toEqual(fuller);
    expect((await c.quotaOf(c.beta)).limits).toEqual(emptier);
  });

  it("follows a node to the account it changed to, and leaves the old account's quota as it was", async () => {
    const c = await plan();
    await c.reads(c.alpha, ACCOUNT_A, c.used(0.5));
    await c.reads(c.beta, ACCOUNT_A, c.used(0.5));
    const ana = await c.hire('Ana');
    const first = await c.turn(ana.id);
    const [ran] = c.sentTo(first);
    await c.refuses(first, "You've hit your usage limit.", { window: 'seven_day', resetsAt: c.at(50) });
    expect((await c.quotaOf(c.alpha)).limits).toMatchObject({ status: 'rejected', windows: [c.used(0.5).windows[0], { name: 'seven_day', utilization: 1, resetsAt: c.at(50) }] });
    /* One node signs in to another account, whose reading has room: it takes the queued turn; the other node still waits. */
    const moved = c.other(ran!);
    await c.reads(moved, ACCOUNT_B, c.used(0.2));
    await pump(c.ctx, ana.id);
    expect(c.sentTo((await c.turnsOf(ana.id)).at(-1)!.id)).toEqual([moved.id]);
    expect((await c.quotaOf({ id: ran! })).limits).toMatchObject({ status: 'rejected' });
    expect((await planQuotas(c.db, c.plan.id)).map(q => q.account).sort()).toEqual([ACCOUNT_A, ACCOUNT_B]);
  });

  it('takes the window and the reset the node read from the provider, and waits for the account that lets go first', async () => {
    const c = await plan();
    await c.reads(c.alpha, ACCOUNT_A, c.used(0.5));
    await c.reads(c.beta, ACCOUNT_B, c.used(0.5));
    const [ana, ben] = [await c.hire('Ana'), await c.hire('Ben')];
    const one = await c.turn(ana.id);
    const two = await c.turn(ben.id);
    expect(new Set([...c.sentTo(one), ...c.sentTo(two)])).toEqual(new Set([c.alpha.id, c.beta.id]));
    /* An absolute time the node read and a week the provider named: each account until its own reset. */
    await c.refuses(one, 'You\u2019ve hit your usage limit. Try again at Dec 9th, 2099 3:45 PM.', { resetsAt: c.at(30) });
    await c.refuses(two, "You've hit your usage limit.", { window: 'seven_day', resetsAt: c.at(60) });
    const cid = await c.hire('Cid');
    expect(c.sentTo(await c.turn(cid.id))).toEqual([]);
    expect(await agentState(c.ctx, cid.id)).toMatchObject({ queued: 1, limitUntil: c.at(30) });
    expect(await agentState(c.ctx, cid.id)).not.toHaveProperty('limitProbe');
    expect((await c.planRow()).limits).toMatchObject({ status: 'rejected', windows: [c.used(0.5).windows[0], { name: UNKNOWN_WINDOW, utilization: 1, resetsAt: c.at(30) }] });
    expect((await c.planRow()).limits).not.toHaveProperty('probeAt');
  });

  it("holds the plan while every account on a machine on the line is at its limit, whatever the account of a machine away last read", async () => {
    const c = await plan();
    await c.reads(c.alpha, ACCOUNT_A, c.used(0.5));
    await c.reads(c.beta, ACCOUNT_B, c.used(0.1));
    /* Beta's machine goes away: the room its account read last is no room anybody can use now. */
    const here = (id: NodeIdentity) => id.kind !== 'node' || id.nodeId !== c.beta.id;
    vi.mocked(c.ctx.hub.isOnline).mockImplementation(here);
    vi.mocked(c.ctx.hub.isReady).mockImplementation(here);
    const ana = await c.hire('Ana');
    const first = await c.turn(ana.id);
    expect(c.sentTo(first)).toEqual([c.alpha.id]);
    await c.refuses(first, "You've hit your usage limit.", { resetsAt: c.at(2) });
    /* The turn waits and says until when, and the plan is held, so its agents may fall back to another plan. */
    const ben = await c.hire('Ben');
    expect(c.sentTo(await c.turn(ben.id))).toEqual([]);
    expect(await agentState(c.ctx, ben.id)).toMatchObject({ queued: 1, limitUntil: c.at(2) });
    expect((await c.planRow()).limits).toMatchObject({ status: 'rejected', windows: [c.used(0.5).windows[0], { name: UNKNOWN_WINDOW, utilization: 1, resetsAt: c.at(2) }] });
    /* Beta is back with room of its account: the plan speaks for it again. */
    vi.mocked(c.ctx.hub.isOnline).mockReturnValue(true);
    vi.mocked(c.ctx.hub.isReady).mockReturnValue(true);
    await c.reads(c.beta, ACCOUNT_B, c.used(0.2));
    expect((await c.planRow()).limits).toEqual(c.used(0.2));
  });

  it("places no turn of a head on a node whose account is at its limit, also while no other node has room for it", async () => {
    const c = await plan();
    await c.reads(c.alpha, ACCOUNT_A, c.used(0.5));
    await c.reads(c.beta, ACCOUNT_B, c.used(0.5));
    const ana = await c.hire('Ana');
    const first = await c.turn(ana.id);
    const [ran] = c.sentTo(first);
    await c.refuses(first);
    /* The department's head, on this plan. */
    const head = { ...c.head, subscriptionId: c.plan.id };
    const free = c.other(ran!);
    expect(await placement(c.ctx, head, c.plan, node => node.kind !== 'node' || node.nodeId !== free.id)).toBeNull();
    expect(await placement(c.ctx, head, c.plan, () => true)).toMatchObject({ nodeId: free.id });
  });

  it("shows each account with its machines, whether its provider confirmed it and its last reading, but neither its key nor its address", async () => {
    const c = await plan();
    await c.reads(c.alpha, ACCOUNT_A, c.used(0.5));
    await c.reads(c.beta, null, c.used(0.2));
    const [gamma] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.sub.ownerPersonId, machineKey: 'machine-of-gamma', hostname: 'gamma-box' }).returning();
    const third = (await c.db.insert(nodes).values({ companyId: c.companyId, machineId: gamma!.id, subscriptionId: c.plan.id, status: 'ready', version: '0.46.4', keyHash: 'key-of-gamma' }).returning())[0]!;
    await c.reads(third, ACCOUNT_B, null);
    const read = new Date(c.now).toISOString();
    const view = (await subView(c.db, onlineIn(c.ctx.hub, c.ctx.config), c.plan.id))!;
    /* Nodes made in one millisecond of the still clock come in the order of their ids. */
    expect(view.quotas).toHaveLength(3);
    expect(view.quotas).toEqual(expect.arrayContaining([
      { machineIds: [c.alpha.machineId], confirmed: true, limits: c.used(0.5), limitsUpdatedAt: read },
      { machineIds: [c.beta.machineId], confirmed: false, limits: c.used(0.2), limitsUpdatedAt: read },
      { machineIds: [gamma!.id], confirmed: true, limits: null, limitsUpdatedAt: null },
    ]));
    expect(JSON.stringify(view)).not.toContain(ACCOUNT_A);
    expect(JSON.stringify(view)).not.toContain(ACCOUNT_B);
  });

  it("after a merge that kept no quota of an account, starts none over before the plan's probe, then goes by each account's own reading", async () => {
    const c = await plan();
    await c.reads(c.alpha, ACCOUNT_A, c.used(0.5));
    await c.reads(c.beta, ACCOUNT_B, c.used(0.5));
    const [ana, ben] = [await c.hire('Ana'), await c.hire('Ben')];
    const one = await c.turn(ana.id);
    const two = await c.turn(ben.id);
    await c.refuses(one);
    await c.refuses(two);
    const probe = new Date(c.now + LIMIT_PROBE_MS).toISOString();
    expect((await c.planRow()).limits).toMatchObject({ status: 'rejected', probeAt: probe });
    /* A merge carries no quota of an account over: each account is unknown. */
    await c.db.delete(planAccountLimits).where(eq(planAccountLimits.subscriptionId, c.plan.id));
    expect((await subView(c.db, onlineIn(c.ctx.hub, c.ctx.config), c.plan.id))!.quotas.map(q => q.limits)).toEqual([null, null]);
    /* A missing row is no reset: the plan holds turns until its probe, and says so as a check, not a reset. */
    const cid = await c.hire('Cid');
    const waiting = await c.turn(cid.id);
    expect(c.sentTo(waiting)).toEqual([]);
    expect(await agentState(c.ctx, cid.id)).toMatchObject({ limitUntil: probe, limitProbe: true });
    /* One account reads room of its own: the turn goes to its node, and the account nothing read keeps the plan's hold. */
    const sent = c.sent.mock.calls.length;
    await c.reads(c.beta, ACCOUNT_B, c.used(0.2));
    expect(c.sentTo(waiting)).toEqual([c.beta.id]);
    expect((await c.quotaOf(c.alpha)).limits).toMatchObject({ status: 'rejected', probeAt: probe });
    expect(c.sent.mock.calls.slice(sent).filter(([to, message]) => message.type === 'job.run' && to.kind === 'node' && to.nodeId === c.alpha.id)).toEqual([]);
  });

  it('orders the accounts by when they let turns go, then by the room they have', () => {
    const now = Date.parse('2099-01-01T00:00:00.000Z');
    const reading = (utilization: number, status: Limits['status'] = 'allowed', resetsAt = '2099-01-01T05:00:00.000Z') => ({ limits: { status, windows: [{ name: 'five_hour', utilization, resetsAt }] }, limitsUpdatedAt: new Date(now) });
    const held = reading(1, 'rejected');
    const sooner = reading(1, 'rejected', '2099-01-01T01:00:00.000Z');
    expect(freestQuota([held, reading(0.7), reading(0.3)], null, now)).toEqual(reading(0.3));
    expect(freestQuota([held, sooner], null, now)).toEqual(sooner);
    /* Past the share set for tasks an account holds task turns back until its window starts over. */
    expect(freestQuota([reading(0.9), reading(0.95, 'allowed', '2099-01-01T01:00:00.000Z')], 80, now)).toEqual(reading(0.95, 'allowed', '2099-01-01T01:00:00.000Z'));
    expect(freestQuota([{ limits: null, limitsUpdatedAt: null }, held], null, now)).toEqual({ limits: null, limitsUpdatedAt: null });
    expect(freestQuota([], null, now)).toBeNull();
  });
});

describe("the quota of another program's plan (#2149)", () => {
  it('stays one for the whole plan: a refusal on one node holds both, and fills the five hours until their reset, as before', async () => {
    const c = await plan('claude');
    await c.reads(c.alpha, ACCOUNT_A, c.used(0.5));
    await c.reads(c.beta, ACCOUNT_B, c.used(0.5));
    const ana = await c.hire('Ana');
    const first = await c.turn(ana.id);
    await c.refuses(first);
    expect((await c.planRow()).limits).toMatchObject({ status: 'rejected', windows: [{ name: 'five_hour', utilization: 1, resetsAt: c.at(3) }] });
    expect(await planQuotas(c.db, c.plan.id)).toHaveLength(2);
    expect(await planQuotas(c.db, c.plan.id)).toEqual(expect.arrayContaining([
      { account: ACCOUNT_A, nodeIds: [c.alpha.id], limits: null, limitsUpdatedAt: null },
      { account: ACCOUNT_B, nodeIds: [c.beta.id], limits: null, limitsUpdatedAt: null },
    ]));
    const ben = await c.hire('Ben');
    expect(c.sentTo(await c.turn(ben.id))).toEqual([]);
    expect(await agentState(c.ctx, ben.id)).toMatchObject({ limitUntil: c.at(3) });
    expect(await agentState(c.ctx, ben.id)).not.toHaveProperty('limitProbe');
    expect((await subView(c.db, onlineIn(c.ctx.hub, c.ctx.config), c.plan.id))!.quotas).toEqual([]);
  });
});

/* #2149 Security: an account's key is a hash of its ids, the same in every company, and names the account as its address does,
   which the head of Operations does not read (agent-sql.ts). Neither does it read the key; the orchestrator does, as the address. */
describe("the agents' SQL and the account keys", () => {
  it('hides the key of each account from the head of Operations, and keeps the rest of its quota readable', async () => {
    const sql = agentSqlOn((await createTestDb()).$client);
    const run = (mode: SqlMode, statement: string) => sql.run(statement, mode);
    for (const statement of ['SELECT account_key FROM nodes', 'SELECT account_key FROM plan_account_limits']) {
      await expect(run('read', statement), statement).rejects.toThrow(/permission denied/);
      expect((await run('write', statement))[0]!.rows, statement).toEqual([]);
    }
    expect((await run('read', 'SELECT subscription_id, limits, limits_updated_at FROM plan_account_limits'))[0]!.rows).toEqual([]);
    expect((await run('read', 'SELECT id, subscription_id FROM nodes'))[0]!.rows).toEqual([]);
  });
});
