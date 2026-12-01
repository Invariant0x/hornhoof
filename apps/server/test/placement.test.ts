import { eq, inArray } from 'drizzle-orm';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { FastifyInstance } from 'fastify';
import { describe, expect, it } from 'vitest';
import { agents, companies, departments, jobs, machineDepartments, machines, nodes as nodeRows, people, personAccess, subscriptions, tasks } from '../src/db/schema.js';
import { only } from '../src/db/selections.js';
import { pump } from '../src/modules/conversation/queue.js';
import { nodeIdentity } from '../src/modules/nodes/hub.js';
import { as, connectNode, invitePerson, listen, setUpCompany, testApp, until, type FakeNode } from './helpers.js';

type Run = { type: 'job.run'; jobId: string; prompt: string; sessionId: string | null };

const MAC = { machineId: 'mac-0001-abcd', hostname: 'dev-mac', os: 'darwin', arch: 'arm64' };
const LAPTOP = { ...MAC, machineId: 'laptop-0002-abcd', hostname: 'dev-laptop' };
const codeOf = (command: string) => command.split('--join ')[1]!;
const hello = { type: 'hello' as const, version: '0.9.0', loggedIn: true, running: [] };

/* The CEO's Claude plan on dev-mac and on dev-laptop, each node online and signed in, and two employees on the plan. */
async function planOnTwoMachines(env: NodeJS.ProcessEnv = {}) {
  const { app, db } = await testApp(env);
  const url = await listen(app);
  const ceo = await setUpCompany(app);
  const connected = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(ceo) })).json();
  const plan = connected.subscriptions[0].id as string;
  const onMac = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code: codeOf(connected.command), ...MAC } })).json();
  const alone = (await app.inject({ method: 'POST', url: '/api/machines/command', ...as(ceo) })).json();
  const laptop = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code: codeOf(alone.command), ...LAPTOP } })).json();
  const added = (await app.inject({ method: 'POST', url: `/api/machines/${laptop.machine.id}/plans`, payload: { subscription: plan }, ...as(ceo) })).json();
  const onLaptop = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code: codeOf(added.command), ...LAPTOP } })).json();
  const nodes = { mac: onMac.nodes[0] as { nodeId: string; key: string }, laptop: onLaptop.nodes[0] as { nodeId: string; key: string } };
  const mac = await connectNode(url, nodes.mac.key);
  mac.send(hello);
  const lap = await connectNode(url, nodes.laptop.key);
  lap.send(hello);
  const [acme] = await db.select().from(companies);
  const [dev] = await db.insert(departments).values({ companyId: acme!.id, templateKey: 'development', roleCode: 'DEV' }).returning();
  const hire = async (name: string) => (await db.insert(agents).values({ companyId: acme!.id, kind: 'worker', name, roleKey: 'DEV-BE', departmentId: dev!.id, model: '', subscriptionId: plan }).returning())[0]!;
  const bruno = await hire('Bruno');
  const vera = await hire('Vera');
  await until(async () => (await state(app, ceo, bruno.id)).ready);
  /* A machine that works for a department, once both nodes of the plan take turns. */
  const worksFor = async (hostname: string, departmentId = dev!.id) => {
    await until(async () => (await db.select().from(nodeRows)).filter(n => n.subscriptionId === plan && n.status === 'ready').length === 2 && app.ctx.hub.isReady(nodeIdentity(nodes.mac.nodeId)) && app.ctx.hub.isReady(nodeIdentity(nodes.laptop.nodeId)));
    const [machine] = await db.select().from(machines).where(eq(machines.hostname, hostname));
    await db.insert(machineDepartments).values({ machineId: machine!.id, departmentId, companyId: acme!.id });
  };
  return { app, db, url, ceo, plan, nodes, mac, lap, bruno, vera, acme: acme!, worksFor };
}

const state = async (app: FastifyInstance, token: string, id: string) => (await app.inject({ url: `/api/agents/${id}/events`, ...as(token) })).json().state;
const write = async (app: FastifyInstance, token: string, id: string, text: string) =>
  expect((await app.inject({ method: 'POST', url: `/api/agents/${id}/messages`, payload: { text }, ...as(token) })).statusCode).toBeLessThan(300);

async function nextRun(node: FakeNode): Promise<Run> {
  const m = await node.next();
  if (m.type !== 'job.run') throw new Error(`Expected job.run, got ${m.type}`);
  return m as Run;
}

