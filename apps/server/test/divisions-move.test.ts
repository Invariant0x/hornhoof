import { and, eq, inArray, isNull } from 'drizzle-orm';
import { describe, expect, it, vi } from 'vitest';
import { agentChanges, agents, departments, divisionLinks, divisionPipelines, divisions, divisionStages, jobs, notebookNotes, pendingWakes, subscriptions, taskEvents, tasks, turns } from '../src/db/schema.js';
import { createCoordinationRoute } from '../src/modules/tasks/coordination-route.js';
import { as, setUpCompany, testApp } from './helpers.js';

/* A move without loss (#2470): a department into a division changes one link, two departments make a division named
   after the one moved into, and a division goes into another with its departments, pipelines and tasks. The tasks,
   people, events, turns and notebook of every department are the same before and after (#2484). */

async function company() {
  const { app, db } = await testApp();
  const ceo = await setUpCompany(app);
  const build = async (payload: Record<string, unknown>) => {
    const res = await app.inject({ method: 'POST', url: '/api/departments/build', payload, ...as(ceo) });
    if (res.statusCode !== 201) throw new Error(res.body);
    return res.json();
  };
  return { app, db, build, refused: async (payload: Record<string, unknown>) => (await app.inject({ method: 'POST', url: '/api/departments/build', payload, ...as(ceo) })).json().error?.message };
}

type Db = Awaited<ReturnType<typeof company>>['db'];

/* Work a department has done and has open, with its log and a note of its head. */
async function withWork(db: Db, name: string, number: number) {
  const [dept] = await db.select().from(departments).where(eq(departments.name, name));
  const [head] = await db.select().from(agents).where(eq(agents.departmentId, dept!.id));
  const [acme] = [dept!.companyId];
  const made = await db.insert(tasks).values([
    { companyId: acme, number, title: `Open work of ${name}`, departmentId: dept!.id, assigneeAgentId: head!.id },
    { companyId: acme, number: number + 1, title: `Done work of ${name}`, departmentId: dept!.id, status: 'done', closedAt: new Date() },
  ]).returning();
  /* Its route, as create_task gives every task. */
  await db.transaction(tx => createCoordinationRoute(tx, made[0]!));
  await db.insert(taskEvents).values(made.map(t => ({ companyId: acme, taskId: t.id, kind: 'created' as const, text: t.title })));
  await db.insert(notebookNotes).values({ companyId: acme, number: 1, text: `How ${name} works`, departmentId: dept!.id });
  return dept!;
}

/* Everything a department holds, row by row, but the link to its division. */
async function holdings(db: Db) {
  const ids = (await db.select({ id: departments.id }).from(departments)).map(d => d.id);
  const rows = async <T extends { id: unknown }>(list: Promise<T[]>) => (await list).sort((a, b) => String(a.id).localeCompare(String(b.id)));
  const work = await rows(db.select().from(tasks).where(inArray(tasks.departmentId, ids)));
  return {
    tasks: work,
    people: await rows(db.select().from(agents).where(inArray(agents.departmentId, ids))),
    events: work.length ? await rows(db.select().from(taskEvents).where(inArray(taskEvents.taskId, work.map(t => t.id)))) : [],
    turns: await rows(db.select().from(turns)),
    notebook: await rows(db.select().from(notebookNotes)),
  };
}

const staffed = (template: string, name?: string) => ({ template, ...(name ? { name } : {}), staff: true });

