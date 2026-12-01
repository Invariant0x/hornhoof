import { machineTurnCeiling, type NodeLoad } from '@hornhoof/protocol';
import { and, count, eq, inArray, isNull, sql, type SQL } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import type { Db } from '../../db/client.js';
import { agents, jobs, nodes, subscriptions } from '../../db/schema.js';
import { nodeIdentity, ownMachine, type NodeHub, type NodeIdentity, type SaidLoad } from '../nodes/hub.js';
import { hostResources, latestReport } from '../nodes/host-load.js';
import { roomFor } from '../nodes/program-room.js';
import { lookRoom, placement, type PlacedAgent, type Placement } from './placement.js';

type Reader = Pick<Db, 'select'>;
type Locker = Pick<Db, 'select' | 'execute'>;
type Plan = Pick<typeof subscriptions.$inferSelect, 'id' | 'kind' | 'label' | 'turnLimit'>;
type MachineRoom = (node: NodeIdentity, machineId: string) => boolean;
type Ceiling = (node: NodeIdentity, machineId: string) => number | null;
/* The turns that count together against a plan's limit on a machine: those of one department's employees. The orchestrator
   and the employees of no department are one more group, null. */
type Counted = PlacedAgent & { departmentId: string | null };
/* machine: the turn waits for the machine's ceiling, counted over all its plans and departments, not for its department's. */
export type SubscriptionWait = { label: string; running: number; limit: number; machine?: true };

const ofGroup = (departmentId: string | null) => (departmentId ? eq(agents.departmentId, departmentId) : isNull(agents.departmentId));

/* The running turns of the plan's employees of one department; with no plan, of every plan and department (#2309). */
const counted = (subscriptionId?: string, departmentId?: string | null): SQL | undefined =>
  subscriptionId === undefined ? undefined : and(eq(jobs.subscriptionId, subscriptionId), ofGroup(departmentId ?? null));

/* Those running turns on each machine. */
async function runningByMachine(db: Reader, own: string, subscriptionId?: string, departmentId?: string | null) {
  const rows = await db.select({ personal: nodes.machineId, builtin: jobs.builtinMachine, running: count() })
    .from(jobs).innerJoin(agents, eq(agents.id, jobs.agentId)).leftJoin(nodes, eq(jobs.nodeId, nodes.id))
    .where(and(eq(jobs.kind, 'conversation'), eq(jobs.status, 'running'), counted(subscriptionId, departmentId)))
    .groupBy(nodes.machineId, jobs.builtinMachine);
  const personal = new Map<string, number>();
  const builtin = new Map<string, number>();
  for (const row of rows) {
    const counts = row.personal ? personal : builtin;
    const machine = row.personal ?? row.builtin ?? own;
    counts.set(machine, (counts.get(machine) ?? 0) + row.running);
  }
  return (node: Pick<NodeIdentity, 'kind'>, machineId: string) => (node.kind === 'node' ? personal : builtin).get(machineId) ?? 0;
}

type Running = Awaited<ReturnType<typeof runningByMachine>>;

function belowLimit(running: Running, limit: number): MachineRoom {
  return (node, machineId) => running(node, machineId) < limit;
}

/* How many turns a machine runs at once, as its node said of its processors and memory last; null while it said nothing,
   and then only each department's limit holds there (#2309). */
const ceilingOf = (load: NodeLoad | null): number | null => (load ? machineTurnCeiling(hostResources(load)) : null);

/* The ceilings of these machines (of every one, given none), from the newest word any node of a machine said: the nodes of
   its plans share its processors and memory, so a plan whose own node said nothing yet still counts under the ceiling its
   card shows. Its built-in node counts apart, by its own word, as its turns do. */
async function ceilings(db: Reader, hub: Pick<NodeHub, 'loadOf'>, machineIds?: string[]): Promise<Ceiling> {
  const rows = await db.select({ id: nodes.id, machineId: nodes.machineId }).from(nodes).where(machineIds && inArray(nodes.machineId, machineIds));
  const said = new Map<string, SaidLoad[]>();
  for (const row of rows) {
    const load = hub.loadOf(nodeIdentity(row.id));
    if (load) said.set(row.machineId, [...(said.get(row.machineId) ?? []), load]);
  }
  return (node, machineId) => (node.kind === 'builtin' ? builtinCeiling(hub, node) : ceilingOf(latestReport(said.get(machineId) ?? []) ?? null));
}

const builtinCeiling = (hub: Pick<NodeHub, 'loadOf'>, node: NodeIdentity): number | null => ceilingOf(hub.loadOf(node));

export async function machineCeiling(db: Reader, hub: Pick<NodeHub, 'loadOf'>, node: NodeIdentity, machineId: string): Promise<number | null> {
  return node.kind === 'builtin' ? builtinCeiling(hub, node) : (await ceilings(db, hub, [machineId]))(node, machineId);
}