const finish = (node: FakeNode, run: Run, sessionId: string) => node.send({ type: 'job.done', jobId: run.jobId, ok: true, sessionId, result: 'ok', tail: '', error: null });

describe('agents of one plan on several machines', () => {
  it('places new work on another node of the same plan while its current node waits for an update', async () => {
    const { app, db, ceo, nodes, mac, lap, bruno } = await planOnTwoMachines({ HORNHOOF_CONTROL_DIR: mkdtempSync(join(tmpdir(), 'hh-placement-drain-')) });
    await db.update(agents).set({ nodeId: nodes.mac.nodeId }).where(eq(agents.id, bruno.id));
    const response = await app.inject({ method: 'POST', url: '/api/nodes/update', headers: { authorization: `Bearer ${nodes.mac.key}` }, payload: {} });
    expect(response.statusCode).toBe(200);
    expect(response.json().ready).toBe(true);
    await write(app, ceo, bruno.id, 'Use the available machine');
    const sent = await nextRun(lap);
    expect(sent.prompt).toContain('Use the available machine');
    expect(mac.queued()).toBe(0);
    expect((await db.select().from(agents).where(eq(agents.id, bruno.id)))[0]!.nodeId).toBe(nodes.laptop.nodeId);
  });

  it.each(['working', 'blocked'] as const)('keeps an employee with a task %s waiting for its own machine through the update, and sends the turn there when it is back', async status => {
    const { app, db, ceo, nodes, mac, lap, bruno } = await planOnTwoMachines({ HORNHOOF_CONTROL_DIR: mkdtempSync(join(tmpdir(), 'hh-placement-drain-')) });
    await db.update(agents).set({ nodeId: nodes.mac.nodeId }).where(eq(agents.id, bruno.id));
    await db.insert(tasks).values({ companyId: bruno.companyId, number: 1, title: 'Checkout API', executorAgentId: bruno.id, assigneeAgentId: bruno.id, status });
    await app.inject({ method: 'POST', url: '/api/nodes/update', headers: { authorization: `Bearer ${nodes.mac.key}` }, payload: {} });
    await write(app, ceo, bruno.id, 'Wait for your own machine');
    expect(await state(app, ceo, bruno.id)).toMatchObject({ ready: true, reason: null, queued: 1, machineDrain: { state: 'restarting' } });
    expect(mac.queued() + lap.queued()).toBe(0);
    expect((await db.select().from(agents).where(eq(agents.id, bruno.id)))[0]!.nodeId).toBe(nodes.mac.nodeId);
    mac.send({ ...hello, version: '0.9.1', boot: { startedAt: '2026-11-04T11:00:00.000Z', machineUpAt: '2026-11-04T09:00:00.000Z', container: 'second' } });
    expect((await nextRun(mac)).prompt).toContain('Wait for your own machine');
    expect(lap.queued()).toBe(0);
  });

  it('queues messages with machineDrain while every node of a plan waits for an update', async () => {
    const { app, ceo, nodes, mac, lap, bruno } = await planOnTwoMachines({ HORNHOOF_CONTROL_DIR: mkdtempSync(join(tmpdir(), 'hh-placement-drain-')) });
    for (const node of [nodes.mac, nodes.laptop]) await app.inject({ method: 'POST', url: '/api/nodes/update', headers: { authorization: `Bearer ${node.key}` }, payload: {} });
    await write(app, ceo, bruno.id, 'Wait for the update');
    expect(await state(app, ceo, bruno.id)).toMatchObject({ ready: true, reason: null, machineDrain: { state: 'restarting' } });
    expect(mac.queued() + lap.queued()).toBe(0);
  });

  it('takes a node through its update without touching its turn: work goes elsewhere, and it takes work again when it is back', async () => {
    const { app, db, ceo, nodes, mac, lap, bruno, vera } = await planOnTwoMachines({ HORNHOOF_CONTROL_DIR: mkdtempSync(join(tmpdir(), 'hh-placement-drain-')) });
    const prepare = async () => (await app.inject({ method: 'POST', url: '/api/nodes/update', headers: { authorization: `Bearer ${nodes.mac.key}` }, payload: {} })).json();
    const boot = (startedAt: string, container: string) => ({ startedAt, machineUpAt: '2026-11-04T09:00:00.000Z', container });
    mac.send({ ...hello, boot: boot('2026-11-04T10:00:00.000Z', 'first') });
    await until(async () => (await db.select().from(nodeRows).where(eq(nodeRows.id, nodes.mac.nodeId)))[0]!.boot?.startedAt === '2026-11-04T10:00:00.000Z');

    await write(app, ceo, bruno.id, 'A long turn');
    const long = await nextRun(mac);
    expect((await prepare())).toMatchObject({ ready: false, drain: { state: 'waiting', turnsLeft: 1 } });

    /* The turn goes on, and the node hears nothing that would stop it. */
    expect((await db.select().from(jobs).where(eq(jobs.id, long.jobId)))[0]).toMatchObject({ status: 'running', error: null });
    expect(mac.queued()).toBe(0);

    /* A new employee's turn goes to the other machine of the plan. */
    await write(app, ceo, vera.id, 'Goes elsewhere');
    finish(lap, await nextRun(lap), 'vera-on-laptop');
    await until(async () => !(await state(app, ceo, vera.id)).busy);
    expect((await db.select().from(agents).where(eq(agents.id, vera.id)))[0]!.nodeId).toBe(nodes.laptop.nodeId);

    /* Its last turn ended, so the installer may replace it. Meanwhile no machine of the plan can take a new turn. */
    finish(mac, long, 'bruno-on-mac');
    await until(async () => (await db.select().from(jobs).where(eq(jobs.id, long.jobId)))[0]!.status === 'done');
    expect((await prepare())).toMatchObject({ ready: true, drain: { state: 'restarting' } });
    lap.close();
    await until(() => !app.ctx.hub.isReady(nodeIdentity(nodes.laptop.nodeId)));
    await write(app, ceo, vera.id, 'Waits for the machine');
    await until(async () => (await state(app, ceo, vera.id)).machineDrain?.state === 'restarting');
    expect(mac.queued()).toBe(0);

    /* The installer replaces it; the new node's first words give it work again. */
    mac.send({ ...hello, version: '0.9.1', boot: boot('2026-11-04T11:00:00.000Z', 'second') });
    const after = await nextRun(mac);
    expect(after.prompt).toContain('Waits for the machine');
    expect((await db.select().from(jobs).where(eq(jobs.id, long.jobId)))[0]!.error).toBeNull();
    expect((await app.inject({ url: '/api/machines', ...as(ceo) })).json().machines.flatMap((m: { drain: unknown }) => m.drain ?? [])).toEqual([]);
  });

  it('starts each new employee on the machine of its plan with the fewest agents, and keeps it there', async () => {
    const { app, db, ceo, nodes, mac, lap, bruno, vera } = await planOnTwoMachines();
    await write(app, ceo, bruno.id, 'Hi');
    const first = await nextRun(mac);
    finish(mac, first, 'bruno-on-mac');
    await until(async () => !(await state(app, ceo, bruno.id)).busy);
    expect((await db.select().from(agents).where(eq(agents.id, bruno.id)))[0]!.nodeId).toBe(nodes.mac.nodeId);

    await write(app, ceo, vera.id, 'Hi');
    finish(lap, await nextRun(lap), 'vera-on-laptop');
    await until(async () => !(await state(app, ceo, vera.id)).busy);
    expect((await db.select().from(agents).where(eq(agents.id, vera.id)))[0]!.nodeId).toBe(nodes.laptop.nodeId);

    await write(app, ceo, bruno.id, 'Again');
    expect((await nextRun(mac)).sessionId).toBe('bruno-on-mac');
    expect(lap.queued()).toBe(0);
  });

  it('starts a new employee on the machine of its plan that its nodes say is freer, though it holds more agents', async () => {
    const { app, db, ceo, nodes, mac, lap, bruno, vera } = await planOnTwoMachines();
    const GIB = 1024 ** 3;
    mac.send({ type: 'load', cpus: 8, load: 7.6, memFree: 1 * GIB, memTotal: 16 * GIB, tests: 1, jobs: 3 });
    lap.send({ type: 'load', cpus: 8, load: 0.4, memFree: 12 * GIB, memTotal: 16 * GIB, tests: 0, jobs: 1 });
    await until(() => app.ctx.hub.loadOf(nodeIdentity(nodes.mac.nodeId))?.load === 7.6 && app.ctx.hub.loadOf(nodeIdentity(nodes.laptop.nodeId)) !== null);
    await db.update(agents).set({ nodeId: nodes.laptop.nodeId }).where(eq(agents.id, bruno.id));
    await write(app, ceo, vera.id, 'Hi');
    finish(lap, await nextRun(lap), 'vera-on-laptop');
    await until(async () => !(await state(app, ceo, vera.id)).busy);
    expect((await db.select().from(agents).where(eq(agents.id, vera.id)))[0]!.nodeId).toBe(nodes.laptop.nodeId);
    expect(mac.queued()).toBe(0);
  });

  it("moves an employee whose machine went away to another of its plan's machines, in a fresh session there", async () => {
    const { app, db, ceo, nodes, mac, lap, bruno } = await planOnTwoMachines();
    await write(app, ceo, bruno.id, 'Hi');
    finish(mac, await nextRun(mac), 'bruno-on-mac');
    await until(async () => !(await state(app, ceo, bruno.id)).busy);
    mac.close();
    await mac.closed;
    await write(app, ceo, bruno.id, 'Are you there?');
    const run = await nextRun(lap);
    expect(run.sessionId).toBeNull();
    expect(run.prompt).toContain('Are you there?');
    expect((await db.select().from(agents).where(eq(agents.id, bruno.id)))[0]!.nodeId).toBe(nodes.laptop.nodeId);
  });

  it('keeps an employee with a task in progress waiting for its own machine, whose folder may hold its work', async () => {
    const { app, db, ceo, url, nodes, mac, lap, bruno } = await planOnTwoMachines();
    await write(app, ceo, bruno.id, 'Hi');
    finish(mac, await nextRun(mac), 'bruno-on-mac');
    await until(async () => !(await state(app, ceo, bruno.id)).busy);
    await db.insert(tasks).values({ companyId: bruno.companyId, number: 1, title: 'Checkout API', executorAgentId: bruno.id, assigneeAgentId: bruno.id, status: 'working' });
    mac.close();
    await mac.closed;
    await until(async () => (await state(app, ceo, bruno.id)).reason === 'machine_offline');
    const back = await connectNode(url, nodes.mac.key);
    back.send(hello);
    await until(async () => (await state(app, ceo, bruno.id)).ready);
    await write(app, ceo, bruno.id, 'Are you there?');
    const run = await nextRun(back);
    expect(lap.queued()).toBe(0);
    expect(run.sessionId).toBe('bruno-on-mac');
    expect(run.prompt).toContain('Are you there?');
    expect((await db.select().from(agents).where(eq(agents.id, bruno.id)))[0]!.nodeId).toBe(nodes.mac.nodeId);
  });

  it('sends the waiting turn of an employee with work in progress to another machine of its plan once its own is disconnected', async () => {
    const { app, db, ceo, plan, nodes, mac, lap, bruno } = await planOnTwoMachines();
    await write(app, ceo, bruno.id, 'Hi');
    finish(mac, await nextRun(mac), 'bruno-on-mac');
    await until(async () => !(await state(app, ceo, bruno.id)).busy);
    await db.insert(tasks).values({ companyId: bruno.companyId, number: 1, title: 'Checkout API', executorAgentId: bruno.id, assigneeAgentId: bruno.id, status: 'working' });
    mac.close();
    await mac.closed;
    await until(async () => (await state(app, ceo, bruno.id)).reason === 'machine_offline');
    /* A turn waits for him, as a task or a timer queues one. */
    await db.insert(jobs).values({ companyId: bruno.companyId, subscriptionId: plan, agentId: bruno.id, kind: 'conversation', prompt: 'Go on with the checkout', timeoutMs: 900000, status: 'queued' });
    const [own] = await db.select(only(nodeRows, 'machineId')).from(nodeRows).where(eq(nodeRows.id, nodes.mac.nodeId));
    expect((await app.inject({ method: 'POST', url: `/api/machines/${own!.machineId}/disconnect`, ...as(ceo) })).statusCode).toBe(204);
    const run = await nextRun(lap);
    expect(run.prompt).toContain('Go on with the checkout');
    expect(run.sessionId).toBeNull();
  });

  it('waits while no machine of the plan can take a turn, and goes out on the first that can', async () => {
    const { app, ceo, url, nodes, mac, lap, bruno } = await planOnTwoMachines();
    mac.close();
    lap.close();
    await Promise.all([mac.closed, lap.closed]);
    await until(async () => (await state(app, ceo, bruno.id)).reason === 'machine_offline');
    const back = await connectNode(url, nodes.laptop.key);
    back.send({ ...hello, loggedIn: false });
    await until(async () => (await state(app, ceo, bruno.id)).reason === 'needs_login');
    back.send({ type: 'status', loggedIn: true, limits: null });
    await until(async () => (await state(app, ceo, bruno.id)).ready);
    await write(app, ceo, bruno.id, 'Hi');
    expect((await nextRun(back)).prompt).toContain('Hi');
  });

  it("opens a new employee's window on the live terminal of the machine its first turn would go to", async () => {
    const { app, ceo, mac, lap, vera } = await planOnTwoMachines();
    expect((await state(app, ceo, vera.id)).terminal).toBe(false);
    mac.send({ ...hello, terminals: true });
    lap.send({ ...hello, terminals: true });
    await until(async () => (await state(app, ceo, vera.id)).terminal === true);
  });

  it('lets go of the machine of an employee moved to a company key, which runs it on the built-in node', async () => {
    const NODE_KEY = 'k'.repeat(40);
    const { app, db, url, ceo, mac, bruno } = await planOnTwoMachines({ NODE_KEY });
    await write(app, ceo, bruno.id, 'Hi');
    finish(mac, await nextRun(mac), 'bruno-on-mac');
    await until(async () => !(await state(app, ceo, bruno.id)).busy);
    const builtin = await connectNode(url, NODE_KEY);
    builtin.send(hello);
    const [key] = await db.select().from(subscriptions).where(eq(subscriptions.kind, 'api_key'));
    await db.update(agents).set({ subscriptionId: key!.id }).where(eq(agents.id, bruno.id));
    await until(async () => (await state(app, ceo, bruno.id)).ready);
    await write(app, ceo, bruno.id, 'On the key now');
    const run = await nextRun(builtin);
    expect(run.sessionId).toBeNull();
    expect((await db.select().from(agents).where(eq(agents.id, bruno.id)))[0]!.nodeId).toBeNull();
    builtin.close();
  });

  it('shows the employee the machine it runs on', async () => {
    const { app, ceo, mac, bruno } = await planOnTwoMachines();
    const card = async () => (await app.inject({ url: `/api/agents/${bruno.id}`, ...as(ceo) })).json();
    expect((await card()).machine).toBeNull();
    await write(app, ceo, bruno.id, 'Hi');
    finish(mac, await nextRun(mac), 'bruno-on-mac');
    await until(async () => (await card()).machine !== null);
    expect((await card()).machine).toMatchObject({ hostname: 'dev-mac' });
  });

  it('shows the orchestrator the machine it runs on', async () => {
    const { app, db, ceo, plan, nodes } = await planOnTwoMachines();
    const org = async () => (await app.inject({ url: '/api/org', ...as(ceo) })).json().orchestrator;
    expect((await org()).machine).toBeNull();
    await db.update(agents).set({ subscriptionId: plan, nodeId: nodes.laptop.nodeId }).where(eq(agents.kind, 'orchestrator'));
    expect((await org()).machine).toMatchObject({ hostname: 'dev-laptop' });
  });
});

