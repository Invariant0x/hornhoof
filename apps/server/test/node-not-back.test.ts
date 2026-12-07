/* A node that stopped for an update and does not come back, as one a firewall keeps from its machine's front, shows on
   its machine's card and is signalled to Operations once: the node itself cannot say it. */
import { asc, eq } from 'drizzle-orm';
import type { FastifyInstance } from 'fastify';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import type { NodeStopReason } from '@hornhoof/protocol';
import { agents, companies, departments, jobs, nodes, subscriptions } from '../src/db/schema.js';
import { minuteRound } from '../src/modules/agents/timers.js';
import { nodeIdentity } from '../src/modules/nodes/hub.js';
import { as, connectNode, listen, setUpCompany, testApp, until } from './helpers.js';

/* No ping comes in a test, so no node is dropped for a pong that came late on a busy machine. */
const NODE_PING_MS = '2147483647';
const NODE_KEY = 'k'.repeat(40);
const MINUTE = 60_000;
const STOPPED = Date.parse('2026-11-24T10:00:00.000Z');
const UP = '2026-11-24T06:00:00.000Z';
const STARTED = '2026-11-24T08:00:00.000Z';
const boot = (startedAt: string) => ({ startedAt, machineUpAt: UP, container: 'c1' });
const hello = (startedAt: string) => ({ type: 'hello' as const, version: '0.45.3', loggedIn: true, running: [], boot: boot(startedAt) });

/* The company with its built-in node, an Operations employee on it, and the CEO's Claude plan on a made-up machine. */
async function world() {
  const { app, db } = await testApp({ NODE_PING_MS, NODE_KEY });
  onTestFinished(() => app.close());
  app.ctx.startedAt = new Date(STOPPED - 60 * MINUTE);
  app.ctx.clock = () => STOPPED;
  const url = await listen(app);
  const ceo = await setUpCompany(app);
  const [company] = await db.select().from(companies);
  const [apiKey] = await db.select().from(subscriptions);
  const builtin = await connectNode(url, NODE_KEY);
  builtin.send({ type: 'hello', version: '0.45.3', loggedIn: true, running: [] });
  await until(async () => (await db.select().from(subscriptions))[0]!.status === 'ready');
  const [ops] = await db.insert(departments).values({ companyId: company!.id, templateKey: 'operations', roleCode: 'OPS' }).returning();
  const [rob] = await db.insert(agents).values({ companyId: company!.id, kind: 'worker', name: 'Rob', roleKey: 'OPS-FIX', departmentId: ops!.id, model: '', subscriptionId: apiKey!.id }).returning();
  const connected = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(ceo) })).json();
  const code = (connected.command as string).split('--join ')[1];
  const joined = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code, machineId: 'linux-0003-abcd', hostname: 'worker-3', os: 'linux', arch: 'x86_64' } })).json();
  const key = joined.nodes[0].key as string;
  const row = async () => (await db.select().from(nodes).where(eq(nodes.machineId, joined.machine.id)))[0]!;
  const turns = () => db.select().from(jobs).where(eq(jobs.agentId, rob!.id)).orderBy(asc(jobs.createdAt));
  return { app, db, url, ceo, key, row, turns };
}

type World = Awaited<ReturnType<typeof world>>;

/* The node comes, says it stops for this reason, and goes. */
async function stopsFor(w: World, reason: NodeStopReason, startedAt = STARTED, stopped = STOPPED) {
  const node = await connectNode(w.url, w.key);
  node.send(hello(startedAt));
  await until(async () => (await w.row()).boot?.startedAt === startedAt);
  node.send({ type: 'node.stopping', startedAt, exit: { kind: 'planned', reason, startedAt, at: new Date(stopped).toISOString(), log: '' } });
  await until(async () => (await w.row()).boot?.stopped?.kind === 'planned');
  await gone(w, node);
}

async function gone(w: World, node: Awaited<ReturnType<typeof connectNode>>) {
  node.close();
  const { id } = await w.row();
  await until(async () => !w.app.ctx.hub.isOnline(nodeIdentity(id)));
}