/* What a machine's card says of its turns: how many of all its plans and departments run there, and its ceiling; none
   while its node said nothing of its processors. */
export type MachineTurns = { running: number; ceiling: number };
export const machineTurns = (db: Reader, own: string) => runningByMachine(db, own);
export function turnsView(running: number, load: NodeLoad | null): MachineTurns | null {
  const ceiling = ceilingOf(load);
  return ceiling === null ? null : { running, ceiling };
}

function belowCeiling(ceiling: Ceiling, running: Running): MachineRoom {
  return (node, machineId) => running(node, machineId) < (ceiling(node, machineId) ?? Infinity);
}

/* Room for the agent's department on the plan at a machine, and for one more turn of all on the machine. */
async function roomOn(ctx: Ctx, agent: Counted, plan: Plan): Promise<MachineRoom> {
  const own = ownMachine(ctx.config);
  const department = belowLimit(await runningByMachine(ctx.db, own, plan.id, agent.departmentId), plan.turnLimit);
  const machine = belowCeiling(await ceilings(ctx.db, ctx.hub), await runningByMachine(ctx.db, own));
  return (node, machineId) => department(node, machineId) && machine(node, machineId);
}

/* Choose a machine with room for the agent's department and under the machine's ceiling while preserving its other
   placement constraints. The claim checks it again under lock. */
export async function turnPlacement(ctx: Ctx, agent: Counted, plan: Plan): Promise<Placement | null> {
  return placement(ctx, agent, plan, node => roomFor(ctx, node, agent.id), await roomOn(ctx, agent, plan));
}

/* Why the agent's turn waits for the plan, counted in its own department, or on the whole machine when that is full. */
export async function subscriptionWait(ctx: Ctx, agent: Counted, plan: Plan): Promise<SubscriptionWait | null> {
  const roomy = lookRoom(ctx, agent);
  const place = await placement(ctx, agent, plan, roomy, () => true);
  if (!place || await placement(ctx, agent, plan, roomy, await roomOn(ctx, agent, plan))) return null;
  const own = ownMachine(ctx.config);
  const n = (await runningByMachine(ctx.db, own, plan.id, agent.departmentId))(place.node, place.machineId);
  if (n >= plan.turnLimit) return { label: plan.label, running: n, limit: plan.turnLimit };
  const ceiling = await machineCeiling(ctx.db, ctx.hub, place.node, place.machineId);
  return ceiling === null ? null : { label: plan.label, running: (await runningByMachine(ctx.db, own))(place.node, place.machineId), limit: ceiling, machine: true };
}

/* The subscription row serializes concurrent claims, terminal turn records and changes to the ceiling. */
export async function lockTurnLimit(db: Reader, subscriptionId: string): Promise<number | null> {
  const [plan] = await db.select({ limit: subscriptions.turnLimit }).from(subscriptions)
    .where(and(eq(subscriptions.id, subscriptionId), isNull(subscriptions.removedAt))).for('no key update');
  return plan?.limit ?? null;
}

/* Whether the agent's department has no place left on the plan at the machine, or the machine none under its ceiling,
   asked under the plan's lock and the machine's: the plans of one machine take its places one at a time. ceilingOf: the
   machine's ceiling, null while none of its nodes said anything of it. */
export async function holdsTurnForRoom(db: Locker, subscriptionId: string, agentId: string | null, node: NodeIdentity, own: string, ceilingOf: (machineId: string) => Promise<number | null> = async () => null): Promise<boolean> {
  const limit = await lockTurnLimit(db, subscriptionId);
  if (limit === null) return true;
  const [machine] = node.kind === 'node' ? await db.select({ id: nodes.machineId }).from(nodes).where(eq(nodes.id, node.nodeId)) : [];
  const machineId = node.kind === 'builtin' ? node.machine : machine?.id;
  if (!machineId) return true;
  const running = await runningByMachine(db, own, subscriptionId, await groupOf(db, agentId));
  if (running(node, machineId) >= limit) return true;
  const ceiling = await ceilingOf(machineId);
  return ceiling !== null && (await machineFull(db, node, machineId, own, ceiling));
}

/* Whether the machine runs its ceiling of turns, counted under a lock of its own, which a claim of any plan there takes. */
async function machineFull(db: Locker, node: NodeIdentity, machineId: string, own: string, ceiling: number): Promise<boolean> {
  await db.execute(sql`SELECT pg_advisory_xact_lock(hashtextextended(${`turns:${node.kind}:${machineId}`}, 0))`);
  return (await runningByMachine(db, own))(node, machineId) >= ceiling;
}

/* The department whose turns an agent's turn counts with; null for the orchestrator and employees of none. */
async function groupOf(db: Reader, agentId: string | null): Promise<string | null> {
  if (!agentId) return null;
  const [agent] = await db.select({ departmentId: agents.departmentId }).from(agents).where(eq(agents.id, agentId));
  return agent?.departmentId ?? null;
}
