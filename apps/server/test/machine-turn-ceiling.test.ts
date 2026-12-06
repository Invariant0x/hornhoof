import type { NodeLoad } from '@hornhoof/protocol';
import { and, eq } from 'drizzle-orm';
import { describe, expect, it, vi } from 'vitest';
import { hashToken } from '../src/crypto/tokens.js';
import { agents, departments, machines, nodes, subscriptions, tasks } from '../src/db/schema.js';
import { enqueueTurn } from '../src/modules/conversation/queue.js';
import { holdsTurnForRoom, machineCap } from '../src/modules/conversation/subscription-room.js';
import { ownMachine, type NodeIdentity } from '../src/modules/nodes/hub.js';
import { handleNodeMessage } from '../src/modules/nodes/messages.js';
import { createRoute, departmentStages } from '../src/modules/tasks/echelons-store.js';
import { routeOf } from '../src/modules/tasks/route-records.js';
import { taskWakeOf } from '../src/modules/tasks/wake-state.js';
import { BUILTIN } from './builtin.js';
import { failureCompany } from './failure-company.js';

/* #2309: the limit of a plan's turns is one department's on a machine (#2252), and a machine ran 19 turns of several
   departments on 8 cores, so its checks found no room. A machine runs no more turns at once than its processors and its
   memory allow, of all its plans and departments together; a department's own limit holds below it. */
const GIB = 2 ** 30;
/* What a node says of its machine: 6 cores leave one past a check's five and run 3 turns; 8 cores and 16 GiB run 9. */
const machine = (cpus: number, gib: number): NodeLoad & { at: number } => ({ cpus, load: 0, tests: 0, jobs: 0, memFree: gib * GIB, memTotal: gib * GIB, at: Date.now() });

async function atMachine(load: (NodeLoad & { at: number }) | null, env: NodeJS.ProcessEnv = {}) {
  const c = await failureCompany(env);
  vi.spyOn(c.ctx.hub, 'loadOf').mockReturnValue(load);
  const [sales] = await c.db.insert(departments).values({ companyId: c.companyId, templateKey: 'marketing', roleCode: 'MKT' }).returning();
  const team = (departmentId: string, role: string, size: number) =>
    Promise.all(Array.from({ length: size }, (_, i) => c.hire(`${role} ${i + 1}`, 'worker', role, departmentId)));
  const turn = (agentId: string) => enqueueTurn(c.ctx, { companyId: c.companyId, agentId, prompt: 'Start work.', createdBy: null });
  const status = async (jobId: string) => (await c.jobOf(jobId)).status;
  const finish = (jobId: string) => handleNodeMessage(c.ctx, BUILTIN, { type: 'job.done', jobId, ok: true, sessionId: 'test-session', result: 'Done.', tail: '', error: null });
  /* A turn on a task of the employee's own in its department, as the tracker queues it when it gives the task. */
  const taskTurn = async (agentId: string, work: Partial<typeof tasks.$inferInsert>) => {
    const [task] = await c.db.insert(tasks).values({ companyId: c.companyId, departmentId: c.dev.id, assigneeAgentId: agentId, executorAgentId: agentId, number: ++taskNumber, title: 'Waiting work', ...work }).returning();
    const stages = await departmentStages(c.ctx, c.dev.id);
    await c.db.transaction(tx => createRoute(tx, task!, {}, stages));
    const route = await routeOf(c.db, task!);
    return enqueueTurn(c.ctx, { companyId: c.companyId, agentId, taskId: task!.id, prompt: 'Task work.', createdBy: null, message: { personId: null, text: 'Task work.', taskWake: taskWakeOf(task!, { why: 'assigned', version: task!.version }, route.state) } });
  };
  return { ...c, sales: sales!, team, turn, status, finish, taskTurn };
}

let taskNumber = 0;

/* The computer the server runs on, which its install knows by its host id: its built-in node runs the company's API keys,
   and the node of a person's plan on that computer's row runs the plan's turns, on the same processors and memory. */