const notBackOn = async (app: FastifyInstance, token: string) => {
  const answer = await app.inject({ url: '/api/machines', ...as(token) });
  expect(answer.statusCode).toBe(200);
  return answer.json().machines[0].notBack;
};
const at = (w: World, minutes: number) => {
  w.app.ctx.clock = () => STOPPED + minutes * MINUTE;
};
const round = (w: World) =>
  minuteRound(w.app.ctx, new Date(w.app.ctx.clock()), what => err => {
    throw err instanceof Error ? err : new Error(`${what}: ${String(err)}`);
  });

describe('a node that stopped for an update and has not come back', () => {
  it.each(['hornhoof_update', 'node_update'] as const)('shows on its machine after 5 minutes when it stopped for %s, until it is back', async reason => {
    const w = await world();
    await stopsFor(w, reason);
    at(w, 4.9);
    expect(await notBackOn(w.app, w.ceo)).toBeUndefined();
    at(w, 5);
    expect(await notBackOn(w.app, w.ceo)).toEqual([{ provider: 'claude', since: new Date(STOPPED).toISOString() }]);
    const back = await connectNode(w.url, w.key);
    back.send(hello('2026-11-24T10:06:00.000Z'));
    await until(async () => (await notBackOn(w.app, w.ceo)) === undefined);
  });

  it.each(['program_update', 'stopped', 'server_restart'] as const)('says nothing of a node that stopped for %s', async reason => {
    const w = await world();
    await stopsFor(w, reason);
    at(w, 60);
    expect(await notBackOn(w.app, w.ceo)).toBeUndefined();
  });

  it('says nothing of a node that only lost its connection', async () => {
    const w = await world();
    const node = await connectNode(w.url, w.key);
    node.send(hello(STARTED));
    await until(async () => (await w.row()).boot?.startedAt === STARTED);
    await gone(w, node);
    at(w, 60);
    expect(await notBackOn(w.app, w.ceo)).toBeUndefined();
  });

  it('counts from when the server came back, as the time it was off is not the node\'s', async () => {
    const w = await world();
    await stopsFor(w, 'hornhoof_update');
    w.app.ctx.startedAt = new Date(STOPPED + 20 * MINUTE);
    at(w, 24);
    expect(await notBackOn(w.app, w.ceo)).toBeUndefined();
    at(w, 25);
    expect(await notBackOn(w.app, w.ceo)).toMatchObject([{ since: new Date(STOPPED).toISOString() }]);
  });

  it('tells Operations once each time, and screens when it shows and when it goes', async () => {
    const w = await world();
    const told = vi.spyOn(w.app.ctx.bus, 'publish');
    const nudges = () => told.mock.calls.filter(([, message]) => message.type === 'requests' && 'machines' in message).length;
    await stopsFor(w, 'hornhoof_update');
    await round(w);
    expect(await w.turns()).toEqual([]);
    expect(nudges()).toBe(0);
    at(w, 6);
    await round(w);
    await round(w);
    expect(nudges()).toBe(1);
    const turns = await w.turns();
    expect(turns).toHaveLength(1);
    expect(turns[0]!.prompt).toContain('worker-3');
    expect(turns[0]!.prompt).toContain('claude');
    expect(turns[0]!.prompt).toContain('has not come back');
    expect(turns[0]!.prompt).toContain('_nodes');

    /* Back, and stopped for the next update some time later: a new spell. */
    const back = await connectNode(w.url, w.key);
    back.send(hello('2026-11-24T10:07:00.000Z'));
    await until(async () => (await w.row()).boot?.stopped === undefined);
    await round(w);
    expect(nudges()).toBe(2);
    await gone(w, back);
    await stopsFor(w, 'node_update', '2026-11-24T10:08:00.000Z', STOPPED + 9 * MINUTE);
    at(w, 30);
    await round(w);
    expect(await w.turns()).toHaveLength(2);
  });
});
