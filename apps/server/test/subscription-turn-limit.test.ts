import { eq } from 'drizzle-orm';
import { expect, it, vi } from 'vitest';
import { agentInbox, agents, jobs, machines, nodes, subscriptions, tasks } from '../src/db/schema.js';
import { INBOX_PROMPT } from '../src/modules/conversation/constants.js';
import { enqueueTurn, openTypedTurn, pump } from '../src/modules/conversation/queue.js';
import { createRoute, departmentStages } from '../src/modules/tasks/echelons-store.js';
import { routeOf } from '../src/modules/tasks/route-records.js';
import { taskWakeOf } from '../src/modules/tasks/wake-state.js';
import { holdsTurnForRoom } from '../src/modules/conversation/subscription-room.js';
import { ownMachine } from '../src/modules/nodes/hub.js';
import { handleNodeMessage } from '../src/modules/nodes/messages.js';
import { BUILTIN } from './builtin.js';
import { failureCompany } from './failure-company.js';

async function plan() {
  const c = await failureCompany();
  const hire = (name: string) => c.hire(name, 'worker', 'DEV-BE', c.dev.id);
  const turn = (agentId: string) =>
    enqueueTurn(c.ctx, { companyId: c.companyId, agentId, prompt: 'Start work.', createdBy: null });
  const patch = (turnLimit: number) => c.app.inject({
    method: 'PATCH', url: `/api/subscriptions/${c.sub.id}`, payload: { turnLimit }, ...c.as(c.ceo),
  });
  const finish = (jobId: string) => handleNodeMessage(c.ctx, BUILTIN, {
    type: 'job.done', jobId, ok: true, sessionId: 'test-session', result: 'Done.', tail: '', error: null,
  });
  const status = async (jobId: string) => (await c.jobOf(jobId)).status;
  const statuses = (jobIds: string[]) => Promise.all(jobIds.map(status));
  /* Sets the order in which the waiting turns arrived. */
  const arrived = async (jobIds: string[]) => {
    for (const [order, id] of jobIds.entries()) await c.db.update(jobs).set({ createdAt: new Date(1_000 + order) }).where(eq(jobs.id, id));
  };
  const team = (size: number) => Promise.all(Array.from({ length: size }, (_, i) => hire(`Worker ${i + 1}`)));
  return { ...c, hire, hireAs: c.hire, turn, patch, finish, status, statuses, arrived, team };
}

let taskNumber = 0;

/* A turn on a task of the employee's own, as the tracker queues it when it gives the task. A report waits a short while. */
async function taskTurn(c: Awaited<ReturnType<typeof plan>>, agentId: string, work: Partial<typeof tasks.$inferInsert>, report?: string) {
  const [task] = await c.db.insert(tasks).values({
    companyId: c.companyId, departmentId: c.dev.id, assigneeAgentId: agentId, executorAgentId: agentId,
    number: ++taskNumber, title: 'Waiting work', ...work,
  }).returning();
  const stages = await departmentStages(c.ctx, c.dev.id);
  await c.db.transaction(tx => createRoute(tx, task!, {}, stages));
  const route = await routeOf(c.db, task!);
  return enqueueTurn(c.ctx, {
    companyId: c.companyId, agentId, taskId: task!.id, prompt: 'Task work.', createdBy: null,
    message: { personId: null, text: 'Task work.', report, taskWake: taskWakeOf(task!, { why: 'assigned', version: task!.version }, route.state) },
  });
}

const urgentTurn = (c: Awaited<ReturnType<typeof plan>>, agentId: string) => taskTurn(c, agentId, { urgent: true });

/* One place on the plan, taken, and three employees to wait for it. */
async function onePlace() {
  const c = await plan();
  expect((await c.patch(1)).statusCode).toBe(200);
  const [busy, first, second, third] = await c.team(4);
  const active = await c.turn(busy!.id);
  return { c, active, first: first!, second: second!, third: third! };
}

/* An urgent turn of the employee's that cannot be sent: its task changes once it waits. */
async function stuckTurn(c: Awaited<ReturnType<typeof plan>>, agentId: string, change: (taskId: string) => Promise<Partial<typeof tasks.$inferInsert>>) {
  const id = await urgentTurn(c, agentId);
  const taskId = (await c.jobOf(id)).taskId!;
  await c.db.update(tasks).set(await change(taskId)).where(eq(tasks.id, taskId));
  return id;
}

