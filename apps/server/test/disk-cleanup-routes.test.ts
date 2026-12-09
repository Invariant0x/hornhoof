/* A cleaning of a machine's disk at its owner's word (#2393): the owner sees the plan of every node of the machine first, the
   objects and the bytes that would come back, then has that plan carried out and sees what went, the bytes that came back
   and what stayed and why. The right is the budget's: the one who joined the computer, by themselves or through the
   orchestrator; not a head, not another person, not the CEO of a computer that is not theirs, and never on the server's own
   computer. A fake node answers with made-up objects. */
import { createHash } from 'node:crypto';
import { DISK_CLEANUP_AREAS, type ServerMessage } from '@hornhoof/protocol';
import { eq } from 'drizzle-orm';
import { describe, expect, it, onTestFinished } from 'vitest';
import { orchestratorHeaders } from '../src/auth/internal.js';
import { agents, companies, departments, machines, nodes, subscriptions } from '../src/db/schema.js';
import { as, connectNode, listen, nextOf, setUpCompany, testApp, until, type FakeNode } from './helpers.js';
import { invitePerson } from './helpers-company.js';

const NODE_PING_MS = '2147483647';
const AT = '2026-12-07T09:00:00.000Z';
const measure = { scope: 'dockerVm', source: 'node', state: 'measured', totalBytes: 500e9, freeBytes: 100e9, measuredAt: AT, validUntil: AT, why: null } as const;

/* Bob's machine worker-1, joined with his own plan, its node connected. */
async function bobsMachine(env: Record<string, string> = {}) {
  const { app, db } = await testApp({ NODE_PING_MS, ...env });
  onTestFinished(() => app.close());
  const url = await listen(app);
  const ceo = await setUpCompany(app);
  const bob = await invitePerson(app, ceo, { name: 'Bob', email: 'bob@example.com', access: { whole: true } });
  const connected = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(bob) })).json();
  const code = (connected.command as string).split('--join ')[1];
  const joined = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code, machineId: 'linux-0001-abcd', hostname: 'worker-1', os: 'linux', arch: 'x86_64' } })).json();
  const node = await connectNode(url, joined.nodes[0].key as string);
  node.send({ type: 'hello', version: '0.47.0', loggedIn: true, running: [], load: { cpus: 8, load: 1, memFree: 8e9, memTotal: 16e9, tests: 0, jobs: 0 } });
  const me = (await app.inject({ url: '/api/me', ...as(bob) })).json();
  const [row] = await db.select({ id: nodes.id }).from(nodes);
  return { app, db, url, ceo, bob, node, key: joined.nodes[0].key as string, machine: joined.machine.id as string, bobId: (me.person?.id ?? me.id) as string, label: row!.id.slice(0, 8) };
}

/* Bob's machine worker-2 with his Claude and Codex plans, each with its node connected. */
async function twoNodes() {
  const { app, db } = await testApp({ NODE_PING_MS });
  onTestFinished(() => app.close());
  const url = await listen(app);
  const ceo = await setUpCompany(app);
  const bob = await invitePerson(app, ceo, { name: 'Bob', email: 'bob@example.com', access: { whole: true } });
  const connected = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude', 'codex'] }, ...as(bob) })).json();
  const code = (connected.command as string).split('--join ')[1];
  const joined = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code, machineId: 'linux-0002-abcd', hostname: 'worker-2', os: 'linux', arch: 'x86_64' } })).json();
  const plug = async (key: string) => {
    const node = await connectNode(url, key);
    node.send({ type: 'hello', version: '0.47.0', loggedIn: true, running: [], load: { cpus: 8, load: 1, memFree: 8e9, memTotal: 16e9, tests: 0, jobs: 0 } });
    return node;
  };
  const keys = (joined.nodes as { key: string }[]).map(node => node.key);
  const rows = await db.select({ id: nodes.id }).from(nodes);
  return { app, bob, machine: joined.machine.id as string, nodes: [await plug(keys[0]!), await plug(keys[1]!)], labels: rows.map(row => row.id.slice(0, 8)) };
}

