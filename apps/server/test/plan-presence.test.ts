import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { jobs, machines, nodes, subscriptions, type JOB_KINDS, type JOB_STATUSES } from '../src/db/schema.js';
import { onlineIn, subViews } from '../src/modules/subscriptions/views.js';
import { failureCompany } from './failure-company.js';

const MINUTE = 60_000;
type Turn = { status?: (typeof JOB_STATUSES)[number]; kind?: (typeof JOB_KINDS)[number]; nodeId?: string | null };

/* A hub no node is connected to, each away this long. */
const awayFor = (ms: number) => onlineIn({ isOnline: () => false, builtins: () => [], awaySince: () => Date.now() - ms }, { machineId: null });

async function planOnMachine() {
  const c = await failureCompany();
  await c.db.update(subscriptions).set({ kind: 'personal', provider: 'claude' }).where(eq(subscriptions.id, c.sub.id));
  const [machine] = await c.db.insert(machines).values({ companyId: c.companyId, personId: c.sub.ownerPersonId, machineKey: 'host-a', hostname: 'host-a' }).returning();
  const [node] = await c.db.insert(nodes).values({ companyId: c.companyId, machineId: machine!.id, subscriptionId: c.sub.id, status: 'ready', version: '0.5.2', keyHash: 'hash' }).returning();
  const turn = (over: Turn = {}) => c.db.insert(jobs).values({ companyId: c.companyId, subscriptionId: c.sub.id, nodeId: node!.id, prompt: 'work', timeoutMs: 1000, status: 'running', kind: 'conversation', ...over });
  return { ...c, turn };
}

async function shown(c: Awaited<ReturnType<typeof failureCompany>>, online: ReturnType<typeof awayFor>) {
  const [view] = await subViews(c.db, online, c.sub.id);
  return { plan: view!.online, machines: view!.machines.map(m => m.online) };
}

describe('whether a plan is online', () => {
  it('is proved by a turn running on its machine, whose connection dropped a minute ago', async () => {
    const c = await planOnMachine();
    await c.turn();
    expect(await shown(c, awayFor(MINUTE))).toEqual({ plan: true, machines: [true] });
  });

  /* Hornhoof keeps such a turn for the machine, and counts a machine as gone after five minutes. */
  it('is not proved by a turn kept for a machine that has been away six minutes', async () => {
    const c = await planOnMachine();
    await c.turn();
    expect(await shown(c, awayFor(6 * MINUTE))).toEqual({ plan: false, machines: [false] });
  });

  it.each<Turn>([{ status: 'queued' }, { status: 'done' }, { kind: 'tools' }])('is not proved by what is no running turn: %o', async over => {
    const c = await planOnMachine();
    await c.turn(over);
    expect(await shown(c, awayFor(MINUTE))).toEqual({ plan: false, machines: [false] });
  });

  /* Clearing a plan's nodes leaves its turns with none: such a turn runs nowhere, though this server's own node is there. */
  it('is not proved by a turn of a plan that names no node', async () => {
    const c = await planOnMachine();
    await c.turn({ nodeId: null });
    expect(await shown(c, awayFor(MINUTE))).toEqual({ plan: false, machines: [false] });
  });

  it.each([[MINUTE, true], [6 * MINUTE, false]])('of a key follows its turn on a built-in node away %i ms', async (ms, online) => {
    const c = await failureCompany();
    await c.db.insert(jobs).values({ companyId: c.companyId, subscriptionId: c.sub.id, prompt: 'work', timeoutMs: 1000, status: 'running', kind: 'conversation' });
    expect((await shown(c, awayFor(ms))).plan).toBe(online);
  });
});

describe("a plan's limits", () => {
  const reading = { status: 'rejected' as const, windows: [{ name: 'five_hour', utilization: 1, resetsAt: '2026-11-03T00:53:00.000Z' }], complete: true };

  /* A screen shows each window's last value with its age, and judges a limit by the time of the reading. */
  it('are shown as last read with the time they were read, however old, a window started over since included', async () => {
    const c = await planOnMachine();
    await c.db.update(subscriptions).set({ limits: reading, limitsUpdatedAt: new Date('2026-11-03T00:40:00.000Z') }).where(eq(subscriptions.id, c.sub.id));
    const [view] = await subViews(c.db, () => false, c.sub.id);
    expect(view).toMatchObject({ limits: reading, limitsUpdatedAt: '2026-11-03T00:40:00.000Z' });
  });

  it('say nothing where the time of the reading is unknown', async () => {
    const c = await planOnMachine();
    await c.db.update(subscriptions).set({ limits: reading, limitsUpdatedAt: null }).where(eq(subscriptions.id, c.sub.id));
    const [view] = await subViews(c.db, () => false, c.sub.id);
    expect(view).toMatchObject({ limits: null, limitsUpdatedAt: null });
  });
});
