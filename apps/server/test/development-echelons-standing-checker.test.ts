import { and, eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agents, jobs, machines, nodes, subscriptions, taskEvents } from '../src/db/schema.js';
import { loadTask, submit } from '../src/modules/tasks/engine.js';
import { standingCheckersRound, tellOfStandingCheckers } from '../src/modules/tasks/standing-checkers.js';
import { BASE, fixture } from './development-echelons-fixture.js';

/* A checker whose plan cannot work now is no checker to hand a stage to while another one can take it (#2454). */

const submitted = { summary: 'Keep totals.', evidence: 'The changed source and tests are on the task branch.', review: { baseCommit: BASE } };
const HOUR_MS = 3_600_000;
const inDays = (days: number) => new Date(Date.now() + days * 86_400_000).toISOString();

type Fixture = Awaited<ReturnType<typeof fixture>>;

/* The Codex plan, which no one of the fixture's own checkers is on, stops: as the program asks for a sign-in again. */
const signedOut = (f: Fixture, id = f.codex.id) => f.db.update(subscriptions).set({ status: 'needs_login' }).where(eq(subscriptions.id, id));

/* The fixture's reviewer moves onto the Codex plan, on a model as strong as the author's, so the plan's state is its own. */
const reviewerOnCodex = (f: Fixture) => f.db.update(agents).set({ subscriptionId: f.codex.id, model: 'gpt-6.1-sol' }).where(eq(agents.id, f.reviewer.id));

/* The turn a checker's stage is waiting on, queued that long ago. */
async function waitingTurn(f: Fixture, agentId: string, subscriptionId: string, ageMs: number) {
  const createdAt = new Date(Date.now() - ageMs);
  await f.db.insert(jobs).values({ companyId: f.task.companyId, agentId, subscriptionId, taskId: f.task.id, kind: 'conversation', prompt: 'Review it.', timeoutMs: 900_000, status: 'queued', createdAt });
}

const lettersTo = async (f: Fixture, agentId: string) =>
  (await f.db.select({ prompt: jobs.prompt }).from(jobs).where(and(eq(jobs.agentId, agentId), eq(jobs.status, 'queued')))).map(row => row.prompt);

describe('a checker whose plan cannot work now (#2454)', () => {
  it('passes over a reviewer of another provider whose plan asks for a sign-in for one that works', async () => {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    await f.hire('Away', 'worker', 'DEV-REV', f.codex.id, 'gpt-6.1-sol');
    await signedOut(f);
    const moved = await submit(f.ctx, f.author.id, f.task.id, submitted);
    expect(moved.task).toMatchObject({ status: 'review', assigneeAgentId: f.reviewer.id });
  });

  it('passes over a reviewer whose plan is at its limit until the limit starts over', async () => {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    await f.hire('Away', 'worker', 'DEV-REV', f.codex.id, 'gpt-6.1-sol');
    const limits = { status: 'rejected' as const, windows: [{ name: 'seven_day', utilization: 1, resetsAt: inDays(4) }] };
    await f.db.update(subscriptions).set({ limits, limitsUpdatedAt: new Date() }).where(eq(subscriptions.id, f.codex.id));
    const moved = await submit(f.ctx, f.author.id, f.task.id, submitted);
    expect(moved.task.assigneeAgentId).toBe(f.reviewer.id);
  });

  it('passes over a reviewer whose plan used its share for tasks until it starts over', async () => {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    await f.hire('Away', 'worker', 'DEV-REV', f.codex.id, 'gpt-6.1-sol');
    const limits = { status: 'allowed' as const, windows: [{ name: 'seven_day', utilization: 0.9, resetsAt: inDays(4) }] };
    await f.db.update(subscriptions).set({ limits, limitsUpdatedAt: new Date(), budget: 80 }).where(eq(subscriptions.id, f.codex.id));
    const moved = await submit(f.ctx, f.author.id, f.task.id, submitted);
    expect(moved.task.assigneeAgentId).toBe(f.reviewer.id);
  });

  it('passes over a reviewer all of whose plan\'s machines are away', async () => {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    await f.hire('Away', 'worker', 'DEV-REV', f.codex.id, 'gpt-6.1-sol');
    const [box] = await f.db.insert(machines).values({ companyId: f.task.companyId, personId: f.codex.ownerPersonId!, machineKey: 'away-machine-0001', hostname: 'away-box' }).returning();
    await f.db.insert(nodes).values({ companyId: f.task.companyId, machineId: box!.id, subscriptionId: f.codex.id, status: 'ready', version: '0.46.5', keyHash: 'away-node-key', lastSeenAt: new Date(Date.now() - 2 * HOUR_MS) });
    const moved = await submit(f.ctx, f.author.id, f.task.id, submitted);
    expect(moved.task.assigneeAgentId).toBe(f.reviewer.id);
  });

  it('still prefers a reviewer of another provider whose plan works', async () => {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    const other = await f.hire('Other provider', 'worker', 'DEV-REV', f.codex.id, 'gpt-6.1-sol');
    const moved = await submit(f.ctx, f.author.id, f.task.id, submitted);
    expect(moved.task.assigneeAgentId).toBe(other.id);
  });

  it('waits, and tells the head who stands and why, when only reviewers whose plans cannot work fit', async () => {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    await reviewerOnCodex(f);
    await signedOut(f);
    const moved = await submit(f.ctx, f.author.id, f.task.id, submitted);
    expect(moved.task).toMatchObject({ status: 'waiting', assigneeAgentId: null });
    expect(await f.detail()).toMatchObject({ echelons: { stage: 'review', phase: 'waiting', ownerAgentId: null } });
    expect(moved.wakes).toHaveLength(1);
    expect(moved.wakes[0]).toMatchObject({ agentId: f.head.id, why: 'blocked' });
    expect(moved.wakes[0]!.text).toContain('Reviewer');
    expect(moved.wakes[0]!.text).toContain('sign-in');
  });

  it('names until when a reviewer that only stands for its limit waits', async () => {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    await reviewerOnCodex(f);
    const until = inDays(4);
    await f.db.update(subscriptions).set({ limits: { status: 'rejected', windows: [{ name: 'seven_day', utilization: 1, resetsAt: until }] }, limitsUpdatedAt: new Date() }).where(eq(subscriptions.id, f.codex.id));
    const moved = await submit(f.ctx, f.author.id, f.task.id, submitted);
    expect(moved.task.assigneeAgentId).toBeNull();
    expect(moved.wakes[0]!.text).toContain(until);
  });

  it('keeps the reviewer the head named, though its plan cannot work now', async () => {
    const f = await fixture({ authorProvider: 'claude' });
    await reviewerOnCodex(f);
    await signedOut(f);
    const moved = await submit(f.ctx, f.author.id, f.task.id, submitted);
    expect(moved.task).toMatchObject({ status: 'review', assigneeAgentId: f.reviewer.id });
  });

  it('keeps the independence of the reviewer: a working author is no reviewer when the only reviewer stands', async () => {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    await f.db.update(agents).set({ skills: [...f.author.skills, ...f.reviewer.skills] }).where(eq(agents.id, f.author.id));
    await reviewerOnCodex(f);
    await signedOut(f);
    const moved = await submit(f.ctx, f.author.id, f.task.id, submitted);
    expect(moved.task.assigneeAgentId).toBeNull();
  });
});

