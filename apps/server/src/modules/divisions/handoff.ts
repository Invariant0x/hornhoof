import { randomUUID } from 'node:crypto';
import { and, asc, eq, notInArray, sql } from 'drizzle-orm';
import { departments, divisionLinks, divisionPipelines, divisionStages, tasks } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { departmentHead, divisionManager, recipientFor } from '../routing/recipients.js';
import { createCoordinationRoute } from '../tasks/echelons-store.js';
import { note } from '../tasks/events.js';
import { recordCause } from '../tasks/notification-cause.js';
import { lastTaskNumber } from '../tasks/numbers.js';
import { CLOSED, refuse, type Actor, type Live, type Task, type Tx, type Wake } from '../tasks/state.js';
import { move } from '../tasks/transitions.js';

/* A division's pipeline carries its work from department to department (#2470): a task that carries a stage is handed on
   when it is accepted, to the next stage's department, and sent back along a return link when the stage finds what it got
   not good enough. Each stage task goes to the head of its department, who breaks it down there. */

type Stage = typeof divisionStages.$inferSelect;
type StageAt = { stage: Stage; pipeline: typeof divisionPipelines.$inferSelect; divisionId: string };

async function stageAt(tx: Pick<Tx, 'select'>, stageId: string): Promise<StageAt | undefined> {
  const [row] = await tx
    .select({ stage: divisionStages, pipeline: divisionPipelines, divisionId: departments.divisionId })
    .from(divisionStages)
    .innerJoin(divisionPipelines, eq(divisionPipelines.id, divisionStages.pipelineId))
    .innerJoin(departments, eq(departments.id, divisionStages.departmentId))
    .where(eq(divisionStages.id, stageId));
  return row?.divisionId ? { ...row, divisionId: row.divisionId } : undefined;
}

/* The stages a link of a kind leads to from a stage, in the pipeline's order. */
async function linkedFrom(tx: Pick<Tx, 'select'>, stageId: string, kind: 'next' | 'return'): Promise<Stage[]> {
  return tx
    .select({ stage: divisionStages })
    .from(divisionLinks)
    .innerJoin(divisionStages, eq(divisionStages.id, divisionLinks.toStageId))
    .where(and(eq(divisionLinks.fromStageId, stageId), eq(divisionLinks.kind, kind)))
    .orderBy(asc(divisionStages.position))
    .then(rows => rows.map(r => r.stage));
}

/* The work of a stage, under the same task as the stage it comes from: one coordination task for the head of the stage's
   department, which serves what that one served and answers to the same people. */
async function giveStage(tx: Tx, from: Task, at: StageAt, stage: Stage, actor: Actor, text: { title: string; brief: string }, id: string = randomUUID()): Promise<{ task: Task; wake: Wake } | null> {
  const holder = await recipientFor({ db: tx }, { kind: 'task', companyId: from.companyId, departmentId: stage.departmentId, divisionId: at.divisionId });
  if (!holder) return null;
  const last = await lastTaskNumber(tx, from.companyId);
  const [row] = await tx.insert(tasks).values({
    id,
    companyId: from.companyId,
    number: last + 1,
    parentId: from.parentId,
    departmentId: stage.departmentId,
    divisionStageId: stage.id,
    title: text.title,
    brief: text.brief,
    body: '',
    assigneeAgentId: holder.id,
    after: [],
    workKind: from.workKind,
    riskClass: from.riskClass,
    urgent: from.urgent,
    goalId: from.goalId,
    responsiblePersonId: from.responsiblePersonId,
    askedByPersonId: from.askedByPersonId,
    dueAt: from.dueAt,
    createdByPersonId: actor.personId ?? null,
    createdByAgentId: actor.agentId ?? null,
    updatedAt: new Date(),
  }).returning();
  await createCoordinationRoute(tx, row!);
  const event = await note(tx, row!, { kind: 'created', actor, text: row!.brief, data: { toStatus: row!.status, assignee: holder.id, after: [], divisionStage: stage.id, from: from.id } });
  const wake: Wake = { agentId: holder.id, taskId: row!.id, why: 'assigned' };
  recordCause([wake], { kind: 'created', actor }, event.id, row!);
  return { task: row!, wake };
}

/* The work a stage got, named as the division's task names it when there is one. */
async function workName(tx: Pick<Tx, 'select'>, task: Task): Promise<string> {
  if (!task.parentId) return task.title;
  const [parent] = await tx.select({ title: tasks.title }).from(tasks).where(eq(tasks.id, task.parentId));
  return parent?.title ?? task.title;
}

/* A task of a stage was accepted: its work goes on to the next stage, the one its pipeline links it to. At a fork the
   division's manager chooses, and after the last stage nothing more goes on. Work a task waits for, which a return sent,
   goes back to that task and no further. */
export async function handOnStage(tx: Tx, done: Task, actor: Actor): Promise<{ wakes: Wake[]; rows: Task[] }> {
  if (done.status !== 'done' || !done.divisionStageId) return { wakes: [], rows: [] };
  const at = await stageAt(tx, done.divisionStageId);
  if (!at) return { wakes: [], rows: [] };
  const [waiting] = await tx.select(idOnly(tasks)).from(tasks)
    .where(and(eq(tasks.companyId, done.companyId), sql`${tasks.after} @> ${JSON.stringify([done.id])}::jsonb`, notInArray(tasks.status, [...CLOSED]))).limit(1);
  if (waiting) return { wakes: [], rows: [] };
  const next = await linkedFrom(tx, at.stage.id, 'next');
  if (!next.length) return { wakes: [], rows: [] };
  if (next.length > 1) {
    const chooser = await recipientFor({ db: tx }, { kind: 'task', companyId: done.companyId, departmentId: null, divisionId: at.divisionId });
    if (!chooser) return { wakes: [], rows: [] };
    const options = next.map(s => s.name).join(' or ');
    return { wakes: [{ agentId: chooser.id, taskId: done.parentId ?? done.id, why: 'done', note: `#${done.number} finished the stage ${at.stage.name} of ${at.pipeline.name}. It goes on to ${options}: choose one and give it to that department's head with its stage.` }], rows: [] };
  }
  const name = await workName(tx, done);
  const given = await giveStage(tx, done, at, next[0]!, actor, {
    title: `${next[0]!.name}: ${name}`.slice(0, 120),
    brief: `The stage ${next[0]!.name} of ${at.pipeline.name}, after #${done.number} (${at.stage.name}) was accepted. Read its result first and go on from it.`,
  });
  return given ? { wakes: [given.wake], rows: [given.task] } : { wakes: [], rows: [] };
}

/* Who may send a stage's work back: its holder, the head of its department or the division's manager, and nobody who would
   only get the stage's task for want of them. */
async function mayReturn(tx: Pick<Tx, 'select'>, task: Task, at: StageAt, actor: Actor): Promise<boolean> {
  if (actor.personId) return false;
  if (task.assigneeAgentId === actor.agentId) return true;
  const head = task.departmentId ? await departmentHead({ db: tx }, task.departmentId) : null;
  const manager = await divisionManager({ db: tx }, at.divisionId);
  return [head?.id, manager?.id].includes(actor.agentId);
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
    }, id);
    if (!given) throw refuse(409, 'task_invalid', `Nobody takes work of ${target.name} now: its department has no head and the division no manager.`);
    returned = given.task;
    wakes.push(given.wake);
  }, wakes);
  return { task: row, returned: returned!, wakes };
}

