import { and, eq, inArray, isNull } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agents, departments, divisionLinks, divisions, divisionStages, pendingWakes, taskEvents, taskRoutes, tasks } from '../src/db/schema.js';
import { returnStage } from '../src/modules/divisions/handoff.js';
import { createCoordinationRoute } from '../src/modules/tasks/echelons-store.js';
import { loadTask } from '../src/modules/tasks/state.js';
import { move } from '../src/modules/tasks/transitions.js';
import { as, setUpCompany, testApp } from './helpers.js';

/* A division's pipeline hands its work on (#2470): a stage task accepted gives the next stage's department its task, held
   by its head, under the same division task; at a fork the division's manager chooses; a stage sends work back along its
   return link, and the work it gets back goes on from where it waits, not down the pipeline again (#2484). */

async function campaign() {
  const { app, db } = await testApp();
  const ceo = await setUpCompany(app);
  const built = await app.inject({ method: 'POST', url: '/api/departments/build', payload: { items: [{ division: { template: 'marketing' }, staff: true }] }, ...as(ceo) });
  if (built.statusCode !== 201) throw new Error(built.body);
  const [division] = await db.select().from(divisions);
  const inside = await db.select().from(departments).where(eq(departments.divisionId, division!.id));
  const dept = (name: string) => inside.find(d => d.name === name)!;
  const headIn = async (departmentId: string) => (await db.select().from(agents).where(and(eq(agents.departmentId, departmentId), eq(agents.kind, 'head'), isNull(agents.removedAt))))[0]!;
  const headOf = (name: string) => headIn(dept(name).id);
  /* A task's route, as create_task gives every task. */
  const routed = (row: typeof tasks.$inferSelect) => db.transaction(tx => createCoordinationRoute(tx, row));
  const [manager] = await db.select().from(agents).where(eq(agents.divisionId, division!.id));
  const stages = await db.select().from(divisionStages);
  const stage = (name: string) => stages.find(s => s.name === name)!;
  const [work] = await db.insert(tasks).values({ companyId: division!.companyId, number: 1, title: 'Launch the spring campaign', divisionId: division!.id, assigneeAgentId: manager!.id }).returning();
  await routed(work!);
  let number = 1;
  /* A stage's task under the division's work, held by the head of the stage's department. */
  const stageTask = async (name: string, holder?: string) => {
    const at = stage(name);
    const head = holder ?? (await headIn(at.departmentId)).id;
    const [row] = await db.insert(tasks).values({ companyId: division!.companyId, number: ++number, title: `${name}: Launch the spring campaign`, parentId: work!.id, departmentId: at.departmentId, divisionStageId: at.id, assigneeAgentId: head }).returning();
    await routed(row!);
    return row!;
  };
  const accept = async (id: string, by: string) => move(app.ctx, await loadTask(db, id), { status: 'done', closedAt: new Date(), assigneeAgentId: null }, { kind: 'done', actor: { agentId: by } });
  const under = async () => db.select().from(tasks).where(eq(tasks.parentId, work!.id));
  return { app, db, division: division!, dept, headOf, manager: manager!, stage, work: work!, stageTask, accept, under, routed };
}

describe("a division's pipeline hands its work on (#2484)", () => {
  it('gives the next stage its task, held by the head of its department, when a stage is accepted', async () => {
    const c = await campaign();
    const brief = await c.stageTask('Brief and goal');
    await c.accept(brief.id, brief.assigneeAgentId!);
    const content = await c.headOf('Content');
    const [next] = (await c.under()).filter(t => t.id !== brief.id);
    expect(next).toMatchObject({ title: 'Text: Launch the spring campaign', departmentId: c.dept('Content').id, divisionStageId: c.stage('Text').id, parentId: c.work.id, assigneeAgentId: content.id, status: 'open' });
    expect(next!.brief).toBe(`The stage Text of Campaign, after #${brief.number} (Brief and goal) was accepted. Read its result first and go on from it.`);
    expect((await c.db.select().from(taskRoutes).where(eq(taskRoutes.taskId, next!.id)))[0]!.state).toMatchObject({ resultKind: 'coordination' });
    expect(await c.db.select().from(pendingWakes).where(eq(pendingWakes.taskId, next!.id))).toEqual([expect.objectContaining({ agentId: content.id, why: 'assigned' })]);
  });

  it('asks the manager to choose at a fork, and hands nothing on after the last stage', async () => {
    const c = await campaign();
    const text = await c.stageTask('Text');
    await c.accept(text.id, text.assigneeAgentId!);
    expect((await c.under()).map(t => t.id)).toEqual([text.id]);
    const [asked] = await c.db.select().from(pendingWakes).where(and(eq(pendingWakes.agentId, c.manager.id), eq(pendingWakes.taskId, c.work.id), eq(pendingWakes.why, 'done')));
    expect(asked!.note).toBe(`#${text.number} finished the stage Text of Campaign. It goes on to Video or Publication: choose one and give it to that department's head with its stage.`);

    const publish = await c.stageTask('Publication');
    await c.accept(publish.id, publish.assigneeAgentId!);
    expect((await c.under()).filter(t => t.status !== 'done')).toEqual([]);
  });

  it('hands nothing on for a task of no stage', async () => {
    const c = await campaign();
    const content = await c.headOf('Content');
    const [plain] = await c.db.insert(tasks).values({ companyId: c.division.companyId, number: 9, title: 'Fix a typo', parentId: c.work.id, departmentId: c.dept('Content').id, assigneeAgentId: content.id }).returning();
    await c.routed(plain!);
    await c.accept(plain!.id, content.id);
    expect((await c.under()).map(t => t.id)).toEqual([plain!.id]);
  });
});