describe('moving a department (#2484)', () => {
  it('puts a department into a division by its one link, and nothing it holds changes', async () => {
    const { db, build } = await company();
    await build({ items: [staffed('sales', 'Sales'), { division: { template: 'marketing' } }] });
    const sales = await withWork(db, 'Sales', 1);
    const [marketing] = await db.select().from(divisions);
    const before = await holdings(db);
    await build({ items: [{ move: sales.id, into: marketing!.id }] });
    expect((await db.select().from(departments).where(eq(departments.id, sales.id)))[0]!.divisionId).toBe(marketing!.id);
    expect(await holdings(db)).toEqual(before);
  });

  it('makes two departments in no division one, named after the one moved into, with a project manager', async () => {
    const { db, build } = await company();
    await build({ items: [staffed('sales'), staffed('support')] });
    await db.update(departments).set({ name: 'Sales' }).where(eq(departments.templateKey, 'sales'));
    await db.update(departments).set({ name: 'Support' }).where(eq(departments.templateKey, 'support'));
    const sales = await withWork(db, 'Sales', 1);
    const support = await withWork(db, 'Support', 3);
    const before = await holdings(db);
    await build({ items: [{ move: support.id, into: sales.id, staff: true }] });
    const [division] = await db.select().from(divisions);
    expect(division).toMatchObject({ name: 'Sales', templateKey: null });
    expect((await db.select().from(departments).where(inArray(departments.id, [sales.id, support.id]))).map(d => d.divisionId)).toEqual([division!.id, division!.id]);
    expect(await db.select().from(agents).where(eq(agents.divisionId, division!.id))).toEqual([expect.objectContaining({ kind: 'manager', roleKey: 'DIV-PRJ' })]);
    expect(await holdings(db)).toEqual(before);
  });

  it('goes next to a department that is in a division by joining that division', async () => {
    const { db, build } = await company();
    await build({ items: [staffed('sales', 'Sales'), { division: { template: 'marketing' } }] });
    const sales = await withWork(db, 'Sales', 1);
    const [content] = await db.select().from(departments).where(eq(departments.name, 'Content'));
    await build({ items: [{ move: sales.id, into: content!.id }] });
    expect((await db.select().from(departments).where(eq(departments.id, sales.id)))[0]!.divisionId).toBe(content!.divisionId);
    expect(await db.select().from(divisions)).toHaveLength(1);
  });

  it('leaves the stages it held in the division it leaves, and its tasks keep their department', async () => {
    const { db, build } = await company();
    await build({ items: [{ division: { template: 'marketing' } }, { division: { template: 'marketing', name: 'Marketing Europe' } }] });
    const [first, second] = await db.select().from(divisions).orderBy(divisions.position);
    const [video] = await db.select().from(departments).where(eq(departments.divisionId, first!.id)).then(rows => rows.filter(d => d.name === 'Video production'));
    await build({ items: [{ move: video!.id, into: second!.id }] });
    const [campaign] = await db.select().from(divisionPipelines).where(eq(divisionPipelines.divisionId, first!.id));
    expect((await db.select().from(divisionStages).where(eq(divisionStages.pipelineId, campaign!.id))).map(s => s.name).sort()).toEqual(['Brief and goal', 'Publication', 'Text']);
    expect((await db.select().from(departments).where(eq(departments.id, video!.id)))[0]!.divisionId).toBe(second!.id);
  });

  it('keeps the pipeline it leaves whole: the stage before its own hands on to the stage after', async () => {
    const { db, build } = await company();
    await build({ items: [{ division: { template: 'marketing' } }, { division: { template: 'marketing', name: 'Marketing Europe' } }] });
    const [first, second] = await db.select().from(divisions).orderBy(divisions.position);
    const [video] = (await db.select().from(departments).where(eq(departments.divisionId, first!.id))).filter(d => d.name === 'Video production');
    const [campaign] = await db.select().from(divisionPipelines).where(eq(divisionPipelines.divisionId, first!.id));
    const stages = await db.select().from(divisionStages).where(eq(divisionStages.pipelineId, campaign!.id));
    const id = (name: string) => stages.find(st => st.name === name)!.id;
    /* Text goes to Publication only through Video. */
    await db.delete(divisionLinks).where(and(eq(divisionLinks.fromStageId, id('Text')), eq(divisionLinks.toStageId, id('Publication'))));
    await build({ items: [{ move: video!.id, into: second!.id }] });
    const links = await db.select().from(divisionLinks).where(eq(divisionLinks.pipelineId, campaign!.id));
    const named = (from: string, to: string, kind: string) => ({ from, to, kind });
    const nameOf = (stageId: string) => stages.find(st => st.id === stageId)!.name;
    expect(links.map(l => named(nameOf(l.fromStageId), nameOf(l.toStageId), l.kind)).sort((a, b) => `${a.from}${a.to}`.localeCompare(`${b.from}${b.to}`))).toEqual([
      named('Brief and goal', 'Text', 'next'),
      named('Text', 'Publication', 'next'),
    ]);
  });

  it('bridges a run of its stages, through a loop of theirs, to the stage after, and never a stage to itself', async () => {
    const { db, build } = await company();
    await build({ items: [{ division: { template: 'marketing' } }, { division: { template: 'marketing', name: 'Marketing Europe' } }] });
    const [first, second] = await db.select().from(divisions).orderBy(divisions.position);
    const [video] = (await db.select().from(departments).where(eq(departments.divisionId, first!.id))).filter(d => d.name === 'Video production');
    const [campaign] = await db.select().from(divisionPipelines).where(eq(divisionPipelines.divisionId, first!.id));
    const stages = await db.select().from(divisionStages).where(eq(divisionStages.pipelineId, campaign!.id));
    const id = (name: string) => stages.find(st => st.name === name)!.id;
    /* Video hands on to an Edit of its own department, which may send it back to Video or on back to Text, and goes on to
       Publication: Text reaches Publication only through the two stages that go. */
    const [edit] = await db.insert(divisionStages).values({ companyId: campaign!.companyId, pipelineId: campaign!.id, departmentId: video!.id, name: 'Edit', position: 9 }).returning();
    await db.delete(divisionLinks).where(and(eq(divisionLinks.pipelineId, campaign!.id), eq(divisionLinks.kind, 'next'), eq(divisionLinks.toStageId, id('Publication'))));
    const next = (from: string, to: string) => ({ companyId: campaign!.companyId, pipelineId: campaign!.id, fromStageId: from, toStageId: to, kind: 'next' as const });
    await db.insert(divisionLinks).values([next(id('Video'), edit!.id), next(edit!.id, id('Video')), next(edit!.id, id('Text')), next(edit!.id, id('Publication'))]);
    await build({ items: [{ move: video!.id, into: second!.id }] });
    const names = new Map([...stages.map(st => [st.id, st.name] as const), [edit!.id, 'Edit']]);
    const links = await db.select().from(divisionLinks).where(and(eq(divisionLinks.pipelineId, campaign!.id), eq(divisionLinks.kind, 'next')));
    expect(links.map(l => `${names.get(l.fromStageId)} > ${names.get(l.toStageId)}`).sort()).toEqual(['Brief and goal > Text', 'Text > Publication']);
  });

  it("refuses to move a department while work is open at its stages of its division's pipeline", async () => {
    const { db, build, refused } = await company();
    await build({ items: [{ division: { template: 'marketing' } }, { division: { template: 'marketing', name: 'Marketing Europe' } }] });
    const [first, second] = await db.select().from(divisions).orderBy(divisions.position);
    const [video] = (await db.select().from(departments).where(eq(departments.divisionId, first!.id))).filter(d => d.name === 'Video production');
    const [stage] = await db.select().from(divisionStages).where(eq(divisionStages.departmentId, video!.id));
    const [open] = await db.insert(tasks).values({ companyId: first!.companyId, number: 5, title: 'Video: spring', departmentId: video!.id, divisionStageId: stage!.id }).returning();
    expect(await refused({ items: [{ move: video!.id, into: second!.id }] })).toBe(`#5 is at the stage ${stage!.name} of Video production in its division's pipeline. Finish it or send it on first, then move Video production.`);
    expect((await db.select().from(tasks).where(eq(tasks.id, open!.id)))[0]!.divisionStageId).toBe(stage!.id);
    await db.update(tasks).set({ status: 'done', closedAt: new Date() }).where(eq(tasks.id, open!.id));
    await build({ items: [{ move: video!.id, into: second!.id }] });
  });

  it('refuses a move into itself, a division into a department, and a department into the division it is in', async () => {
    const { db, build, refused } = await company();
    await build({ items: [staffed('sales'), { division: { template: 'marketing' } }] });
    const [sales] = await db.select().from(departments).where(eq(departments.templateKey, 'sales'));
    const [marketing] = await db.select().from(divisions);
    const [content] = await db.select().from(departments).where(eq(departments.name, 'Content'));
    expect(await refused({ items: [{ move: sales!.id, into: sales!.id }] })).toBe('A department or a division cannot move into itself.');
    expect(await refused({ items: [{ move: marketing!.id, into: sales!.id }] })).toBe('Marketing is a division: it moves into another division, not into a department.');
    expect(await refused({ items: [{ move: content!.id, into: marketing!.id }] })).toBe("Content is in Marketing's division already.");
  });
});

