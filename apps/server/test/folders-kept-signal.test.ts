import type { DiskReport } from '@hornhoof/protocol';
import { asc, eq } from 'drizzle-orm';
import { describe, expect, it, onTestFinished } from 'vitest';
import { agents, companies, departments, jobs, subscriptions } from '../src/db/schema.js';
import { minuteRound } from '../src/modules/agents/timers.js';
import { as, connectNode, listen, setUpCompany, testApp, until } from './helpers.js';

/* No ping comes in a test, so no node is dropped for a pong that came late on a busy machine. */
const NODE_PING_MS = '2147483647';
const NODE_KEY = 'k'.repeat(40);
const GB = 1e9;
/* A made-up machine's disk with room to spare, so only what it keeps speaks. */
const ROOMY: DiskReport = { total: 500 * GB, free: 200 * GB, threshold: 50 * GB, parts: { workingCopies: 12 * GB }, low: null, cleaned: [] };
const load = (disk: DiskReport, tests: number) => ({ type: 'load' as const, cpus: 8, load: 1, memFree: 8 * GB, memTotal: 16 * GB, tests, jobs: 0, disk });

describe("Operations hears of the folders a machine keeps for employees who work there no more", () => {
  it('once for each folder, one turn for the machine, never for the worktree of a closed task, and again after it was cleared', async () => {
    const { app, db } = await testApp({ NODE_PING_MS, NODE_KEY });
    onTestFinished(() => app.close());
    const url = await listen(app);
    const ceo = await setUpCompany(app);
    const [acme] = await db.select().from(companies);
    const companyId = acme!.id;
    const [sub] = await db.select().from(subscriptions);
    const builtin = await connectNode(url, NODE_KEY);
    builtin.send({ type: 'hello', version: '0.45.0', loggedIn: true, running: [], load: load(ROOMY, 0) });
    await until(async () => (await db.select().from(subscriptions))[0]!.status === 'ready');
    const [ops] = await db.insert(departments).values({ companyId, templateKey: 'operations', roleCode: 'OPS' }).returning();
    const [rob] = await db.insert(agents).values({ companyId, kind: 'worker', name: 'Rob', roleKey: 'OPS-FIX', departmentId: ops!.id, model: '', subscriptionId: sub!.id }).returning();
    const [dev] = await db.insert(departments).values({ companyId, templateKey: 'development', roleCode: 'DEV' }).returning();
    const [ann] = await db.insert(agents).values({ companyId, kind: 'worker', name: 'Ann', roleKey: 'DEV-DEV', departmentId: dev!.id, model: '', subscriptionId: sub!.id }).returning();

    const round = () =>
      minuteRound(app.ctx, new Date('2026-11-29T22:00:00.000Z'), what => err => {
        throw err instanceof Error ? err : new Error(`${what}: ${String(err)}`);
      });
    const says = async (kept: NonNullable<DiskReport['kept']>, tests: number) => {
      builtin.send(load({ ...ROOMY, kept }, tests));
      await until(async () => (await app.inject({ url: '/api/machines', ...as(ceo) })).json().builtin?.load?.tests === tests);
    };
    const robTurns = () => db.select().from(jobs).where(eq(jobs.agentId, rob!.id)).orderBy(asc(jobs.createdAt));

    const folder = { part: 'workingCopies' as const, agent: ann!.id, path: 'shop', task: null, bytes: 2 * GB, why: 'unpushed' as const };
    const closedTask = { part: 'workingCopies' as const, agent: ann!.id, path: 'shop-7', task: 7, bytes: GB, why: 'uncommitted' as const };
    await says([folder, closedTask], 1);
    await round();
    await round();
    let turns = await robTurns();
    expect(turns).toHaveLength(1);
    expect(turns[0]!.prompt).toMatch(/Ann \([0-9a-f-]{36}\), shop: commits on no remote, 2 GB/);
    expect(turns[0]!.prompt).not.toMatch(/shop-7/);
    expect(turns[0]!.prompt).toMatch(/Do not delete a folder yourself/);

    const notes = { part: 'workingCopies' as const, agent: ann!.id, path: '.', task: null, bytes: GB / 2, why: 'uncommitted' as const, ignored: ['notes.md', 'drafts/'] };
    await says([folder, notes], 2);
    await round();
    turns = await robTurns();
    expect(turns).toHaveLength(2);
    expect(turns[1]!.prompt).toMatch(/Ann \([0-9a-f-]{36}\), \.: changes or files not committed, 0\.5 GB; notes\.md, drafts\//);
    expect(turns[1]!.prompt).not.toMatch(/shop:/);

    await says([], 3);
    await round();
    await says([folder], 4);
    await round();
    expect(await robTurns()).toHaveLength(3);
  });

  it('says nothing while no machine keeps such a folder', async () => {
    const { app, db } = await testApp({ NODE_PING_MS, NODE_KEY });
    onTestFinished(() => app.close());
    const url = await listen(app);
    const ceo = await setUpCompany(app);
    const [acme] = await db.select().from(companies);
    const [sub] = await db.select().from(subscriptions);
    const builtin = await connectNode(url, NODE_KEY);
    builtin.send({ type: 'hello', version: '0.45.0', loggedIn: true, running: [], load: load(ROOMY, 0) });
    await until(async () => (await db.select().from(subscriptions))[0]!.status === 'ready');
    const [ops] = await db.insert(departments).values({ companyId: acme!.id, templateKey: 'operations', roleCode: 'OPS' }).returning();
    const [rob] = await db.insert(agents).values({ companyId: acme!.id, kind: 'worker', name: 'Rob', roleKey: 'OPS-FIX', departmentId: ops!.id, model: '', subscriptionId: sub!.id }).returning();
    builtin.send(load(ROOMY, 1));
    await until(async () => (await app.inject({ url: '/api/machines', ...as(ceo) })).json().builtin?.load?.tests === 1);
    await minuteRound(app.ctx, new Date('2026-11-29T22:00:00.000Z'), what => err => {
      throw err instanceof Error ? err : new Error(`${what}: ${String(err)}`);
    });
    expect(await db.select().from(jobs).where(eq(jobs.agentId, rob!.id))).toHaveLength(0);
  });
});
