import { and, eq, gte, lt, type SQL } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { jobs, machines, nodes } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { when } from '../tasks/silent.js';

/* What an agent kept in its node's /tmp, its scratchpad too, is gone once the node runs in a new container, as after an
   update that replaced it. The agent's first turn on that node since says so, when a turn of it ran there before. */
export async function scratchGone(db: Pick<Ctx['db'], 'select'>, agentId: string, nodeId: string | null): Promise<string | null> {
  if (!nodeId) return null;
  const [node] = await db.select({ since: nodes.containerSince, host: machines.hostname }).from(nodes).leftJoin(machines, eq(machines.id, nodes.machineId)).where(eq(nodes.id, nodeId));
  if (!node?.since) return null;
  const ran = (at: SQL) => db.select(idOnly(jobs)).from(jobs).where(and(eq(jobs.agentId, agentId), eq(jobs.nodeId, nodeId), eq(jobs.kind, 'conversation'), at)).limit(1);
  const [before] = await ran(lt(jobs.startedAt, node.since));
  const [since] = await ran(gte(jobs.startedAt, node.since));
  if (!before || since) return null;
  return `The node of ${node.host || 'your machine'} runs in a new container since ${when(node.since.toISOString())}, as after an update that replaced it: what you kept in its /tmp, your scratchpad too, is gone. Keep what must outlast a turn in your working folder or on the task.`;
}
