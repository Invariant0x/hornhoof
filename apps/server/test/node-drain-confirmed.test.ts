/* A node that waits for its update waits only for the work it says itself it runs: the parts it counts, and the turns whose
   program it names as running there. A part or a turn the database still holds as running, of which the node says nothing,
   holds no update back (#2287: a part the node no longer had held one 45 minutes, and a turn without a program an hour).
   Without a recent report of the node, the database's own signs decide as before. Made-up machine and people. */
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { LOAD_MS } from '@hornhoof/protocol';
import { eq } from 'drizzle-orm';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { hashToken } from '../src/crypto/tokens.js';
import { agents, companies, departments, jobs, machines, nodes, people, subscriptions, tasks, testParts, testRuns } from '../src/db/schema.js';
import { idOnly } from '../src/db/selections.js';
import { TURN_TIMEOUT_MS } from '../src/modules/conversation/queue.js';
import { handleNodeMessage } from '../src/modules/nodes/messages.js';
import { connectNode, listen, setUpCompany, testApp, until } from './helpers.js';

const BUILTIN_KEY = 'builtin-confirmed-drain-key-0123456789ab';
const NODE_KEY = 'personal-confirmed-drain-key-0123456789';

/* A personal node, online, with one turn of its worker that it took a minute ago, well within the time a turn just taken
   counts as live by the database alone; and its updater asking to let it move. */
async function stand() {
  vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] });
  vi.setSystemTime(new Date('2026-11-30T20:00:00.000Z'));
  onTestFinished(() => { vi.useRealTimers(); });
  const { app, db } = await testApp({ NODE_KEY: BUILTIN_KEY, HORNHOOF_CONTROL_DIR: mkdtempSync(join(tmpdir(), 'hh-confirmed-drain-')) });
  await setUpCompany(app);
  const url = await listen(app);
  const [company] = await db.select().from(companies);
  const [person] = await db.select(idOnly(people)).from(people);
  const [dept] = await db.insert(departments).values({ companyId: company!.id, templateKey: 'development', roleCode: 'DEV' }).returning();
  const [machine] = await db.insert(machines).values({ companyId: company!.id, personId: person!.id, machineKey: 'desk-host-key', hostname: 'desk' }).returning();
  const [sub] = await db.insert(subscriptions).values({ companyId: company!.id, provider: 'claude', kind: 'personal', label: 'Claude', ownerPersonId: person!.id, status: 'ready' }).returning();
  const [node] = await db.insert(nodes).values({ companyId: company!.id, machineId: machine!.id, subscriptionId: sub!.id, keyHash: hashToken(NODE_KEY), status: 'ready', version: '0.45.10' }).returning();
  const [worker] = await db.insert(agents).values({ companyId: company!.id, departmentId: dept!.id, subscriptionId: sub!.id, nodeId: node!.id, kind: 'worker', model: '', roleKey: 'DEV-BE', name: 'Worker' }).returning();
  const [task] = await db.insert(tasks).values({ companyId: company!.id, number: 1, title: 'Checkout', status: 'working', assigneeAgentId: worker!.id }).returning();
  const takenAt = new Date(Date.now() - 60_000);
  const [turn] = await db.insert(jobs).values({ companyId: company!.id, subscriptionId: sub!.id, agentId: worker!.id, nodeId: node!.id, taskId: task!.id, kind: 'conversation', prompt: 'Work on #1', status: 'running', createdAt: takenAt, startedAt: takenAt, timeoutMs: TURN_TIMEOUT_MS }).returning();
  const sock = await connectNode(url, NODE_KEY);
  onTestFinished(() => sock.close());
  sock.send({ type: 'hello', version: '0.45.10', loggedIn: true, running: [turn!.id] });
  const identity = { kind: 'node' as const, nodeId: node!.id };
  await until(() => app.ctx.hub.isReady(identity));
  /* What the node says it runs, now. */
  const says = (load: { tests: number; jobs: number; live?: string[] }) =>
    handleNodeMessage(app.ctx, identity, { type: 'load', cpus: 8, load: 0.2, memTotal: 16e9, memFree: 12e9, ...load }, new Date());
  const ask = async () => (await app.inject({ method: 'POST', url: '/api/nodes/update', headers: { authorization: `Bearer ${NODE_KEY}` }, payload: {} })).json();
  /* A part of a test run of the turn, which the database holds as running on the node since a minute ago, and the turn
     ended, so the part alone may hold the node. */
  const part = async () => {
    const [run] = await db.insert(testRuns).values({ companyId: company!.id, number: 1, taskId: task!.id, agentId: worker!.id, jobId: turn!.id, kind: 'tests', command: 'make check', timeoutMs: 60 * 60_000, status: 'running' }).returning();
    await db.insert(testParts).values({ companyId: company!.id, runId: run!.id, part: 1, status: 'running', nodeId: node!.id, machineId: machine!.id, machineName: 'desk', queuedAt: takenAt, startedAt: takenAt });
    await db.update(jobs).set({ status: 'done', finishedAt: new Date() }).where(eq(jobs.id, turn!.id));
  };
  return { app, db, worker: worker!, turn: turn!, says, ask, part };
}

