import { and, eq, inArray, isNull, sql } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { agents, departments, divisionLinks, divisionPipelines, divisions, divisionStages, pendingWakes, taskEvents, taskRoutes, tasks } from '../src/db/schema.js';
import { chooseNextStage, returnStage, startStage } from '../src/modules/divisions/pipeline-steps.js';
import { createCoordinationRoute } from '../src/modules/tasks/coordination-route.js';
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
  /* The next number of the company, as Hornhoof gives numbers too. */
  const nextNumber = async () => (await db.select({ n: sql<number>`coalesce(max(${tasks.number}), 0)` }).from(tasks))[0]!.n + 1;
  /* A stage's task under the division's work, held by the head of the stage's department. */
  const stageTask = async (name: string, holder?: string) => {
    const at = stage(name);
    const head = holder ?? (await headIn(at.departmentId)).id;
    const [row] = await db.insert(tasks).values({ companyId: division!.companyId, number: await nextNumber(), title: `${name}: Launch the spring campaign`, parentId: work!.id, departmentId: at.departmentId, divisionStageId: at.id, assigneeAgentId: head }).returning();
    await routed(row!);
    return row!;
  };
  const accept = async (id: string, by: string, text?: string) => move(app.ctx, await loadTask(db, id), { status: 'done', closedAt: new Date(), assigneeAgentId: null }, { kind: 'done', actor: { agentId: by }, ...(text ? { text } : {}) });
  /* The wakes made since the last look, so a step shows whom it woke and nobody else. */
  let seen = new Set<string>();
  const newWakes = async () => {
    const rows = (await db.select().from(pendingWakes)).filter(w => !seen.has(w.id));
    seen = new Set([...seen, ...rows.map(w => w.id)]);
    return rows;
  };
  const under = async () => db.select().from(tasks).where(eq(tasks.parentId, work!.id));
  return { app, db, division: division!, dept, headOf, manager: manager!, stage, work: work!, stageTask, accept, under, routed, newWakes };
}

