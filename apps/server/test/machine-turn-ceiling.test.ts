import type { NodeLoad } from '@hornhoof/protocol';
import { and, asc, eq } from 'drizzle-orm';
import { describe, expect, it, vi } from 'vitest';
import { hashToken } from '../src/crypto/tokens.js';
import { agents, departments, jobs, machines, nodes, subscriptions, tasks } from '../src/db/schema.js';
import { enqueueTurn } from '../src/modules/conversation/queue.js';
import { holdsTurnForRoom, machineCap } from '../src/modules/conversation/subscription-room.js';
import { ownMachine, type NodeIdentity } from '../src/modules/nodes/hub.js';
import { tellOfMachinesLow } from '../src/modules/nodes/machine-low-signal.js';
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

  it('lowers the ceiling to 1 under high disk IO pressure or NVMe heat without stopping running turns, and restores after hysteresis', async () => {
    let now = Date.parse('2026-11-20T12:00:00.000Z');
    const c = await atMachine(null);
    c.ctx.clock = () => now;
    vi.spyOn(c.ctx.hub, 'report').mockImplementation((_id, next) => {
      vi.mocked(c.ctx.hub.loadOf).mockReturnValue({ ...next, at: now });
    });
    const report = async (extra: Partial<NodeLoad>) => {
      await handleNodeMessage(c.ctx, BUILTIN, {
        type: 'load',
        cpus: 6,
        load: 0,
        tests: 0,
        jobs: 0,
        memFree: 16 * GIB,
        memTotal: 16 * GIB,
        ...extra,
      });
    };

    /* Unavailable sensors (macOS) and readings just below tempWarn (76.4 C vs 76.5 C) keep the ceiling of 3. */
    await report({ ioPressure: { state: 'unavailable' }, diskTemp: { state: 'unavailable' } });
    const builders = await c.team(c.dev.id, 'DEV-BE', 4);
    const t0 = await c.turn(builders[0]!.id);
    const t1 = await c.turn(builders[1]!.id);
    await report({
      ioPressure: { state: 'measured', some: { avg10: 25, avg60: 50 }, full: { avg10: 15, avg60: 20 } },
      diskTemp: { state: 'measured', celsius: 76.4, maxCelsius: 83.5, critCelsius: 86.5 },
    });
    expect((await c.app.inject({ url: '/api/machines', ...c.as(c.ceo) })).json().builtin.turns).toEqual({
      running: 2,
      ceiling: 3,
    });

    /* Heavy IO stall (some 68 %, full 54 %) and hot NVMe (81.4 C at 83.5 C max) lower ceiling to 1; running 2 turns go on, 3rd waits. */
    now += 20_000;
    await report({
      ioPressure: { state: 'measured', some: { avg10: 60, avg60: 68, avg300: 68 }, full: { avg10: 51, avg60: 54, avg300: 54 } },
      diskTemp: { state: 'measured', celsius: 81.4, maxCelsius: 83.5, critCelsius: 86.5 },
    });
    const t2 = await c.turn(builders[2]!.id);
    expect(await Promise.all([t0, t1, t2].map(c.status))).toEqual(['running', 'running', 'queued']);
    const throttled = (await c.app.inject({ url: '/api/machines', ...c.as(c.ceo) })).json().builtin.turns;
    expect(throttled).toMatchObject({
      running: 2,
      ceiling: 1,
      throttle: { baseCeiling: 3, ioFullPct: 54, tempCelsius: 81.4, tempLimitCelsius: 83.5 },
    });

    /* Finish one running turn so 1 turn runs at ceiling 1; queue a head turn and an urgent worker turn, then finish the last running turn: urgent goes first. */
    await c.finish(t0);
    expect(await c.status(t2), '1 running turn still fills ceiling 1').toBe('queued');
    const headTurn = await c.turn(c.head.id);
    const urgentTurn = await c.taskTurn(builders[3]!.id, { urgent: true });
    await c.finish(t1);
    expect(await Promise.all([urgentTurn, headTurn, t2].map(c.status))).toEqual(['running', 'queued', 'queued']);

    /* Deadband (full 16 % > 12 % clear) holds ceiling at 1; calm (full 6 %, temp 70 C) holds until 60 s, then restores 3 and starts queued turns. */
    now += 20_000;
    await report({
      ioPressure: { state: 'measured', some: { avg10: 18, avg60: 22 }, full: { avg10: 14, avg60: 16 } },
      diskTemp: { state: 'measured', celsius: 74.5, maxCelsius: 83.5, critCelsius: 86.5 },
    });
    expect(await Promise.all([headTurn, t2].map(c.status))).toEqual(['queued', 'queued']);

    now += 20_000;
    const calm: Partial<NodeLoad> = {
      ioPressure: { state: 'measured', some: { avg10: 5, avg60: 8 }, full: { avg10: 3, avg60: 6 } },
      diskTemp: { state: 'measured', celsius: 70, maxCelsius: 83.5, critCelsius: 86.5 },
    };
    await report(calm);
    now += 30_000;
    await report(calm);
    expect(await Promise.all([headTurn, t2].map(c.status)), 'still inside 60 s hysteresis hold').toEqual(['queued', 'queued']);

    now += 30_000;
    await report(calm);
    expect(await Promise.all([urgentTurn, headTurn, t2].map(c.status)), 'restored ceiling 3 starts waiting turns').toEqual([
      'running',
      'running',
      'running',
    ]);
  });

  it('sends Operations one signal per disk-pressure episode and no repeats across a long episode', async () => {
    let now = Date.parse('2026-11-20T14:00:00.000Z');
    const c = await atMachine(null);
    c.ctx.clock = () => now;
    vi.spyOn(c.ctx.hub, 'isOnline').mockReturnValue(true);

    const [ops] = await c.db.insert(departments).values({ companyId: c.companyId, templateKey: 'operations', roleCode: 'OPS' }).returning();
    const [fixer] = await c.db
      .insert(agents)
      .values({ companyId: c.companyId, kind: 'worker', name: 'Rob', roleKey: 'OPS-FIX', departmentId: ops!.id, model: '', subscriptionId: c.sub.id })
      .returning();
    const [plan] = await c.db
      .insert(subscriptions)
      .values({ companyId: c.companyId, ownerPersonId: c.sub.ownerPersonId, kind: 'personal', provider: 'claude', label: 'Worker plan', status: 'ready' })
      .returning();
    const [box] = await c.db
      .insert(machines)
      .values({ companyId: c.companyId, personId: c.sub.ownerPersonId, hostname: 'alpha-box', machineKey: 'alpha-box', role: 'worker' })
      .returning();
    const [workerNode] = await c.db
      .insert(nodes)
      .values({ companyId: c.companyId, machineId: box!.id, subscriptionId: plan!.id, keyHash: 'alpha-node', status: 'ready', version: '0.46.0' })
      .returning();

    const setLoad = (full60: number, celsius: number, workerHot = false) => {
      vi.mocked(c.ctx.hub.loadOf).mockImplementation(node => {
        if (node.kind === 'node' && node.nodeId === workerNode!.id) {
          return {
            ...machine(8, 16),
            at: now,
            ioPressure: { state: 'unavailable' },
            diskTemp: workerHot ? { state: 'measured', celsius: 80.5, maxCelsius: null, critCelsius: null } : { state: 'unavailable' },
          };
        }
        return {
          ...machine(8, 16),
          at: now,
          ioPressure: { state: 'measured', some: { avg10: full60, avg60: full60 }, full: { avg10: full60, avg60: full60 } },
          diskTemp: { state: 'measured', celsius, maxCelsius: 83.5, critCelsius: 86.5 },
        };
      });
    };
    const opsTurns = () =>
      c.db
        .select()
        .from(jobs)
        .where(and(eq(jobs.agentId, fixer!.id), eq(jobs.kind, 'conversation')))
        .orderBy(asc(jobs.createdAt));

    /* Long episode spanning 20 minutes and fluctuating severity sends exactly one Operations turn. */
    setLoad(54, 81.4);
    await tellOfMachinesLow(c.ctx);
    expect(await opsTurns()).toHaveLength(1);
    expect((await opsTurns())[0]!.prompt).toContain('81.4');

    now += 5 * 60_000;
    setLoad(35, 79.5);
    await tellOfMachinesLow(c.ctx);
    now += 15 * 60_000;
    setLoad(58, 82.1);
    await tellOfMachinesLow(c.ctx);
    expect(await opsTurns()).toHaveLength(1);

    /* Recover for > 60 s, then start a second episode (plus a registered worker machine): Operations hears once per new episode. */
    now += 60_000;
    setLoad(4, 68);
    await tellOfMachinesLow(c.ctx);
    now += 65_000;
    setLoad(4, 68);
    await tellOfMachinesLow(c.ctx);

    now += 60_000;
    setLoad(52, 70, true);
    await tellOfMachinesLow(c.ctx);
    const allTurns = await opsTurns();
    expect(allTurns).toHaveLength(3);
    expect(allTurns.some(t => t.prompt.includes('machine alpha-box'))).toBe(true);
  });
  it('keeps one disk-pressure episode, its signal and its calm hold across a node that drops and comes back', async () => {
    let now = Date.parse('2026-11-20T16:00:00.000Z');
    const c = await atMachine(null);
    c.ctx.clock = () => now;
    vi.spyOn(c.ctx.hub, 'isOnline').mockReturnValue(true);
    const [ops] = await c.db.insert(departments).values({ companyId: c.companyId, templateKey: 'operations', roleCode: 'OPS' }).returning();
    const [fixer] = await c.db
      .insert(agents)
      .values({ companyId: c.companyId, kind: 'worker', name: 'Rob', roleKey: 'OPS-FIX', departmentId: ops!.id, model: '', subscriptionId: c.sub.id })
      .returning();
    const opsTurns = () => c.db.select().from(jobs).where(and(eq(jobs.agentId, fixer!.id), eq(jobs.kind, 'conversation')));
    const pressure = (full60: number, some60: number): Partial<NodeLoad> => ({
      ioPressure: { state: 'measured', some: { avg10: some60, avg60: some60 }, full: { avg10: full60, avg60: full60 } },
      diskTemp: { state: 'unavailable' },
    });
    /* Each word is said at the fake clock's now; null is a node that dropped and says nothing. */
    const say = (extra: Partial<NodeLoad> | null) => vi.mocked(c.ctx.hub.loadOf).mockReturnValue(extra && { ...machine(8, 16), ...extra, at: now });
    const turns = async () => (await c.app.inject({ url: '/api/machines', ...c.as(c.ceo) })).json().builtin.turns;

    /* Some 65 % with full 10 % lowers 9 to 5, and Operations hears once, of the some figure that crossed its threshold. */
    say(pressure(10, 65));
    await tellOfMachinesLow(c.ctx);
    expect(await opsTurns()).toHaveLength(1);
    expect((await opsTurns())[0]!.prompt).toContain('disk IO pressure some avg60 65% (full 10%)');
    expect((await turns()).ceiling).toBe(5);

    /* The node drops under the load and comes back still loaded: the same episode, no second signal. */
    now += 20_000;
    say(null);
    await tellOfMachinesLow(c.ctx);
    now += 20_000;
    say(pressure(52, 66));
    await tellOfMachinesLow(c.ctx);
    expect(await opsTurns()).toHaveLength(1);
    expect((await turns()).ceiling).toBe(1);

    /* Calm for 30 s, a drop, calm again: the hold counts from the first calm report and restores 9 only at 60 s. */
    now += 20_000;
    say(pressure(4, 8));
    expect((await turns()).ceiling).toBe(1);
    now += 30_000;
    say(null);
    await tellOfMachinesLow(c.ctx);
    now += 20_000;
    say(pressure(4, 8));
    expect((await turns()).ceiling, '50 s of calm').toBe(1);
    now += 10_000;
    say(pressure(4, 8));
    const restored = await turns();
    expect(restored.ceiling, '60 s of calm').toBe(9);
    expect(restored.throttle).toBeUndefined();
    expect(await opsTurns()).toHaveLength(1);
  });
});