describe('a stage held by a checker whose plan cannot work (#2454)', () => {
  async function heldByStanding() {
    const f = await fixture({ authorProvider: 'claude' });
    await reviewerOnCodex(f);
    await signedOut(f);
    await submit(f.ctx, f.author.id, f.task.id, submitted);
    return f;
  }

  it('is shown to the head once its turn on the task waited over an hour', async () => {
    const f = await heldByStanding();
    await waitingTurn(f, f.reviewer.id, f.codex.id, 2 * HOUR_MS);
    await tellOfStandingCheckers(f.ctx, new Date());
    const letters = await lettersTo(f, f.head.id);
    expect(letters).toHaveLength(1);
    expect(letters[0]).toContain(`#${f.task.number}`);
    expect(letters[0]).toContain('Reviewer');
    expect(letters[0]).toContain('sign-in');
    const notes = await f.db.select({ text: taskEvents.text }).from(taskEvents).where(eq(taskEvents.taskId, f.task.id));
    expect(notes.some(n => n.text?.includes('Reviewer'))).toBe(true);
  });

  it('is shown once, not again each minute', async () => {
    const f = await heldByStanding();
    await waitingTurn(f, f.reviewer.id, f.codex.id, 2 * HOUR_MS);
    await tellOfStandingCheckers(f.ctx, new Date());
    await tellOfStandingCheckers(f.ctx, new Date(Date.now() + 60_000));
    expect(await lettersTo(f, f.head.id)).toHaveLength(1);
  });

  it('is not shown while its turn waited less than an hour', async () => {
    const f = await heldByStanding();
    await waitingTurn(f, f.reviewer.id, f.codex.id, HOUR_MS / 2);
    await tellOfStandingCheckers(f.ctx, new Date());
    expect(await lettersTo(f, f.head.id)).toHaveLength(0);
  });

  it('is not shown when the plan works again', async () => {
    const f = await heldByStanding();
    await waitingTurn(f, f.reviewer.id, f.codex.id, 2 * HOUR_MS);
    await f.db.update(subscriptions).set({ status: 'ready' }).where(eq(subscriptions.id, f.codex.id));
    await tellOfStandingCheckers(f.ctx, new Date());
    expect(await lettersTo(f, f.head.id)).toHaveLength(0);
  });
});

describe('a stage that waits as everyone who fits stands (#2454)', () => {
  async function waitingOnStanding() {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    await reviewerOnCodex(f);
    await signedOut(f);
    await submit(f.ctx, f.author.id, f.task.id, submitted);
    return f;
  }

  it('takes its checker by itself once that checker\'s plan can work again', async () => {
    const f = await waitingOnStanding();
    await f.db.update(subscriptions).set({ status: 'ready' }).where(eq(subscriptions.id, f.codex.id));
    await standingCheckersRound(f.ctx, new Date());
    expect(await loadTask(f.db, f.task.id)).toMatchObject({ status: 'review', assigneeAgentId: f.reviewer.id });
    expect(await f.detail()).toMatchObject({ echelons: { stage: 'review', phase: 'active', ownerAgentId: f.reviewer.id } });
    expect(await lettersTo(f, f.reviewer.id)).toHaveLength(1);
  });

  it('keeps waiting while that plan still cannot work', async () => {
    const f = await waitingOnStanding();
    await standingCheckersRound(f.ctx, new Date());
    expect(await loadTask(f.db, f.task.id)).toMatchObject({ status: 'waiting', assigneeAgentId: null });
  });

  it('leaves a stage that waits for another reason to the head', async () => {
    const f = await fixture({ authorProvider: 'claude', autoReviewer: true });
    await f.db.update(agents).set({ model: 'claude-haiku-5-5' }).where(eq(agents.id, f.reviewer.id));
    await submit(f.ctx, f.author.id, f.task.id, submitted);
    await f.db.update(agents).set({ model: 'claude-opus-5-5' }).where(eq(agents.id, f.reviewer.id));
    await standingCheckersRound(f.ctx, new Date());
    expect(await loadTask(f.db, f.task.id)).toMatchObject({ status: 'waiting', assigneeAgentId: null });
  });
});