describe('moving a division into another (#2484)', () => {
  it('takes its departments, pipelines and tasks; its manager leaves and hands its open work to the one who stays', async () => {
    const { app, db, build } = await company();
    await build({ items: [{ division: { template: 'marketing' }, staff: true }, { division: { template: 'marketing', name: 'Marketing Europe' }, staff: true }] });
    const [stays, goes] = await db.select().from(divisions).orderBy(divisions.position);
    const managerOf = async (divisionId: string) => (await db.select().from(agents).where(eq(agents.divisionId, divisionId)))[0]!;
    const leaving = await managerOf(goes!.id);
    const staying = await managerOf(stays!.id);
    const [open] = await db.insert(tasks).values({ companyId: goes!.companyId, number: 1, title: 'Plan the launch', divisionId: goes!.id, assigneeAgentId: leaving.id }).returning();
    await db.transaction(tx => createCoordinationRoute(tx, open!));
    const moved = await db.select().from(departments).where(eq(departments.divisionId, goes!.id));
    await withWork(db, moved[0]!.name!, 2);
    /* A tool step of the leaving manager still runs: it ends with its leaving, as its bot does. */
    const [sub] = await db.select().from(subscriptions);
    const [running] = await db.insert(jobs).values({ companyId: goes!.companyId, subscriptionId: sub!.id, agentId: leaving.id, kind: 'tools', prompt: 'step', timeoutMs: 900000, status: 'running', startedAt: new Date() }).returning();
    const refresh = vi.spyOn(app.ctx.telegram, 'refresh');
    const before = await holdings(db);
    expect(before.tasks.length).toBeGreaterThan(0);
    expect(before.notebook.length).toBeGreaterThan(0);

    await build({ items: [{ move: goes!.id, into: stays!.id }] });
    expect((await db.select().from(divisions).where(eq(divisions.id, goes!.id)))[0]!.removedAt).not.toBeNull();
    expect((await db.select().from(departments).where(inArray(departments.id, moved.map(d => d.id)))).every(d => d.divisionId === stays!.id)).toBe(true);
    const pipelines = await db.select().from(divisionPipelines).where(eq(divisionPipelines.divisionId, stays!.id));
    expect(pipelines.map(p => p.isDefault).sort()).toEqual([false, true]);
    expect((await db.select().from(tasks).where(eq(tasks.id, open!.id)))[0]).toMatchObject({ divisionId: stays!.id, assigneeAgentId: staying.id });
    expect(await db.select().from(pendingWakes).where(eq(pendingWakes.taskId, open!.id))).toEqual([expect.objectContaining({ agentId: staying.id, why: 'assigned' })]);
    expect((await db.select().from(agents).where(eq(agents.id, leaving.id)))[0]!.removedAt).not.toBeNull();
    expect(await db.select().from(agentChanges).where(eq(agentChanges.agentId, leaving.id))).toContainEqual(expect.objectContaining({ field: 'removed' }));
    expect((await db.select().from(jobs).where(eq(jobs.id, running!.id)))[0]!.status).toBe('failed');
    expect(refresh).toHaveBeenCalledWith([leaving.id]);
    expect(await db.select().from(agents).where(eq(agents.kind, 'manager')).then(rows => rows.filter(a => !a.removedAt))).toEqual([expect.objectContaining({ id: staying.id })]);
    expect(await holdings(db)).toEqual(before);
  });

  it('brings its manager along to a division that has none', async () => {
    const { db, build } = await company();
    await build({ items: [{ division: { template: 'marketing' } }, { division: { template: 'marketing', name: 'Marketing Europe' }, staff: true }] });
    const [stays, goes] = await db.select().from(divisions).orderBy(divisions.position);
    const [manager] = await db.select().from(agents).where(eq(agents.divisionId, goes!.id));
    await build({ items: [{ move: goes!.id, into: stays!.id }] });
    expect((await db.select().from(agents).where(eq(agents.id, manager!.id)))[0]).toMatchObject({ divisionId: stays!.id, removedAt: null });
    expect(await db.select().from(divisions).where(isNull(divisions.removedAt))).toEqual([expect.objectContaining({ id: stays!.id })]);
  });
});
