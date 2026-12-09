import type { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { and, eq, sql } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { hashToken } from '../src/crypto/tokens.js';
import { agents, departments, divisions, divisionStages, goals, jobs, pendingWakes, pipelines, subscriptions, tasks } from '../src/db/schema.js';
import { createTask } from '../src/modules/tasks/engine.js';
import { nudgeTrackerKeepers } from '../src/modules/tracker/nudge.js';
import { as, listen, mcp, setUpCompany, testApp } from './helpers.js';

/* The project manager of a division keeps its tracker, Ivan's word of 08.12: the goals, pipelines and tasks of every
   department of the division and the division's own tasks, in words people read, and never who does the work, its
   status or its route (#2484). */

type Res = { content: { text: string }[]; isError?: boolean };
const call = async (c: Client, name: string, args: Record<string, unknown> = {}) => (await c.callTool({ name, arguments: args })) as Res;

async function company() {
  const { app, db } = await testApp();
  await listen(app);
  const ceo = await setUpCompany(app);
  const built = await app.inject({ method: 'POST', url: '/api/departments/build', payload: { items: [{ division: { template: 'marketing' }, staff: true }, { template: 'sales', staff: true }] }, ...as(ceo) });
  if (built.statusCode !== 201) throw new Error(built.body);
  const [division] = await db.select().from(divisions);
  const [manager] = await db.select().from(agents).where(eq(agents.kind, 'manager'));
  const [content] = await db.select().from(departments).where(eq(departments.name, 'Content'));
  const [sales] = await db.select().from(departments).where(eq(departments.templateKey, 'sales'));
  const headOf = async (departmentId: string) => (await db.select().from(agents).where(and(eq(agents.departmentId, departmentId), eq(agents.kind, 'head'))))[0]!;
  const [sub] = await db.select().from(subscriptions);
  const token = 'division-tracker-token-0123456789abcdef0123456789';
  await db.insert(jobs).values({ companyId: division!.companyId, subscriptionId: sub!.id, agentId: manager!.id, kind: 'conversation', prompt: 'hi', timeoutMs: 900000, status: 'running', startedAt: new Date(), toolTokenHash: hashToken(token) });
  const pm = await mcp(app, token);
  const work = async (departmentId: string, title: string) => {
    const head = await headOf(departmentId);
    return (await createTask(app.ctx, { agentId: head.id }, { title, brief: 'Synthetic work.', body: '', departmentId, assigneeAgentId: head.id, executor: true, resultKind: 'coordination' })).task;
  };
  /* An employee's own tool client, as its running job gets one. */
  const clientOf = async (agentId: string, token: string) => {
    await db.insert(jobs).values({ companyId: division!.companyId, subscriptionId: sub!.id, agentId, kind: 'conversation', prompt: 'hi', timeoutMs: 900000, status: 'running', startedAt: new Date(), toolTokenHash: hashToken(token) });
    return mcp(app, token);
  };
  return { app, db, ctx: app.ctx, division: division!, manager: manager!, content: content!, sales: sales!, pm, work, headOf, clientOf, ceo };
}

describe("a division's project manager keeps its tracker (#2484)", () => {
  it('has the tracker among its role skills', async () => {
    const { app, manager } = await company();
    expect(app.ctx.templates.managers.get('DIV-PRJ')!.skills.map(s => s.id)).toContain('hh-keep-tracker');
    expect(manager.skills).toContain('hh-keep-tracker');
  });

  it("tidies the tasks of every department of its division and the division's own, and no other department's", async () => {
    const { db, division, content, sales, pm, work } = await company();
    const inside = await work(content.id, 'Write the spring post');
    expect((await call(pm, 'tidy_task', { task: inside.number, title: 'Schools read the spring post' })).isError).toBeFalsy();
    expect((await db.select().from(tasks).where(eq(tasks.id, inside.id)))[0]!.title).toBe('Schools read the spring post');

    const [own] = await db.insert(tasks).values({ companyId: division.companyId, number: 900, title: 'Launch the spring campaign', divisionId: division.id }).returning();
    expect((await call(pm, 'tidy_task', { task: own!.number, why: 'Schools choose their tools in spring.' })).isError).toBeFalsy();
    expect((await db.select().from(tasks).where(eq(tasks.id, own!.id)))[0]!.why).toBe('Schools choose their tools in spring.');

    const outside = await work(sales.id, 'Call the district office');
    const refused = await call(pm, 'tidy_task', { task: outside.number, title: 'Anything' });
    expect(refused.isError).toBe(true);
    expect(refused.content[0]!.text).toBe(`#${outside.number} is not of your division. Its own product manager or head keeps it.`);
  });

  it("sets goals and pipelines of its division's departments, each named, and of no other", async () => {
    const { db, content, sales, pm } = await company();
    const goal = await call(pm, 'set_goal', { title: 'Schools hear of the spring release', department: content.id });
    expect(goal.isError).toBeFalsy();
    expect((await db.select().from(goals).where(eq(goals.title, 'Schools hear of the spring release')))[0]!.departmentId).toBe(content.id);
    expect((await call(pm, 'set_goal', { title: 'Unplaced' })).content[0]!.text).toBe('Name the department of the goal, or say it is a goal of the company.');
    expect((await call(pm, 'set_goal', { title: 'Sell more', department: sales.id })).isError).toBe(true);
    expect((await call(pm, 'set_goal', { title: 'Everyone', company: true })).isError).toBe(true);

    const stages = [{ key: 'draft', parent: null, name: 'Draft', ownerRole: 'MKT-WRITE' }];
    expect((await call(pm, 'set_pipeline', { department: content.id, name: 'Posts', stages })).isError).toBeFalsy();
    expect((await db.select().from(pipelines).where(eq(pipelines.name, 'Posts')))[0]!.departmentId).toBe(content.id);
    expect((await call(pm, 'set_pipeline', { department: sales.id, name: 'Calls', stages: [{ key: 'call', parent: null, name: 'Call', ownerRole: 'SAL-SDR' }] })).isError).toBe(true);
  });

  it("reads the pipelines of its division's departments", async () => {
    const { db, division, sales, pm } = await company();
    const inside = new Set((await db.select().from(departments).where(eq(departments.divisionId, division.id))).map(d => d.id));
    const read = JSON.parse((await call(pm, 'goals')).content[0]!.text) as { pipelines: { department: { id: string } }[] };
    expect(read.pipelines.length).toBeGreaterThan(0);
    expect(read.pipelines.every(p => inside.has(p.department.id))).toBe(true);
    expect(read.pipelines.some(p => p.department.id === sales.id)).toBe(false);
  });

  it("gets a round sooner on a change in its division's departments or its own tasks, and not on one elsewhere", async () => {
    const { ctx, db, division, manager, content, sales } = await company();
    const now = Date.parse('2026-03-02T09:00:00.000Z');
    ctx.clock = () => now;
    const nudged = async (place: { departmentId: string | null; divisionId?: string | null }) => {
      await db.update(agents).set({ timerMinutes: 240, timerOrder: 'Go over the tracker.', timerAt: new Date(now - 60 * 60_000), timerNudgedAt: null }).where(eq(agents.id, manager.id));
      await nudgeTrackerKeepers(ctx, { companyId: division.companyId, ...place });
      return (await db.select({ at: agents.timerNudgedAt }).from(agents).where(eq(agents.id, manager.id)))[0]!.at !== null;
    };
    expect(await nudged({ departmentId: content.id })).toBe(true);
    expect(await nudged({ departmentId: null, divisionId: division.id })).toBe(true);
    expect(await nudged({ departmentId: sales.id })).toBe(false);
  });
});

describe("a division's pipeline tools, as its project manager calls them (#2484)", () => {
  it("starts its division's task on the pipeline with start_stage, which no head has and no other division's task takes", async () => {
    const { app, db, division, pm, headOf, clientOf, ceo } = await company();
    const [launch] = await db.insert(tasks).values({ companyId: division.companyId, number: 900, title: 'Launch the spring campaign', divisionId: division.id }).returning();
    const started = await call(pm, 'start_stage', { task: launch!.number, title: 'Brief: the spring campaign', brief: 'Who we reach and why.' });
    expect(started.isError).toBeFalsy();
    const [brief] = await db.select().from(tasks).where(eq(tasks.parentId, launch!.id));
    const [management] = await db.select().from(departments).where(eq(departments.name, 'Management'));
    const head = await headOf(management!.id);
    expect(brief).toMatchObject({ title: 'Brief: the spring campaign', departmentId: management!.id, assigneeAgentId: head.id });
    expect(started.content[0]!.text).toBe(`#900 started at Brief and goal as #${brief!.number}, with its department's head. Hornhoof hands it on as each stage is accepted.`);
    /* Its head alone is woken: the wake went out as its turn. */
    expect(await db.select().from(pendingWakes).where(eq(pendingWakes.taskId, brief!.id))).toEqual([]);
    expect((await db.select().from(jobs).where(eq(jobs.taskId, brief!.id))).map(j => j.agentId)).toEqual([head.id]);

    const built = await app.inject({ method: 'POST', url: '/api/departments/build', payload: { items: [{ division: { template: 'marketing', name: 'Marketing Europe' }, staff: true }] }, ...as(ceo) });
    expect(built.statusCode).toBe(201);
    const [europe] = await db.select().from(divisions).where(eq(divisions.name, 'Marketing Europe'));
    const [theirs] = await db.insert(tasks).values({ companyId: division.companyId, number: 990, title: 'Launch in Europe', divisionId: europe!.id }).returning();
    expect(await call(pm, 'start_stage', { task: theirs!.number, title: 'Brief', brief: 'Brief.' })).toMatchObject({ isError: true, content: [{ text: '#990 is not of your division.' }] });

    const contentHead = await clientOf(head.id, 'division-tracker-head-token-0123456789abcdef012345');
    expect((await contentHead.listTools()).tools.map(t => t.name)).toEqual(expect.arrayContaining(['return_stage']));
    expect((await contentHead.listTools()).tools.map(t => t.name)).not.toContain('start_stage');
  });

  it('chooses the way on at a fork and sends a stage back, and answers a wrong call in words it can act on', async () => {
    const { db, division, pm } = await company();
    const stages = await db.select().from(divisionStages);
    const stage = (name: string) => stages.find(s => s.name === name)!;
    const next = async () => (await db.select({ n: sql<number>`coalesce(max(${tasks.number}), 0)` }).from(tasks))[0]!.n + 1;
    const [work] = await db.insert(tasks).values({ companyId: division.companyId, number: await next(), title: 'Launch the spring campaign', divisionId: division.id }).returning();
    const [text] = await db.insert(tasks).values({ companyId: division.companyId, number: await next(), title: 'Text: Launch the spring campaign', parentId: work!.id, departmentId: stage('Text').departmentId, divisionStageId: stage('Text').id, status: 'done', closedAt: new Date() }).returning();

    const chosen = await call(pm, 'next_stage', { task: text!.number, to: 'Video' });
    const [video] = await db.select().from(tasks).where(eq(tasks.divisionStageId, stage('Video').id));
    expect(chosen.isError).toBeFalsy();
    expect(chosen.content[0]!.text).toBe(`#${text!.number} went on to Video as #${video!.number}, with its head.`);

    const back = await call(pm, 'return_stage', { task: video!.number, reason: 'Shorter, please.' });
    expect(back.isError).toBeFalsy();
    expect(back.content[0]!.text).toMatch(new RegExp(`^#${video!.number} went back to its earlier stage as #\\d+\\. It waits for that`));

    const again = await call(pm, 'next_stage', { task: text!.number, to: 'Publication' });
    expect(again).toMatchObject({ isError: true, content: [{ text: `#${text!.number} went on already, as #${video!.number}.` }] });
    expect((await call(pm, 'next_stage', { task: 99999, to: 'Video' })).content[0]!.text).toBe('There is no task 99999.');
  });
});
