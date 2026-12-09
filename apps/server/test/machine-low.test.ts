import type { DiskReport } from '@hornhoof/protocol';
import { asc, eq } from 'drizzle-orm';
import type { FastifyInstance } from 'fastify';
import { createHash } from 'node:crypto';
import { isDeepStrictEqual } from 'node:util';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { agents, companies, departments, jobs, subscriptions, tasks } from '../src/db/schema.js';
import { orchestratorHeaders } from '../src/auth/internal.js';
import { minuteRound } from '../src/modules/agents/timers.js';
import { budgetUse } from '../src/modules/nodes/machine-disk.js';
import { createTask } from '../src/modules/tasks/engine.js';
import { as, connectNode, listen, nextOf, setUpCompany, testApp, until, type FakeNode } from './helpers.js';
import { invitePerson } from './helpers-company.js';

/* No ping comes in a test, so no node is dropped for a pong that came late on a busy machine. */
const NODE_PING_MS = '2147483647';
const GB = 1e9;
const LOW_SINCE = '2026-11-20T10:00:00.000Z';
/* A made-up machine's disk: 40 GB free of 500, under the 50 GB it needs for heavy work after cleaning 8 GB itself. */
const DISK: DiskReport = {
  total: 500 * GB,
  free: 40 * GB,
  parts: { images: 60 * GB, volumes: 30 * GB, buildCache: 20 * GB, workingCopies: 12 * GB, recordings: 2 * GB, checkTemp: 5 * GB },
  threshold: 50 * GB,
  low: { since: LOW_SINCE },
  cleaned: [{ part: 'checkTemp', bytes: 8 * GB, at: '2026-11-20T09:59:00.000Z' }],
};
const ROOMY: DiskReport = { ...DISK, free: 120 * GB, low: null };
const load = (disk?: DiskReport) => ({ type: 'load' as const, cpus: 8, load: 1, memFree: 8 * GB, memTotal: 16 * GB, tests: 0, jobs: 0, ...(disk ? { disk } : {}) });

type Card = { id: string; hostname: string | null; owner: { id: string; name: string } | null; since: string; disk: DiskReport; names: Record<string, string> };

/* Bob's machine worker-1, joined with his own plan and connected, and Carol, who sees one department only. */
async function bobsMachine(env: Record<string, string> = {}) {
  const { app, db } = await testApp({ NODE_PING_MS, ...env });
  onTestFinished(() => app.close());
  const url = await listen(app);
  const ceo = await setUpCompany(app);
  const bob = await invitePerson(app, ceo, { name: 'Bob', email: 'bob@example.com', access: { whole: true } });
  const [acme] = await db.select().from(companies);
  const [sales] = await db.insert(departments).values({ companyId: acme!.id, templateKey: 'sales', roleCode: 'SAL' }).returning();
  const carol = await invitePerson(app, ceo, { name: 'Carol', email: 'carol@example.com', access: { departments: [sales!.id] } });
  const connected = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(bob) })).json();
  const code = (connected.command as string).split('--join ')[1];
  const joined = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code, machineId: 'linux-0001-abcd', hostname: 'worker-1', os: 'linux', arch: 'x86_64' } })).json();
  const node = await connectNode(url, joined.nodes[0].key as string);
  node.send({ type: 'hello', version: '0.41.0', loggedIn: true, running: [], load: load(ROOMY) });
  const me = (await app.inject({ url: '/api/me', ...as(bob) })).json();
  return { app, db, ceo, bob, carol, node, machine: joined.machine.id as string, bobId: (me.person?.id ?? me.id) as string };
}

/* Bob's machine worker-2 with his Claude and Codex plans, each with its node connected and saying nothing of its disk yet. */
async function twoPlans() {
  const { app } = await testApp({ NODE_PING_MS });
  onTestFinished(() => app.close());
  const url = await listen(app);
  const ceo = await setUpCompany(app);
  const connected = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude', 'codex'] }, ...as(ceo) })).json();
  const plans = connected.subscriptions as { id: string; provider: string }[];
  const code = (connected.command as string).split('--join ')[1];
  const joined = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code, machineId: 'linux-0002-abcd', hostname: 'worker-2', os: 'linux', arch: 'x86_64' } })).json();
  const nodes = joined.nodes as { key: string; subscriptionId?: string; subscription?: string }[];
  const plug = async (provider: string) => {
    const plan = plans.find(p => p.provider === provider)!.id;
    const node = await connectNode(url, nodes.find(n => (n.subscriptionId ?? n.subscription) === plan)!.key);
    node.send({ type: 'hello', version: '0.41.0', loggedIn: true, running: [], load: load() });
    return { plan, node };
  };
  return { app, ceo, claude: await plug('claude'), codex: await plug('codex') };
}