describe("a division's pipeline hands its work on (#2484)", () => {
  it('gives the next stage its task with the result, held by the head of its department, and wakes that head alone', async () => {
    const c = await campaign();
    const brief = await c.stageTask('Brief and goal');
    await c.newWakes();
    await c.accept(brief.id, brief.assigneeAgentId!, 'Goal: 500 schools hear of the release. Tone: plain.');
    const content = await c.headOf('Content');
    const [next] = (await c.under()).filter(t => t.id !== brief.id);
    expect(next).toMatchObject({ title: 'Text: Launch the spring campaign', departmentId: c.dept('Content').id, divisionStageId: c.stage('Text').id, parentId: c.work.id, assigneeAgentId: content.id, status: 'open' });
    expect(next!.brief).toBe(`The stage Text of Campaign, after #${brief.number} (Brief and goal) was accepted. Its result: Goal: 500 schools hear of the release. Tone: plain.`);
    expect((await c.db.select().from(taskRoutes).where(eq(taskRoutes.taskId, next!.id)))[0]!.state).toMatchObject({ resultKind: 'coordination' });
    /* No copy to the manager or the head of the stage before: the hand-off is in the tracker. */
    expect(await c.newWakes()).toEqual([expect.objectContaining({ agentId: content.id, taskId: next!.id, why: 'assigned' })]);
  });

  it('says where to read the result when the stage handed in no words', async () => {
    const c = await campaign();
    const brief = await c.stageTask('Brief and goal');
    await c.accept(brief.id, brief.assigneeAgentId!);
    const [next] = (await c.under()).filter(t => t.id !== brief.id);
    expect(next!.brief).toBe(`The stage Text of Campaign, after #${brief.number} (Brief and goal) was accepted. Read its result there first and go on from it.`);
  });

  it('asks the manager to choose at a fork, hands the work on its choice, and hands nothing on after the last stage', async () => {
    const c = await campaign();
    const text = await c.stageTask('Text');
    await c.newWakes();
    await c.accept(text.id, text.assigneeAgentId!, 'The script, two minutes.');
    expect((await c.under()).map(t => t.id)).toEqual([text.id]);
    const asked = (await c.newWakes()).filter(w => w.why === 'done');
    expect(asked).toEqual([expect.objectContaining({ agentId: c.manager.id, taskId: c.work.id })]);
    expect(asked[0]!.note).toBe(`#${text.number} finished the stage Text of Campaign. It goes on to Video or Publication: choose one with next_stage on #${text.number}, and Hornhoof gives it to that department's head.`);

    const video = await c.headOf('Video production');
    const { given } = await chooseNextStage(c.app.ctx, { agentId: c.manager.id }, text.id, ' video ');
    expect(given).toMatchObject({ title: 'Video: Launch the spring campaign', departmentId: c.dept('Video production').id, divisionStageId: c.stage('Video').id, parentId: c.work.id, assigneeAgentId: video.id });
    expect(given.brief).toBe(`The stage Video of Campaign, after #${text.number} (Text) was accepted. Its result: The script, two minutes.`);
    expect(await c.newWakes()).toEqual([expect.objectContaining({ agentId: video.id, taskId: given.id, why: 'assigned' })]);
    await expect(chooseNextStage(c.app.ctx, { agentId: c.manager.id }, text.id, 'Publication')).rejects.toMatchObject({ status: 409, message: `#${text.number} went on already, as #${given.number}.` });

    const publish = await c.stageTask('Publication');
    const before = (await c.under()).map(t => t.id).sort();
    await c.accept(publish.id, publish.assigneeAgentId!);
    expect((await c.under()).map(t => t.id).sort()).toEqual(before);
  });

  it("lets only the division's manager choose, only an accepted stage's way on, and only one of its next stages", async () => {
    const c = await campaign();
    const text = await c.stageTask('Text');
    await expect(chooseNextStage(c.app.ctx, { agentId: c.manager.id }, text.id, 'Video')).rejects.toMatchObject({ status: 409 });
    await c.accept(text.id, text.assigneeAgentId!);
    await expect(chooseNextStage(c.app.ctx, { agentId: text.assigneeAgentId! }, text.id, 'Video')).rejects.toMatchObject({ status: 403 });
    await expect(chooseNextStage(c.app.ctx, { personId: '00000000-0000-4000-8000-0000000000f1' }, text.id, 'Video')).rejects.toMatchObject({ status: 403 });
    await expect(chooseNextStage(c.app.ctx, { agentId: c.manager.id }, text.id, 'Brief and goal')).rejects.toMatchObject({ status: 400, message: `#${text.number} (Text) goes on to Video or Publication.` });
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

describe("the division's manager starts its work on the pipeline (#2484)", () => {
  it('gives the first stage its task under the division task, held by that head alone, and Hornhoof hands it on from there', async () => {
    const c = await campaign();
    await c.newWakes();
    const started = await startStage(c.app.ctx, { agentId: c.manager.id }, c.work.id, { title: 'Brief: the spring campaign', brief: 'Who we reach and why.' });
    const management = await c.headOf('Management');
    expect(started).toMatchObject({ stage: 'Brief and goal' });
    expect(started.given).toMatchObject({ title: 'Brief: the spring campaign', brief: 'Who we reach and why.', departmentId: c.dept('Management').id, divisionStageId: c.stage('Brief and goal').id, parentId: c.work.id, assigneeAgentId: management.id, status: 'open' });
    expect(await c.newWakes()).toEqual([expect.objectContaining({ agentId: management.id, taskId: started.given.id, why: 'assigned' })]);
    await c.accept(started.given.id, management.id, 'Goal: 500 schools.');
    const content = await c.headOf('Content');
    expect((await c.under()).filter(t => t.id !== started.given.id)).toEqual([expect.objectContaining({ divisionStageId: c.stage('Text').id, assigneeAgentId: content.id })]);
  });

  it("starts at a stage named, and refuses anyone but the division's manager, a stage it has not and a closed task", async () => {
    const c = await campaign();
    const text = await startStage(c.app.ctx, { agentId: c.manager.id }, c.work.id, { stage: ' text ', title: 'Text first', brief: 'The brief is known.' });
    expect(text.given.divisionStageId).toBe(c.stage('Text').id);
    const content = await c.headOf('Content');
    await expect(startStage(c.app.ctx, { agentId: content.id }, c.work.id, { title: 'Mine', brief: 'Mine.' })).rejects.toMatchObject({ status: 403, message: `#${c.work.number} is not of your division.` });
    await expect(startStage(c.app.ctx, { agentId: c.manager.id }, c.work.id, { stage: 'Print', title: 'Print', brief: 'Print.' })).rejects.toMatchObject({ status: 400, message: 'Campaign starts at Brief and goal or Text or Video or Publication: name one as stage.' });
    await expect(startStage(c.app.ctx, { agentId: c.manager.id }, text.given.id, { title: 'Under a stage', brief: 'No.' })).rejects.toMatchObject({ status: 409 });
    await c.db.update(tasks).set({ status: 'cancelled', closedAt: new Date() }).where(eq(tasks.id, c.work.id));
    await expect(startStage(c.app.ctx, { agentId: c.manager.id }, c.work.id, { title: 'Late', brief: 'Late.' })).rejects.toMatchObject({ status: 409 });
  });

  it('starts on the pipeline named, else on the default or the only one, and names them all where it cannot tell', async () => {
    const c = await campaign();
    const [campaignLine] = await c.db.update(divisionPipelines).set({ isDefault: true }).where(eq(divisionPipelines.divisionId, c.division.id)).returning();
    /* A second pipeline of the division: an announcement Content makes. */
    const [launch] = await c.db.insert(divisionPipelines).values({ companyId: c.work.companyId, divisionId: c.division.id, name: 'Launch', position: 1 }).returning();
    await c.db.insert(divisionStages).values({ companyId: c.work.companyId, pipelineId: launch!.id, departmentId: c.dept('Content').id, name: 'Announcement' });
    const start = (pipeline?: string) => startStage(c.app.ctx, { agentId: c.manager.id }, c.work.id, { ...(pipeline === undefined ? {} : { pipeline }), title: 'Work', brief: 'The work.' });
    const both = "Your division's pipelines are Campaign and Launch: name one as pipeline.";
    expect(await start(' lAUNCH ')).toMatchObject({ stage: 'Announcement' });
    expect(await start()).toMatchObject({ stage: 'Brief and goal' });
    await expect(start('Print')).rejects.toMatchObject({ status: 400, message: both });
    await c.db.update(divisionPipelines).set({ isDefault: false }).where(eq(divisionPipelines.id, campaignLine!.id));
    await expect(start()).rejects.toMatchObject({ status: 400, message: both });
    await c.db.update(divisionPipelines).set({ archivedAt: new Date() }).where(eq(divisionPipelines.id, launch!.id));
    expect(await start()).toMatchObject({ stage: 'Brief and goal' });
    await c.db.update(divisionPipelines).set({ archivedAt: new Date() }).where(eq(divisionPipelines.id, campaignLine!.id));
    await expect(start()).rejects.toMatchObject({ status: 400, message: 'Your division has no pipeline yet.' });
  });

  it('hands an accepted stage on once, and not again on a later move of it', async () => {
    const c = await campaign();
    const brief = await c.stageTask('Brief and goal');
    await c.accept(brief.id, brief.assigneeAgentId!);
    const after = (await c.under()).map(t => t.id).sort();
    await move(c.app.ctx, await loadTask(c.db, brief.id), { silent: 0 }, { kind: 'updated', actor: { agentId: c.manager.id } });
    expect((await c.under()).map(t => t.id).sort()).toEqual(after);
  });
});

describe("a stage sends its work back along its pipeline's return link (#2484)", () => {
  it('lets the manager choose the way on at a fork whose stage sent work back before', async () => {
    const c = await campaign();
    const brief = c.stage('Brief and goal');
    await c.db.insert(divisionLinks).values({ companyId: c.division.companyId, pipelineId: brief.pipelineId, fromStageId: c.stage('Text').id, toStageId: brief.id, kind: 'return' });
    const text = await c.stageTask('Text');
    const { returned } = await returnStage(c.app.ctx, { agentId: text.assigneeAgentId! }, text.id, 'Which schools?');
    await c.accept(returned.id, returned.assigneeAgentId!);
    await c.accept(text.id, text.assigneeAgentId!);
    const { given } = await chooseNextStage(c.app.ctx, { agentId: c.manager.id }, text.id, 'Video');
    expect(given.divisionStageId).toBe(c.stage('Video').id);
  });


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

  it('hands an accepted stage on though another task only waits for it, as no return sent it', async () => {
    const c = await campaign();
    const brief = await c.stageTask('Brief and goal');
    const [waiting] = await c.db.insert(tasks).values({ companyId: c.division.companyId, number: 50, title: 'Plan the posts once the goal is set', departmentId: c.dept('Content').id, assigneeAgentId: (await c.headOf('Content')).id, after: [brief.id] }).returning();
    await c.routed(waiting!);
    await c.accept(brief.id, brief.assigneeAgentId!);
    expect((await c.under()).filter(t => t.id !== brief.id)).toEqual([expect.objectContaining({ divisionStageId: c.stage('Text').id })]);
  });

  it('refuses to send work a return sent back on down the pipeline, as it goes back to the task that waits for it', async () => {
    const c = await campaign();
    const video = await c.stageTask('Video');
    const { returned } = await returnStage(c.app.ctx, { agentId: video.assigneeAgentId! }, video.id, 'Shorter, please.');
    await c.accept(returned.id, returned.assigneeAgentId!);
    await expect(chooseNextStage(c.app.ctx, { agentId: c.manager.id }, returned.id, 'Video')).rejects.toMatchObject({ status: 409, message: `#${returned.number} was sent back, so its work goes back to the task that waits for it, not on.` });
    expect((await c.under()).map(t => t.id).sort()).toEqual([video.id, returned.id].sort());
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
