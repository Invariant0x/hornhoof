import { and, eq, isNotNull, isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agents, tasks, testParts, testRuns } from '../../db/schema.js';
import type { NodeIdentity } from '../nodes/hub.js';
import { partsOfNode } from '../nodes/check-slots.js';
import { liveSubscription } from '../conversation/queue.js';
import { recipientFor } from '../routing/recipients.js';
import { alreadyAlerted, busyAgentIds, enqueueProgramAlarm, screenReader, when } from '../tasks/silent.js';
import { saying } from '../../locales/index.js';
import { WAIT_MS } from './constants.js';

const sending = new WeakMap<Ctx, Set<string>>();

/* Who hears of a part that is silent or waits: the head of whoever started the run, who may read it, or else whoever
   reads screens. */
async function runReader(ctx: Ctx, companyId: string, starter: string | null) {
  const [agent] = starter ? await ctx.db.select().from(agents).where(and(eq(agents.id, starter), eq(agents.companyId, companyId))) : [];
  const head = agent && await recipientFor(ctx, { kind: 'notice', about: agent });
  if (head && head.kind === 'head' && await liveSubscription(ctx, head.id)) return head;
  return screenReader(ctx, companyId, starter ?? '', await busyAgentIds(ctx));
}

/* A repeat attempt has a new id. Someone hears once for the part in its run, including across a reconnect or restart. */
export async function alertSilentPart(ctx: Ctx, node: NodeIdentity, partId: string): Promise<void> {
  const { id, kind, number, companyId, agentId, taskId } = testRuns;
  const [row] = await ctx.db.select({ part: testParts.part, machine: testParts.machineName, startedAt: testParts.startedAt, run: { id, kind, number, companyId, agentId, taskId }, task: tasks.number }).from(testParts)
    .innerJoin(testRuns, eq(testRuns.id, testParts.runId)).innerJoin(tasks, eq(tasks.id, testRuns.taskId))
    .where(and(eq(testParts.id, partId), eq(testParts.status, 'running'), isNotNull(testParts.startedAt), isNull(tasks.paused), partsOfNode(ctx, node)));
  if (!row) return;
  const { run, part } = row;
  const caseId = `run-part:${run.id}:${part}`;
  const pending = sending.get(ctx) ?? new Set<string>();
  sending.set(ctx, pending);
  if (pending.has(caseId)) return;
  pending.add(caseId);
  try {
    if (await alreadyAlerted(ctx, caseId)) return;
    const to = await runReader(ctx, run.companyId, run.agentId);
    if (!to) return;
    const work = run.kind === 'work';
    const name = `${work ? 'Work' : 'Test'} run ${run.number}, part ${part}`;
    const text = `Hornhoof: ${name} on ${row.machine ?? 'a machine'}, running since ${when(row.startedAt!.toISOString())}, has given no output or progress within its expected time. ` +
      `Task #${row.task}. Read ${work ? 'work_run' : 'test_run'} ${run.number} for the part's state.`;
    await enqueueProgramAlarm(ctx, to, { caseId, text, task: { id: run.taskId, number: row.task },
      detail: saying(words => words.notices.runSilent(work, run.number, part)) });
  } finally { pending.delete(caseId); }
}

type QueuedRun = Pick<typeof testRuns.$inferSelect, 'id' | 'kind' | 'number' | 'companyId' | 'agentId' | 'taskId'>;

/* Told once a run, so that a machine is brought on or another way chosen before its waiting parts end unserved. Not while
   its task is paused, as a pause lets no turn reach anybody: once it is resumed, a run that still waits is told of. */
export async function alertQueuedRun(ctx: Ctx, run: QueuedRun, since: Date): Promise<void> {
  const caseId = `run-queue:${run.id}`;
  const [task] = await ctx.db.select({ number: tasks.number, paused: tasks.paused }).from(tasks).where(eq(tasks.id, run.taskId));
  if (!task || task.paused) return;
  if (await alreadyAlerted(ctx, caseId)) return;
  const to = await runReader(ctx, run.companyId, run.agentId);
  if (!to) return;
  const work = run.kind === 'work';
  const text = `Hornhoof: ${work ? 'Work' : 'Test'} run ${run.number} of task #${task.number} has waited for a machine since ${when(since.toISOString())}. ` +
    `A part that waits ${WAIT_MS / 3_600_000} hours ends unserved. Read ${work ? 'work_run' : 'test_run'} ${run.number} for what holds it, then bring a machine on or have it checked another way.`;
  await enqueueProgramAlarm(ctx, to, { caseId, text, task: { id: run.taskId, number: task.number }, detail: saying(words => words.notices.runQueued(work, run.number)) });
}