it('starts four concurrent turns by default and reports why the fifth waits', async () => {
  const c = await plan();
  const team = await c.team(5);
  const active = await Promise.all(team.slice(0, 4).map(agent => c.turn(agent.id)));
  expect(await Promise.all(active.map(c.status))).toEqual(['running', 'running', 'running', 'running']);
  expect(await c.status(await c.turn(team[4]!.id))).toBe('queued');
  const { state } = (await c.app.inject({ url: `/api/agents/${team[4]!.id}/events`, ...c.as(c.ceo) })).json();
  expect(state).toMatchObject({ queued: 1, memoryWait: false, subscriptionWait: { label: c.sub.label, running: 4, limit: 4 } });
});

it('admits the fifth turn at a custom limit and keeps the sixth waiting', async () => {
  const c = await plan();
  expect((await c.patch(5)).statusCode).toBe(200);
  const team = await c.team(6);
  const first = await Promise.all(team.slice(0, 5).map(agent => c.turn(agent.id)));
  expect(await Promise.all(first.map(c.status))).toEqual(Array(5).fill('running'));
  expect(await c.status(await c.turn(team[5]!.id))).toBe('queued');
});

it('gives a freed place to urgent work first and then to the earliest normal turn', async () => {
  const c = await plan();
  const team = await c.team(7);
  const active: string[] = [];
  for (const agent of team.slice(0, 4)) active.push(await c.turn(agent.id));
  const normal = await c.turn(team[4]!.id);
  const urgent = await urgentTurn(c, team[5]!.id);
  const later = await c.turn(team[6]!.id);
  expect(await Promise.all([normal, urgent, later].map(c.status))).toEqual(['queued', 'queued', 'queued']);
  await c.finish(active[0]!);
  expect(await Promise.all([normal, urgent, later].map(c.status))).toEqual(['queued', 'running', 'queued']);
  await c.finish(active[1]!);
  expect(await Promise.all([normal, urgent, later].map(c.status))).toEqual(['running', 'running', 'queued']);
});

it('orders the turns that can actually go without changing the order within an agent', async () => {
  const c = await plan();
  expect((await c.patch(1)).statusCode).toBe(200);
  const [busy, first, second] = await c.team(3);
  const active = await c.turn(busy!.id);
  const oldest = await c.turn(first!.id);
  const later = await c.turn(second!.id);
  const urgent = await urgentTurn(c, second!.id);
  const arrivals = [oldest, later, urgent];
  for (const [order, id] of arrivals.entries()) {
    await c.db.update(jobs).set({ createdAt: new Date(1_000 + order) }).where(eq(jobs.id, id));
  }
  expect(await Promise.all(arrivals.map(c.status))).toEqual(['queued', 'queued', 'queued']);

  /* The second employee's urgent turn brings it the place; its first turn still goes first. */
  await c.finish(active);
  expect(await Promise.all(arrivals.map(c.status))).toEqual(['queued', 'running', 'queued']);
  await c.finish(later);
  expect(await Promise.all(arrivals.map(c.status))).toEqual(['queued', 'done', 'running']);
  await c.finish(urgent);
  expect(await c.status(oldest)).toBe('running');
});

it('gives a place for the urgent turn that waits behind a low one, and sends the low one first', async () => {
  const { c, active, first, second } = await onePlace();
  const low = await taskTurn(c, first.id, { priority: 'low' });
  const normal = await c.turn(second.id);
  const urgent = await urgentTurn(c, first.id);
  const turns = [low, normal, urgent];
  await c.arrived(turns);

  await c.finish(active);
  expect(await c.statuses(turns)).toEqual(['running', 'queued', 'queued']);
  await c.finish(low);
  expect(await c.statuses(turns)).toEqual(['done', 'queued', 'running']);
});

it('ranks equally urgent employees by the oldest turn of that urgency, not by their first turns', async () => {
  const { c, active, first, second } = await onePlace();
  const normal = await c.turn(first.id);
  const low = await taskTurn(c, second.id, { priority: 'low' });
  const olderUrgent = await urgentTurn(c, second.id);
  const laterUrgent = await urgentTurn(c, first.id);
  const turns = [normal, low, olderUrgent, laterUrgent];
  await c.arrived(turns);

  await c.finish(active);
  expect(await c.statuses(turns)).toEqual(['queued', 'running', 'queued', 'queued']);
});

