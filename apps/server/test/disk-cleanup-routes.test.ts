/* A cleaning of a machine's disk at its owner's word (#2393): the owner sees the plan of every node of the machine first, the
   objects and the bytes that would come back, then has that plan carried out and sees what went, the bytes that came back
   and what stayed and why. The right is the budget's: the one who joined the computer, by themselves or through the
   orchestrator; not a head, not another person, not the CEO of a computer that is not theirs, and never on the server's own
   computer. A fake node answers with made-up objects. */
import { createHash } from 'node:crypto';
import { DISK_CLEANUP_AREAS, type ServerMessage } from '@hornhoof/protocol';
import { describe, expect, it, onTestFinished } from 'vitest';
import { orchestratorHeaders } from '../src/auth/internal.js';
import { agents, companies, departments, nodes, subscriptions } from '../src/db/schema.js';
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
  return { app, db, ceo, bob, node, machine: joined.machine.id as string, bobId: (me.person?.id ?? me.id) as string, label: row!.id.slice(0, 8) };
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
async function cleans(node: FakeNode): Promise<Extract<ServerMessage, { type: 'disk.cleanup.run' }>> {
  const asked = await nextOf(node, 'disk.cleanup.run');
  node.send({ type: 'disk.cleanup.done', requestId: asked.requestId, result: { state: 'complete', scope: 'dockerVm', expectedBytes: 4096, actualBytes: 4096, released: [{ id: 'cache/dependencies/aa', bytes: 4096 }], skips: [{ id: 'tests/part-1', reason: 'changed' }], before: measure, after: { ...measure, freeBytes: 100e9 + 4096 } } });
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
    expect(done.json().result).toMatchObject({ state: 'complete', expectedBytes: 4096, actualBytes: 4096, released: [{ id: `${label}/cache/dependencies/aa`, bytes: 4096 }], skips: [{ id: `${label}/tests/part-1`, reason: 'changed' }], before: { freeBytes: 100e9 }, after: { freeBytes: 100e9 + 4096 } });
  });

  it('carries out no plan but the last one shown, and that one once', async () => {
    const { app, bob, node, machine } = await bobsMachine();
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

  it('refuses a head for the owner, another person, the CEO of a computer that is not theirs, and asks no node', async () => {
    const { app, db, ceo, node, machine, bobId } = await bobsMachine();
    const dana = await invitePerson(app, ceo, { name: 'Dana', email: 'dana@example.com', access: { whole: true } });
    const [acme] = await db.select().from(companies);
    const [plan] = await db.select().from(subscriptions);
    const [sales] = await db.insert(departments).values({ companyId: acme!.id, templateKey: 'sales', roleCode: 'SAL' }).returning();
    const [head] = await db.insert(agents).values({ companyId: acme!.id, subscriptionId: plan!.id, model: '', kind: 'head', name: 'Sasha', roleKey: 'SAL-HEAD', departmentId: sales!.id }).returning();
    const heard: string[] = [];
    void (async () => {
      for (;;) heard.push((await node.next()).type);
    })().catch(() => {});
    for (const call of [preview(machine), run(machine, AT)]) {
      expect((await app.inject({ ...call, headers: orchestratorHeaders(bobId, head!.id) })).statusCode, `${call.url} from a head for the owner`).toBe(403);
      expect((await app.inject({ ...call, ...as(dana) })).statusCode, `${call.url} from another person`).toBe(403);
      expect((await app.inject({ ...call, ...as(ceo) })).statusCode, `${call.url} from the CEO`).toBe(403);
    }
    expect(heard.filter(type => type.startsWith('disk.cleanup'))).toEqual([]);
  });

  it("refuses a cleaning of the server's own computer, whose built-in node runs every company of the server, even to its owner", async () => {
    const own = createHash('sha256').update('hornhoof-host:linux-0001-abcd').digest('hex');
    const { app, bob, machine } = await bobsMachine({ HORNHOOF_HOST_ID: own });
    const refused = await app.inject({ ...preview(machine), ...as(bob) });
    expect(refused.statusCode).toBe(403);
    expect((await app.inject({ ...run(machine, AT), ...as(bob) })).statusCode).toBe(403);
  });

  it('puts the plans and the results of every node of the machine together, and shows a node that could not as all of it staying', async () => {
    const { app, bob, machine, nodes: [one, two], labels } = await twoNodes();
    const planned = app.inject({ ...preview(machine), ...as(bob) });
    await Promise.all([plans(one!), plans(two!)]);
    const { plan } = (await planned).json();
    expect(plan.expectedBytes).toBe(2 * 4096);
    expect(plan.take.map((item: { id: string }) => item.id).sort()).toEqual(labels.map(label => `${label}/cache/dependencies/aa`).sort());

    const cleaned = app.inject({ ...run(machine, plan.at), ...as(bob) });
    const [, refused] = await Promise.all([cleans(one!), nextOf(two!, 'disk.cleanup.run')]);
    two!.send({ type: 'disk.cleanup.done', requestId: refused.requestId, error: 'the disk could not be read' });
    const { result } = (await cleaned).json();
    expect(result).toMatchObject({ state: 'partial', expectedBytes: 4096, actualBytes: 4096 });
    expect(result.released).toHaveLength(1);
    const silent = result.skips.filter((skip: { reason: string }) => skip.reason === 'unreadable');
    expect(silent).toHaveLength(1);
    expect(silent[0].id).toMatch(/^[0-9a-f-]{8}\/\*$/);
  });

  it('says the plan is stale when the node made another since', async () => {
    const { app, bob, node, machine } = await bobsMachine();
    const planned = app.inject({ ...preview(machine), ...as(bob) });
    await plans(node);
    const { plan } = (await planned).json();
    const cleaned = app.inject({ ...run(machine, plan.at), ...as(bob) });
    const asked = await nextOf(node, 'disk.cleanup.run');
    node.send({ type: 'disk.cleanup.done', requestId: asked.requestId, error: 'stale_plan' });
    const stale = await cleaned;
    expect(stale.statusCode).toBe(409);
    expect(stale.json().error.message).toContain('not the last plan');
  });

  it('says so while no node of the machine is on the line, or none can plan', async () => {
    const { app, bob, node, machine } = await bobsMachine();
    const planned = app.inject({ ...preview(machine), ...as(bob) });
    const asked = await nextOf(node, 'disk.cleanup.plan');
    node.send({ type: 'disk.cleanup.planned', requestId: asked.requestId, error: 'the disk could not be read' });
    const failed = await planned;
    expect(failed.statusCode).toBe(409);
    expect(failed.json().error.message).toContain('the disk could not be read');
    node.close();
    /* Once the server knows the node is off the line, which a word to it says at once. */
    await until(async () => (await app.inject({ method: 'POST', url: `/api/machines/${machine}/disk-measure`, ...as(bob) })).statusCode === 409);
    const off = await app.inject({ ...preview(machine), ...as(bob) });
    expect(off.statusCode).toBe(409);
    expect(off.json().error).toMatchObject({ reason: 'machine_offline' });
  });
});
