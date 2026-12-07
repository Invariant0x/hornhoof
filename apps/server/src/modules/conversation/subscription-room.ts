import {
  machineTurnCeiling,
  stepTurnThrottle,
  type AdmitReason,
  type PressureState,
  type TurnThrottle,
} from '@hornhoof/protocol';
import { and, count, eq, isNull, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import type { Db } from '../../db/client.js';
import { agents, jobs, machines, nodes, subscriptions } from '../../db/schema.js';
import { builtinOf, nodeIdentity, ownMachine, type NodeHub, type NodeIdentity, type SaidLoad } from '../nodes/hub.js';
import { hostResources, latestReport } from '../nodes/host-load.js';
import { isBuiltinHost, planNodes } from '../nodes/nodes.js';
import { roomFor } from '../nodes/program-room.js';
import { lookRoom, placement, type PlacedAgent, type Placement } from './placement.js';
import { modelName, runsModel, turnModel } from './model-nodes.js';

type Reader = Pick<Db, 'select'>;
type Locker = Pick<Db, 'select' | 'execute'>;
type Plan = Pick<typeof subscriptions.$inferSelect, 'id' | 'kind' | 'label' | 'turnLimit' | 'provider' | 'models'>;
type MachineRoom = (node: NodeIdentity, machineId: string) => boolean;
/* What tells the computers of a server apart: the machine it runs on and its host. */
type Server = { machineId: string | null; hostId: string | null };
/* A machine row, or a built-in node, which names its computer itself. */
type Where = { kind: 'node' } | Extract<NodeIdentity, { kind: 'builtin' }>;
type Row = { id: string; networkId: string | null; machineKey: string };
/* The turns that count together against a plan's limit on a machine: those of one department's employees. The orchestrator
   and the employees of no department are one more group, null. */
type Counted = PlacedAgent & { departmentId: string | null };
/* machine: the turn waits for the machine's ceiling, counted over all its plans and departments, not for its department's.
   disk: what of the machine's disk holds new turns back there, which makes its ceiling none (#2374). */
export type SubscriptionWait = { label: string; running: number; limit: number; machine?: true; disk?: AdmitReason[] };
/* The turn waits for a machine of its plan whose account runs its model: how many of the plan's machines said they run it,
   0 while the plan keeps it from a node that has said nothing since the server started, and the model's name. */
export type ModelWait = { model: string; name: string; machines: number };

const pressureStates = new WeakMap<object, Map<string, PressureState>>();
const dispatchedCeilings = new WeakMap<object, Map<string, number>>();

function mapForHub<V>(store: WeakMap<object, Map<string, V>>, hub: object): Map<string, V> {
  let map = store.get(hub);
  if (!map) {
    map = new Map();
    store.set(hub, map);
  }
  return map;
}

const statesOf = (hub: object) => mapForHub(pressureStates, hub);
const dispatchedOf = (hub: object) => mapForHub(dispatchedCeilings, hub);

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

/* How many turns a machine runs at once, from its processors and memory (#2309) and lowered with hysteresis under disk IO
   pressure or NVMe heat (#2395); null while it said nothing, and then only each department's limit holds there. None while
   its node says its disk holds new turns back, as the computer's own disk is under its reserve: the turns that run go on,
   and no new one starts, a head's or the orchestrator's neither (#2374). disk: the reasons, with their figures. The
   pressure episode goes on while the disk holds turns back, so the ceiling the disk gives back is the throttled one. */
type Ceiling = { ceiling: number; throttle: TurnThrottle | null; disk: AdmitReason[] | null };
function ceilingOf(hub: object, computer: string, load: SaidLoad | null, now?: number): Ceiling | null {
  /* A computer that said nothing just now keeps its episode: a node that dropped under the load and came back goes on with
     the same since, ceiling and calm hold, and Operations is not told of it again. */
  if (!load) return null;
  const states = statesOf(hub);
  const base = machineTurnCeiling(hostResources(load));
  const step = stepTurnThrottle(base, load, states.get(computer) ?? null, now ?? load.at);
  if (step.state) states.set(computer, step.state);
  else states.delete(computer);
  const turn = load.disk?.machine?.admission.turn;
  if (turn?.status === 'stopped') return { ceiling: 0, throttle: step.throttle, disk: turn.reasons.filter(reason => reason.effect === 'stop') };
  return { ceiling: step.ceiling, throttle: step.throttle, disk: null };
}

/* The computer a machine row stands for: the server's own where the row is the computer the server runs on, else its place
   in the network, which names its built-in node, else the row itself. A computer's built-in node, which runs the API keys'
   turns, and the nodes of its plans share its processors and memory, so their turns count together, against one ceiling,
   and the newest word of any of them sets it (#2309). */
const computerOfRow = (server: Server, row: Row): string =>
  isBuiltinHost({ key: row.machineKey, networkId: row.networkId }, server.hostId, server.machineId) ? ownMachine(server) : (row.networkId ?? row.id);

const ROW = { id: machines.id, networkId: machines.networkId, machineKey: machines.machineKey };

/* The computer of a machine row or of a built-in node, of every machine of the server. */
async function computers(db: Reader, server: Server): Promise<(where: Where, machineId: string) => string> {
  const rows = await db.select(ROW).from(machines);
  const of = new Map(rows.map(row => [row.id, computerOfRow(server, row)]));
  return (where, machineId) => (where.kind === 'builtin' ? where.machine : (of.get(machineId) ?? machineId));
}

/* The running turns of all plans and departments on each computer; a turn whose node is gone counts on the server's. */
async function runningOnComputers(db: Reader, server: Server): Promise<(computer: string) => number> {
  const rows = await db.select({ ...ROW, builtin: jobs.builtinMachine, running: count() })
    .from(jobs).innerJoin(agents, eq(agents.id, jobs.agentId)).leftJoin(nodes, eq(jobs.nodeId, nodes.id)).leftJoin(machines, eq(machines.id, nodes.machineId))
    .where(and(eq(jobs.kind, 'conversation'), eq(jobs.status, 'running')))
    .groupBy(machines.id, machines.networkId, machines.machineKey, jobs.builtinMachine);
  const counts = new Map<string, number>();
  for (const { id, networkId, machineKey, builtin, running } of rows) {
    const computer = id === null || machineKey === null ? (builtin ?? ownMachine(server)) : computerOfRow(server, { id, networkId, machineKey });
    counts.set(computer, (counts.get(computer) ?? 0) + running);
  }
  return computer => counts.get(computer) ?? 0;
}

/* The ceilings of the computers, from the newest word any of their nodes said, the built-in node's too; none for a
   computer none of whose nodes said anything. */
async function ceilings(
  db: Reader,
  hub: Pick<NodeHub, 'loadOf'>,
  server: Server,
  now?: number,
): Promise<(computer: string) => Ceiling | null> {
  const rows = await db.select({ ...ROW, node: nodes.id }).from(nodes).innerJoin(machines, eq(machines.id, nodes.machineId));
  const said = new Map<string, SaidLoad[]>();
  for (const { node, ...row } of rows) {
    const computer = computerOfRow(server, row);
    said.set(computer, [...(said.get(computer) ?? []), ...wordOf(hub, nodeIdentity(node))]);
  }
  return computer => ceilingOf(hub, computer, latestReport([...(said.get(computer) ?? []), ...wordOf(hub, builtinOf(computer))]) ?? null, now);
}

const wordOf = (hub: Pick<NodeHub, 'loadOf'>, node: NodeIdentity): SaidLoad[] => {
  const load = hub.loadOf(node);
  return load ? [load] : [];
};

/* What a machine's card says of its turns: how many of all plans and departments run on its computer, its ceiling, and
   any active disk-pressure or temperature reduction (#2395); none while no node of it said anything of its processors.
   disk: why its disk holds new turns back, while it does (#2374). */
export type MachineTurns = { running: number; ceiling: number; throttle?: TurnThrottle; disk?: AdmitReason[] };
export async function machineTurns(
  db: Reader,
  hub: Pick<NodeHub, 'loadOf'>,
  server: Server,
  now?: number,
): Promise<(where: Where, machineId: string) => MachineTurns | null> {
  const computerOf = await computers(db, server);
  const ceilingOn = await ceilings(db, hub, server, now);
  const running = await runningOnComputers(db, server);
  return (where, machineId) => {
    const computer = computerOf(where, machineId);
    const found = ceilingOn(computer);
    if (found === null) return null;
    return {
      running: running(computer),
      ceiling: found.ceiling,
      ...(found.throttle ? { throttle: found.throttle } : {}),
      ...(found.disk ? { disk: found.disk } : {}),
    };
  };
}

/* A machine's computer and its ceiling, which a claim counts the computer's running turns against under its lock. */
export type MachineCap = { computer: string; ceiling: number; disk: AdmitReason[] | null; running: (db: Reader) => Promise<number> };
export async function machineCap(
  db: Reader,
  hub: Pick<NodeHub, 'loadOf'>,
  server: Server,
  node: NodeIdentity,
  machineId: string,
  now?: number,
): Promise<MachineCap | null> {
  const computer = (await computers(db, server))(node, machineId);
  const found = (await ceilings(db, hub, server, now))(computer);
  return found === null ? null : { computer, ceiling: found.ceiling, disk: found.disk, running: async reader => (await runningOnComputers(reader, server))(computer) };
}

/* Records the computer's ceiling after a load report and returns true when it rose above the last ceiling dispatch saw. */
export async function ceilingRoseOnLoad(
  ctx: Pick<Ctx, 'db' | 'hub' | 'config' | 'clock'>,
  node: NodeIdentity,
): Promise<boolean> {
  const [row] = node.kind === 'node' ? await ctx.db.select({ id: nodes.machineId }).from(nodes).where(eq(nodes.id, node.nodeId)) : [];
  const machineId = node.kind === 'builtin' ? node.machine : row?.id;
  if (!machineId) return false;
  const cap = await machineCap(ctx.db, ctx.hub, ctx.config, node, machineId, ctx.clock());
  if (!cap) return false;
  const seen = dispatchedOf(ctx.hub);
  const previous = seen.get(cap.computer);
  seen.set(cap.computer, cap.ceiling);
  return previous !== undefined && cap.ceiling > previous;
}

/* Room for the agent's department on the plan at a machine, and for one more turn of all on the machine's computer. */
async function roomOn(ctx: Ctx, agent: Counted, plan: Plan): Promise<MachineRoom> {
  const department = belowLimit(await runningByMachine(ctx.db, plan.id, agent.departmentId, ownMachine(ctx.config)), plan.turnLimit);
  const turns = await machineTurns(ctx.db, ctx.hub, ctx.config, ctx.clock());
  return (node, machineId) => {
    const machine = turns(node, machineId);
    return department(node, machineId) && (!machine || machine.running < machine.ceiling);
  };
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
  const n = (await runningByMachine(ctx.db, plan.id, agent.departmentId, own))(place.node, place.machineId);
  if (n >= plan.turnLimit) return { label: plan.label, running: n, limit: plan.turnLimit };
  const cap = await machineCap(ctx.db, ctx.hub, ctx.config, place.node, place.machineId, ctx.clock());
  return cap === null ? null : { label: plan.label, running: await cap.running(ctx.db), limit: cap.ceiling, machine: true, ...(cap.disk ? { disk: cap.disk } : {}) };
}

/* Why the agent's turn waits for its model: some machines of its plan cannot run it, none of those that can takes the turn
   now, and one of the others could have (#2146). */
export async function modelWait(ctx: Ctx, agent: Counted, plan: Plan): Promise<ModelWait | null> {
  const model = plan.kind === 'personal' ? turnModel(plan, agent.model) : null;
  if (!model) return null;
  const all = await planNodes(ctx.db, [plan.id]);
  const machines = all.filter(runsModel(ctx, all, model)).length;
  if (machines === all.length) return null;
  const roomy = lookRoom(ctx, agent);
  const room = await roomOn(ctx, agent, plan);
  if (await placement(ctx, agent, plan, roomy, room)) return null;
  if (!(await placement(ctx, { ...agent, model: '' }, plan, roomy, room))) return null;
  return { model, name: modelName(plan, model), machines };
}

/* The subscription row serializes concurrent claims, terminal turn records and changes to the ceiling. */
export async function lockTurnLimit(db: Reader, subscriptionId: string): Promise<number | null> {
  const [plan] = await db.select({ limit: subscriptions.turnLimit }).from(subscriptions)
    .where(and(eq(subscriptions.id, subscriptionId), isNull(subscriptions.removedAt))).for('no key update');
  return plan?.limit ?? null;
}

/* Whether the agent's department has no place left on the plan at the machine, or the machine's computer none under its
   ceiling, asked under the plan's lock and the computer's: the plans of one computer take its places one at a time. capOf:
   the computer and its ceiling, null while none of its nodes said anything of it. */
export async function holdsTurnForRoom(db: Locker, subscriptionId: string, agentId: string | null, node: NodeIdentity, own: string, capOf: (machineId: string) => Promise<MachineCap | null> = async () => null): Promise<boolean> {
  const limit = await lockTurnLimit(db, subscriptionId);
  if (limit === null) return true;
  const [machine] = node.kind === 'node' ? await db.select({ id: nodes.machineId }).from(nodes).where(eq(nodes.id, node.nodeId)) : [];
  const machineId = node.kind === 'builtin' ? node.machine : machine?.id;
  if (!machineId) return true;
  const running = await runningByMachine(db, subscriptionId, await groupOf(db, agentId), own);
  if (running(node, machineId) >= limit) return true;
  const cap = await capOf(machineId);
  return cap !== null && (await machineFull(db, cap));
}

/* Whether the computer runs its ceiling of turns, counted under a lock of its own, which a claim of any plan there takes,
   by a plan's node or by its built-in node. */
async function machineFull(db: Locker, cap: MachineCap): Promise<boolean> {
  await db.execute(sql`SELECT pg_advisory_xact_lock(hashtextextended(${`turns:${cap.computer}`}, 0))`);
  return (await cap.running(db)) >= cap.ceiling;
}

/* The department whose turns an agent's turn counts with; null for the orchestrator and employees of none. */
async function groupOf(db: Reader, agentId: string | null): Promise<string | null> {
  if (!agentId) return null;
  const [agent] = await db.select({ departmentId: agents.departmentId }).from(agents).where(eq(agents.id, agentId));
  return agent?.departmentId ?? null;
}