it.each<{ name: string; stuck: (c: Awaited<ReturnType<typeof plan>>, agentId: string) => Promise<string> }>([
  { name: 'on a closed task', stuck: (c, agentId) => stuckTurn(c, agentId, async () => ({ status: 'done', closedAt: new Date() })) },
  { name: 'on a paused task', stuck: (c, agentId) => stuckTurn(c, agentId, async root => ({ paused: { at: new Date().toISOString(), reason: 'Later.', by: { personId: c.sub.ownerPersonId! }, root } })) },
  { name: 'on a task that comes after an open one', stuck: (c, agentId) => stuckTurn(c, agentId, async () => {
    const [before] = await c.db.insert(tasks).values({ companyId: c.companyId, departmentId: c.dev.id, number: ++taskNumber, title: 'Earlier work' }).returning();
    return { after: [before!.id] };
  }) },
  { name: 'held back to a later time', stuck: async (c, agentId) => {
    const id = await taskTurn(c, agentId, { urgent: true }, 'The checks passed.');
    await c.db.update(jobs).set({ notBefore: new Date(Date.now() + 3_600_000) }).where(eq(jobs.id, id));
    return id;
  } },
])('ranks an employee by an urgent turn that can go, not by an older one $name, which stays waiting', async ({ stuck }) => {
  const { c, active, first, second, third } = await onePlace();
  const low = await taskTurn(c, first.id, { priority: 'low' });
  const older = await stuck(c, first.id);
  const normal = await c.turn(second.id);
  const urgent = await urgentTurn(c, second.id);
  const newer = await urgentTurn(c, first.id);
  const high = await taskTurn(c, third.id, { priority: 'high' });
  const turns = [low, older, normal, urgent, newer, high];
  await c.arrived(turns);

  await c.finish(active);
  expect(await c.statuses(turns)).toEqual(['queued', 'queued', 'running', 'queued', 'queued', 'queued']);
});

it('does not rank an employee by an urgent turn held by the share set for tasks', async () => {
  const { c, active, first, second } = await onePlace();
  const resetsAt = new Date(Date.now() + 3_600_000).toISOString();
  await c.db.update(subscriptions).set({ budget: 50, limits: { status: 'allowed', windows: [{ name: 'five_hour', utilization: 0.8, resetsAt }] }, limitsUpdatedAt: new Date() }).where(eq(subscriptions.id, c.sub.id));
  const words = (agentId: string) => enqueueTurn(c.ctx, { companyId: c.companyId, agentId, prompt: 'A question.', createdBy: c.sub.ownerPersonId });
  const earlier = await words(second.id);
  const later = await words(first.id);
  const urgent = await urgentTurn(c, first.id);
  const turns = [earlier, later, urgent];
  await c.arrived(turns);

  await c.finish(active);
  expect(await c.statuses(turns)).toEqual(['running', 'queued', 'queued']);
});

/* At the plan's limit only an empty start, which opens the saved program, may go. */
it("does not rank an employee by an urgent turn held by the plan's limit", async () => {
  const { c, active, first, second } = await onePlace();
  const start = async (agentId: string) => (await c.db.insert(jobs).values({ companyId: c.companyId, subscriptionId: c.sub.id, agentId, kind: 'conversation', prompt: '', timeoutMs: 1000 }).returning())[0]!.id;
  const urgent = await urgentTurn(c, first.id);
  const earlier = await start(second.id);
  const later = await start(first.id);
  const turns = [urgent, earlier, later];
  await c.arrived(turns);
  const resetsAt = new Date(Date.now() + 3_600_000).toISOString();
  await c.db.update(subscriptions).set({ limits: { status: 'rejected', windows: [{ name: 'five_hour', utilization: 1, resetsAt }] }, limitsUpdatedAt: new Date() }).where(eq(subscriptions.id, c.sub.id));

  await c.finish(active);
  expect(await c.statuses(turns)).toEqual(['queued', 'running', 'queued']);
});