const cardsOf = async (app: FastifyInstance, token: string): Promise<Card[]> => {
  const answer = await app.inject({ url: '/api/requests', ...as(token) });
  expect(answer.statusCode).toBe(200);
  return answer.json().machinesLow ?? [];
};
const diskOn = async (app: FastifyInstance, token: string) => (await app.inject({ url: '/api/machines', ...as(token) })).json().machines[0]?.load?.disk;
const says = async (app: FastifyInstance, token: string, node: FakeNode, disk: DiskReport) => {
  node.send(load(disk));
  /* The server says it back in the schema's own order of keys, so the two are compared as values. */
  await until(async () => isDeepStrictEqual(await diskOn(app, token), disk));
};

describe("a machine's disk", () => {
  it('shows on its card as its node says it: the total, the free space and Hornhoof’s share by part', async () => {
    const { app, ceo, bob, node } = await bobsMachine();
    await says(app, ceo, node, ROOMY);
    expect(await diskOn(app, ceo)).toEqual(ROOMY);
    expect(await diskOn(app, bob)).toEqual(ROOMY);
  });

  it("adds up what each node measures in its own folder, and names each node's working folders by its plan, the biggest first", async () => {
    const { app, ceo, claude, codex } = await twoPlans();
    const own = { workingCopies: 12 * GB, recordings: 2 * GB, checkTemp: 5 * GB };
    claude.node.send({ ...load({ ...ROOMY, parts: { images: 60 * GB, volumes: 50 * GB, ...own } }), tests: 1 });
    codex.node.send({ ...load({ ...ROOMY, parts: { images: 60 * GB, volumes: 50 * GB, workingCopies: 20 * GB, checkTemp: GB }, cleaned: [] }), tests: 2 });
    /* Both nodes' words are in once the machine counts the tests of both. */
    const machine = async () => (await app.inject({ url: '/api/machines', ...as(ceo) })).json().machines[0];
    await until(async () => (await machine())?.load?.tests === 3);
    const shown = await machine();
    expect(shown.load.disk.parts).toEqual({ images: 60 * GB, volumes: 50 * GB, workingCopies: 32 * GB, recordings: 2 * GB, checkTemp: 6 * GB });
    expect(shown.folders).toEqual([{ plan: codex.plan, bytes: 20 * GB }, { plan: claude.plan, bytes: 12 * GB }]);
  });

  it('shows nothing of the disk of a node too old to say it', async () => {
    const { app, ceo, node } = await bobsMachine();
    node.send(load());
    await until(async () => (await diskOn(app, ceo)) === undefined);
    expect(await cardsOf(app, ceo)).toEqual([]);
  });
});

