import { eq, isNull } from 'drizzle-orm';
import type { FastifyInstance, FastifyRequest } from 'fastify';
import { describe, expect, it } from 'vitest';
import { orchestratorHeaders } from '../src/auth/internal.js';
import { agents, departments, machines, nodeCodes, nodes, people, subscriptions } from '../src/db/schema.js';
import { hashToken } from '../src/crypto/tokens.js';
import { departmentsOfMachines } from '../src/modules/departments/machines.js';
import { identify } from '../src/modules/nodes/socket.js';
import { as, connectNode, invitePerson, listen, setUpCompany, testApp, until } from './helpers.js';

/* A plan's state, which follows its nodes. */
const planStatus = async (app: FastifyInstance, planId: string) => (await app.ctx.db.select({ status: subscriptions.status }).from(subscriptions).where(eq(subscriptions.id, planId)))[0]!.status;

/* Two synthetic computers of the CEO's: alpha keeps the plan's node that works, beta the one whose install was lost. */
const ALPHA = { machineId: 'mac-2403-alpha', hostname: 'alpha-box', os: 'darwin', arch: 'arm64' };
const BETA = { machineId: 'mac-2403-beta', hostname: 'beta-box', os: 'linux', arch: 'x86_64' };

type Joined = { machine: { id: string }; nodes: { nodeId: string; subscriptionId: string | null; key: string }[] };

const codeOf = (command: string) => command.split('--join ')[1]!;
const join = (app: FastifyInstance, command: string, machine: typeof ALPHA) => app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code: codeOf(command), ...machine } });
/* What a node's key opens: the node it belongs to, or nothing. */
async function keyOpens(app: FastifyInstance, key: string): Promise<string | null> {
  const id = await identify(app.ctx, { headers: { authorization: `Bearer ${key}` } } as unknown as FastifyRequest);
  return id?.kind === 'node' ? id.nodeId : null;
}

/* One Codex plan of the CEO's on alpha, connected and ready, and on beta, joined with a key and never connected since, as
   Operations found it on #2359. An employee works on each node, and beta works for Development. */
async function lostOnBeta() {
  const { app, db } = await testApp();
  const url = await listen(app);
  const ceo = await setUpCompany(app);
  const connect = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['codex'] }, ...as(ceo) })).json();
  const planId = connect.subscriptions[0].id as string;
  const alpha = (await join(app, connect.command, ALPHA)).json() as Joined;
  const working = alpha.nodes[0]!;
  const socket = await connectNode(url, working.key);
  socket.send({ type: 'hello', version: '0.9.0', loggedIn: true, running: [] });
  const row = async (nodeId: string) => (await db.select().from(nodes).where(eq(nodes.id, nodeId)))[0]!;
  await until(async () => (await row(working.nodeId)).status === 'ready');
  const bare = (await app.inject({ method: 'POST', url: '/api/machines/command', ...as(ceo) })).json();
  const beta = (await join(app, bare.command, BETA)).json() as Joined;
  const add = (await app.inject({ method: 'POST', url: `/api/machines/${beta.machine.id}/plans`, payload: { subscription: planId }, ...as(ceo) })).json();
  const lost = ((await join(app, add.command, BETA)).json() as Joined).nodes.find(n => n.subscriptionId === planId)!;
  const [company] = await db.select({ companyId: machines.companyId }).from(machines).where(eq(machines.id, beta.machine.id));
  const [dev] = await db.insert(departments).values({ companyId: company!.companyId, templateKey: 'development', roleCode: 'DEV' }).returning();
  expect((await app.inject({ method: 'PATCH', url: `/api/machines/${beta.machine.id}`, payload: { departments: [dev!.id] }, ...as(ceo) })).statusCode).toBe(200);
  const hire = async (name: string, nodeId: string) =>
    (await db.insert(agents).values({ companyId: company!.companyId, name, kind: 'worker', roleKey: 'DEV-BE', departmentId: dev!.id, subscriptionId: planId, nodeId, model: '' }).returning())[0]!;
  const ana = await hire('Ana', working.nodeId);
  const ben = await hire('Ben', lost.nodeId);
  /* The orchestrator and a head of the company, each acting for the CEO. */
  const [owner] = await db.select({ id: people.id }).from(people).where(eq(people.isOwner, true));
  const [orchestrator] = await db.select({ id: agents.id }).from(agents).where(eq(agents.kind, 'orchestrator'));
  const [head] = await db.insert(agents).values({ companyId: company!.companyId, departmentId: dev!.id, kind: 'head', name: 'Dev head', model: '' }).returning();
  const forCeo = (agentId: string) => ({ headers: orchestratorHeaders(owner!.id, agentId) });
  const restore = (who: object = as(ceo), machineId = beta.machine.id, plan = planId) => app.inject({ method: 'POST', url: `/api/machines/${machineId}/plans/${plan}/restore`, ...who });
  const codes = () => db.select().from(nodeCodes).where(isNull(nodeCodes.usedAt));
  return { app, db, url, ceo, planId, alpha, working, socket, beta, lost, dev: dev!, ana, ben, row, restore, codes, companyId: company!.companyId,
    orchestrator: forCeo(orchestrator!.id), head: forCeo(head!.id) };
}

