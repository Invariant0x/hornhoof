import { eq } from 'drizzle-orm';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import type { Limits } from '@hornhoof/protocol';
import { agents, jobs, people, subscriptions } from '../src/db/schema.js';
import { heldUntil } from '../src/modules/conversation/limits.js';
import { agentState, pump } from '../src/modules/conversation/queue.js';
import { failureCompany } from './failure-company.js';

const HOUR = 60 * 60_000;

/* A plan with half of it set for task turns, whose week is almost used up. */
const nearlyUsed = (resetsAt: string): Limits => ({ status: 'allowed', windows: [{ name: 'seven_day', utilization: 0.97, resetsAt }] });

describe('the share of a plan set for tasks', () => {
  const plan = (budget: number | null) => ({ budget, limits: nearlyUsed(new Date(Date.now() + HOUR).toISOString()), limitsUpdatedAt: new Date() });

  it.each(['worker', 'head'])('holds a %s past it', kind => {
    expect(heldUntil(plan(50), kind, '')).not.toBeNull();
  });

  it('holds neither the orchestrator past it, nor anyone on a plan with no share set', () => {
    expect(heldUntil(plan(50), 'orchestrator', '')).toBeNull();
    for (const kind of ['worker', 'head']) expect(heldUntil(plan(null), kind, '')).toBeNull();
  });

  it('holds nobody below it', () => {
    for (const kind of ['worker', 'head']) expect(heldUntil(plan(98), kind, '')).toBeNull();
  });
});

/* Bruno and Hana on a plan past its share for tasks, with nowhere else to go. */
async function pastShare() {
  const c = await failureCompany();
  vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout'] });
  onTestFinished(() => { vi.useRealTimers(); });
  await c.db.update(subscriptions).set({ budget: 50, limits: nearlyUsed(new Date(Date.now() + HOUR).toISOString()), limitsUpdatedAt: new Date() }).where(eq(subscriptions.id, c.sub.id));
  const [person] = await c.db.select().from(people).where(eq(people.companyId, c.companyId)).limit(1);
  const waiting = async (agentId: string, prompt: string, createdBy: string | null = null) =>
    (await c.db.insert(jobs).values({ companyId: c.companyId, subscriptionId: c.sub.id, agentId, kind: 'conversation', prompt, createdBy, timeoutMs: 1000, status: 'queued' }).returning())[0]!;
  return { ...c, person: person!, waiting };
}

describe('a plan past its share for tasks', () => {
  it.each([
    { who: 'worker', what: 'a timer' },
    { who: 'worker', what: 'an employee\'s letter' },
    { who: 'head', what: 'a timer' },
    { who: 'head', what: 'an employee\'s letter' },
  ])('keeps $what to a $who waiting', async ({ who }) => {
    const c = await pastShare();
    const agentId = who === 'head' ? c.head.id : c.agent.id;
    const turn = await c.waiting(agentId, 'Check the progress of the task.');
    await pump(c.ctx, agentId);
    expect(await c.jobOf(turn.id)).toMatchObject({ status: 'queued' });
    expect(await agentState(c.ctx, agentId)).toMatchObject({ held: { reason: 'budget' } });
  });

  it.each(['worker', 'head'])("still sends a person's own words to a %s", async who => {
    const c = await pastShare();
    const agentId = who === 'head' ? c.head.id : c.agent.id;
    const words = await c.waiting(agentId, 'How is it going?', c.person.id);
    await pump(c.ctx, agentId);
    expect(await c.jobOf(words.id)).toMatchObject({ status: 'running' });
  });

  it("holds none of the orchestrator's turns", async () => {
    const c = await pastShare();
    const [orchestrator] = await c.db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
    await c.db.update(agents).set({ subscriptionId: c.sub.id }).where(eq(agents.id, orchestrator!.id));
    expect(await agentState(c.ctx, orchestrator!.id)).toMatchObject({ budgetUntil: null });
  });
});
