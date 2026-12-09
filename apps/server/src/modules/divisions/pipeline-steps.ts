import { randomUUID } from 'node:crypto';
import { and, asc, eq, isNull, sql } from 'drizzle-orm';
import { divisionLinks, divisionPipelines, divisionStages, taskEvents, tasks } from '../../db/schema.js';
import { divisionManager, headIdOf } from '../routing/recipients.js';
import { published } from '../tasks/events.js';
import { keepWakes } from '../tasks/outbox.js';
import { lockCompany } from '../tasks/releases.js';
import { CLOSED, refuse, type Actor, type Live, type Task, type Tx, type Wake } from '../tasks/state.js';
import { move } from '../tasks/transitions.js';
import { giveStage, handTo, linkedFrom, sentBack, stageAt, workName, type Stage, type StageAt } from './handoff.js';

/* The steps a division's manager and a stage take on its pipeline (#2484): the manager starts the work and chooses the way on
   at a fork, and a stage sends its work back along a return link. Each is a move of its own, so it lives apart from the
   hand-on that runs inside the move accepting a task (handoff.ts), which tasks/transitions.ts calls: that keeps the tasks'
   modules from importing this one back. */

/* The task a stage's accepted work went on to already, if it did; work it sent back does not count. */
async function wentOnAs(tx: Pick<Tx, 'select'>, done: Task): Promise<number | null> {
  const [given] = await tx.select({ number: tasks.number }).from(taskEvents).innerJoin(tasks, eq(tasks.id, taskEvents.taskId))
    .where(and(eq(taskEvents.kind, 'created'), sql`${taskEvents.data}->>'from' = ${done.id}`, sql`${taskEvents.data} ? 'divisionStage'`, sql`not (${taskEvents.data} ? 'back')`)).limit(1);
  return given?.number ?? null;
}

/* An accepted task of a stage, and its place, that the actor may choose the way on for: only the division's manager. */
async function forkAt(db: Live['db'], actor: Actor, taskId: string): Promise<{ done: Task; at: StageAt }> {
  const [done] = await db.select().from(tasks).where(eq(tasks.id, taskId));
  const at = done?.status === 'done' && done.divisionStageId ? await stageAt(db, done.divisionStageId) : undefined;
  if (!done || !at) throw refuse(409, 'task_invalid', "Only an accepted task of a division's pipeline stage goes on to a next stage.");
  const manager = await divisionManager({ db }, at.divisionId);
  if (!manager || manager.id !== actor.agentId) throw refuse(403, 'task_not_yours', `Where #${done.number} goes on is the division's project manager's to choose.`);
  if (await sentBack(db, done)) throw refuse(409, 'task_invalid', `#${done.number} was sent back, so its work goes back to the task that waits for it, not on.`);
  return { done, at };
}

/* The manager's choice at a fork: the stage named among those the accepted stage leads to gets the work, held by its
   department's head, and only that head is woken. Once: a stage's work goes on one way. */
export async function chooseNextStage(ctx: Live, actor: Actor, taskId: string, to: string): Promise<{ task: Task; given: Task; wakes: Wake[] }> {
  const { done, at } = await forkAt(ctx.db, actor, taskId);
  const next = await linkedFrom(ctx.db, at.stage.id, 'next');
  const target = next.find(s => s.name.toLowerCase() === to.trim().toLowerCase());
  if (!target) throw refuse(400, 'task_invalid', `#${done.number} (${at.stage.name}) goes on to ${next.map(s => s.name).join(' or ') || 'no further stage'}.`);
  const given = await ctx.db.transaction(async tx => {
    await lockCompany(tx, done.companyId);
    const went = await wentOnAs(tx, done);
    if (went !== null) throw refuse(409, 'task_invalid', `#${done.number} went on already, as #${went}.`);
    const handed = await handTo(tx, done, at, target, actor);
    if (!handed) throw refuse(409, 'task_invalid', `Nobody takes work of ${target.name} now: its department has no head and the company no orchestrator.`);
    await keepWakes(tx, done.companyId, [handed.wake]);
    return handed;
  });
  published(ctx, given.task);
  return { task: done, given: given.task, wakes: [given.wake] };
}

/* Who may send a stage's work back: its holder, the head of its department or the division's manager, and nobody who would
   only get the stage's task for want of them. */
async function mayReturn(tx: Pick<Tx, 'select'>, task: Task, at: StageAt, actor: Actor): Promise<boolean> {
  if (actor.personId) return false;
  if (task.assigneeAgentId === actor.agentId) return true;
  const head = await headIdOf({ db: tx }, task.departmentId);
  const manager = await divisionManager({ db: tx }, at.divisionId);
  return [head, manager?.id].includes(actor.agentId);
}

/* The stage a return goes to: the one its return link names, or of several the one named as to. */
function returnTarget(at: StageAt, back: Stage[], to?: string): Stage {
  const named = to?.trim().toLowerCase();
  const target = named ? back.find(s => s.name.toLowerCase() === named) : back.length === 1 ? back[0] : undefined;
  if (target) return target;
  throw refuse(400, 'task_invalid', back.length
    ? `The stage ${at.stage.name} goes back to ${back.map(s => s.name).join(' or ')}: name one as to.`
    : `The stage ${at.stage.name} of ${at.pipeline.name} has no way back. Tell the division's project manager what is missing.`);
}

/* A stage sends its work back along its pipeline's return link, with why: the stage it leads to gets a task with the reason,
   and this one waits for it and goes on once that is accepted. to: the stage's name, when it has more than one way back. */
