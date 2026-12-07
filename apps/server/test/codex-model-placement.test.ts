import type { ModelOption } from '@hornhoof/protocol';
import { and, eq } from 'drizzle-orm';
import { describe, expect, it, vi } from 'vitest';
import { agentFallbacks, agents, jobs, machines, nodes, subscriptions, tasks } from '../src/db/schema.js';
import { startCalls } from '../src/modules/calls/calls.js';
import { placedProgram } from '../src/modules/conversation/placement.js';
import { enqueueTurn, startProgram } from '../src/modules/conversation/queue.js';
import { agentState } from '../src/modules/conversation/state.js';
import { nodeIdentity, type NodeIdentity } from '../src/modules/nodes/hub.js';
import { handleNodeMessage } from '../src/modules/nodes/messages.js';
import { failureCompany } from './failure-company.js';

/* Two accounts of one Codex plan: every account runs the plain model, only some the strong one. Synthetic names. */
const PLAIN: ModelOption = { id: 'gpt-6-luna', name: 'GPT-6 Luna' };
const STRONG: ModelOption = { id: 'gpt-6.2-astra', name: 'GPT-6.2 Astra' };
const usageLimit = { kind: 'usage_limit' as const, text: 'You have hit your usage limit.', retryable: false };

/* A Codex plan of the CEO's with a node on each of two machines, alpha and beta, which tell the models their accounts run
   as their status does. Its employees work in Development. */
async function codexTeam() {
  const c = await failureCompany();
  const [plan] = await c.db.insert(subscriptions).values({ companyId: c.companyId, provider: 'codex', kind: 'personal', label: 'Codex team', status: 'ready', ownerPersonId: c.sub.ownerPersonId }).returning();
  const node = async (name: string) => {
    const [box] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.sub.ownerPersonId, machineKey: `machine-of-${name}`, hostname: `${name}-box` }).returning();
    return (await c.db.insert(nodes).values({ companyId: c.companyId, machineId: box!.id, subscriptionId: plan!.id, status: 'ready', version: '0.46.1', keyHash: `key-of-${name}` }).returning())[0]!;
  };
  const alpha = await node('alpha');
  const beta = await node('beta');
  const says = (n: { id: string }, models: ModelOption[]) => handleNodeMessage(c.ctx, nodeIdentity(n.id), { type: 'status', loggedIn: true, limits: null, models }, new Date());
  const hire = async (name: string, model: ModelOption | null) =>
    (await c.db.insert(agents).values({ companyId: c.companyId, name, kind: 'worker', roleKey: 'DEV-BE', departmentId: c.dev.id, subscriptionId: plan!.id, model: model?.id ?? '' }).returning())[0]!;
  const turn = (agentId: string) => enqueueTurn(c.ctx, { companyId: c.companyId, agentId, prompt: 'Start work.', createdBy: null });
  const finish = async (jobId: string) => {
    const job = await c.jobOf(jobId);
    await handleNodeMessage(c.ctx, nodeIdentity(job.nodeId!), { type: 'job.done', jobId, ok: true, sessionId: 'session', result: 'Done.', tail: '', error: null }, new Date());
  };
  /* Where each job went out to and on which model, in the order it was sent. */
  const sentTo = (jobId: string) => c.sent.mock.calls.flatMap(([to, message]) =>
    message.type === 'job.run' && message.jobId === jobId ? [{ node: to.kind === 'node' ? to.nodeId : to.machine, model: message.model }] : []);
  const limit = (n: number) => c.db.update(subscriptions).set({ turnLimit: n }).where(eq(subscriptions.id, plan!.id));
  /* A node that is away: connected nodes are ready in these tests, this one is not. */
  const away = (n: { id: string }) => {
    const ready = (id: NodeIdentity) => !(id.kind === 'node' && id.nodeId === n.id);
    vi.mocked(c.ctx.hub.isReady).mockImplementation(ready);
    vi.mocked(c.ctx.hub.isOnline).mockImplementation(ready);
  };
  const back = () => {
    vi.mocked(c.ctx.hub.isReady).mockReturnValue(true);
    vi.mocked(c.ctx.hub.isOnline).mockReturnValue(true);
  };
  return { ...c, plan: plan!, alpha, beta, says, hire, turn, finish, sentTo, limit, away, back };
}

