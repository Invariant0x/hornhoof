import { and, count, eq, isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import type { Db } from '../../db/client.js';
import { agents, jobs, nodes, subscriptions } from '../../db/schema.js';
import { ownMachine, type NodeIdentity } from '../nodes/hub.js';
import { roomFor } from '../nodes/program-room.js';
import { lookRoom, placement, type PlacedAgent, type Placement } from './placement.js';

type Reader = Pick<Db, 'select'>;
type Plan = Pick<typeof subscriptions.$inferSelect, 'id' | 'kind' | 'label' | 'turnLimit'>;
type MachineRoom = (node: NodeIdentity, machineId: string) => boolean;
/* The turns that count together against a plan's limit on a machine: those of one department's employees. The orchestrator
   and the employees of no department are one more group, null. */
type Counted = PlacedAgent & { departmentId: string | null };
export type SubscriptionWait = { label: string; running: number; limit: number };

const ofGroup = (departmentId: string | null) => (departmentId ? eq(agents.departmentId, departmentId) : isNull(agents.departmentId));

/* The plan's running turns of one department's employees, on each machine. */
async function runningByMachine(db: Reader, subscriptionId: string, departmentId: string | null, own: string) {
  const rows = await db.select({ personal: nodes.machineId, builtin: jobs.builtinMachine, running: count() })
    .from(jobs).innerJoin(agents, eq(agents.id, jobs.agentId)).leftJoin(nodes, eq(jobs.nodeId, nodes.id))
    .where(and(eq(jobs.subscriptionId, subscriptionId), eq(jobs.kind, 'conversation'), eq(jobs.status, 'running'), ofGroup(departmentId)))
    .groupBy(nodes.machineId, jobs.builtinMachine);
  const personal = new Map<string, number>();
  const builtin = new Map<string, number>();
  for (const row of rows) {
    const counts = row.personal ? personal : builtin;
    const machine = row.personal ?? row.builtin ?? own;
    counts.set(machine, (counts.get(machine) ?? 0) + row.running);
  }
  return (node: NodeIdentity, machineId: string) => (node.kind === 'node' ? personal : builtin).get(machineId) ?? 0;
}

function belowLimit(running: Awaited<ReturnType<typeof runningByMachine>>, limit: number): MachineRoom {
  return (node, machineId) => running(node, machineId) < limit;
}

/* Choose a machine with room for the agent's department while preserving its other placement constraints. The claim checks
   it again under lock. */
export async function turnPlacement(ctx: Ctx, agent: Counted, plan: Plan): Promise<Placement | null> {
  const running = await runningByMachine(ctx.db, plan.id, agent.departmentId, ownMachine(ctx.config));
  return placement(ctx, agent, plan, node => roomFor(ctx, node, agent.id), belowLimit(running, plan.turnLimit));
}

/* Why the agent's turn waits for the plan, counted in its own department. */
export async function subscriptionWait(ctx: Ctx, agent: Counted, plan: Plan): Promise<SubscriptionWait | null> {
  const roomy = lookRoom(ctx, agent);
  const place = await placement(ctx, agent, plan, roomy, () => true);
  if (!place) return null;
  const running = await runningByMachine(ctx.db, plan.id, agent.departmentId, ownMachine(ctx.config));
  const n = running(place.node, place.machineId);
  if (n < plan.turnLimit || await placement(ctx, agent, plan, roomy, belowLimit(running, plan.turnLimit))) return null;
  return { label: plan.label, running: n, limit: plan.turnLimit };
}

/* The subscription row serializes concurrent claims, terminal turn records and changes to the ceiling. */
export async function lockTurnLimit(db: Reader, subscriptionId: string): Promise<number | null> {
  const [plan] = await db.select({ limit: subscriptions.turnLimit }).from(subscriptions)
    .where(and(eq(subscriptions.id, subscriptionId), isNull(subscriptions.removedAt))).for('no key update');
  return plan?.limit ?? null;
}

/* Whether the agent's department has no place left on the plan at the machine, asked under the plan's lock. */
export async function holdsTurnForRoom(db: Reader, subscriptionId: string, agentId: string | null, node: NodeIdentity, own: string): Promise<boolean> {
  const limit = await lockTurnLimit(db, subscriptionId);
  if (limit === null) return true;
  const [machine] = node.kind === 'node' ? await db.select({ id: nodes.machineId }).from(nodes).where(eq(nodes.id, node.nodeId)) : [];
  const machineId = node.kind === 'builtin' ? node.machine : machine?.id;
  if (!machineId) return true;
  const running = await runningByMachine(db, subscriptionId, await groupOf(db, agentId), own);
  return running(node, machineId) >= limit;
}

/* The department whose turns an agent's turn counts with; null for the orchestrator and employees of none. */
async function groupOf(db: Reader, agentId: string | null): Promise<string | null> {
  if (!agentId) return null;
  const [agent] = await db.select({ departmentId: agents.departmentId }).from(agents).where(eq(agents.id, agentId));
  return agent?.departmentId ?? null;
}