/* An employee switched off sends only what people wrote to it. */
it('does not rank a switched-off employee by an urgent task turn', async () => {
  const { c, active, first, second } = await onePlace();
  const earlier = await c.turn(second.id);
  const later = await c.turn(first.id);
  const urgent = await urgentTurn(c, first.id);
  const turns = [earlier, later, urgent];
  await c.arrived(turns);
  await c.db.update(agents).set({ switchedOffAt: new Date() }).where(eq(agents.id, first.id));

  await c.finish(active);
  expect(await c.statuses(turns)).toEqual(['running', 'queued', 'queued']);
});

it.each([
  /* The first turn takes the waiting inbox turn along. */
  { name: 'unread letters', unread: true, expected: ['running', 'done', 'queued'] },
  { name: 'nothing unread', unread: false, expected: ['queued', 'queued', 'running'] },
])('ranks an employee by its waiting inbox turn only when it would be sent: $name', async ({ unread, expected }) => {
  const { c, active, first, second } = await onePlace();
  const low = await taskTurn(c, first.id, { priority: 'low' });
  const [inbox] = await c.db.insert(jobs).values({ companyId: c.companyId, subscriptionId: c.sub.id, agentId: first.id, kind: 'conversation', prompt: INBOX_PROMPT, inboxWake: true, timeoutMs: 1000 }).returning();
  const normal = await c.turn(second.id);
  if (unread) await c.db.insert(agentInbox).values({ companyId: c.companyId, agentId: first.id, senderKind: 'hornhoof', senderName: 'Hornhoof', kind: 'notification', text: 'News.', jobId: inbox!.id });
  const turns = [low, inbox!.id, normal];
  await c.arrived(turns);

  await c.finish(active);
  expect(await c.statuses(turns)).toEqual(expected);
});

it('gives an urgent waiter the destination place ahead of a normal turn moved onto its plan', async () => {
  const c = await plan();
  const [activeAgent, waiter, moving] = await c.team(3);
  const [destination] = await c.db.insert(subscriptions).values({
    companyId: c.companyId, ownerPersonId: c.sub.ownerPersonId, kind: 'api_key',
    provider: c.sub.provider, label: 'Destination', status: 'ready', turnLimit: 1,
  }).returning();
  for (const agent of [activeAgent!, waiter!]) await c.db.update(agents).set({ subscriptionId: destination!.id }).where(eq(agents.id, agent.id));
  const active = await c.turn(activeAgent!.id);
  const urgent = await urgentTurn(c, waiter!.id);
  expect(await c.status(active)).toBe('running');
  expect(await c.status(urgent)).toBe('queued');
  /* Make a place available while its completion wake has yet to reach the destination queue. */
  await c.db.update(jobs).set({ status: 'done', finishedAt: new Date() }).where(eq(jobs.id, active));
  const beforeDispatch = c.ctx.conversationEffects.beforeDispatch;
  vi.spyOn(c.ctx.conversationEffects, 'beforeDispatch').mockImplementation(async (ctx, id) => {
    if (id !== moving!.id) return beforeDispatch(ctx, id);
    const [moved] = await ctx.db.update(agents).set({ subscriptionId: destination!.id })
      .where(eq(agents.id, id)).returning({ id: agents.id });
    return Boolean(moved);
  });
  const normal = await c.turn(moving!.id);
  await pump(c.ctx, waiter!.id);
  expect(await Promise.all([urgent, normal].map(c.status))).toEqual(['running', 'queued']);
});

it('counts a person-started terminal turn while further agent turns wait', async () => {
  const c = await plan();
  expect((await c.patch(1)).statusCode).toBe(200);
  const [agent, typist, next] = await c.team(3);
  const active = await c.turn(agent!.id);
  expect(await c.status(active)).toBe('running');
  const entered = await openTypedTurn(c.ctx, BUILTIN, typist!.id, 'Words typed by the owner.', c.sub.ownerPersonId);
  expect(entered).not.toBeNull();
  expect(await c.status(entered!.jobId)).toBe('running');
  const waiting = await c.turn(next!.id);
  expect(await c.status(waiting)).toBe('queued');
  await c.finish(active);
  expect(await c.status(waiting)).toBe('queued');
  await c.finish(entered!.jobId);
  expect(await c.status(waiting)).toBe('running');
});