async function atServer(said: (node: NodeIdentity) => (NodeLoad & { at: number }) | null) {
  const c = await atMachine(null, { HORNHOOF_HOST_ID: hashToken('hornhoof-host:server-box') });
  vi.mocked(c.ctx.hub.loadOf).mockImplementation(said);
  const [plan] = await c.db.insert(subscriptions).values({ companyId: c.companyId, ownerPersonId: c.sub.ownerPersonId, kind: 'personal', provider: 'claude', label: 'Second plan', status: 'ready' }).returning();
  const [box] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.sub.ownerPersonId, machineKey: 'server-box', role: 'worker' }).returning();
  const [node] = await c.db.insert(nodes).values({ companyId: c.companyId, machineId: box!.id, subscriptionId: plan!.id, keyHash: 'plan-node', status: 'ready', version: '0.44.3' }).returning();
  const keys = await c.team(c.dev.id, 'DEV-BE', 2);
  const sellers = await c.team(c.sales.id, 'MKT-WRITE', 2);
  for (const agent of sellers) await c.db.update(agents).set({ subscriptionId: plan!.id, nodeId: node!.id }).where(eq(agents.id, agent.id));
  const turns = [];
  for (const agent of [keys[0]!, sellers[0]!, keys[1]!, sellers[1]!]) turns.push(await c.turn(agent.id));
  const waits = async () => (await c.app.inject({ url: `/api/agents/${sellers[1]!.id}/events`, ...c.as(c.ceo) })).json().state.subscriptionWait;
  return { ...c, box: box!, turns, waits };
}