describe('the card of a machine short of disk space', () => {
  it('comes to its owner and the CEO while the node is low, with the numbers, and to nobody else', async () => {
    const { app, ceo, bob, carol, node, machine, bobId } = await bobsMachine();
    await says(app, ceo, node, ROOMY);
    expect(await cardsOf(app, ceo)).toEqual([]);

    await says(app, ceo, node, DISK);
    const card: Card = { id: machine, hostname: 'worker-1', owner: { id: bobId, name: 'Bob' }, since: LOW_SINCE, disk: DISK, names: {} };
    expect(await cardsOf(app, ceo)).toEqual([card]);
    expect(await cardsOf(app, bob)).toEqual([card]);
    expect(await cardsOf(app, carol)).toEqual([]);
  });

  it("names the company's employees whose work the node keeps, and no one it does not know", async () => {
    const { app, db, ceo, node } = await bobsMachine();
    const [employee] = await db.select({ id: agents.id, name: agents.name }).from(agents).limit(1);
    const elsewhere = '00000000-0000-4000-8000-000000000001';
    const kept: NonNullable<DiskReport['kept']> = [
      { part: 'workingCopies', agent: employee!.id, path: 'hornhoof', task: 12, bytes: 9 * GB, why: 'uncommitted' },
      { part: 'workingCopies', agent: elsewhere, path: 'copy', task: null, bytes: 2 * GB, why: 'unpushed' },
      { part: 'workingCopies', agent: 'not-an-id', path: 'scratch', task: null, bytes: GB, why: 'unpushed' },
    ];
    await says(app, ceo, node, { ...DISK, kept });
    const [card] = await cardsOf(app, ceo);
    expect(card!.disk.kept).toEqual(kept);
    expect(card!.names).toEqual({ [employee!.id]: employee!.name });
  });

  it('keeps ignored-file paths on a kept copy from the node load through to the low-space card', async () => {
    const { app, db, ceo, node } = await bobsMachine();
    const [employee] = await db.select({ id: agents.id, name: agents.name }).from(agents).limit(1);
    const kept: NonNullable<DiskReport['kept']> = [
      { part: 'workingCopies', agent: employee!.id, path: 'shop-7', task: 7, bytes: GB, why: 'ignored', ignored: ['.env', 'local/'] },
    ];
    node.send({ ...load({ ...DISK, kept }), tests: 1 });
    const machine = async () => (await app.inject({ url: '/api/machines', ...as(ceo) })).json().machines[0];
    await until(async () => (await machine())?.load?.tests === 1);
    const [card] = await cardsOf(app, ceo);
    expect(card?.disk.kept).toEqual(kept);
    expect(card?.names).toEqual({ [employee!.id]: employee!.name });
  });

  it('goes away by itself once the node has room again, or is off the line', async () => {
    const { app, ceo, node } = await bobsMachine();
    await says(app, ceo, node, DISK);
    expect(await cardsOf(app, ceo)).toHaveLength(1);
    await says(app, ceo, node, ROOMY);
    expect(await cardsOf(app, ceo)).toEqual([]);

    await says(app, ceo, node, DISK);
    node.close();
    await until(async () => (await cardsOf(app, ceo)).length === 0);
  });

  it('tells screens once when a card comes and once when it goes', async () => {
    const { app, ceo, node } = await bobsMachine();
    const told = vi.spyOn(app.ctx.bus, 'publish');
    const nudges = () => told.mock.calls.filter(([, message]) => message.type === 'requests' && 'machines' in message).length;
    const round = () => minuteRound(app.ctx, new Date(), () => () => {});
    await says(app, ceo, node, ROOMY);
    await round();
    expect(nudges()).toBe(0);
    await says(app, ceo, node, DISK);
    await round();
    await round();
    expect(nudges()).toBe(1);
    await says(app, ceo, node, ROOMY);
    await round();
    await round();
    expect(nudges()).toBe(2);
  });

  it('signals an Operations employee once per low spell when unowned space holds the threshold, falls back to the Program operator, and never asks a person to run commands', async () => {
    const NODE_KEY = 'k'.repeat(40);
    const { app, db } = await testApp({ NODE_PING_MS, NODE_KEY });
    onTestFinished(() => app.close());
    const url = await listen(app);
    const ceo = await setUpCompany(app);
    const [acme] = await db.select().from(companies);
    const companyId = acme!.id;
    const [sub] = await db.select().from(subscriptions);
    const builtin = await connectNode(url, NODE_KEY);
    builtin.send({ type: 'hello', version: '0.43.0', loggedIn: true, running: [], load: load(ROOMY) });
    await until(async () => (await db.select().from(subscriptions))[0]!.status === 'ready');

    const [ops] = await db.insert(departments).values({ companyId, templateKey: 'operations', roleCode: 'OPS' }).returning();
    const [rob] = await db.insert(agents).values({ companyId, kind: 'worker', name: 'Rob', roleKey: 'OPS-FIX', departmentId: ops!.id, model: '', subscriptionId: sub!.id }).returning();
    const [pia] = await db.insert(agents).values({ companyId, kind: 'worker', name: 'Pia', roleKey: 'OPS-PROGRAM', departmentId: ops!.id, model: '', subscriptionId: sub!.id }).returning();

    /* Synthetic 126 GB data disk held under 20 GB by 66.1 GB of volumes and foreign space, cleaned list empty. */
    const gbBytes = (n: number) => Math.round(n * GB);
    const foreignLow: DiskReport = {
      total: gbBytes(126),
      free: gbBytes(18.4),
      threshold: gbBytes(20),
      parts: { volumes: gbBytes(66.1), containers: gbBytes(10.9), images: gbBytes(8.1), buildCache: gbBytes(0.8), workingCopies: gbBytes(1) },
      low: { since: '2026-11-24T10:14:00.000Z' },
      cleaned: [],
    };

    const round = () =>
      minuteRound(app.ctx, new Date('2026-11-24T10:15:00.000Z'), what => err => {
        throw err instanceof Error ? err : new Error(`${what}: ${String(err)}`);
      });
    builtin.send({ ...load(foreignLow), tests: 1 });
    await until(async () => (await app.inject({ url: '/api/machines', ...as(ceo) })).json().builtin?.load?.tests === 1);
    await round();
    await round();

    const robTurns = await db.select().from(jobs).where(eq(jobs.agentId, rob!.id)).orderBy(asc(jobs.createdAt));
    expect(robTurns).toHaveLength(1);
    expect(robTurns[0]!.prompt).toMatch(/18\.4 GB/);
    expect(robTurns[0]!.prompt).toMatch(/20 GB/);
    expect(robTurns[0]!.prompt).not.toMatch(/ask.*person.*command/i);

    /* When Rob (OPS-FIX) is switched off and a new low spell starts after recovery, Pia (OPS-PROGRAM) receives the signal. */
    builtin.send({ ...load(ROOMY), tests: 2 });
    await until(async () => (await app.inject({ url: '/api/machines', ...as(ceo) })).json().builtin?.load?.tests === 2);
    await round();

    await db.update(agents).set({ switchedOffAt: new Date('2026-11-24T10:20:00.000Z') }).where(eq(agents.id, rob!.id));
    builtin.send({ ...load({ ...foreignLow, low: { since: '2026-11-24T10:25:00.000Z' } }), tests: 3 });
    await until(async () => (await app.inject({ url: '/api/machines', ...as(ceo) })).json().builtin?.load?.tests === 3);
    await round();

    const piaTurns = await db.select().from(jobs).where(eq(jobs.agentId, pia!.id)).orderBy(asc(jobs.createdAt));
    expect(piaTurns).toHaveLength(1);
  });

  it('answers tasks.read on a node socket with open, paused, and blocked task numbers, and resolves largest working copies on /api/machines', async () => {
    const { app, db, ceo, node } = await bobsMachine();
    const [acme] = await db.select().from(companies);
    await until(async () => (await db.select().from(subscriptions))[0]?.status === 'ready');
    const [sub] = await db.select().from(subscriptions);
    const [dev] = await db.insert(departments).values({ companyId: acme!.id, templateKey: 'development', roleCode: 'DEV' }).returning();
    const [hana] = await db.insert(agents).values({ companyId: acme!.id, kind: 'head', name: 'Hana', roleKey: 'DEV-HEAD', departmentId: dev!.id, model: '', subscriptionId: sub!.id }).returning();

    const tOpen = (await createTask(app.ctx, { agentId: hana!.id }, { title: 'Open task', brief: '', body: 'b', departmentId: dev!.id, assigneeAgentId: hana!.id, executor: true, resultKind: 'code' })).task;
    const tPaused = (await createTask(app.ctx, { agentId: hana!.id }, { title: 'Paused task', brief: '', body: 'b', departmentId: dev!.id, assigneeAgentId: hana!.id, executor: true, resultKind: 'code' })).task;
    await db.update(tasks).set({ paused: { at: '2026-11-24T10:00:00.000Z', reason: 'hold', by: { agentId: hana!.id }, root: tPaused.id } }).where(eq(tasks.id, tPaused.id));
    const tBlocked = (await createTask(app.ctx, { agentId: hana!.id }, { title: 'Blocked task', brief: '', body: 'b', departmentId: dev!.id, assigneeAgentId: hana!.id, executor: true, resultKind: 'code' })).task;
    await db.update(tasks).set({ status: 'blocked' }).where(eq(tasks.id, tBlocked.id));
    const tDone = (await createTask(app.ctx, { agentId: hana!.id }, { title: 'Done task', brief: '', body: 'b', departmentId: dev!.id, assigneeAgentId: hana!.id, executor: true, resultKind: 'code' })).task;
    await db.update(tasks).set({ status: 'done', closedAt: new Date('2026-11-24T10:05:00.000Z') }).where(eq(tasks.id, tDone.id));
    const tCancelled = (await createTask(app.ctx, { agentId: hana!.id }, { title: 'Cancelled task', brief: '', body: 'b', departmentId: dev!.id, assigneeAgentId: hana!.id, executor: true, resultKind: 'code' })).task;
    await db.update(tasks).set({ status: 'cancelled', closedAt: new Date('2026-11-24T10:06:00.000Z') }).where(eq(tasks.id, tCancelled.id));

    node.send({ type: 'tasks.read' } as unknown as Parameters<FakeNode['send']>[0]);
    const reply = await nextOf(node, 'tasks.open' as Parameters<typeof nextOf>[1]) as unknown as { type: 'tasks.open'; tasks: { open: number[]; upTo: number } | null; companyId: string | null };
    expect(reply.companyId, "the company the node serves, whose share of the machine's disk it keeps apart (#2488)").toBe(acme!.id);
    expect(reply.tasks?.open).toEqual(expect.arrayContaining([tOpen.number, tPaused.number, tBlocked.number]));
    expect(reply.tasks?.open).not.toContain(tDone.number);
    expect(reply.tasks?.open).not.toContain(tCancelled.number);
    expect(reply.tasks?.upTo).toBeGreaterThanOrEqual(tCancelled.number);

    const withCopies = {
      ...ROOMY,
      copies: [{ agent: hana!.id, path: `shop-${tOpen.number}`, task: tOpen.number, bytes: 8 * GB }],
    } as DiskReport;
    node.send({ ...load(withCopies), tests: 4 });
    await until(async () => (await app.inject({ url: '/api/machines', ...as(ceo) })).json().machines[0]?.load?.tests === 4);
    const machine = (await app.inject({ url: '/api/machines', ...as(ceo) })).json().machines[0];
    expect(machine.load.disk.copies).toEqual([{ agent: hana!.id, path: `shop-${tOpen.number}`, task: tOpen.number, bytes: 8 * GB }]);
    expect(machine.copyNames).toEqual({ [hana!.id]: 'Hana' });
  });
});