/* The limit holds for each department on its own: one department's turns never take another's places (#2252). */
it("counts only the employee's own department, so another department's turn starts while one is full", async () => {
  const c = await plan();
  const devs = await c.team(5);
  const marketer = await c.hireAs('Marketer', 'worker', 'OPS-WATCH', c.ops.id);
  const active = await Promise.all(devs.slice(0, 4).map(agent => c.turn(agent.id)));
  expect(await Promise.all(active.map(c.status))).toEqual(Array(4).fill('running'));
  expect(await c.status(await c.turn(marketer.id))).toBe('running');
  expect(await c.status(await c.turn(devs[4]!.id))).toBe('queued');
  const { state } = (await c.app.inject({ url: `/api/agents/${devs[4]!.id}/events`, ...c.as(c.ceo) })).json();
  expect(state.subscriptionWait).toEqual({ label: c.sub.label, running: 4, limit: 4 });
});

it('keeps each department to its limit when their turns are taken at once', async () => {
  const c = await plan();
  const devs = await c.team(6);
  const ops = await Promise.all(['Ops 1', 'Ops 2', 'Ops 3', 'Ops 4', 'Ops 5', 'Ops 6'].map(name => c.hireAs(name, 'worker', 'OPS-WATCH', c.ops.id)));
  const turns = await Promise.all([...devs, ...ops].map(agent => c.turn(agent.id)));
  const statuses = await Promise.all(turns.map(c.status));
  expect(statuses.slice(0, 6).filter(status => status === 'running')).toHaveLength(4);
  expect(statuses.slice(6).filter(status => status === 'running')).toHaveLength(4);
});

it('counts employees without a department as a group of their own', async () => {
  const c = await plan();
  const devs = await c.team(4);
  const [loose] = await c.db.insert(agents).values({ companyId: c.companyId, name: 'Loose', kind: 'worker', roleKey: 'DEV-BE', departmentId: null, subscriptionId: c.sub.id, model: '' }).returning();
  const active = await Promise.all(devs.map(agent => c.turn(agent.id)));
  expect(await Promise.all(active.map(c.status))).toEqual(Array(4).fill('running'));
  expect(await c.status(await c.turn(loose!.id))).toBe('running');
});

/* The check under the plan's lock counts the department of the turn's own employee: with the departmentless group full,
   a developer's turn that its placement found room for goes, where a check of the wrong group would hold it. */
it('takes a turn under the lock by its own department while the employees without one are full', async () => {
  const c = await plan();
  const loose = await c.db.insert(agents).values(['Loose 1', 'Loose 2', 'Loose 3', 'Loose 4'].map(name => (
    { companyId: c.companyId, name, kind: 'worker' as const, roleKey: 'DEV-BE', departmentId: null, subscriptionId: c.sub.id, model: '' }
  ))).returning();
  const active = await Promise.all(loose.map(agent => c.turn(agent.id)));
  expect(await Promise.all(active.map(c.status))).toEqual(Array(4).fill('running'));
  const [dev] = await c.team(1);
  expect(await c.status(await c.turn(dev!.id))).toBe('running');
});

it('holds a full department under the plan lock and no other group, however many claims ask at once', async () => {
  const c = await plan();
  const devs = await c.team(5);
  const marketer = await c.hireAs('Marketer', 'worker', 'OPS-WATCH', c.ops.id);
  const [loose] = await c.db.insert(agents).values({ companyId: c.companyId, name: 'Loose', kind: 'worker', roleKey: 'DEV-BE', departmentId: null, subscriptionId: c.sub.id, model: '' }).returning();
  const active = await Promise.all(devs.slice(0, 4).map(agent => c.turn(agent.id)));
  expect(await Promise.all(active.map(c.status))).toEqual(Array(4).fill('running'));
  const held = (agentId: string | null) => c.db.transaction(tx => holdsTurnForRoom(tx, c.sub.id, agentId, BUILTIN, ownMachine(c.ctx.config)));
  expect(await Promise.all([devs[4]!.id, marketer.id, loose!.id, null].map(held))).toEqual([true, false, false, false]);
});