describe("a stage sends its work back along its pipeline's return link (#2484)", () => {
  it('gives the earlier stage a task with the reason and lets this one wait for it', async () => {
    const c = await campaign();
    const video = await c.stageTask('Video');
    const sent = await returnStage(c.app.ctx, { agentId: video.assigneeAgentId! }, video.id, 'The script runs four minutes; we need one.');
    const content = await c.headOf('Content');
    expect(sent.returned).toMatchObject({ title: 'Text again: Launch the spring campaign', departmentId: c.dept('Content').id, divisionStageId: c.stage('Text').id, parentId: c.work.id, assigneeAgentId: content.id });
    expect(sent.returned.brief).toBe(`#${video.number} (Video) sent this back: The script runs four minutes; we need one.`);
    expect((await loadTask(c.db, video.id)).after).toEqual([sent.returned.id]);
    expect(await c.db.select().from(taskEvents).where(eq(taskEvents.taskId, video.id))).toContainEqual(expect.objectContaining({ kind: 'updated', text: 'Sent back to Text: The script runs four minutes; we need one.' }));
    expect(await c.db.select().from(pendingWakes).where(eq(pendingWakes.taskId, sent.returned.id))).toEqual([expect.objectContaining({ agentId: content.id, why: 'assigned' })]);
  });

  it('brings the work back to the stage that waits for it, not down the pipeline again', async () => {
    const c = await campaign();
    const video = await c.stageTask('Video');
    const { returned } = await returnStage(c.app.ctx, { agentId: c.manager.id }, video.id, 'Shorter, please.');
    await c.accept(returned.id, returned.assigneeAgentId!);
    expect((await c.under()).map(t => t.id).sort()).toEqual([video.id, returned.id].sort());
    expect(await c.db.select().from(taskEvents).where(eq(taskEvents.taskId, video.id))).toContainEqual(expect.objectContaining({ kind: 'started' }));
    expect(await c.db.select().from(pendingWakes).where(and(eq(pendingWakes.taskId, video.id), eq(pendingWakes.why, 'assigned')))).toEqual([expect.objectContaining({ agentId: video.assigneeAgentId })]);
  });

  it('asks which stage to go back to where there are two, and goes to the one named', async () => {
    const c = await campaign();
    const video = await c.stageTask('Video');
    const brief = c.stage('Brief and goal');
    await c.db.insert(divisionLinks).values({ companyId: c.division.companyId, pipelineId: brief.pipelineId, fromStageId: c.stage('Video').id, toStageId: brief.id, kind: 'return' });
    await expect(returnStage(c.app.ctx, { agentId: video.assigneeAgentId! }, video.id, 'Wrong goal')).rejects.toMatchObject({ status: 400, message: expect.stringMatching(/^The stage Video goes back to (Text or Brief and goal|Brief and goal or Text): name one as to\.$/) });
    const { returned } = await returnStage(c.app.ctx, { agentId: video.assigneeAgentId! }, video.id, 'Wrong goal', ' brief and goal ');
    expect(returned).toMatchObject({ divisionStageId: brief.id, departmentId: c.dept('Management').id });
  });

  it('refuses work that is closed or carries no stage', async () => {
    const c = await campaign();
    const text = await c.stageTask('Text');
    await c.accept(text.id, text.assigneeAgentId!);
    await expect(returnStage(c.app.ctx, { agentId: c.manager.id }, text.id, 'Again')).rejects.toMatchObject({ status: 409 });
    await expect(returnStage(c.app.ctx, { agentId: c.manager.id }, c.work.id, 'Again')).rejects.toMatchObject({ status: 400, message: `#${c.work.number} carries no stage of a division's pipeline, so it has no way back.` });
  });

  it('refuses a stage with no way back, and anyone but its holder, its head or the manager', async () => {
    const c = await campaign();
    const publish = await c.stageTask('Publication');
    await expect(returnStage(c.app.ctx, { agentId: publish.assigneeAgentId! }, publish.id, 'Again')).rejects.toMatchObject({ status: 400, message: 'The stage Publication of Campaign has no way back. Tell the division\'s project manager what is missing.' });
    const video = await c.stageTask('Video');
    const content = await c.headOf('Content');
    await expect(returnStage(c.app.ctx, { agentId: content.id }, video.id, 'Again')).rejects.toMatchObject({ status: 403 });
    await expect(returnStage(c.app.ctx, { personId: c.division.ownerPersonId ?? '00000000-0000-4000-8000-0000000000f1' }, video.id, 'Again')).rejects.toMatchObject({ status: 403 });
    /* With no head and no manager there, the orchestrator would get the stage's task, but it does not send work back. */
    const [orchestrator] = await c.db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
    await c.db.update(agents).set({ removedAt: new Date() }).where(inArray(agents.id, [(await c.headOf('Video production')).id, c.manager.id]));
    await expect(returnStage(c.app.ctx, { agentId: orchestrator!.id }, video.id, 'Again')).rejects.toMatchObject({ status: 403 });
  });
});