/* The node plans: one cache would go, a test folder stays as in use. */
async function plans(node: FakeNode) {
  const asked = await nextOf(node, 'disk.cleanup.plan');
  node.send({ type: 'disk.cleanup.planned', requestId: asked.requestId, plan: { at: AT, expectedBytes: 4096, take: [{ id: 'cache/dependencies/aa', area: 'cache', kind: 'cache', owner: 'node', bytes: 4096 }], skips: [{ id: 'tests/part-1', reason: 'in_use', bytes: 10 }] } });
}

/* The node cleans the plan it was asked to: the cache went, the test folder changed since. */
async function cleans(node: FakeNode, afterAt: string = AT): Promise<Extract<ServerMessage, { type: 'disk.cleanup.run' }>> {
  const asked = await nextOf(node, 'disk.cleanup.run');
  node.send({ type: 'disk.cleanup.done', requestId: asked.requestId, result: { state: 'complete', scope: 'dockerVm', expectedBytes: 4096, actualBytes: 4096, released: [{ id: 'cache/dependencies/aa', kind: 'cache', bytes: 4096 }], skips: [{ id: 'tests/part-1', reason: 'changed' }], before: measure, after: { ...measure, freeBytes: 100e9 + 4096, measuredAt: afterAt, validUntil: afterAt } } });
  return asked;
}

const preview = (machine: string) => ({ method: 'POST' as const, url: `/api/machines/${machine}/disk-cleanup/preview` });
const run = (machine: string, previewAt: string) => ({ method: 'POST' as const, url: `/api/machines/${machine}/disk-cleanup`, payload: { previewAt } });

