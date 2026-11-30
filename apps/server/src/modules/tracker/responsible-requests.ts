import { and, eq, inArray, isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agents, requests, taskWaits } from '../../db/schema.js';
import { keepWakes } from '../tasks/outbox.js';
import { refuse, type Actor, type Request, type Task, type Tx, type Wake } from '../tasks/state.js';
import { moveWaitOwner, requestSourceKey } from '../tasks/wait-state.js';

/* The questions about a task that follow whoever answers for it: a question or a choice on the task itself. */
const FOLLOWS: Request['kind'][] = ['question', 'choice'];

/* A request an agent answers, not a person: a stuck task for its head or the orchestrator, or a question about a task a
   department head answers for. */
export const forAnAgent = (r: Pick<Request, 'kind' | 'audience' | 'triageAgentId'>) =>
  r.audience === 'internal' && (r.kind === 'stuck' || (FOLLOWS.includes(r.kind) && r.triageAgentId !== null));

/* Where a new question about the task goes when its asker names nobody: to the head that answers for it, else to the
   person who does. Other questions keep their own rule. */
export function responsibleRoute(task: Pick<Task, 'responsiblePersonId' | 'responsibleAgentId'>, kind: Request['kind'], topic: Request['decisionTopic']): { recipientPersonId?: string; triageAgentId?: string } {
  if (!FOLLOWS.includes(kind) || topic !== 'task') return {};
  if (task.responsibleAgentId) return { triageAgentId: task.responsibleAgentId };
  return task.responsiblePersonId ? { recipientPersonId: task.responsiblePersonId } : {};
}

/* Only a department head of the company still at work may answer for a task in a person's place. */
export async function requireHead(ctx: Pick<Ctx, 'db'>, companyId: string, agentId: string): Promise<string> {
  const [head] = await ctx.db.select({ id: agents.id }).from(agents)
    .where(and(eq(agents.id, agentId), eq(agents.companyId, companyId), eq(agents.kind, 'head'), isNull(agents.removedAt)));
  if (!head) throw refuse(400, 'responsible_invalid', 'Only a department head of the company can answer for a task in place of a person.');
  return head.id;
}

/* A new person or head answers for the task: its open questions that went to the one before, or to nobody named, go to the
   new one, with what waits on them; a head is woken for each. A question someone named another person for stays. */
export async function followResponsible(tx: Tx, before: Task, after: Task, actor: Actor): Promise<Wake[]> {
  const open = await tx.select().from(requests)
    .where(and(eq(requests.taskId, after.id), eq(requests.status, 'open'), eq(requests.decisionTopic, 'task'), inArray(requests.kind, FOLLOWS)));
  const agentId = after.responsibleAgentId;
  const personId = agentId ? null : after.responsiblePersonId;
  if (!agentId && !personId) return [];
  const unnamed = (r: Request) => r.recipientPersonId === null && r.triageAgentId === null;
  const moving = open.filter(r => unnamed(r) || (before.responsiblePersonId !== null && r.recipientPersonId === before.responsiblePersonId) || (before.responsibleAgentId !== null && r.triageAgentId === before.responsibleAgentId));
  const wakes: Wake[] = [];
  for (const request of moving) {
    await tx.update(requests).set({ recipientPersonId: personId, triageAgentId: agentId, explained: null, ...(agentId ? { audience: 'internal' as const } : {}) }).where(eq(requests.id, request.id));
    const [wait] = await tx.select().from(taskWaits).where(and(eq(taskWaits.taskId, after.id), eq(taskWaits.sourceKey, requestSourceKey(request.id)), inArray(taskWaits.state, ['active', 'legacy_needs_plan'])));
    if (wait) await moveWaitOwner(tx, wait, agentId ? { agentId } : { personId: personId! }, actor);
    if (agentId) wakes.push({ agentId, taskId: after.id, why: 'explain', text: request.id });
  }
  await keepWakes(tx, after.companyId, wakes);
  return wakes;
}
