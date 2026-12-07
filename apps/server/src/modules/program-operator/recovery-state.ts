import type { OperatorError, OperatorRecoveryState } from '@hornhoof/protocol/program-operator';
import { and, desc, eq, isNotNull, isNull, ne, or, type SQL } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agents, jobs, nodes, programOperatorCases, subscriptions } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { GONE_ALONG } from '../conversation/constants.js';
import { liveNode } from '../nodes/nodes.js';
import { requestRecoveryState } from './rpc.js';

type Case = typeof programOperatorCases.$inferSelect;

const programRan = and(isNotNull(jobs.startedAt), or(isNull(jobs.result), ne(jobs.result, GONE_ALONG)));

/* A turn that is going on now: it runs, or it went out to a node named and waits there. */
export const goingOn = or(eq(jobs.status, 'running'), and(eq(jobs.status, 'queued'), or(isNotNull(jobs.nodeId), isNotNull(jobs.builtinMachine))));

/* What reached a node: a turn that started there (not one that went out inside an earlier turn), one that runs, or one that
   went out to a node named and waits there. A message that waits in the employee's queue on no node yet is none, however new:
   the turn it waits behind has the program. */
export const reachedNode = or(programRan, goingOn);

const noProgramState = (row: Case): OperatorRecoveryState => ({
  type: 'program.recovery_state',
  agentKey: row.agentId,
  jobId: row.jobId,
  instance: row.instance,
  request: '',
  program: 'gone',
  current: null,
  generation: 0,
  input: 'unknown',
  wait: null,
  runningTool: false,
  retrying: false,
  busy: false,
});

async function liveNodeOnPlan(ctx: Ctx, nodeId: string | null, subscriptionId: string): Promise<string | null> {
  if (!nodeId) return null;
  const [placed] = await ctx.db
    .select(idOnly(nodes))
    .from(nodes)
    .where(and(eq(nodes.id, nodeId), eq(nodes.subscriptionId, subscriptionId), liveNode))
    .limit(1);
  return placed?.id ?? null;
}

type OnPlan = { agentId: string; companyId: string; subscriptionId: string };

/* The live node of the plan the employee's newest turn of these is on. */
async function newestTurnNodeOnPlan(ctx: Ctx, at: OnPlan, which: SQL | undefined): Promise<string | null> {
  const [turn] = await ctx.db
    .select({ nodeId: jobs.nodeId })
    .from(jobs)
    .innerJoin(nodes, and(eq(nodes.id, jobs.nodeId), eq(nodes.subscriptionId, at.subscriptionId), liveNode))
    .where(and(eq(jobs.agentId, at.agentId), eq(jobs.companyId, at.companyId), eq(jobs.kind, 'conversation'), eq(jobs.subscriptionId, at.subscriptionId), which))
    .orderBy(desc(jobs.createdAt))
    .limit(1);
  return turn?.nodeId ?? null;
}

/* The node of an employee's program on its personal plan, which its screen, the keys typed into it and its recovery state all
   ask: the node of the turn going on now; else the node the employee was placed on; else the node its newest turn started on.
   Each is a live node of the plan: a turn that waits on no node, one that ended on none and a node that left the plan point
   nowhere and are passed over. */
export async function programNodeOnPlan(ctx: Ctx, at: OnPlan & { placedNodeId: string | null }): Promise<string | null> {
  return (await newestTurnNodeOnPlan(ctx, at, goingOn)) ?? (await liveNodeOnPlan(ctx, at.placedNodeId, at.subscriptionId)) ?? newestTurnNodeOnPlan(ctx, at, reachedNode);
}

/* Where the employee's program is now; else, on the plan of the case, the case's own node while it is live. */
async function recoveryNodeId(ctx: Ctx, row: Case, current: { subscriptionId: string; placedNodeId: string | null }, samePlan: boolean): Promise<string | null> {
  const placed = await programNodeOnPlan(ctx, { agentId: row.agentId, companyId: row.companyId, ...current });
  return placed ?? (samePlan ? liveNodeOnPlan(ctx, row.nodeId, current.subscriptionId) : null);
}

/* Ask the employee's current node rather than a stale case.nodeId left behind after a plan or node switch. */
export async function currentRecoveryState(ctx: Ctx, row: Case): Promise<OperatorRecoveryState | null> {
  const [current] = await ctx.db
    .select({ agentNodeId: agents.nodeId, subId: subscriptions.id, subKind: subscriptions.kind })
    .from(agents)
    .innerJoin(subscriptions, and(eq(subscriptions.id, agents.subscriptionId), isNull(subscriptions.removedAt)))
    .where(and(eq(agents.id, row.agentId), isNull(agents.removedAt)));
  if (!current || current.subKind !== 'personal') return noProgramState(row);
  const [caseJob] = await ctx.db.select({ subscriptionId: jobs.subscriptionId }).from(jobs).where(eq(jobs.id, row.jobId));
  const nodeId = await recoveryNodeId(ctx, row, { subscriptionId: current.subId, placedNodeId: current.agentNodeId }, current.subId === caseJob?.subscriptionId);
  return nodeId ? requestRecoveryState(ctx, { ...row, nodeId }) : noProgramState(row);
}

export function unavailableOperatorHold(row: Case): boolean {
  return row.recoveryHold && row.reason === 'assignment_unrecorded' && row.resolution?.outcome === 'operator_unavailable';
}

const screenBusy = (state: OperatorRecoveryState): boolean =>
  state.runningTool || state.retrying || state.busy;

const READY_INPUT = new Set<OperatorRecoveryState['input']>(['empty', 'hornhoof']);

/* Only what the node sees right now counts. Hornhoof's own unsent words are replaced when the saved words continue. */
export function recoveryScreenRefusal(state: OperatorRecoveryState | null): OperatorError | null {
  if (!state) return 'node_unavailable';
  if (state.program === 'gone') return null;
  if (state.wait === 'protected') return 'protected_screen';
  if (state.wait) return 'input_not_proven';
  if (screenBusy(state)) return 'program_busy';
  return READY_INPUT.has(state.input) ? null : 'input_not_proven';
}

export async function operatorRecoveryHolds(ctx: Ctx, agentId: string): Promise<boolean> {
  return recoveryHolds(ctx, eq(programOperatorCases.agentId, agentId));
}

export async function recoveryHolds(ctx: Ctx, scope: SQL): Promise<boolean> {
  const [held] = await ctx.db.select(idOnly(programOperatorCases)).from(programOperatorCases).where(and(scope, eq(programOperatorCases.recoveryHold, true))).limit(1);
  return Boolean(held);
}
