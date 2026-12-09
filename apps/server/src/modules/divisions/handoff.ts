import { randomUUID } from 'node:crypto';
import { and, asc, desc, eq, inArray, ne, sql } from 'drizzle-orm';
import { departments, divisionLinks, divisionPipelines, divisionStages, taskEvents, tasks } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { recipientFor, recipientIdFor } from '../routing/recipients.js';
import { createCoordinationRoute } from '../tasks/coordination-route.js';
import { note } from '../tasks/events.js';
import { recordCause } from '../tasks/notification-cause.js';
import { lastTaskNumber } from '../tasks/numbers.js';
import type { Actor, Task, Tx, Wake } from '../tasks/state.js';

/* A division's pipeline carries its work from department to department (#2470): a task that carries a stage is handed on
   when it is accepted, to the next stage's department, and sent back along a return link when the stage finds what it got
   not good enough. Each stage task goes to the head of its department, who breaks it down there. A routine hand-off wakes
   that head once and nobody else: the result goes with the task, and the manager reads hand-offs in the tracker. Only a
   fork, which needs a choice, wakes the manager (Ivan's word of 08.12, #2484).
   What runs here runs inside the move that accepts a task, from tasks/transitions.ts, so nothing here moves a task itself:
   the manager's and a stage's own steps, which do, are in pipeline-steps.ts. */

export type Stage = typeof divisionStages.$inferSelect;
export type StageAt = { stage: Stage; pipeline: typeof divisionPipelines.$inferSelect; divisionId: string };

export async function stageAt(tx: Pick<Tx, 'select'>, stageId: string): Promise<StageAt | undefined> {
  const [row] = await tx
    .select({ stage: divisionStages, pipeline: divisionPipelines, divisionId: departments.divisionId })
    .from(divisionStages)
    .innerJoin(divisionPipelines, eq(divisionPipelines.id, divisionStages.pipelineId))
    .innerJoin(departments, eq(departments.id, divisionStages.departmentId))
    .where(eq(divisionStages.id, stageId));
  return row?.divisionId ? { ...row, divisionId: row.divisionId } : undefined;
}

/* The stages a link of a kind leads to from a stage, in the pipeline's order. */
export async function linkedFrom(tx: Pick<Tx, 'select'>, stageId: string, kind: 'next' | 'return'): Promise<Stage[]> {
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
export async function giveStage(tx: Tx, from: Task, at: StageAt, stage: Stage, actor: Actor, text: { title: string; brief: string; back?: boolean }, id: string = randomUUID()): Promise<{ task: Task; wake: Wake } | null> {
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
  const event = await note(tx, row!, { kind: 'created', actor, text: row!.brief, data: { toStatus: row!.status, assignee: holder.id, after: [], divisionStage: stage.id, from: from.id, ...(text.back ? { back: true } : {}) } });
  const wake: Wake = { agentId: holder.id, taskId: row!.id, why: 'assigned' };
  recordCause([wake], { kind: 'created', actor }, event.id, row!);
  return { task: row!, wake };
}

/* The work a stage got, named as the division's task names it when there is one. */
export async function workName(tx: Pick<Tx, 'select'>, task: Task): Promise<string> {
  if (!task.parentId) return task.title;
  const [parent] = await tx.select({ title: tasks.title }).from(tasks).where(eq(tasks.id, task.parentId));
  return parent?.title ?? task.title;
}

/* What an accepted stage handed in: its last report or acceptance with words, for the next stage to go on from. */
async function resultOf(tx: Pick<Tx, 'select'>, done: Task): Promise<string> {
  const [said] = await tx.select({ text: taskEvents.text }).from(taskEvents)
    .where(and(eq(taskEvents.taskId, done.id), inArray(taskEvents.kind, ['report', 'done']), ne(taskEvents.text, '')))
    .orderBy(desc(taskEvents.createdAt)).limit(1);
  return said?.text?.trim().slice(0, 2000) ?? '';
}

/* The next stage's task, with what the stage before handed in on it, so its head needs no letter to go on. */
export async function handTo(tx: Tx, done: Task, at: StageAt, next: Stage, actor: Actor): Promise<{ task: Task; wake: Wake } | null> {
  const name = await workName(tx, done);
  const result = await resultOf(tx, done);
  const after = `The stage ${next.name} of ${at.pipeline.name}, after #${done.number} (${at.stage.name}) was accepted.`;
  return giveStage(tx, done, at, next, actor, {
    title: `${next.name}: ${name}`.slice(0, 120),
    brief: result ? `${after} Its result: ${result}` : `${after} Read its result there first and go on from it.`,
  });
}

/* A task of a stage was accepted: its work goes on to the next stage, the one its pipeline links it to. At a fork the
   division's manager chooses, and after the last stage nothing more goes on. Work a task waits for, which a return sent,
   goes back to that task and no further. */
export async function handOnStage(tx: Tx, before: Task, done: Task, actor: Actor): Promise<{ wakes: Wake[]; rows: Task[] }> {
  const none = { wakes: [], rows: [] };
  /* Only the move that accepts it: a later move of an accepted task hands nothing on again. */
  if (before.status === 'done' || done.status !== 'done' || !done.divisionStageId) return none;
  const at = await stageAt(tx, done.divisionStageId);
  if (!at || (await sentBack(tx, done))) return none;
  const next = await linkedFrom(tx, at.stage.id, 'next');
  if (next.length > 1) return { wakes: await askToChoose(tx, done, at, next), rows: [] };
  const given = next.length ? await handTo(tx, done, at, next[0]!, actor) : null;
  return given ? { wakes: [given.wake], rows: [given.task] } : none;
}

/* Work a return sent goes back to the task that waits for it, not down the pipeline: the task a return made, as its
   creation says. Another task that only waits for a stage's task stops nothing from going on. */
export async function sentBack(tx: Pick<Tx, 'select'>, done: Task): Promise<boolean> {
  const [made] = await tx.select(idOnly(taskEvents)).from(taskEvents)
    .where(and(eq(taskEvents.taskId, done.id), eq(taskEvents.kind, 'created'), sql`${taskEvents.data} ? 'back'`)).limit(1);
  return Boolean(made);
}

/* At a fork the division's manager chooses the way on, once, with next_stage; Hornhoof then hands the work over. */
async function askToChoose(tx: Pick<Tx, 'select'>, done: Task, at: StageAt, next: Stage[]): Promise<Wake[]> {
  const chooser = await recipientIdFor({ db: tx }, { kind: 'task', companyId: done.companyId, departmentId: null, divisionId: at.divisionId });
  if (!chooser) return [];
  const options = next.map(s => s.name).join(' or ');
  return [{ agentId: chooser, taskId: done.parentId ?? done.id, why: 'done', note: `#${done.number} finished the stage ${at.stage.name} of ${at.pipeline.name}. It goes on to ${options}: choose one with next_stage on #${done.number}, and Hornhoof gives it to that department's head.` }];
}