describe("a department's employees on the machines that work for it", () => {
  const nodeOf = async (db: Awaited<ReturnType<typeof planOnTwoMachines>>['db'], id: string) => (await db.select().from(agents).where(eq(agents.id, id)))[0]!.nodeId;

  it("sends an employee's turn to its plan's node on a machine of its department, from a node elsewhere too, and keeps it there", async () => {
    const { app, db, ceo, nodes, mac, lap, bruno, worksFor } = await planOnTwoMachines();
    await db.update(agents).set({ nodeId: nodes.mac.nodeId }).where(eq(agents.id, bruno.id));
    await worksFor('dev-laptop');
    await write(app, ceo, bruno.id, 'Work where the department works');
    finish(lap, await nextRun(lap), 'bruno-on-laptop');
    expect(mac.queued()).toBe(0);
    await until(async () => !(await state(app, ceo, bruno.id)).busy);
    expect(await nodeOf(db, bruno.id)).toBe(nodes.laptop.nodeId);
    await write(app, ceo, bruno.id, 'And again');
    expect((await nextRun(lap)).prompt).toContain('And again');
    expect(mac.queued()).toBe(0);
  });

  it('keeps an employee with work in progress on its own node elsewhere there', async () => {
    const { app, db, ceo, nodes, mac, lap, bruno, worksFor } = await planOnTwoMachines();
    await db.update(agents).set({ nodeId: nodes.mac.nodeId }).where(eq(agents.id, bruno.id));
    await db.insert(tasks).values({ companyId: bruno.companyId, number: 1, title: 'Checkout API', executorAgentId: bruno.id, assigneeAgentId: bruno.id, status: 'working' });
    await worksFor('dev-laptop');
    await write(app, ceo, bruno.id, 'Finish it where it is');
    expect((await nextRun(mac)).prompt).toContain('Finish it where it is');
    expect(lap.queued()).toBe(0);
    expect(await nodeOf(db, bruno.id)).toBe(nodes.mac.nodeId);
  });

  it("places an employee of a department no machine works for as before, whatever another department's machines are", async () => {
    const { app, db, ceo, nodes, mac, lap, bruno, acme, worksFor } = await planOnTwoMachines();
    await db.update(agents).set({ nodeId: nodes.mac.nodeId }).where(eq(agents.id, bruno.id));
    const [design] = await db.insert(departments).values({ companyId: acme.id, templateKey: 'design', roleCode: 'DES' }).returning();
    await worksFor('dev-laptop', design!.id);
    await write(app, ceo, bruno.id, 'Stay where you are');
    expect((await nextRun(mac)).prompt).toContain('Stay where you are');
    expect(lap.queued()).toBe(0);
  });

  it("places an employee as before while the owner of its department's machine does not have that department, and on it once they do", async () => {
    const { app, db, ceo, nodes, mac, lap, bruno, acme, worksFor } = await planOnTwoMachines();
    await db.update(agents).set({ nodeId: nodes.mac.nodeId }).where(eq(agents.id, bruno.id));
    const [design] = await db.insert(departments).values({ companyId: acme.id, templateKey: 'design', roleCode: 'DES' }).returning();
    await invitePerson(app, ceo, { name: 'Lia', email: 'lia@acme.com', access: { departments: [design!.id] } });
    const [lia] = await db.select({ id: people.id }).from(people).where(eq(people.name, 'Lia'));
    await db.update(machines).set({ personId: lia!.id }).where(eq(machines.hostname, 'dev-laptop'));
    /* A tick of Development on Lia's laptop from before she came to see Design only. */
    await worksFor('dev-laptop');
    await write(app, ceo, bruno.id, 'Stay where you are');
    /* Wherever the turn goes, it is looked for there once it went. */
    await until(() => mac.queued() + lap.queued() === 1);
    expect([mac.queued(), lap.queued()]).toEqual([1, 0]);
    finish(mac, await nextRun(mac), 'bruno-on-mac');
    await until(async () => !(await state(app, ceo, bruno.id)).busy);
    await db.insert(personAccess).values({ companyId: acme.id, personId: lia!.id, departmentId: (await db.select().from(agents).where(eq(agents.id, bruno.id)))[0]!.departmentId });
    await write(app, ceo, bruno.id, 'Now on the laptop');
    expect((await nextRun(lap)).prompt).toContain('Now on the laptop');
    expect(mac.queued()).toBe(0);
  });

  /* These machines go to Lia, who sees only the departments named: Design, made for her here, unless others are named. */
  const liaOwns = async (s: Awaited<ReturnType<typeof planOnTwoMachines>>, hostnames: string[], named?: string[]) => {
    const [design] = await s.db.insert(departments).values({ companyId: s.acme.id, templateKey: 'design', roleCode: 'DES' }).returning();
    await invitePerson(s.app, s.ceo, { name: 'Lia', email: 'lia@acme.com', access: { departments: named ?? [design!.id] } });
    const [lia] = await s.db.select({ id: people.id }).from(people).where(eq(people.name, 'Lia'));
    await s.db.update(machines).set({ personId: lia!.id }).where(inArray(machines.hostname, hostnames));
    return { lia: lia!, design: design! };
  };

  it('moves an employee off its own node on a machine whose owner lost its department, to another node of its plan', async () => {
    const s = await planOnTwoMachines();
    const { app, db, ceo, nodes, mac, lap, bruno, worksFor } = s;
    await db.update(agents).set({ nodeId: nodes.laptop.nodeId }).where(eq(agents.id, bruno.id));
    await liaOwns(s, ['dev-laptop']);
    /* A tick of Development on Lia's laptop from before she came to see Design only. */
    await worksFor('dev-laptop');
    await write(app, ceo, bruno.id, 'Leave the laptop');
    await until(() => mac.queued() + lap.queued() === 1);
    expect([mac.queued(), lap.queued()]).toEqual([1, 0]);
    finish(mac, await nextRun(mac), 'bruno-on-mac');
    await until(async () => !(await state(app, ceo, bruno.id)).busy);
    expect(await nodeOf(db, bruno.id)).toBe(nodes.mac.nodeId);
  });

  it('sends no turn to machines whose owner lost the department, though the employee has work in progress there, and says it waits for a machine', async () => {
    const s = await planOnTwoMachines();
    const { app, db, ceo, plan, nodes, mac, lap, bruno, acme, worksFor } = s;
    await db.update(agents).set({ nodeId: nodes.laptop.nodeId }).where(eq(agents.id, bruno.id));
    await db.insert(tasks).values({ companyId: bruno.companyId, number: 1, title: 'Checkout API', executorAgentId: bruno.id, assigneeAgentId: bruno.id, status: 'working' });
    const { lia } = await liaOwns(s, ['dev-mac', 'dev-laptop']);
    await worksFor('dev-mac');
    await worksFor('dev-laptop');
    /* A turn waits for him, as a task or a timer queues one, and the queue takes it up. */
    const [turn] = await db.insert(jobs).values({ companyId: bruno.companyId, subscriptionId: plan, agentId: bruno.id, kind: 'conversation', prompt: 'Go on with the checkout', timeoutMs: 900000, status: 'queued' }).returning();
    await pump(app.ctx, bruno.id);
    expect((await db.select(only(jobs, 'status')).from(jobs).where(eq(jobs.id, turn!.id)))[0]).toEqual({ status: 'queued' });
    expect((await state(app, ceo, bruno.id)).reason).toBe('waiting_machine');
    /* Once Lia has the department again, its ticks count and the turn goes to his own node. */
    await db.insert(personAccess).values({ companyId: acme.id, personId: lia.id, departmentId: bruno.departmentId! });
    await pump(app.ctx, bruno.id);
    expect((await nextRun(lap)).prompt).toContain('Go on with the checkout');
    expect(mac.queued()).toBe(0);
  });

  it.each([
    ['works for its department by a tick that counts', 'development', 'development'],
    ['works for no department', 'design', null],
    ["is ticked for another department, which its owner lost", 'development', 'design'],
  ] as const)('keeps an employee on its own node on a machine that %s', async (_, sees, ticked) => {
    const s = await planOnTwoMachines();
    const { app, db, ceo, nodes, mac, lap, bruno, worksFor } = s;
    await db.update(agents).set({ nodeId: nodes.laptop.nodeId }).where(eq(agents.id, bruno.id));
    const dev = bruno.departmentId!;
    const { design } = await liaOwns(s, ['dev-laptop'], sees === 'development' ? [dev] : undefined);
    if (ticked) await worksFor('dev-laptop', ticked === 'development' ? dev : design.id);
    await write(app, ceo, bruno.id, 'Stay on the laptop');
    await until(() => mac.queued() + lap.queued() === 1);
    expect([mac.queued(), lap.queued()]).toEqual([0, 1]);
  });

  it('starts a new employee of a department on its machine, though another of the plan holds fewer', async () => {
    const { app, db, ceo, nodes, mac, lap, bruno, vera, worksFor } = await planOnTwoMachines();
    await db.update(agents).set({ nodeId: nodes.laptop.nodeId }).where(eq(agents.id, vera.id));
    await db.update(agents).set({ nodeId: null }).where(eq(agents.id, bruno.id));
    await worksFor('dev-laptop');
    await write(app, ceo, bruno.id, 'Start on the laptop');
    expect((await nextRun(lap)).prompt).toContain('Start on the laptop');
    expect(mac.queued()).toBe(0);
    expect(await nodeOf(db, bruno.id)).toBe(nodes.laptop.nodeId);
  });
});
