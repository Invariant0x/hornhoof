import type { EchelonStage } from '@hornhoof/protocol/echelons';
import { and, eq, isNotNull, lte, notInArray, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agents, jobs, taskEvents, tasks } from '../../db/schema.js';
import { idOnly, only } from '../../db/selections.js';
import { loggable } from '../../errors.js';
import { enqueueTurn } from '../conversation/queue.js';
import { checkerStands, standText } from './checker-stands.js';
import { departmentHead } from './echelons-assign.js';
import { resumeStandingRoutes } from './engine.js';
import { ownNote } from './events.js';
import { routeOf } from './route-records.js';
import { CLOSED, loadTask, type Task } from './state.js';
import { wakeAll } from './wake.js';

/* How long a checker's turn on its stage waits on a plan that cannot work before the head hears of it. */
export const STANDING_MS = 60 * 60_000;
const CHECKING: ReadonlySet<EchelonStage> = new Set(['review', 'cleanup', 'security', 'tests']);

type LongWait = { taskId: string; agentId: string };

/* Each minute: a stage that waited as everyone who fits stood takes a checker whose plan can work again, and the head
   hears of a stage whose owner's plan has kept it waiting over an hour (#2454). */
export async function standingCheckersRound(ctx: Ctx, now: Date): Promise<void> {
  await wakeAll(ctx, (await resumeStandingRoutes(ctx)).wakes);
  await tellOfStandingCheckers(ctx, now);
}

/* A checking stage whose owner's turn on the task waited over an hour on a plan that cannot work now: the head hears of it
   once for that task, stage and owner, and the task keeps the line in its history (#2454). */
export async function tellOfStandingCheckers(ctx: Ctx, now: Date): Promise<void> {
  for (const wait of await longWaits(ctx, now)) {
    await tellOfOne(ctx, wait).catch(error => ctx.log.warn({ error: loggable(error), taskId: wait.taskId }, 'Telling the head of a stage whose owner cannot work failed.'));
  }
}

/* The holders of open tasks with a turn on them queued over an hour ago. */
const longWaits = (ctx: Ctx, now: Date): Promise<LongWait[]> =>
  ctx.db.selectDistinct({ taskId: sql<string>`${jobs.taskId}`, agentId: jobs.agentId }).from(jobs)
    .innerJoin(tasks, and(eq(tasks.id, jobs.taskId), eq(tasks.assigneeAgentId, jobs.agentId)))
    .where(and(eq(jobs.status, 'queued'), isNotNull(jobs.taskId), lte(jobs.createdAt, new Date(now.getTime() - STANDING_MS)), notInArray(tasks.status, [...CLOSED])));

async function tellOfOne(ctx: Ctx, wait: LongWait): Promise<void> {
  const task = await loadTask(ctx.db, wait.taskId);
  const stage = await heldStage(ctx, task, wait.agentId);
  if (!stage || (await toldBefore(ctx, task, stage, wait.agentId))) return;
  const stand = await checkerStands(ctx, wait.agentId);
  if (!stand) return;
  const [holder] = await ctx.db.select(only(agents, 'name')).from(agents).where(eq(agents.id, wait.agentId));
  const text = `#${task.number}: its ${stage} has waited over an hour for ${standText(holder?.name ?? 'its owner', stand)}. Assign the stage to another eligible employee with update_task, echelonStage and ownerAgentId, or let it wait.`;
  await ctx.db.transaction(tx => ownNote(tx, task, { kind: 'stuck', text, data: { standing: { stage, agentId: wait.agentId } } }));
  const head = await departmentHead(ctx.db, task).catch(() => null);
  if (head) await enqueueTurn(ctx, { companyId: task.companyId, agentId: head, prompt: text, createdBy: null, message: { personId: null, text, notification: { source: 'blocked', tasks: [{ id: task.id, number: task.number }] } } });
}

/* The checking stage the agent holds on the task now, if any. */
async function heldStage(ctx: Ctx, task: Task, agentId: string): Promise<EchelonStage | null> {
  const { stage, phase, assignment } = (await routeOf(ctx.db, task)).state;
  return stage && CHECKING.has(stage) && phase === 'active' && assignment?.agentId === agentId ? stage : null;
}

/* The head heard of this owner at this stage of the task before. */
async function toldBefore(ctx: Ctx, task: Task, stage: EchelonStage, agentId: string): Promise<boolean> {
  const [told] = await ctx.db.select(idOnly(taskEvents)).from(taskEvents).where(and(eq(taskEvents.taskId, task.id), eq(taskEvents.kind, 'stuck'),
    sql`${taskEvents.data}->'standing'->>'stage' = ${stage}`, sql`${taskEvents.data}->'standing'->>'agentId' = ${agentId}`)).limit(1);
  return Boolean(told);
}