describe("a machine whose computer's own disk holds new turns back (#2374)", () => {
  const HELD_SINCE = '2026-12-06T12:00:00.000Z';
  const HOST_SHORT = { code: 'host_reserve', scope: 'host', effect: 'stop', actualBytes: 21 * GB, thresholdBytes: 24_719_239_782, resume: { freeAtLeastBytes: 27_191_163_760 } } as const;
  const measure = (scope: 'host' | 'dockerVm', total: number, free: number) => ({ scope, source: scope === 'host' ? 'hostMount' : 'node', state: 'measured', totalBytes: total, freeBytes: free, measuredAt: HELD_SINCE, validUntil: '2026-12-06T12:15:00.000Z', why: null }) as const;
  const onMachine = (held: boolean, usedBytes = 12 * GB): DiskReport => {
    const turn = held ? { status: 'stopped' as const, reasons: [HOST_SHORT] } : { status: 'allowed' as const, reasons: [] };
    return {
      ...ROOMY,
      machine: {
        budget: { limitBytes: 20 * GB, usedBytes, reservedBytes: GB },
        hostReserveBytes: 24_719_239_782,
        heldSince: held ? HELD_SINCE : null,
        measures: { host: measure('host', 494_384_795_648, 21 * GB), dockerVm: measure('dockerVm', 500 * GB, 120 * GB) },
        admission: { turn, light: turn, heavy: turn },
      },
    };
  };

  it('gives its owner and the CEO a card with the reason, the free space, the reserve and the room that lets turns start, and nobody else', async () => {
    const { app, ceo, bob, carol, node, machine, bobId } = await bobsMachine();
    await says(app, ceo, node, onMachine(true));
    const card = { id: machine, hostname: 'worker-1', owner: { id: bobId, name: 'Bob' }, since: HELD_SINCE, disk: onMachine(true), names: {}, turnsHeld: [HOST_SHORT] };
    expect(await cardsOf(app, ceo)).toEqual([card]);
    expect(await cardsOf(app, bob)).toEqual([card]);
    expect(await cardsOf(app, carol)).toEqual([]);
    await says(app, ceo, node, onMachine(false));
    expect(await cardsOf(app, ceo)).toEqual([]);
  });

  it("shows the shared budget by kind for the viewer's company alone, Docker's build cache once, and what others take without their names", async () => {
    const { app, db, ceo, bob, carol, node } = await bobsMachine();
    const [acme] = await db.select().from(companies);
    /* Of 45 GB used: Docker's build cache 20 GB, which every installation shares; this company's nodes 19 GB; 6 GB of others. */
    await says(app, ceo, node, onMachine(false, 45 * GB));
    const use = {
      usedBytes: 45 * GB,
      reservedBytes: GB,
      sharedBytes: 20 * GB,
      unattributedBytes: 6 * GB,
      byCompany: [
        { companyId: acme!.id, kind: 'workingCopies', bytes: 12 * GB },
        { companyId: acme!.id, kind: 'checkTemp', bytes: 5 * GB },
        { companyId: acme!.id, kind: 'recordings', bytes: 2 * GB },
      ],
    };
    const shown = async (token: string) => (await app.inject({ url: '/api/machines', ...as(token) })).json().machines.map((m: { diskUse?: unknown }) => m.diskUse);
    expect(await shown(ceo)).toEqual([use]);
    expect(await shown(bob)).toEqual([use]);
    expect(await shown(carol), 'one who sees one department sees no machine of another person').toEqual([]);
  });

  it("credits the viewer's company only with what its own nodes take: the built-in node runs every company of the server", () => {
    /* The machine's word comes from the built-in node, whose 19 GB of folders hold the turns of every company on the server. */
    const said = onMachine(false, 45 * GB);
    expect(budgetUse(said, 'company-a', [])).toEqual({ usedBytes: 45 * GB, reservedBytes: GB, sharedBytes: 20 * GB, unattributedBytes: 25 * GB, byCompany: [] });
    /* With a plan node of the company beside it, that node's own folders are the company's, and the rest stays nameless. */
    const plan: DiskReport = { ...ROOMY, parts: { workingCopies: 4 * GB, checkTemp: GB } };
    expect(budgetUse(said, 'company-a', [plan, undefined])).toEqual({
      usedBytes: 45 * GB,
      reservedBytes: GB,
      sharedBytes: 20 * GB,
      unattributedBytes: 20 * GB,
      byCompany: [
        { companyId: 'company-a', kind: 'workingCopies', bytes: 4 * GB },
        { companyId: 'company-a', kind: 'checkTemp', bytes: GB },
      ],
    });
  });
});