describe('a Codex turn goes only to a machine whose account runs its model (#2146)', () => {
  it('sends a model only to the node whose account runs it, and a model both run to either', async () => {
    const c = await codexTeam();
    await c.says(c.beta, [PLAIN, STRONG]);
    await c.says(c.alpha, [PLAIN]);
    const stella = await c.hire('Stella', STRONG);
    const strong = await c.turn(stella.id);
    expect(c.sentTo(strong)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    /* The plan's list is what its nodes run together, whichever spoke last. */
    expect((await c.db.select().from(subscriptions).where(eq(subscriptions.id, c.plan.id)))[0]!.models!.map(m => m.id)).toEqual([PLAIN.id, STRONG.id]);
    await c.limit(1);
    const [ana, ben] = [await c.hire('Ana', PLAIN), await c.hire('Ben', PLAIN)];
    /* One place of the department on each machine: Stella holds beta's, so Ana takes alpha's and Ben waits for either. */
    const first = await c.turn(ana.id), second = await c.turn(ben.id);
    expect(c.sentTo(first)).toEqual([{ node: c.alpha.id, model: PLAIN.id }]);
    expect((await c.jobOf(second)).status).toBe('queued');
    await c.finish(strong);
    expect(c.sentTo(second)).toEqual([{ node: c.beta.id, model: PLAIN.id }]);
  });

  it('keeps the turn queued with its reason while the only node that runs its model is full or away, and sends it once when that node can take it', async () => {
    const c = await codexTeam();
    await c.says(c.beta, [PLAIN, STRONG]);
    await c.says(c.alpha, [PLAIN]);
    await c.limit(1);
    const [bea, stella] = [await c.hire('Bea', STRONG), await c.hire('Stella', STRONG)];
    const running = await c.turn(bea.id);
    const waiting = await c.turn(stella.id);
    expect(c.sentTo(running)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    expect((await c.jobOf(waiting)).status).toBe('queued');
    expect(c.sentTo(waiting)).toEqual([]);
    expect(await agentState(c.ctx, stella.id)).toMatchObject({ queued: 1, modelWait: { model: STRONG.id, name: STRONG.name, machines: 1 } });
    /* The node away when the place opens: the turn stays queued, and goes out once the node is back. */
    c.away(c.beta);
    await c.finish(running);
    expect(c.sentTo(waiting)).toEqual([]);
    expect(await agentState(c.ctx, stella.id)).toMatchObject({ queued: 1, modelWait: { model: STRONG.id, machines: 1 } });
    c.back();
    await c.says(c.beta, [PLAIN, STRONG]);
    expect(c.sentTo(waiting)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    await c.says(c.beta, [PLAIN, STRONG]);
    await c.says(c.alpha, [PLAIN]);
    expect(c.sentTo(waiting)).toHaveLength(1);
    expect(await agentState(c.ctx, stella.id)).not.toHaveProperty('modelWait');
  });

  it('follows the accounts when their models switch, even away from the node the agent holds work on', async () => {
    const c = await codexTeam();
    await c.says(c.alpha, [PLAIN, STRONG]);
    await c.says(c.beta, [PLAIN]);
    const stella = await c.hire('Stella', STRONG);
    await c.db.insert(tasks).values({ companyId: c.companyId, departmentId: c.dev.id, assigneeAgentId: stella.id, executorAgentId: stella.id, number: 2146, title: 'Work in progress', status: 'working' });
    const first = await c.turn(stella.id);
    expect(c.sentTo(first)).toEqual([{ node: c.alpha.id, model: STRONG.id }]);
    await c.finish(first);
    await c.says(c.alpha, [PLAIN]);
    await c.says(c.beta, [PLAIN, STRONG]);
    const second = await c.turn(stella.id);
    expect(c.sentTo(second)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    expect((await c.db.select().from(agents).where(eq(agents.id, stella.id)))[0]).toMatchObject({ model: STRONG.id, nodeId: c.beta.id });
  });

  it('sends the original turn before a later arrival of the same model, while a turn of a model both run goes on meanwhile', async () => {
    const c = await codexTeam();
    await c.says(c.beta, [PLAIN, STRONG]);
    await c.says(c.alpha, [PLAIN]);
    await c.limit(1);
    const [bea, fay, lou, pia] = [await c.hire('Bea', STRONG), await c.hire('Fay', STRONG), await c.hire('Lou', STRONG), await c.hire('Pia', PLAIN)];
    const busy = await c.turn(bea.id);
    const original = await c.turn(fay.id);
    const later = await c.turn(lou.id);
    for (const [order, id] of [original, later].entries()) await c.db.update(jobs).set({ createdAt: new Date(1_000 + order) }).where(eq(jobs.id, id));
    const plain = await c.turn(pia.id);
    expect(c.sentTo(plain)).toEqual([{ node: c.alpha.id, model: PLAIN.id }]);
    expect([c.sentTo(original), c.sentTo(later)]).toEqual([[], []]);
    await c.finish(busy);
    expect(c.sentTo(original)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    expect(c.sentTo(later)).toEqual([]);
    await c.finish(original);
    expect(c.sentTo(later)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    expect(c.sentTo(original)).toHaveLength(1);
  });

  it('takes a node that told no list as unknown: no named model goes there while another node told one, every model does while none did', async () => {
    const c = await codexTeam();
    const stella = await c.hire('Stella', STRONG);
    const pia = await c.hire('Pia', null);
    /* No node told a list yet: the plan runs the Default only, as before. */
    const before = await c.turn(stella.id);
    expect(c.sentTo(before)).toEqual([{ node: expect.any(String), model: null }]);
    await c.finish(before);
    await c.says(c.beta, [PLAIN, STRONG]);
    await c.limit(1);
    await c.says(c.alpha, []);
    const named = await c.turn(stella.id);
    expect(c.sentTo(named)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    /* The Default runs on the node that told nothing. */
    const plain = await c.turn(pia.id);
    expect(c.sentTo(plain)).toEqual([{ node: c.alpha.id, model: null }]);
  });

  it('starts an agent\'s program for its window only where its model runs, and counts no such start as a waiting turn', async () => {
    const c = await codexTeam();
    await c.says(c.beta, [PLAIN, STRONG]);
    await c.says(c.alpha, [PLAIN]);
    const stella = await c.hire('Stella', STRONG);
    expect(await placedProgram(c.ctx, stella.id)).toMatchObject({ node: nodeIdentity(c.beta.id), planId: c.plan.id });
    const state = await agentState(c.ctx, stella.id);
    expect(state.queued).toBe(0);
    expect(state).not.toHaveProperty('modelWait');
  });

  it('keeps the turn of an agent with work on its own node for that node while its account has told nothing since the server started, or an empty list', async () => {
    const c = await codexTeam();
    /* The plan's list from before the server started again; since then only beta told its account's list. */
    await c.db.update(subscriptions).set({ models: [PLAIN, STRONG] }).where(eq(subscriptions.id, c.plan.id));
    const stella = await c.hire('Stella', STRONG);
    await c.db.update(agents).set({ nodeId: c.alpha.id }).where(eq(agents.id, stella.id));
    await c.db.insert(tasks).values({ companyId: c.companyId, departmentId: c.dev.id, assigneeAgentId: stella.id, executorAgentId: stella.id, number: 2146, title: 'Work in progress', status: 'working' });
    c.away(c.alpha);
    await c.says(c.beta, [PLAIN, STRONG]);
    const waiting = await c.turn(stella.id);
    expect(c.sentTo(waiting)).toEqual([]);
    expect((await c.db.select().from(agents).where(eq(agents.id, stella.id)))[0]!.nodeId).toBe(c.alpha.id);
    c.back();
    await c.says(c.alpha, [PLAIN, STRONG]);
    expect(c.sentTo(waiting)).toEqual([{ node: c.alpha.id, model: STRONG.id }]);
    await c.finish(waiting);
    /* Its account says an empty list, as one whose list cannot be read does: the agent's work stays where its folder is. */
    await c.says(c.alpha, []);
    const next = await c.turn(stella.id);
    expect(c.sentTo(next)).toEqual([{ node: c.alpha.id, model: STRONG.id }]);
  });

  it('says no model wait for the empty start of a window while the only node that runs the model is full, and says it once a turn of the agent waits', async () => {
    const c = await codexTeam();
    await c.says(c.beta, [PLAIN, STRONG]);
    await c.says(c.alpha, [PLAIN]);
    await c.limit(1);
    const [bea, stella] = [await c.hire('Bea', STRONG), await c.hire('Stella', STRONG)];
    expect(c.sentTo(await c.turn(bea.id))).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    /* Someone opens Stella's window: beta starts her program with an empty turn, which waits for beta's one place. */
    expect(await placedProgram(c.ctx, stella.id)).toMatchObject({ node: nodeIdentity(c.beta.id) });
    await startProgram(c.ctx, nodeIdentity(c.beta.id), stella.id);
    const opened = await agentState(c.ctx, stella.id);
    expect(opened.queued).toBe(1);
    expect(opened).not.toHaveProperty('modelWait');
    await c.turn(stella.id);
    expect(await agentState(c.ctx, stella.id)).toMatchObject({ queued: 2, modelWait: { model: STRONG.id, machines: 1 } });
  });

  it('runs a Claude plan at its limit on its Codex fallback where the model picked there runs, and keeps its own plan, model and effort and the turns that run', async () => {
    const c = await codexTeam();
    await c.says(c.beta, [PLAIN, STRONG]);
    await c.says(c.alpha, [PLAIN]);
    await c.db.update(subscriptions).set({ fallbacks: [{ subscription: c.plan.id, model: null }] }).where(eq(subscriptions.id, c.sub.id));
    await c.db.update(agents).set({ model: 'claude-opus-5-5', effort: 'high' }).where(eq(agents.id, c.agent.id));
    const watching = await enqueueTurn(c.ctx, { companyId: c.companyId, agentId: c.watcher.id, prompt: 'Watch.', createdBy: null });
    const first = await enqueueTurn(c.ctx, { companyId: c.companyId, agentId: c.agent.id, prompt: 'Start work.', createdBy: null });
    expect((await c.jobOf(watching)).status).toBe('running');
    await c.fail(first, usageLimit);
    const bruno = (await c.db.select().from(agents).where(eq(agents.id, c.agent.id)))[0]!;
    expect(bruno).toMatchObject({ subscriptionId: c.plan.id, model: STRONG.id });
    expect((await c.db.select().from(agentFallbacks).where(eq(agentFallbacks.agentId, bruno.id)))[0]).toMatchObject({ homeSubscriptionId: c.sub.id, homeModel: 'claude-opus-5-5', homeEffort: 'high' });
    const [retry] = await c.db.select().from(jobs).where(and(eq(jobs.agentId, bruno.id), eq(jobs.status, 'running')));
    expect(c.sentTo(retry!.id)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    expect(await c.jobOf(watching)).toMatchObject({ status: 'running', subscriptionId: c.sub.id });
  });

  it('starts the one-shot calls of a stage on a node that runs the caller\'s model, outside the turn limit, and says why when none is online', async () => {
    const c = await codexTeam();
    await c.says(c.beta, [PLAIN, STRONG]);
    await c.says(c.alpha, [PLAIN]);
    await c.limit(1);
    const [stella, fay] = [await c.hire('Stella', STRONG), await c.hire('Fay', STRONG)];
    const [task] = await c.db.insert(tasks).values({ companyId: c.companyId, departmentId: c.dev.id, assigneeAgentId: stella.id, executorAgentId: stella.id, number: 2140, title: 'Review', status: 'working' }).returning();
    const own = await c.turn(stella.id);
    await c.db.update(jobs).set({ taskId: task!.id }).where(eq(jobs.id, own));
    expect(c.sentTo(own)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    const caller = { id: own, companyId: c.companyId, agentId: stella.id, agentKind: 'worker' as const, roleKey: 'DEV-BE', departmentId: c.dev.id, skills: [] };
    /* Its turn ran on alpha before the account there changed: the call goes where the model runs now. */
    await c.db.update(jobs).set({ nodeId: c.alpha.id }).where(eq(jobs.id, own));
    await startCalls(c.ctx, caller, { brief: 'Read the diff and say what breaks.' });
    const [call] = await c.db.select().from(jobs).where(and(eq(jobs.kind, 'call'), eq(jobs.subscriptionId, c.plan.id)));
    expect(c.sentTo(call!.id)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    /* The call counts in no turn limit: Fay's turn takes beta's one place once Stella's turn ends, while the call runs. */
    await c.db.update(jobs).set({ status: 'running', startedAt: new Date() }).where(eq(jobs.id, call!.id));
    await c.db.update(jobs).set({ nodeId: c.beta.id }).where(eq(jobs.id, own));
    const waiting = await c.turn(fay.id);
    expect(c.sentTo(waiting)).toEqual([]);
    await c.finish(own);
    expect(c.sentTo(waiting)).toEqual([{ node: c.beta.id, model: STRONG.id }]);
    c.away(c.beta);
    await expect(startCalls(c.ctx, caller, { brief: 'Once more.' })).rejects.toThrow('No machine of your plan that runs GPT-6.2 Astra is online');
  });

  it('runs a persisted named model before any node reports after restart, keeps an unreporting node\'s models on the plan, and drops them once every node reported', async () => {
    const c = await codexTeam();
    await c.db.update(subscriptions).set({ models: [PLAIN, STRONG] }).where(eq(subscriptions.id, c.plan.id));
    const stella = await c.hire('Stella', STRONG);
    /* Neither node has spoken since restart: the persisted named model runs on an online node instead of stalling. */
    const first = await c.turn(stella.id);
    expect(c.sentTo(first)).toEqual([{ node: expect.any(String), model: STRONG.id }]);
    await c.finish(first);
    /* Alpha reports PLAIN while beta has still reported nothing (null): STRONG stays on the plan's list. */
    await c.says(c.alpha, [PLAIN]);
    expect((await c.db.select().from(subscriptions).where(eq(subscriptions.id, c.plan.id)))[0]!.models!.map(m => m.id)).toEqual([PLAIN.id, STRONG.id]);
    /* Once beta also reports PLAIN, no node is unreported anymore, so stale STRONG leaves the plan's list. */
    await c.says(c.beta, [PLAIN]);
    expect((await c.db.select().from(subscriptions).where(eq(subscriptions.id, c.plan.id)))[0]!.models!.map(m => m.id)).toEqual([PLAIN.id]);
  });
});
