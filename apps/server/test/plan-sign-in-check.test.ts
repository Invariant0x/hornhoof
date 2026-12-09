import { eq } from 'drizzle-orm';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { agents, jobs, nodes } from '../src/db/schema.js';
import { nodeIdentity } from '../src/modules/nodes/hub.js';
import { as, connectNode, listen, setUpCompany, testApp, until } from './helpers.js';

/* #2436: a plan's card says what its node's check of the sign-in said, on which machine and when, and how many turns wait
   for that sign-in; the test of a plan says the same. The time is this server's own: a node that has said nothing since the
   server started is not checked yet, whatever its row kept from before. */

const MAC = { machineId: 'mac-0001-abcd', hostname: 'dev-mac', os: 'darwin', arch: 'arm64' };

async function liveCompany() {
  /* No ping comes in a test, so no node is dropped for a pong that came late on a busy machine. */
  const { app, db } = await testApp({ NODE_PING_MS: '2147483647' });
  const url = await listen(app);
  onTestFinished(() => app.close());
  const ceo = await setUpCompany(app);
  return { app, db, url, ceo };
}

type App = Awaited<ReturnType<typeof liveCompany>>['app'];

/* A Claude plan joined on dev-mac, and the node's key there. */
async function claudeOnMac(app: App, ceo: string) {
  const connected = await app.inject({ method: 'POST', url: '/api/subscriptions/connect', payload: { providers: ['claude'] }, ...as(ceo) });
  const code = connected.json().command.split('--join ')[1];
  const joined = await app.inject({ method: 'POST', url: '/api/nodes/join', payload: { code, ...MAC } });
  return joined.json().nodes[0] as { subscriptionId: string; nodeId: string; key: string };
}

const planOf = async (app: App, token: string, id: string) =>
  (await app.inject({ url: '/api/subscriptions', ...as(token) })).json().subscriptions.find((s: { id: string }) => s.id === id) as {
    status: string; signInWaits: number; machines: { hostname: string; status: string; online: boolean; checkedAt: string | null }[];
  };