describe("a cleaning of a machine's disk at its owner's word", () => {
  it('shows the plan of the machine first, and carries out that plan in every area of the node, saying what went and why the rest stayed', async () => {
    const { app, bob, node, machine, label } = await bobsMachine();
    const planned = app.inject({ ...preview(machine), ...as(bob) });
    await plans(node);
    const shown = await planned;
    expect(shown.statusCode).toBe(200);
    const { plan } = shown.json();
    expect(plan).toMatchObject({ expectedBytes: 4096, take: [{ id: `${label}/cache/dependencies/aa`, kind: 'cache', bytes: 4096 }], skips: [{ id: `${label}/tests/part-1`, reason: 'in_use' }] });
    expect(Date.parse(plan.at)).not.toBeNaN();

    const cleaned = app.inject({ ...run(machine, plan.at), ...as(bob) });
    const word = await cleans(node);
    expect(word).toMatchObject({ planAt: AT, areas: [...DISK_CLEANUP_AREAS] });
    const done = await cleaned;
    expect(done.statusCode).toBe(200);
    expect(done.json().result).toMatchObject({ state: 'complete', expectedBytes: 4096, actualBytes: 4096, released: [{ id: `${label}/cache/dependencies/aa`, kind: 'cache', bytes: 4096 }], skips: [{ id: `${label}/tests/part-1`, reason: 'changed' }], before: { freeBytes: 100e9 }, after: { freeBytes: 100e9 + 4096 } });
  });

  it('carries out no plan but the last one shown, and that one once, or before 30 minutes pass on ctx.clock', async () => {
    const { app, bob, node, machine } = await bobsMachine();
    let nowMs = Date.parse(AT);
    app.ctx.clock = () => nowMs;
    const expiredPlan = app.inject({ ...preview(machine), ...as(bob) });
    await plans(node);
    const { plan: firstPlan } = (await expiredPlan).json();
    nowMs += 30 * 60_000 + 1;
    expect((await app.inject({ ...run(machine, firstPlan.at), ...as(bob) })).statusCode, 'expired past 30 minutes').toBe(409);

    const planned = app.inject({ ...preview(machine), ...as(bob) });
    await plans(node);
    const { plan } = (await planned).json();
    const other = await app.inject({ ...run(machine, '2026-12-01T00:00:00.000Z'), ...as(bob) });
    expect(other.statusCode).toBe(409);
    const cleaned = app.inject({ ...run(machine, plan.at), ...as(bob) });
    await cleans(node);
    expect((await cleaned).statusCode).toBe(200);
    expect((await app.inject({ ...run(machine, plan.at), ...as(bob) })).statusCode, 'the same plan again').toBe(409);
  });

  it('refuses a head for the owner, another person, the CEO or orchestrator on a computer that is not theirs, re-checks rights on run, and lets the orchestrator act on the owner computer', async () => {
    const { app, db, url, ceo, bob, node, machine, bobId } = await bobsMachine();
    onTestFinished(() => node.close());
    const dana = await invitePerson(app, ceo, { name: 'Dana', email: 'dana@example.com', access: { whole: true } });
    const [acme] = await db.select().from(companies);
    const [plan] = await db.select().from(subscriptions);
    const [orchestrator] = await db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
    const ceoMe = (await app.inject({ url: '/api/me', ...as(ceo) })).json();
    const ceoId = (ceoMe.person?.id ?? ceoMe.id) as string;
    const [sales] = await db.insert(departments).values({ companyId: acme!.id, templateKey: 'sales', roleCode: 'SAL' }).returning();
    const [head] = await db.insert(agents).values({ companyId: acme!.id, subscriptionId: plan!.id, model: '', kind: 'head', name: 'Sasha', roleKey: 'SAL-HEAD', departmentId: sales!.id }).returning();
    for (const call of [preview(machine), run(machine, AT)]) {
      expect((await app.inject({ ...call, headers: orchestratorHeaders(bobId, head!.id) })).statusCode, `${call.url} from a head for the owner`).toBe(403);
      expect((await app.inject({ ...call, headers: orchestratorHeaders(ceoId, orchestrator!.id) })).statusCode, `${call.url} from the orchestrator on Bob computer`).toBe(403);
      expect((await app.inject({ ...call, ...as(dana) })).statusCode, `${call.url} from another person`).toBe(403);
      expect((await app.inject({ ...call, ...as(ceo) })).statusCode, `${call.url} from the CEO`).toBe(403);
    }

    /* Run-time permission recheck: Bob plans (and no earlier 403 sent any disk.cleanup message), then loses ownership before run -> 403. */
    const bobPlanned = app.inject({ ...preview(machine), ...as(bob) });
    const seenTypes: string[] = [];
    for (;;) {
      const m = await node.next();
      seenTypes.push(m.type);
      if (m.type === 'disk.cleanup.plan') {
        node.send({ type: 'disk.cleanup.planned', requestId: m.requestId, plan: { at: AT, expectedBytes: 4096, take: [], skips: [] } });
        break;
      }
    }
    expect(seenTypes.filter(type => type.startsWith('disk.cleanup'))).toEqual(['disk.cleanup.plan']);
    const bobShown = await bobPlanned;
    expect(bobShown.statusCode).toBe(200);
    await db.update(machines).set({ personId: ceoId }).where(eq(machines.id, machine));
    expect((await app.inject({ ...run(machine, bobShown.json().plan.at as string), ...as(bob) })).statusCode, 'right lost before run').toBe(403);

    /* Orchestrator acting for the CEO on the CEO's own non-server computer succeeds. */
    const ceoConn = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(ceo) })).json();
    const ceoJoin = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code: (ceoConn.command as string).split('--join ')[1], machineId: 'linux-0099-ceoo', hostname: 'ceo-mac', os: 'darwin', arch: 'arm64' } })).json();
    const ceoNode = await connectNode(url, ceoJoin.nodes[0].key as string);
    onTestFinished(() => ceoNode.close());
    ceoNode.send({ type: 'hello', version: '0.47.0', loggedIn: true, running: [], load: { cpus: 8, load: 1, memFree: 8e9, memTotal: 16e9, tests: 0, jobs: 0 } });
    const orchPreview = app.inject({ ...preview(ceoJoin.machine.id as string), headers: orchestratorHeaders(ceoId, orchestrator!.id) });
    await plans(ceoNode);
    const orchShown = await orchPreview;
    expect(orchShown.statusCode).toBe(200);
    const orchClean = app.inject({ ...run(ceoJoin.machine.id as string, orchShown.json().plan.at as string), headers: orchestratorHeaders(ceoId, orchestrator!.id) });
    await cleans(ceoNode);
    expect((await orchClean).statusCode).toBe(200);
  });

  it("refuses a cleaning of the server's own computer to every joiner on that host and to the orchestrator", async () => {
    const own = createHash('sha256').update('hornhoof-host:linux-0001-abcd').digest('hex');
    const { app, db, ceo, bob } = await bobsMachine({ HORNHOOF_HOST_ID: own });
    /* CEO joins the same physical server host first/beside Bob, so two machine rows share linux-0001-abcd. */
    const ceoConn = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(ceo) })).json();
    const ceoJoined = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code: (ceoConn.command as string).split('--join ')[1], machineId: 'linux-0001-abcd', hostname: 'server-host', os: 'linux', arch: 'x86_64' } })).json();
    const ceoMachine = ceoJoined.machine.id as string;
    const bobConn = (await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['codex'] }, ...as(bob) })).json();
    const bobSecond = (await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code: (bobConn.command as string).split('--join ')[1], machineId: 'linux-0001-abcd', hostname: 'server-host', os: 'linux', arch: 'x86_64' } })).json();
    const bobMachine = bobSecond.machine.id as string;
    /* Make CEO's row earlier in createdAt so builtinMachine() returns CEO's row while Bob queries Bob's row. */
    await db.update(machines).set({ createdAt: new Date('2026-01-01T00:00:00.000Z') }).where(eq(machines.id, ceoMachine));
    const [orchestrator] = await db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
    const ceoMe = (await app.inject({ url: '/api/me', ...as(ceo) })).json();
    const ceoId = (ceoMe.person?.id ?? ceoMe.id) as string;

    expect((await app.inject({ ...preview(ceoMachine), ...as(ceo) })).statusCode).toBe(403);
    expect((await app.inject({ ...preview(ceoMachine), headers: orchestratorHeaders(ceoId, orchestrator!.id) })).statusCode).toBe(403);
    expect((await app.inject({ ...preview(bobMachine), ...as(bob) })).statusCode, 'second joiner on server host').toBe(403);
    expect((await app.inject({ ...run(bobMachine, AT), ...as(bob) })).statusCode, 'second joiner run on server host').toBe(403);
  });

  it('puts the plans and the results of every node together, picking the newest after measurement and showing silent nodes as staying', async () => {
    const { app, bob, machine, nodes: [one, two], labels } = await twoNodes();
    const planned = app.inject({ ...preview(machine), ...as(bob) });
    await Promise.all([plans(one!), plans(two!)]);
    const { plan } = (await planned).json();
    expect(plan.expectedBytes).toBe(2 * 4096);
    expect(plan.take.map((item: { id: string }) => item.id).sort()).toEqual(labels.map(label => `${label}/cache/dependencies/aa`).sort());

    const cleaned = app.inject({ ...run(machine, plan.at), ...as(bob) });
    /* Node one reports a newer measuredAt than node two: result.after must pick the newest measurement, not array order. */
    const newerAt = '2026-12-07T09:05:00.000Z';
    const olderAt = '2026-12-07T09:01:00.000Z';
    await Promise.all([cleans(one!, newerAt), cleans(two!, olderAt)]);
    const both = (await cleaned).json().result;
    expect(both.after.measuredAt).toBe(newerAt);

    const againPlan = app.inject({ ...preview(machine), ...as(bob) });
    await Promise.all([plans(one!), plans(two!)]);
    const nextPlan = (await againPlan).json().plan;
    const partialClean = app.inject({ ...run(machine, nextPlan.at), ...as(bob) });
    const [, refused] = await Promise.all([cleans(one!), nextOf(two!, 'disk.cleanup.run')]);
    two!.send({ type: 'disk.cleanup.done', requestId: refused.requestId, error: 'the disk could not be read' });
    const { result } = (await partialClean).json();
    expect(result).toMatchObject({ state: 'partial', expectedBytes: 4096, actualBytes: 4096 });
    expect(result.released).toHaveLength(1);
    const silent = result.skips.filter((skip: { reason: string }) => skip.reason === 'unreadable');
    expect(silent).toHaveLength(1);
    expect(silent[0].id).toMatch(/^[0-9a-f-]{8}\/\*$/);
  });

  it('says the plan is stale when the node made another since, keeps a valid preview across transient offline, and distinguishes online cleanup errors from offline', async () => {
    const { app, url, bob, node, key, machine } = await bobsMachine();
    const planned = app.inject({ ...preview(machine), ...as(bob) });
    await plans(node);
    const { plan } = (await planned).json();
    const cleaned = app.inject({ ...run(machine, plan.at), ...as(bob) });
    const asked = await nextOf(node, 'disk.cleanup.run');
    node.send({ type: 'disk.cleanup.done', requestId: asked.requestId, error: 'stale_plan' });
    const stale = await cleaned;
    expect(stale.statusCode).toBe(409);
    expect(stale.json().error.message).toContain('not the last plan');

    /* Online node failure during run reports the node error without claiming machine_offline. */
    const secondPreview = app.inject({ ...preview(machine), ...as(bob) });
    await plans(node);
    const secondPlan = (await secondPreview).json().plan;
    const failedClean = app.inject({ ...run(machine, secondPlan.at), ...as(bob) });
    const failedAsk = await nextOf(node, 'disk.cleanup.run');
    node.send({ type: 'disk.cleanup.done', requestId: failedAsk.requestId, error: 'permission table unreadable' });
    const failedRes = await failedClean;
    expect(failedRes.statusCode).toBe(409);
    expect(failedRes.json().error.message).toContain('permission table unreadable');
    expect(failedRes.json().error.reason).not.toBe('machine_offline');

    /* Transient offline before run returns 409 machine_offline WITHOUT consuming the valid preview. */
    const thirdPreview = app.inject({ ...preview(machine), ...as(bob) });
    await plans(node);
    const thirdPlan = (await thirdPreview).json().plan;
    node.close();
    await until(async () => (await app.inject({ method: 'POST', url: `/api/machines/${machine}/disk-measure`, ...as(bob) })).statusCode === 409);
    const whileOff = await app.inject({ ...run(machine, thirdPlan.at), ...as(bob) });
    expect(whileOff.statusCode).toBe(409);
    expect(whileOff.json().error).toMatchObject({ reason: 'machine_offline' });

    const back = await connectNode(url, key);
    onTestFinished(() => back.close());
    back.send({ type: 'hello', version: '0.47.0', loggedIn: true, running: [], load: { cpus: 8, load: 1, memFree: 8e9, memTotal: 16e9, tests: 0, jobs: 0 } });
    await until(async () => (await app.inject({ method: 'POST', url: `/api/machines/${machine}/disk-measure`, ...as(bob) })).statusCode === 202);
    const retried = app.inject({ ...run(machine, thirdPlan.at), ...as(bob) });
    await cleans(back);
    expect((await retried).statusCode).toBe(200);
  });

  it('says so while no node of the machine is on the line, or disconnects mid-plan without hanging', { timeout: 10_000 }, async () => {
    const { app, bob, node, machine } = await bobsMachine();
    const planned = app.inject({ ...preview(machine), ...as(bob) });
    const asked = await nextOf(node, 'disk.cleanup.plan');
    node.send({ type: 'disk.cleanup.planned', requestId: asked.requestId, error: 'the disk could not be read' });
    const failed = await planned;
    expect(failed.statusCode).toBe(409);
    expect(failed.json().error.message).toContain('the disk could not be read');

    const cutPlan = app.inject({ ...preview(machine), ...as(bob) });
    await nextOf(node, 'disk.cleanup.plan');
    node.close();
    const cut = await cutPlan;
    expect(cut.statusCode).toBe(409);
    expect(cut.json().error).toMatchObject({ reason: 'machine_offline' });

    const off = await app.inject({ ...preview(machine), ...as(bob) });
    expect(off.statusCode).toBe(409);
    expect(off.json().error).toMatchObject({ reason: 'machine_offline' });
  });
});