describe("a machine's ceiling of turns at once", () => {
  it('holds the turns of two departments on one machine together, and a freed place goes to the one that waits', async () => {
    const c = await atMachine(machine(6, 16));
    const builders = await c.team(c.dev.id, 'DEV-BE', 2);
    const sellers = await c.team(c.sales.id, 'MKT-WRITE', 2);
    const turns = [];
    for (const agent of [builders[0]!, sellers[0]!, builders[1]!, sellers[1]!]) turns.push(await c.turn(agent.id));
    expect(await Promise.all(turns.map(c.status))).toEqual(['running', 'running', 'running', 'queued']);
    const { state } = (await c.app.inject({ url: `/api/agents/${sellers[1]!.id}/events`, ...c.as(c.ceo) })).json();
    expect(state.subscriptionWait, 'the window says the machine is full').toEqual({ label: c.sub.label, running: 3, limit: 3, machine: true });

    await c.finish(turns[0]!);
    expect(await c.status(turns[3]!)).toBe('running');
  });

  it("shares it between the plans of one machine: a place one plan frees goes to another plan's turn that waits", async () => {
    const c = await atMachine(machine(6, 16));
    const [other] = await c.db.insert(subscriptions).values({ companyId: c.companyId, ownerPersonId: c.sub.ownerPersonId, kind: 'api_key', provider: c.sub.provider, label: 'Second plan', status: 'ready' }).returning();
    const builders = await c.team(c.dev.id, 'DEV-BE', 2);
    const sellers = await c.team(c.sales.id, 'MKT-WRITE', 2);
    for (const agent of sellers) await c.db.update(agents).set({ subscriptionId: other!.id }).where(eq(agents.id, agent.id));
    const turns = [];
    for (const agent of [sellers[0]!, sellers[1]!, builders[0]!, builders[1]!]) turns.push(await c.turn(agent.id));
    expect(await Promise.all(turns.map(c.status))).toEqual(['running', 'running', 'running', 'queued']);

    await c.finish(turns[0]!);
    expect(await c.status(turns[3]!), "the first plan's turn takes the place of the second plan's").toBe('running');
  });

  it("holds a plan whose own node said nothing yet under the ceiling the node of another plan on its machine said", async () => {
    const c = await atMachine(null);
    await c.db.update(subscriptions).set({ kind: 'personal', provider: 'claude' }).where(eq(subscriptions.id, c.sub.id));
    const [other] = await c.db.insert(subscriptions).values({ companyId: c.companyId, ownerPersonId: c.sub.ownerPersonId, kind: 'personal', provider: 'claude', label: 'Second plan', status: 'ready' }).returning();
    const [box] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.sub.ownerPersonId, machineKey: 'shared-box', role: 'worker' }).returning();
    const nodeOf = async (subscriptionId: string, key: string) =>
      (await c.db.insert(nodes).values({ companyId: c.companyId, machineId: box!.id, subscriptionId, keyHash: key, status: 'ready', version: '0.44.3' }).returning())[0]!;
    const told = await nodeOf(c.sub.id, 'told');
    const silent = await nodeOf(other!.id, 'silent');
    /* The first plan's node said what the machine has; the second plan's node just came and said nothing yet. */
    vi.mocked(c.ctx.hub.loadOf).mockImplementation(id => (id.kind === 'node' && id.nodeId === told.id ? machine(6, 16) : null));
    const builders = await c.team(c.dev.id, 'DEV-BE', 3);
    const [seller] = await c.team(c.sales.id, 'MKT-WRITE', 1);
    for (const agent of builders) await c.db.update(agents).set({ nodeId: told.id }).where(eq(agents.id, agent.id));
    await c.db.update(agents).set({ subscriptionId: other!.id, nodeId: silent.id }).where(eq(agents.id, seller!.id));
    const turns = [];
    for (const agent of [...builders, seller!]) turns.push(await c.turn(agent.id));
    expect(await Promise.all(turns.map(c.status))).toEqual(['running', 'running', 'running', 'queued']);
    const { state } = (await c.app.inject({ url: `/api/agents/${seller!.id}/events`, ...c.as(c.ceo) })).json();
    expect(state.subscriptionWait, 'the window says the machine is full').toEqual({ label: 'Second plan', running: 3, limit: 3, machine: true });
  });

  it("holds the API keys' turns of the server's built-in node and a plan's turns on the same computer under one ceiling", async () => {
    const c = await atServer(() => machine(6, 16));
    expect(await Promise.all(c.turns.map(c.status))).toEqual(['running', 'running', 'running', 'queued']);
    expect(await c.waits(), 'the window says the machine is full').toEqual({ label: 'Second plan', running: 3, limit: 3, machine: true });
    const cards = (await c.app.inject({ url: '/api/machines', ...c.as(c.ceo) })).json();
    expect(cards.machines.find((m: { id: string }) => m.id === c.box.id).turns, 'its card counts all of them').toEqual({ running: 3, ceiling: 3 });
  });

  it("holds a plan's turns under the ceiling the computer's built-in node said, while the plan's own node said nothing", async () => {
    const c = await atServer(node => (node.kind === 'builtin' ? machine(6, 16) : null));
    expect(await Promise.all(c.turns.map(c.status))).toEqual(['running', 'running', 'running', 'queued']);
    expect(await c.waits(), 'the window says the machine is full').toEqual({ label: 'Second plan', running: 3, limit: 3, machine: true });
  });

  it("says under the plan's lock that the machine is full, whoever's turns fill it", async () => {
    const c = await atMachine(machine(6, 16));
    const builders = await c.team(c.dev.id, 'DEV-BE', 2);
    const [seller, late] = await c.team(c.sales.id, 'MKT-WRITE', 2);
    for (const agent of builders) await c.turn(agent.id);
    const own = ownMachine(c.ctx.config);
    /* The claim is given the machine's ceiling as its node said it: 3 turns on 6 cores. */
    const holds = (agentId: string | null) => holdsTurnForRoom(c.db, c.sub.id, agentId, BUILTIN, own, () => machineCap(c.db, c.ctx.hub, c.ctx.config, BUILTIN, own));
    expect(await holds(seller!.id), 'one place is left').toBe(false);
    await c.turn(seller!.id);
    expect(await Promise.all([late!.id, builders[0]!.id, null].map(holds)), 'asked at once').toEqual([true, true, true]);
  });

  /* The Orchestrator, 01.12: heads and the orchestrator do not wait for hours behind the workers on a full machine. */
  it("puts a head's turn on a full machine ahead of the workers' turns that waited longer", async () => {
    const c = await atMachine(machine(6, 16));
    const builders = await c.team(c.dev.id, 'DEV-BE', 4);
    const turns = [];
    for (const agent of builders) turns.push(await c.turn(agent.id));
    const lead = await c.turn(c.head.id);
    expect(await Promise.all([...turns, lead].map(c.status))).toEqual(['running', 'running', 'running', 'queued', 'queued']);

    await c.finish(turns[0]!);
    expect([await c.status(lead), await c.status(turns[3]!)], "the head's turn takes the place").toEqual(['running', 'queued']);
  });

  /* Urgent work gets the next place first, as released (#2233): a head's ordinary turn does not take it, also where only the
     department's own limit is full, on a machine that said nothing of its processors. */
  it("keeps urgent work of a worker ahead of a head's ordinary turn where the department's limit is full", async () => {
    const c = await atMachine(null);
    await c.db.update(subscriptions).set({ turnLimit: 2 }).where(eq(subscriptions.id, c.sub.id));
    const builders = await c.team(c.dev.id, 'DEV-BE', 3);
    const running = [await c.turn(builders[0]!.id), await c.turn(builders[1]!.id)];
    const lead = await c.turn(c.head.id);
    const urgent = await c.taskTurn(builders[2]!.id, { urgent: true });
    expect(await Promise.all([lead, urgent].map(c.status))).toEqual(['queued', 'queued']);

    await c.finish(running[0]!);
    expect([await c.status(urgent), await c.status(lead)], 'the urgent turn takes the place').toEqual(['running', 'queued']);
  });

  it("puts a head's ordinary turn on a full machine ahead of a worker's turn on work of high priority", async () => {
    const c = await atMachine(machine(6, 16));
    const builders = await c.team(c.dev.id, 'DEV-BE', 4);
    const turns = [];
    for (const agent of builders.slice(0, 3)) turns.push(await c.turn(agent.id));
    const high = await c.taskTurn(builders[3]!.id, { priority: 'high' });
    const lead = await c.turn(c.head.id);
    expect(await Promise.all([high, lead].map(c.status))).toEqual(['queued', 'queued']);

    await c.finish(turns[0]!);
    expect([await c.status(lead), await c.status(high)], "the head's turn takes the place").toEqual(['running', 'queued']);
  });

  it("puts the orchestrator's turn of another plan ahead of the workers of the plan that freed the place", async () => {
    const c = await atMachine(machine(6, 16));
    const [other] = await c.db.insert(subscriptions).values({ companyId: c.companyId, ownerPersonId: c.sub.ownerPersonId, kind: 'api_key', provider: c.sub.provider, label: 'Second plan', status: 'ready' }).returning();
    const [found] = await c.db.select().from(agents).where(and(eq(agents.companyId, c.companyId), eq(agents.kind, 'orchestrator')));
    const orchestrator = found ?? (await c.db.insert(agents).values({ companyId: c.companyId, name: 'Orla', kind: 'orchestrator', subscriptionId: other!.id, model: '' }).returning())[0]!;
    await c.db.update(agents).set({ subscriptionId: other!.id }).where(eq(agents.id, orchestrator.id));
    const builders = await c.team(c.dev.id, 'DEV-BE', 4);
    const turns = [];
    for (const agent of builders) turns.push(await c.turn(agent.id));
    const lead = await c.turn(orchestrator.id);
    expect(await Promise.all([...turns, lead].map(c.status))).toEqual(['running', 'running', 'running', 'queued', 'queued']);

    await c.finish(turns[0]!);
    expect([await c.status(lead), await c.status(turns[3]!)], "the orchestrator's turn takes the place").toEqual(['running', 'queued']);
  });

  it("shows the machine's ceiling and its running turns on its card, and none for a machine that said nothing", async () => {
    const c = await atMachine(machine(6, 16));
    const builders = await c.team(c.dev.id, 'DEV-BE', 2);
    for (const agent of builders) await c.turn(agent.id);
    const card = async () => (await c.app.inject({ url: '/api/machines', ...c.as(c.ceo) })).json().builtin;
    expect((await card()).turns).toEqual({ running: 2, ceiling: 3 });

    vi.mocked(c.ctx.hub.loadOf).mockReturnValue(null);
    expect((await card()).turns).toBeNull();
  });

  it("keeps a department's own limit below the ceiling as it was", async () => {
    const c = await atMachine(machine(8, 16));
    await c.db.update(subscriptions).set({ turnLimit: 2 }).where(eq(subscriptions.id, c.sub.id));
    const builders = await c.team(c.dev.id, 'DEV-BE', 3);
    const [seller] = await c.team(c.sales.id, 'MKT-WRITE', 1);
    const turns = [];
    for (const agent of [...builders, seller!]) turns.push(await c.turn(agent.id));
    expect(await Promise.all(turns.map(c.status))).toEqual(['running', 'running', 'queued', 'running']);
  });

  it('leaves a machine that tells nothing of its processors as it was: only the limit of each department', async () => {
    const c = await atMachine(null);
    const builders = await c.team(c.dev.id, 'DEV-BE', 5);
    const sellers = await c.team(c.sales.id, 'MKT-WRITE', 4);
    const turns = [];
    for (const agent of [...sellers, ...builders]) turns.push(await c.turn(agent.id));
    expect(await Promise.all(turns.map(c.status))).toEqual([...Array(8).fill('running'), 'queued']);
  });
});