export async function returnStage(ctx: Live, actor: Actor, taskId: string, reason: string, to?: string): Promise<{ task: Task; returned: Task; wakes: Wake[] }> {
  const [task] = await ctx.db.select().from(tasks).where(eq(tasks.id, taskId));
  if (!task || CLOSED.includes(task.status)) throw refuse(409, 'task_invalid', 'Only open work goes back along its pipeline.');
  const at = task.divisionStageId ? await stageAt(ctx.db, task.divisionStageId) : undefined;
  if (!at) throw refuse(400, 'task_invalid', `#${task.number} carries no stage of a division's pipeline, so it has no way back.`);
  if (!(await mayReturn(ctx.db, task, at, actor))) throw refuse(403, 'task_not_yours', `#${task.number} is not yours to send back.`);
  const target = returnTarget(at, await linkedFrom(ctx.db, at.stage.id, 'return'), to);
  const id = randomUUID();
  let returned: Task | undefined;
  const wakes: Wake[] = [];
  const row = await move(ctx, task, { after: [...task.after, id] }, { kind: 'updated', actor, text: `Sent back to ${target.name}: ${reason}`, data: { returnedTo: target.id, returnTask: id } }, async tx => {
    const name = await workName(tx, task);
    const given = await giveStage(tx, task, at, target, actor, {
      title: `${target.name} again: ${name}`.slice(0, 120),
      brief: `#${task.number} (${at.stage.name}) sent this back: ${reason}`,
      back: true,
    }, id);
    if (!given) throw refuse(409, 'task_invalid', `Nobody takes work of ${target.name} now: its department has no head and the company no orchestrator.`);
    returned = given.task;
    wakes.push(given.wake);
  }, wakes);
  return { task: row, returned: returned!, wakes };
}

/* The pipeline of a division a manager names, or its default one, or its only one. */
async function pipelineNamed(db: Pick<Tx, 'select'>, divisionId: string, name?: string): Promise<typeof divisionPipelines.$inferSelect> {
  const all = await db.select().from(divisionPipelines).where(and(eq(divisionPipelines.divisionId, divisionId), isNull(divisionPipelines.archivedAt))).orderBy(asc(divisionPipelines.position));
  const wanted = name?.trim().toLowerCase();
  const found = wanted ? all.find(p => p.name.toLowerCase() === wanted) : (all.find(p => p.isDefault) ?? (all.length === 1 ? all[0] : undefined));
  if (found) return found;
  throw refuse(400, 'task_invalid', all.length ? `Your division's pipelines are ${all.map(p => p.name).join(' and ')}: name one as pipeline.` : 'Your division has no pipeline yet.');
}

/* The stage of a pipeline its work starts at: the one named, or the one no hand-off leads to. */
async function firstStage(db: Pick<Tx, 'select'>, pipeline: typeof divisionPipelines.$inferSelect, name?: string): Promise<Stage> {
  const stages = await db.select().from(divisionStages).where(eq(divisionStages.pipelineId, pipeline.id)).orderBy(asc(divisionStages.position));
  const led = new Set((await db.select({ to: divisionLinks.toStageId }).from(divisionLinks).where(and(eq(divisionLinks.pipelineId, pipeline.id), eq(divisionLinks.kind, 'next')))).map(l => l.to));
  const wanted = name?.trim().toLowerCase();
  const starts = wanted ? stages.filter(s => s.name.toLowerCase() === wanted) : stages.filter(s => !led.has(s.id));
  if (starts.length === 1) return starts[0]!;
  throw refuse(400, 'task_invalid', `${pipeline.name} starts at ${(wanted || !starts.length ? stages : starts).map(s => s.name).join(' or ') || 'no stage'}: name one as stage.`);
}

/* A division's task the actor starts a pipeline on, and where: only the division's own manager, on its open task. */
async function startAt(db: Live['db'], actor: Actor, taskId: string, input: { pipeline?: string; stage?: string }): Promise<{ parent: Task; at: StageAt }> {
  const [parent] = await db.select().from(tasks).where(eq(tasks.id, taskId));
  if (!parent || CLOSED.includes(parent.status) || !parent.divisionId) throw refuse(409, 'task_invalid', "A pipeline starts under an open task of a division, which its project manager holds.");
  const manager = await divisionManager({ db }, parent.divisionId);
  if (!manager || manager.id !== actor.agentId) throw refuse(403, 'task_not_yours', `#${parent.number} is not of your division.`);
  const pipeline = await pipelineNamed(db, parent.divisionId, input.pipeline);
  const at = await stageAt(db, (await firstStage(db, pipeline, input.stage)).id);
  if (!at || at.divisionId !== parent.divisionId) throw refuse(409, 'task_invalid', `The first stage of ${pipeline.name} has no department in your division now.`);
  return { parent, at };
}

/* The manager starts a division's work on its pipeline (#2484): the first stage's task, under the division's task, goes to
   that stage's department, held by its head, who alone is woken; from there Hornhoof hands it on as each stage is accepted. */
export async function startStage(ctx: Live, actor: Actor, taskId: string, input: { pipeline?: string; stage?: string; title: string; brief: string }): Promise<{ task: Task; given: Task; stage: string; wakes: Wake[] }> {
  const { parent, at } = await startAt(ctx.db, actor, taskId, input);
  const given = await ctx.db.transaction(async tx => {
    await lockCompany(tx, parent.companyId);
    const handed = await giveStage(tx, { ...parent, parentId: parent.id }, at, at.stage, actor, { title: input.title, brief: input.brief });
    if (!handed) throw refuse(409, 'task_invalid', `Nobody takes work of ${at.stage.name} now: its department has no head and the company no orchestrator.`);
    await keepWakes(tx, parent.companyId, [handed.wake]);
    return handed;
  });
  published(ctx, given.task);
  return { task: parent, given: given.task, stage: at.stage.name, wakes: [given.wake] };
}