it('excludes running one-shot calls from the conversation ceiling', async () => {
  const c = await plan();
  await c.db.insert(jobs).values({
    companyId: c.companyId, subscriptionId: c.sub.id, kind: 'call', status: 'running',
    prompt: 'One-shot work.', timeoutMs: 1000, startedAt: new Date(),
  });
  const team = await c.team(5);
  const first = await Promise.all(team.slice(0, 4).map(agent => c.turn(agent.id)));
  expect(await Promise.all(first.map(c.status))).toEqual(Array(4).fill('running'));
  expect(await c.status(await c.turn(team[4]!.id))).toBe('queued');
});

it('stores the limit and refuses values outside the supported whole-number range', async () => {
  const c = await plan();
  const kept = await c.patch(5);
  expect(kept.statusCode).toBe(200);
  expect(kept.json().subscription.turnLimit).toBe(5);
  for (const invalid of [0, 1.5, 6]) expect((await c.patch(invalid)).statusCode).toBe(400);
  const listed = await c.app.inject({ url: '/api/subscriptions', ...c.as(c.ceo) });
  expect(listed.json().subscriptions).toContainEqual(expect.objectContaining({ id: c.sub.id, turnLimit: 5 }));
});

async function personalNode(c: Awaited<ReturnType<typeof plan>>, name: string, order: number) {
  const [machine] = await c.db.insert(machines).values({
    companyId: c.companyId, personId: c.sub.ownerPersonId, machineKey: name, role: 'worker',
  }).returning();
  const [node] = await c.db.insert(nodes).values({
    companyId: c.companyId, machineId: machine!.id, subscriptionId: c.sub.id, keyHash: name,
    status: 'ready', version: '0.44.3', createdAt: new Date(order),
  }).returning();
  return node!;
}

it('keeps a separate count for each machine of a personal plan', async () => {
  const c = await plan();
  await c.db.update(subscriptions).set({ kind: 'personal', provider: 'claude' }).where(eq(subscriptions.id, c.sub.id));
  const first = await personalNode(c, 'capacity-first', 1);
  const second = await personalNode(c, 'capacity-second', 2);
  const team = await c.team(5);
  for (const agent of team) await c.db.update(agents).set({ nodeId: first.id }).where(eq(agents.id, agent.id));
  for (const agent of team.slice(0, 4)) expect((await c.jobOf(await c.turn(agent.id))).nodeId).toBe(first.id);
  const sent = await c.jobOf(await c.turn(team[4]!.id));
  expect(sent).toMatchObject({ status: 'running', nodeId: second.id });
  expect(c.sent.mock.calls.some(([where, msg]) => where.kind === 'node' && where.nodeId === second.id && msg.type === 'job.run' && msg.jobId === sent.id)).toBe(true);
});

it('reports a full machine and uses an available alternate while an earlier alternate installs', async () => {
  const c = await plan();
  await c.db.update(subscriptions).set({ kind: 'personal', provider: 'claude', turnLimit: 1 }).where(eq(subscriptions.id, c.sub.id));
  const full = await personalNode(c, 'capacity-full', 1);
  const installing = await personalNode(c, 'capacity-installing', 2);
  const spare = await personalNode(c, 'capacity-spare', 3);
  await c.db.update(machines).set({ goCommit: 'a'.repeat(40), goAt: new Date() }).where(eq(machines.id, installing.machineId));
  await c.db.update(nodes).set({ status: 'needs_setup' }).where(eq(nodes.id, spare.id));
  const [active, next] = await c.team(2);
  for (const member of [active!, next!]) await c.db.update(agents).set({ nodeId: full.id }).where(eq(agents.id, member.id));
  expect(await c.jobOf(await c.turn(active!.id))).toMatchObject({ status: 'running', nodeId: full.id });
  const waiting = await c.turn(next!.id);
  expect(await c.status(waiting)).toBe('queued');
  const state = (await c.app.inject({ url: `/api/agents/${next!.id}/events`, ...c.as(c.ceo) })).json().state;
  expect(state.subscriptionWait).toEqual({ label: c.sub.label, running: 1, limit: 1 });

  await c.db.update(nodes).set({ status: 'ready' }).where(eq(nodes.id, spare.id));
  await pump(c.ctx, next!.id);
  expect(await c.jobOf(waiting)).toMatchObject({ status: 'running', nodeId: spare.id });
});