describe('the owner installs a lost node of a personal plan again on one machine (#2403)', () => {
  it('gives a command for that machine, ends the old key at once, and the join takes the node back under its own id', async () => {
    const c = await lostOnBeta();
    expect(await keyOpens(c.app, c.lost.key)).toBe(c.lost.nodeId);
    const ticksBefore = (await departmentsOfMachines(c.db, c.companyId)).get(c.beta.machine.id);
    const res = await c.restore();
    expect(res.statusCode).toBe(201);
    expect(res.json()).toMatchObject({ id: expect.any(String), command: expect.stringContaining('--join '), expiresAt: expect.any(String) });
    expect(await keyOpens(c.app, c.lost.key)).toBeNull();
    expect(await c.row(c.lost.nodeId)).toMatchObject({ keyHash: null, status: 'needs_login', machineId: c.beta.machine.id, subscriptionId: c.planId });
    /* Its node on alpha keeps the plan ready. */
    expect(await planStatus(c.app, c.planId)).toBe('ready');
    /* Another machine runs it no command of this one. */
    expect((await join(c.app, res.json().command, ALPHA)).json().error.reason).toBe('other_machine');
    const back = await join(c.app, res.json().command, BETA);
    expect(back.statusCode).toBe(200);
    expect((back.json() as Joined).nodes).toEqual([expect.objectContaining({ nodeId: c.lost.nodeId, subscriptionId: c.planId })]);
    expect(await keyOpens(c.app, (back.json() as Joined).nodes[0]!.key)).toBe(c.lost.nodeId);
    /* The plan's node on alpha works on as it did, and both employees and beta's department stay. */
    expect(await c.row(c.working.nodeId)).toMatchObject({ status: 'ready', keyHash: hashToken(c.working.key) });
    expect(c.app.ctx.hub.isOnline({ kind: 'node', nodeId: c.working.nodeId })).toBe(true);
    expect(await keyOpens(c.app, c.working.key)).toBe(c.working.nodeId);
    expect((await c.db.select().from(agents).where(eq(agents.id, c.ana.id)))[0]!.nodeId).toBe(c.working.nodeId);
    expect((await c.db.select().from(agents).where(eq(agents.id, c.ben.id)))[0]!.nodeId).toBe(c.lost.nodeId);
    expect((await departmentsOfMachines(c.db, c.companyId)).get(c.beta.machine.id)).toEqual(ticksBefore);
    expect(ticksBefore).toEqual([c.dev.id]);
  });

  it('puts a plan whose only node with a key was the lost one back to waiting for a machine, until the join', async () => {
    const c = await lostOnBeta();
    const only = (await c.app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(c.ceo) })).json().subscriptions[0].id as string;
    const add = (await c.app.inject({ method: 'POST', url: `/api/machines/${c.beta.machine.id}/plans`, payload: { subscription: only }, ...as(c.ceo) })).json();
    expect((await join(c.app, add.command, BETA)).statusCode).toBe(200);
    expect(await planStatus(c.app, only)).toBe('needs_login');
    const res = await c.restore(as(c.ceo), c.beta.machine.id, only);
    expect(res.statusCode).toBe(201);
    expect(await planStatus(c.app, only)).toBe('waiting_machine');
    expect((await join(c.app, res.json().command, BETA)).statusCode).toBe(200);
    expect(await planStatus(c.app, only)).toBe('needs_login');
    expect(await planStatus(c.app, c.planId)).toBe('ready');
  });

  it('refuses another person, a head acting for the owner, a plan that is not on the machine and a connected node, and changes nothing then', async () => {
    const c = await lostOnBeta();
    const oleg = await invitePerson(c.app, c.ceo, { name: 'Oleg', email: 'oleg@example.com', access: { whole: true } });
    const other = (await c.app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(c.ceo) })).json().subscriptions[0].id as string;
    const before = { lost: await c.row(c.lost.nodeId), working: await c.row(c.working.nodeId), codes: (await c.codes()).length };
    const refusals = [
      [await c.restore(as(oleg)), 403, 'not_owner'],
      /* A head never gets a command with a code: it would reach the head's own conversation. */
      [await c.restore(c.head), 403, 'not_owner'],
      [await c.restore(as(c.ceo), c.beta.machine.id, other), 404, 'node_unknown'],
      [await c.restore(as(c.ceo), c.alpha.machine.id), 409, 'node_connected'],
      [await c.restore(as(c.ceo), '00000000-0000-4000-8000-000000002403'), 404, 'machine_unknown'],
    ] as const;
    for (const [res, status, reason] of refusals) expect([res.statusCode, res.json().error.reason]).toEqual([status, reason]);
    expect(await c.row(c.lost.nodeId)).toEqual(before.lost);
    expect(await c.row(c.working.nodeId)).toEqual(before.working);
    expect((await c.codes()).length).toBe(before.codes);
    expect(await keyOpens(c.app, c.lost.key)).toBe(c.lost.nodeId);
    expect(await keyOpens(c.app, c.working.key)).toBe(c.working.nodeId);
  });

  /* A command for the plan given before the press, made for no machine, takes only a plan with no node that has a key: the
     press ends the plan's last key, so that command ends with it rather than coming alive on any computer it is run on. */
  it('ends an earlier command for the plan that names no machine, so it takes the plan nowhere after the press', async () => {
    const c = await lostOnBeta();
    const gamma = { machineId: 'mac-2403-gamma', hostname: 'gamma-box', os: 'linux', arch: 'x86_64' };
    const connect = (await c.app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(c.ceo) })).json();
    const only = connect.subscriptions[0].id as string;
    const add = (await c.app.inject({ method: 'POST', url: `/api/machines/${c.beta.machine.id}/plans`, payload: { subscription: only }, ...as(c.ceo) })).json();
    expect((await join(c.app, add.command, BETA)).statusCode).toBe(200);
    const onGamma = async () => {
      const res = await join(c.app, connect.command, gamma);
      return [res.statusCode, res.json().error?.reason];
    };
    /* While the plan's node on beta has a key, the command from before takes nothing. */
    expect(await onGamma()).toEqual([410, 'code_used']);
    expect((await c.restore(as(c.ceo), c.beta.machine.id, only)).statusCode).toBe(201);
    expect(await onGamma()).toEqual([410, 'code_used']);
    expect(await c.db.select({ id: nodes.id }).from(nodes).where(eq(nodes.subscriptionId, only))).toHaveLength(1);
  });

  /* Each half of the pair is the caller's own on its own: a node of another person's plan on the owner's machine, and a node
     of one's own plan on another person's machine, keep their keys, as do a plan that was removed and a machine that was. */
  it('refuses a node whose machine or plan is not the caller\'s own, a plan that is no personal one or was removed and a removed machine, and keeps their keys', async () => {
    const c = await lostOnBeta();
    const oleg = await invitePerson(c.app, c.ceo, { name: 'Oleg', email: 'oleg@example.com', access: { whole: true } });
    const olegs = (await c.app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(oleg) })).json().subscriptions[0].id as string;
    const key = 'synthetic-node-key-2403';
    const [onCeos] = await c.db.insert(nodes).values({ companyId: c.companyId, machineId: c.beta.machine.id, subscriptionId: olegs, keyHash: hashToken(key) }).returning();
    const codes = (await c.codes()).length;
    const refusals = [
      /* The machine is the CEO's, the plan Oleg's: neither of them may end that node's key. */
      [await c.restore(as(c.ceo), c.beta.machine.id, olegs), 403, 'not_owner'],
      [await c.restore(as(oleg), c.beta.machine.id, olegs), 403, 'not_owner'],
    ] as const;
    for (const [res, status, reason] of refusals) expect([res.statusCode, res.json().error.reason]).toEqual([status, reason]);
    expect(await c.row(onCeos!.id)).toEqual(onCeos);
    expect(await keyOpens(c.app, key)).toBe(onCeos!.id);
    expect((await c.codes()).length).toBe(codes);

    for (const change of [{ removedAt: new Date() }, { kind: 'api_key' as const }]) {
      await c.db.update(subscriptions).set(change).where(eq(subscriptions.id, c.planId));
      const refused = await c.restore();
      expect([refused.statusCode, refused.json().error.reason]).toEqual([404, 'subscription_unknown']);
      await c.db.update(subscriptions).set({ removedAt: null, kind: 'personal' }).where(eq(subscriptions.id, c.planId));
    }
    await c.db.update(machines).set({ revokedAt: new Date() }).where(eq(machines.id, c.beta.machine.id));
    const removedMachine = await c.restore();
    expect([removedMachine.statusCode, removedMachine.json().error.reason]).toEqual([404, 'machine_unknown']);
    expect(await keyOpens(c.app, c.lost.key)).toBe(c.lost.nodeId);
    expect((await c.codes()).length).toBe(codes);
  });

  it('gives a new command at each press and ends the one before, after an expired command and after an install that never connected', async () => {
    const c = await lostOnBeta();
    const first = (await c.restore()).json();
    /* The orchestrator acting for the owner gets the command as with every install command, to give it to the owner. */
    const second = await c.restore(c.orchestrator);
    expect(second.statusCode).toBe(201);
    expect(second.json().command).toContain('--join ');
    expect((await join(c.app, first.command, BETA)).json().error.reason).toBe('code_used');
    /* The install from the newest command joins and never connects: pressed again, its key ends too. */
    const failed = ((await join(c.app, second.json().command, BETA)).json() as Joined).nodes[0]!;
    expect(failed.nodeId).toBe(c.lost.nodeId);
    const third = await c.restore();
    expect(third.statusCode).toBe(201);
    expect(await keyOpens(c.app, failed.key)).toBeNull();
    /* A command that expired is pressed again as well. */
    await c.db.update(nodeCodes).set({ expiresAt: new Date(Date.now() - 1000) }).where(eq(nodeCodes.codeHash, hashToken(codeOf(third.json().command))));
    const fourth = await c.restore();
    expect(fourth.statusCode).toBe(201);
    const back = ((await join(c.app, fourth.json().command, BETA)).json() as Joined).nodes[0]!;
    expect(back.nodeId).toBe(c.lost.nodeId);
    expect(await c.row(c.working.nodeId)).toMatchObject({ status: 'ready', keyHash: hashToken(c.working.key) });
  });
});