describe('a node that waits for its update', () => {
  it('moves at once when it runs none of the turns the database holds as running there', async () => {
    const s = await stand();
    await s.says({ tests: 0, jobs: 0, live: [] });
    expect(await s.ask()).toMatchObject({ ready: true, drain: { state: 'restarting' } });
  });

  it('waits for a turn whose program it names, and moves once it names that program no more', async () => {
    const s = await stand();
    await s.says({ tests: 0, jobs: 1, live: [s.worker.id] });
    expect(await s.ask()).toMatchObject({ ready: false, drain: { state: 'waiting', turnsLeft: 1 } });
    vi.setSystemTime(Date.now() + LOAD_MS);
    await s.says({ tests: 0, jobs: 0, live: [] });
    expect(await s.ask()).toMatchObject({ ready: true, drain: { state: 'restarting' } });
  });

  /* A turn's program comes up only after the node cloned and installed for it, which can take longer than the server keeps
     it as starting: while the node still counts the job, the turn holds the node. */
  it('waits for a turn the node counts while its program is not up yet', async () => {
    const s = await stand();
    vi.setSystemTime(Date.now() + 3 * 60_000);
    await s.says({ tests: 0, jobs: 1, live: [] });
    expect(await s.ask()).toMatchObject({ ready: false, drain: { state: 'waiting', turnsLeft: 1 } });
  });

  /* The jobs a node counts are those Hornhoof sent it: a turn a person typed into the terminal is not among them, and its
     program running there is what the node says of it. */
  it('waits for a turn a person typed, which it does not count, while it names its program', async () => {
    const s = await stand();
    await s.says({ tests: 0, jobs: 0, live: [s.worker.id] });
    expect(await s.ask()).toMatchObject({ ready: false, drain: { state: 'waiting', turnsLeft: 1 } });
  });

  it('moves at once when it counts none of the parts the database holds as running there', async () => {
    const s = await stand();
    await s.part();
    await s.says({ tests: 0, jobs: 0, live: [] });
    expect(await s.ask()).toMatchObject({ ready: true, drain: { state: 'restarting' } });
  });

  it('waits for a part it counts', async () => {
    const s = await stand();
    await s.part();
    await s.says({ tests: 1, jobs: 0, live: [] });
    expect(await s.ask()).toMatchObject({ ready: false, drain: { state: 'waiting', partsLeft: 1 } });
  });

  it('goes by the signs of the work itself when it has not said lately what it runs', async () => {
    const s = await stand();
    await s.says({ tests: 0, jobs: 0, live: [] });
    vi.setSystemTime(Date.now() + 2 * LOAD_MS + 1);
    expect(await s.ask()).toMatchObject({ ready: false, drain: { state: 'waiting', turnsLeft: 1 } });
  });
});
