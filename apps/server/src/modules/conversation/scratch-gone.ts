import { and, eq, gt, gte, lt, sql, type SQL } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { jobs, machines, nodes } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';

const at = (d: Date) => `${d.toISOString().slice(0, 16).replace('T', ' ')} UTC`;

/* What an agent kept in its node's /tmp, its scratchpad too, is gone once the node runs in a new container, as after an
   update that replaced it. The agent's first turn on that node since that carries words says so, when a turn of it ran
   there before: a turn that went out with none, as one that only starts the program or an assistant's new session sent
   as its program built it, told nothing, and the next one says it. */
export async function scratchGone(db: Pick<Ctx['db'], 'select'>, agentId: string, nodeId: string | null): Promise<string | null> {
  if (!nodeId) return null;
  const [node] = await db.select({ since: nodes.containerSince, host: machines.hostname }).from(nodes).leftJoin(machines, eq(machines.id, nodes.machineId)).where(eq(nodes.id, nodeId));
  if (!node?.since) return null;
  const ran = (started: SQL) => db.select(idOnly(jobs)).from(jobs).where(and(eq(jobs.agentId, agentId), eq(jobs.nodeId, nodeId), eq(jobs.kind, 'conversation'), started)).limit(1);
  const note = `The node of ${node.host || 'your machine'} runs in a new container since ${at(node.since)}, as after an update that replaced it: what you kept in its /tmp, your scratchpad too, is gone. Keep what must outlast a turn in your working folder or on the task.`;
  const [before] = await ran(lt(jobs.startedAt, node.since));
  const [told] = await ran(and(gte(jobs.startedAt, node.since), gt(sql`strpos(${jobs.prompt}, ${note})`, 0))!);
  return before && !told ? note : null;
}