describe("the owner's word on a machine's disk (#2374)", () => {
  it("sets the budget of the owner's company and the reserve of the machine through a node of it, from the computer's owner alone", async () => {
    const { app, db, ceo, bob, carol, node, machine } = await bobsMachine();
    const [acme] = await db.select().from(companies);
    const set = (token: string, payload: object) => app.inject({ method: 'PATCH', url: `/api/machines/${machine}/disk-budget`, payload, ...as(token) });
    const told = nextOf(node, 'disk.budget');
    expect((await set(bob, { limitBytes: 20 * GB, hostReserveBytes: 30 * GB })).statusCode).toBe(202);
    expect(await told, 'with the company whose budget it is').toEqual({ type: 'disk.budget', companyId: acme!.id, limitBytes: 20 * GB, hostReserveBytes: 30 * GB });
    const refused = await set(ceo, { hostReserveBytes: 900 * GB });
    expect(refused.statusCode, "the CEO of a computer that is not the CEO's").toBe(403);
    expect(refused.json().error).toMatchObject({ reason: 'not_owner', message: expect.stringContaining('Only the one who joined this computer') });
    expect((await set(carol, { limitBytes: 10 * GB })).statusCode).toBe(403);
    expect((await set(bob, { limitBytes: 10 * GB, hostReserveBytes: 5 * GB })).statusCode).toBe(400);
    /* Any whole bytes from 10 GB are for the node to judge against its disk: the server refuses below, fractions and what no number holds. */
    const toldMore = nextOf(node, 'disk.budget');
    expect((await set(bob, { limitBytes: 55 * GB })).statusCode).toBe(202);
    expect(await toldMore).toEqual({ type: 'disk.budget', companyId: acme!.id, limitBytes: 55 * GB });
    for (const limitBytes of [9 * GB, 10 * GB - 1, 15.5 * GB + 0.5, Number.MAX_SAFE_INTEGER + 1, '55']) {
      expect((await set(bob, { limitBytes })).statusCode, `${limitBytes}`).toBe(400);
    }
  });

  it("measures at the word of the machine's owner or the CEO, and takes the budget of its owner alone: not of another who sees the whole company, nor of a head for the owner", async () => {
    const { app, db, ceo, bob, machine, bobId } = await bobsMachine();
    const dana = await invitePerson(app, ceo, { name: 'Dana', email: 'dana@example.com', access: { whole: true } });
    const [acme] = await db.select().from(companies);
    const [plan] = await db.select().from(subscriptions);
    const [sales] = await db.select().from(departments).where(eq(departments.templateKey, 'sales'));
    const [head] = await db.insert(agents).values({ companyId: acme!.id, subscriptionId: plan!.id, model: '', kind: 'head', name: 'Sasha', roleKey: 'SAL-HEAD', departmentId: sales!.id }).returning();
    const budget = { method: 'PATCH' as const, url: `/api/machines/${machine}/disk-budget`, payload: { limitBytes: 10 * GB } };
    const measure = { method: 'POST' as const, url: `/api/machines/${machine}/disk-measure` };
    for (const call of [budget, measure]) {
      expect((await app.inject({ ...call, ...as(dana) })).statusCode, `${call.method} from one who sees the whole company`).toBe(403);
      expect((await app.inject({ ...call, headers: orchestratorHeaders(bobId, head!.id) })).statusCode, `${call.method} from a head for the owner`).toBe(403);
      expect((await app.inject({ ...call, ...as(bob) })).statusCode, `${call.method} from the owner`).toBe(202);
      expect((await app.inject({ ...call, ...as(ceo) })).statusCode, `${call.method} from the CEO`).toBe(call === budget ? 403 : 202);
    }
  });

  it("keeps the budget of the server's own computer, whose built-in node runs every company of the server, even from its owner", async () => {
    const own = createHash('sha256').update('hornhoof-host:linux-0001-abcd').digest('hex');
    const { app, bob, node, machine } = await bobsMachine({ HORNHOOF_HOST_ID: own });
    const refused = await app.inject({ method: 'PATCH', url: `/api/machines/${machine}/disk-budget`, payload: { hostReserveBytes: 900 * GB }, ...as(bob) });
    expect(refused.statusCode).toBe(403);
    expect(refused.json().error).toMatchObject({ reason: 'not_owner', message: expect.stringContaining("The server's own computer") });
    expect((await app.inject({ method: 'POST', url: `/api/machines/${machine}/disk-measure`, ...as(bob) })).statusCode, 'a look at the disk still goes').toBe(202);
    const heard: string[] = [];
    for (let message = await node.next(); message.type !== 'disk.measure'; message = await node.next()) heard.push(message.type);
    expect(heard, 'no node of the server computer heard a budget').not.toContain('disk.budget');
  });

  it('changes only what the owner names: a missing field stays as it is, null puts it back to the default', async () => {
    const { app, db, bob, node, machine } = await bobsMachine();
    const [acme] = await db.select().from(companies);
    const companyId = acme!.id;
    const set = async (payload: object) => {
      const told = nextOf(node, 'disk.budget');
      expect((await app.inject({ method: 'PATCH', url: `/api/machines/${machine}/disk-budget`, payload, ...as(bob) })).statusCode).toBe(202);
      return told;
    };
    expect(await set({ limitBytes: 10 * GB }), "the machine card sends the budget alone, which keeps the reserve set before").toEqual({ type: 'disk.budget', companyId, limitBytes: 10 * GB });
    expect(await set({ hostReserveBytes: 30 * GB })).toEqual({ type: 'disk.budget', companyId, hostReserveBytes: 30 * GB });
    expect(await set({ limitBytes: null, hostReserveBytes: null })).toEqual({ type: 'disk.budget', companyId, limitBytes: null, hostReserveBytes: null });
    const unchanged = await app.inject({ method: 'PATCH', url: `/api/machines/${machine}/disk-budget`, payload: {}, ...as(bob) });
    expect(unchanged.statusCode, 'a word that changes nothing').toBe(400);
  });

  it('asks a node of the machine to look at its disk again, and says so while none is on the line', async () => {
    const { app, bob, node, machine } = await bobsMachine();
    const measure = () => app.inject({ method: 'POST', url: `/api/machines/${machine}/disk-measure`, ...as(bob) });
    const told = nextOf(node, 'disk.measure');
    expect((await measure()).statusCode).toBe(202);
    expect(await told).toEqual({ type: 'disk.measure' });
    node.close();
    await until(async () => (await measure()).statusCode === 409);
  });
});