/* The folders of agents a node serves no more (#2489): the server names in the plan word the agents the node serves now, shows
   whose each folder of the others is, and sends the folders with unsaved work the owner chose, refusing any other id. */
describe("the folders of agents a node serves no more, at its owner's word", () => {
  /* Bob's machine with Rita served on its plan, Lena removed from it and Mo moved off it. */
  async function withAgents() {
    const machine = await bobsMachine();
    const { db } = machine;
    const [served] = await db.select({ companyId: nodes.companyId, subscriptionId: nodes.subscriptionId }).from(nodes);
    const worker = (name: string, over: Partial<typeof agents.$inferInsert> = {}) =>
      db.insert(agents).values({ companyId: served!.companyId, subscriptionId: served!.subscriptionId, model: '', kind: 'worker', name, ...over }).returning({ id: agents.id }).then(([row]) => row!.id);
    const rita = await worker('Rita');
    const lena = await worker('Lena', { removedAt: new Date(AT) });
    const mo = await worker('Mo', { subscriptionId: null });
    return { ...machine, rita, lena, mo };
  }

  /* The node plans Lena's folder, all of it on a remote, to go, and keeps Mo's for its unsaved work. */
  async function plansFolders(node: FakeNode, lena: string, mo: string) {
    const asked = await nextOf(node, 'disk.cleanup.plan');
    node.send({
      type: 'disk.cleanup.planned',
      requestId: asked.requestId,
      plan: { at: AT, expectedBytes: 8192, take: [{ id: `agents/${lena}`, area: 'agents', kind: 'temporaryCopy', owner: lena, bytes: 8192 }], skips: [{ id: `agents/${mo}`, reason: 'uncommitted', bytes: 4096, path: 'shop' }] },
    });
    return asked;
  }

  it('names the agents the node serves in the plan word, shows whose each folder is, and sends the unsaved folder the owner chose', async () => {
    const { app, bob, node, machine, label, rita, lena, mo } = await withAgents();
    const planned = app.inject({ ...preview(machine), ...as(bob) });
    const asked = await plansFolders(node, lena, mo);
    expect(asked.agents, 'the agents of its plan that are not removed').toContain(rita);
    expect(asked.agents).not.toContain(lena);
    expect(asked.agents).not.toContain(mo);
    const { plan } = (await planned).json();
    expect(plan.take).toEqual([expect.objectContaining({ id: `${label}/agents/${lena}`, area: 'agents', agent: { name: 'Lena', state: 'removed' } })]);
    expect(plan.skips).toEqual([expect.objectContaining({ id: `${label}/agents/${mo}`, reason: 'uncommitted', path: 'shop', agent: { name: 'Mo', state: 'moved' } })]);

    const cleaned = app.inject({ method: 'POST', url: `/api/machines/${machine}/disk-cleanup`, payload: { previewAt: plan.at, unsaved: [`${label}/agents/${mo}`] }, ...as(bob) });
    const word = await nextOf(node, 'disk.cleanup.run');
    expect(word.agents?.unsaved).toEqual([`agents/${mo}`]);
    expect(word.agents?.live).toContain(rita);
    expect(word.agents?.live).not.toContain(lena);
    node.send({ type: 'disk.cleanup.done', requestId: word.requestId, result: { state: 'complete', scope: 'dockerVm', expectedBytes: 8192, actualBytes: 12288, released: [{ id: `agents/${lena}`, kind: 'temporaryCopy', bytes: 8192 }, { id: `agents/${mo}`, kind: 'temporaryCopy', bytes: 4096 }], skips: [], before: measure, after: measure } });
    expect((await cleaned).statusCode).toBe(200);
  });

  it("sends no unsaved folder without the choice, and refuses an id that is none of the plan's unsaved folders, keeping the plan", async () => {
    const { app, bob, node, machine, label, lena, mo } = await withAgents();
    const planned = app.inject({ ...preview(machine), ...as(bob) });
    await plansFolders(node, lena, mo);
    const { plan } = (await planned).json();
    for (const foreign of [`${label}/agents/${lena}`, `${label}/cache/dependencies/aa`, `deadbeef/agents/${mo}`, `agents/${mo}`]) {
      const refused = await app.inject({ method: 'POST', url: `/api/machines/${machine}/disk-cleanup`, payload: { previewAt: plan.at, unsaved: [foreign] }, ...as(bob) });
      expect(refused.statusCode, foreign).toBe(400);
      expect(refused.json().error.reason).toBe('unknown_folder');
    }

    const cleaned = app.inject({ ...run(machine, plan.at), ...as(bob) });
    const word = await nextOf(node, 'disk.cleanup.run');
    expect(word.agents?.unsaved, 'the refused asks did not use the plan up, and nothing unsaved goes unchosen').toEqual([]);
    node.send({ type: 'disk.cleanup.done', requestId: word.requestId, result: { state: 'complete', scope: 'dockerVm', expectedBytes: 8192, actualBytes: 8192, released: [{ id: `agents/${lena}`, kind: 'temporaryCopy', bytes: 8192 }], skips: [{ id: `agents/${mo}`, reason: 'uncommitted', bytes: 4096, path: 'shop' }], before: measure, after: measure } });
    expect((await cleaned).json().result.skips).toEqual([expect.objectContaining({ id: `${label}/agents/${mo}`, reason: 'uncommitted', path: 'shop' })]);
  });
});
