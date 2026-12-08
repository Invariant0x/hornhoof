import { and, eq, isNull } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agents, subscriptions } from '../../db/schema.js';
import { modelLimitUntil, shareUntil } from '../conversation/limits.js';
import { reconnecting } from '../conversation/queue.js';
import { planWaitsFor } from '../conversation/state.js';
import { fallbackTakes } from '../subscriptions/fallback.js';

/* Why a checker's plan takes none of its turns now: it asks for a sign-in or a setup, it is at its limit or used its share
   for tasks until a reset, or every machine of it is away. A plan with no machine yet is none of these: it waits for one. */
export type StandReason = 'needs_login' | 'needs_setup' | 'limit' | 'budget' | 'machine_offline';
export type CheckerStand = { reason: StandReason; until: string | null };

/* Why a stage waits with no owner where everyone who fits stands: it goes on by itself once one of them can work. */
export const CHECKERS_STAND = 'checker_plan_stands';

type Agent = typeof agents.$inferSelect;
type Plan = typeof subscriptions.$inferSelect;

/* Why the checker cannot work now, or null when its plan, or a plan Hornhoof would move it to, takes its turns (#2454). */
export async function checkerStands(ctx: Ctx, agentId: string): Promise<CheckerStand | null> {
  const [row] = await ctx.db.select({ agent: agents, plan: subscriptions }).from(agents)
    .innerJoin(subscriptions, eq(subscriptions.id, agents.subscriptionId))
    .where(and(eq(agents.id, agentId), isNull(agents.removedAt), isNull(subscriptions.removedAt)));
  if (!row) return null;
  const stand = await planStands(ctx, row.agent, row.plan);
  return stand && !(await fallbackTakes(ctx, agentId)) ? stand : null;
}

async function planStands(ctx: Ctx, agent: Agent, plan: Plan): Promise<CheckerStand | null> {
  if (plan.status === 'needs_login' || plan.status === 'needs_setup') return { reason: plan.status, until: null };
  const limit = modelLimitUntil(plan, agent.model);
  if (limit) return { reason: 'limit', until: limit };
  const spent = shareUntil(plan, agent.kind, agent.model);
  if (spent) return { reason: 'budget', until: spent };
  return (await machinesAway(ctx, agent, plan)) ? { reason: 'machine_offline', until: null } : null;
}

/* Every machine of the plan is away, and none only getting back on the line. */
async function machinesAway(ctx: Ctx, agent: Agent, plan: Plan): Promise<boolean> {
  return (await planWaitsFor(ctx, agent, plan)) === 'machine_offline' && !(await reconnecting(ctx, agent.id));
}

const WHY: Record<StandReason, string> = {
  needs_login: 'its plan asks for a sign-in',
  needs_setup: 'its plan waits for its setup',
  limit: 'its plan is at its limit',
  budget: 'its plan used its share for tasks',
  machine_offline: "its plan's machines are away",
};

/* Why it stands, in words the head can act on. */
export const standText = (name: string, stand: CheckerStand): string => `${name}: ${WHY[stand.reason]}${stand.until ? ` until ${stand.until}` : ''}`;

/* What the head reads of a stage that waits, as everyone who may check it stands now. */
export const standingWait = (stage: string, standing: readonly { name: string; stand: CheckerStand }[]): string =>
  `${stage} waits: everyone who may check it stands now. ${standing.map(one => standText(one.name, one.stand)).join('; ')}. It goes on by itself once one of them can work; assign the stage with update_task, echelonStage and ownerAgentId to go on before then.`;