describe("a plan's sign-in as its node checked it (#2436)", () => {
  it('shows on each machine what the check said and when, and not checked yet until the node says it to this server', async () => {
    const { app, db, url, ceo } = await liveCompany();
    const { subscriptionId: plan, nodeId, key } = await claudeOnMac(app, ceo);
    /* What the row kept from before this server started: signed in once, heard from an hour ago. */
    await db.update(nodes).set({ status: 'ready', lastSeenAt: new Date(Date.now() - 3_600_000) }).where(eq(nodes.id, nodeId));
    expect((await planOf(app, ceo, plan)).machines).toEqual([expect.objectContaining({ hostname: 'dev-mac', checkedAt: null })]);

    const node = await connectNode(url, key);
    onTestFinished(() => node.close());
    const first = Date.now();
    node.send({ type: 'hello', version: '0.9.0', loggedIn: false, running: [] });
    await until(async () => (await planOf(app, ceo, plan)).status === 'needs_login');
    const checked = (await planOf(app, ceo, plan)).machines[0]!;
    expect(checked).toMatchObject({ hostname: 'dev-mac', status: 'needs_login', online: true });
    expect(Date.parse(checked.checkedAt!)).toBeGreaterThanOrEqual(first);

    /* Each status the node sends is a new check, with its own time. */
    const before = Date.parse(checked.checkedAt!);
    vi.useFakeTimers({ toFake: ['Date'], now: before + 120_000 });
    onTestFinished(() => { vi.useRealTimers(); });
    node.send({ type: 'status', loggedIn: false, limits: null });
    await until(async () => (await planOf(app, ceo, plan)).machines[0]!.checkedAt === new Date(before + 120_000).toISOString());
  });

  it('counts the turns that wait on a plan whose sign-in its node does not find, and none once it is signed in', async () => {
    const { app, db, url, ceo } = await liveCompany();
    const { subscriptionId: plan, key } = await claudeOnMac(app, ceo);
    const node = await connectNode(url, key);
    onTestFinished(() => node.close());
    node.send({ type: 'hello', version: '0.9.0', loggedIn: false, running: [] });
    await until(async () => (await planOf(app, ceo, plan)).status === 'needs_login');
    const [orchestrator] = await db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
    const turn = { companyId: orchestrator!.companyId, subscriptionId: plan, agentId: orchestrator!.id, kind: 'conversation' as const, prompt: 'Work.', timeoutMs: 1000 };
    await db.insert(jobs).values([{ ...turn, status: 'queued' }, { ...turn, status: 'queued' }, { ...turn, status: 'done' }]);
    /* A plan's own test is no turn of anyone's work. */
    await db.insert(jobs).values({ ...turn, agentId: null, kind: 'test', status: 'queued' });
    expect(await planOf(app, ceo, plan)).toMatchObject({ status: 'needs_login', signInWaits: 2 });

    node.send({ type: 'status', loggedIn: true, limits: null });
    await until(async () => (await planOf(app, ceo, plan)).status === 'ready');
    expect((await planOf(app, ceo, plan)).signInWaits).toBe(0);
  });

  it("answers a plan's test that cannot run with the node, what its check said and when", async () => {
    const { app, url, ceo } = await liveCompany();
    const { subscriptionId: plan, key } = await claudeOnMac(app, ceo);
    const node = await connectNode(url, key);
    onTestFinished(() => node.close());
    node.send({ type: 'hello', version: '0.9.0', loggedIn: false, running: [] });
    /* A node joined a moment ago needs a sign-in before it says anything: what tells its hello was heard is the time of its
       check. A server with no such time gives none at all, and the asserts below fail at once. */
    await until(async () => (await planOf(app, ceo, plan)).machines[0]!.checkedAt !== null);
    const checkedAt = (await planOf(app, ceo, plan)).machines[0]!.checkedAt;
    const res = await app.inject({ method: 'POST', url: `/api/subscriptions/${plan}/test`, ...as(ceo) });
    expect(res.statusCode).toBe(409);
    const error = res.json().error;
    expect(error.reason).toBe('needs_login');
    expect(error.details).toEqual({ nodes: [{ hostname: 'dev-mac', status: 'needs_login', checkedAt }] });
    expect(error.message).toContain('dev-mac');
    expect(error.message).toContain(checkedAt);
    expect(error.message).toMatch(/browser|app/);
  });

  it("counts a plan's machine online on Machines exactly when Subscriptions does: also while a turn goes on it", async () => {
    const { app, db, url, ceo } = await liveCompany();
    const { subscriptionId: plan, nodeId, key } = await claudeOnMac(app, ceo);
    const node = await connectNode(url, key);
    node.send({ type: 'hello', version: '0.9.0', loggedIn: true, running: [] });
    await until(async () => (await planOf(app, ceo, plan)).status === 'ready');
    const [orchestrator] = await db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
    await db.insert(jobs).values({ companyId: orchestrator!.companyId, subscriptionId: plan, nodeId, agentId: orchestrator!.id, kind: 'conversation', prompt: 'Work.', timeoutMs: 1000, status: 'running', startedAt: new Date() });
    /* Its socket drops, and the turn on it goes on within the time Hornhoof waits for a machine to come back. */
    node.close();
    await until(() => !app.ctx.hub.isOnline(nodeIdentity(nodeId)));
    const onPlans = (await planOf(app, ceo, plan)).machines[0]!.online;
    const machine = (await app.inject({ url: '/api/machines', ...as(ceo) })).json().machines.find((m: { hostname: string }) => m.hostname === 'dev-mac');
    expect(onPlans).toBe(true);
    expect(machine.plans).toEqual([expect.objectContaining({ id: plan, online: onPlans })]);
  });
});
