import { modelsFor } from '@hornhoof/protocol';
import { and, asc, desc, eq, inArray, isNull, ne, or, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { agentSpot } from '../../auth/access.js';
import { agentChanges, agentEvents, agentFallbacks, agents, jobs, people, subscriptions, teams, type PlanFallback } from '../../db/schema.js';
import { idOnly, only } from '../../db/selections.js';
import { loggable } from '../../errors.js';
import { releaseLeftProgram } from '../agents/left-programs.js';
import { modelOnPlan, tierIn } from '../agents/role-model.js';
import { heldUntil, modelLimitUntil } from '../conversation/limits.js';
import { conversationOf, takesTurns } from '../conversation/placement.js';
import { enqueueTurn, insertTurn, pump, reconnecting } from '../conversation/queue.js';
import { agentState, planHeld, planWaitsFor, type AgentState } from '../conversation/state.js';
import { orchestratorOf } from '../conversation/turn-records.js';
import { planNodes } from '../nodes/nodes.js';
import { recheckWorkPlans, type AvailableWorkPlan } from '../tasks/plan-waits.js';
import { repinMoved } from '../tasks/echelons-repin.js';
import { orchestratorServing, runsTier, servingSubscriptions } from '../tools/staff.js';

/* Hornhoof's own doing: no person decided it and the orchestrator did not act for one. */
const HORNHOOF = { personId: null, byOrchestrator: false };
/* How long after a plan's window starts over its employees come back, so its program sees the new limit first. */
const BACK_GRACE_MS = 5_000;
const LONGEST_TIMER_MS = 2 ** 31 - 1;

type Agent = typeof agents.$inferSelect;
type Plan = typeof subscriptions.$inferSelect;
type Fallback = typeof agentFallbacks.$inferSelect;
type Target = { plan: Plan; model: string | null };
type UnreadyReason = 'needs_login' | 'needs_setup' | 'machine_offline' | 'waiting_machine';
type HomeHold = { kind: 'timed'; until: string } | { kind: 'unready'; reason: UnreadyReason };

export { heldUntil } from '../conversation/limits.js';

/* The model it runs on its own plan: the one it goes back to from a fallback, else the one it runs now. */
const homeModel = (agent: Agent, kept: Fallback | null): string => (kept ? kept.homeModel : agent.model);

async function planOf(ctx: Ctx, id: string): Promise<Plan | null> {
  const [plan] = await ctx.db.select().from(subscriptions).where(and(eq(subscriptions.id, id), isNull(subscriptions.removedAt)));
  return plan ?? null;
}

/* The strength the employee's role asks for where it works; none for the orchestrator, which keeps its model. */
async function tierOf(ctx: Ctx, agent: Agent) {
  if (agent.kind === 'orchestrator') return null;
  const role = agent.roleKey ? ctx.templates.roles.get(agent.roleKey) : undefined;
  const [team] = agent.teamId ? await ctx.db.select(only(teams, 'turnkey')).from(teams).where(eq(teams.id, agent.teamId)) : [];
  return tierIn(role ?? { tier: 'standard' }, team);
}

const servingFor = async (ctx: Ctx, agent: Agent) => agent.kind === 'orchestrator' ? orchestratorServing(ctx, agent.companyId) : servingSubscriptions(ctx, agent.companyId, await agentSpot(ctx.db, agent));

/* The plans the employee may go on to from its own, in order: those named for that plan, else every personal plan of the
   company that may serve it, oldest first. An API key is paid by the token, so it takes them only where a person named it.
   Only plans that serve where it works and run its role's strength count. */
async function fallbacksOf(ctx: Ctx, agent: Agent, home: Plan): Promise<Target[]> {
  const serving = await servingFor(ctx, agent);
  const tier = await tierOf(ctx, agent);
  const may = new Set(serving.filter(s => tier === null || runsTier(s.provider, tier)).map(s => s.id));
  const named: PlanFallback[] = home.fallbacks.length ? home.fallbacks : serving.filter(s => s.kind === 'personal').map(s => ({ subscription: s.id, model: null }));
  const out: Target[] = [];
  for (const entry of named) {
    if (entry.subscription === home.id || !may.has(entry.subscription)) continue;
    const plan = await planOf(ctx, entry.subscription);
    if (plan) out.push({ plan, model: entry.model });
  }
  return out;
}

/* A plan takes the employee's turns on that model now: signed in, a machine of it there, and nothing of it holds them back. */
async function hasRoom(ctx: Ctx, agent: Agent, plan: Plan, model: string): Promise<boolean> {
  return plan.status === 'ready' && !heldUntil(plan, agent.kind, model) && (await planWaitsFor(ctx, agent, plan)) === null;
}

/* The first fallback with room for the model it would run there. */
async function firstWithRoom(ctx: Ctx, agent: Agent, home: Plan, now: Plan | null, kept: Fallback | null): Promise<Target | null> {
  const back = backTo(agent, kept);
  for (const target of await fallbacksOf(ctx, agent, home)) {
    if (target.plan.id !== now?.id && (await hasRoom(ctx, agent, target.plan, (await runsOn(ctx, agent, home, back, target)).model))) return target;
  }
  return null;
}

/* The model and effort it goes back to on its own plan. */
const backTo = (agent: Agent, kept: Fallback | null) => (kept ? { model: kept.homeModel, effort: kept.homeEffort } : { model: agent.model, effort: agent.effort });

/* The model it runs there: the one named for that fallback, its own on a plan of its own plan's program, else the one its
   role asks for there, or that program's Default for the orchestrator, which has no role, as a move by hand gives it. How
   hard it thinks goes back to the default on another program, which names its levels its own way. A plan of its own program
   that does not run its model gives it that plan's Default, as the program there refuses the model on every launch. */
async function runsOn(ctx: Ctx, agent: Agent, home: Plan, back: { model: string; effort: string | null }, target: Target) {
  const models = modelsFor(target.plan.provider, target.plan.models);
  if (target.model && models.some(m => m.id === target.model)) return { model: target.model, effort: target.plan.provider === home.provider ? back.effort : null };
  if (target.plan.provider === home.provider) return !back.model || !models.length || models.some(m => m.id === back.model) ? back : { model: '', effort: null };
  const tier = await tierOf(ctx, agent);
  return { model: tier ? modelOnPlan(tier, target.plan) : '', effort: null };
}

/* One row per changed field of its card, as a person's change of it leaves, with Hornhoof as the one who changed it. */
function changesOf(agent: Agent, next: { subscriptionId: string; model: string; effort: string | null }) {
  return [
    { field: 'subscription' as const, before: agent.subscriptionId, after: next.subscriptionId },
    ...(next.model !== agent.model ? [{ field: 'model' as const, before: agent.model, after: next.model }] : []),
    ...(next.effort !== agent.effort ? [{ field: 'effort' as const, before: agent.effort, after: next.effort }] : []),
  ].map(change => ({ companyId: agent.companyId, agentId: agent.id, ...HORNHOOF, ...change }));
}

/* Moves the employee, if it is still where it was, and leaves its program on the plan it left for that plan's node to close. */
async function moveAgent(ctx: Ctx, agent: Agent, next: { subscriptionId: string; model: string; effort: string | null }, keep: (tx: Parameters<Parameters<Ctx['db']['transaction']>[0]>[0]) => Promise<unknown>): Promise<boolean> {
  const moved = await ctx.db.transaction(async tx => {
    const [row] = await tx.update(agents).set(next).where(and(eq(agents.id, agent.id), eq(agents.companyId, agent.companyId),
      eq(agents.subscriptionId, agent.subscriptionId!), eq(agents.model, agent.model))).returning({ id: agents.id });
    if (!row) return false;
    await keep(tx);
    await tx.insert(agentChanges).values(changesOf(agent, next));
    return true;
  });
  if (!moved) return false;
  await releaseLeftProgram(ctx, agent.id, agent.subscriptionId!);
  ctx.bus.publish(agent.companyId, { type: 'org' });
  /* Who sees an agent changes with the plan it runs on. */
  ctx.bus.accessChanged(agent.companyId);
  /* Its checking stages follow it to the plan it runs on now, or go back to the head with the reason. */
  await repinMoved(ctx, [agent.id]);
  return true;
}

async function goOn(ctx: Ctx, agent: Agent, home: Plan, kept: Fallback | null, target: Target): Promise<boolean> {
  const next = { subscriptionId: target.plan.id, ...(await runsOn(ctx, agent, home, backTo(agent, kept), target)) };
  return moveAgent(ctx, agent, next, tx =>
    kept
      ? tx.update(agentFallbacks).set({ subscriptionId: target.plan.id }).where(eq(agentFallbacks.agentId, agent.id))
      : tx.insert(agentFallbacks).values({ agentId: agent.id, companyId: agent.companyId, homeSubscriptionId: home.id, homeModel: agent.model, homeEffort: agent.effort, subscriptionId: target.plan.id }),
  );
}

function goHome(ctx: Ctx, agent: Agent, kept: Fallback): Promise<boolean> {
  return moveAgent(ctx, agent, { subscriptionId: kept.homeSubscriptionId, model: kept.homeModel, effort: kept.homeEffort }, tx => tx.delete(agentFallbacks).where(eq(agentFallbacks.agentId, agent.id)));
}

/* Wakes the employee's line once its own plan's window starts over, so it comes back between turns even with no turn to go. */
const backTimers = new WeakMap<Ctx, Map<string, { at: string; timer: NodeJS.Timeout }>>();
function comeBackAt(ctx: Ctx, agentId: string, at: string): void {
  const timers = backTimers.get(ctx) ?? new Map<string, { at: string; timer: NodeJS.Timeout }>();
  backTimers.set(ctx, timers);
  if (timers.get(agentId)?.at === at) return;
  clearTimeout(timers.get(agentId)?.timer);
  const wait = Date.parse(at) - Date.now() + BACK_GRACE_MS;
  const timer = setTimeout(() => {
    timers.delete(agentId);
    if (wait > LONGEST_TIMER_MS) return comeBackAt(ctx, agentId, at);
    void pump(ctx, agentId).catch((err: unknown) => ctx.log.error({ error: loggable(err) }, 'An employee on a fallback plan could not come back.'));
  }, Math.min(Math.max(wait, 0), LONGEST_TIMER_MS));
  timer.unref();
  timers.set(agentId, { at, timer });
}

/* A provider gives the same reset with other milliseconds each time it is asked: the hold is the same one to the minute. */
const holdMinute = (until: string) => {
  const at = Date.parse(until);
  return Number.isNaN(at) ? until : new Date(Math.round(at / 60_000) * 60_000).toISOString();
};

/* Who on the plan its hold stops with no fallback that has room for them. */
async function homeAgents(ctx: Ctx, homeId: string): Promise<Agent[]> {
  const away = ctx.db.select({ id: agentFallbacks.agentId }).from(agentFallbacks).where(eq(agentFallbacks.homeSubscriptionId, homeId));
  return ctx.db.select().from(agents)
    .where(and(or(eq(agents.subscriptionId, homeId), inArray(agents.id, away)), isNull(agents.removedAt), isNull(agents.switchedOffAt), ne(agents.kind, 'assistant')))
    .orderBy(asc(agents.createdAt));
}

async function queuedTurnsOf(ctx: Ctx, agentId: string): Promise<number> {
  const [row] = await ctx.db.select({ n: sql<number>`count(*)::int` }).from(jobs).where(and(conversationOf(agentId), eq(jobs.status, 'queued')));
  return Number(row?.n ?? 0);
}

async function agentLacksFallback(ctx: Ctx, home: Plan, agent: Agent): Promise<{ lacks: boolean; kept: Fallback | null }> {
  const current = agent.subscriptionId === home.id ? home : (agent.subscriptionId ? await planOf(ctx, agent.subscriptionId) : null);
  if (current && (await hasRoom(ctx, agent, current, agent.model))) return { lacks: false, kept: null };
  const kept = agent.subscriptionId === home.id ? null : (await ctx.db.select().from(agentFallbacks).where(eq(agentFallbacks.agentId, agent.id)))[0] ?? null;
  const target = await firstWithRoom(ctx, agent, home, current, kept);
  return { lacks: !target, kept };
}

async function heldWithoutFallback(ctx: Ctx, home: Plan, agent: Agent): Promise<boolean> {
  const { lacks, kept } = await agentLacksFallback(ctx, home, agent);
  return lacks && Boolean(await planHeld(ctx, { ...agent, model: homeModel(agent, kept) }, home));
}

async function stuckOn(ctx: Ctx, home: Plan): Promise<Agent[]> {
  const stuck: Agent[] = [];
  for (const agent of await homeAgents(ctx, home.id)) {
    if (await heldWithoutFallback(ctx, home, agent)) stuck.push(agent);
  }
  return stuck;
}

async function unreadyQueuedWithoutFallback(ctx: Ctx, home: Plan, agent: Agent): Promise<number> {
  const { lacks } = await agentLacksFallback(ctx, home, agent);
  return lacks ? queuedTurnsOf(ctx, agent.id) : 0;
}

async function stuckOnUnready(ctx: Ctx, home: Plan): Promise<{ stuck: Agent[]; turns: number }> {
  const stuck: Agent[] = [];
  let turns = 0;
  for (const agent of await homeAgents(ctx, home.id)) {
    const queued = await unreadyQueuedWithoutFallback(ctx, home, agent);
    if (queued > 0) {
      stuck.push(agent);
      turns += queued;
    }
  }
  return { stuck, turns };
}

function noRoomText(home: Plan & { ownerName: string }, until: string, stuck: Agent[], model: string): string {
  const why = modelLimitUntil(home, model) ? 'is at its usage limit' : 'used the share set for tasks';
  return (
    `Hornhoof: the plan ${home.label} (${home.ownerName}) ${why} until ${until}, and no fallback plan has room for its employees, so their work waits: ${stuck.map(a => a.name).join(', ')}. ` +
    'Give the plan a fallback with room on the Subscriptions screen, connect another plan, or move them to another plan on their cards. They go back to their own plan once its window starts over.'
  );
}

const UNREADY_WHY: Record<UnreadyReason, { why: string; action: (label: string) => string }> = {
  needs_login: {
    why: 'needs a sign-in',
    action: label => `Sign in to ${label} on the Subscriptions screen so the waiting turns go on.`,
  },
  needs_setup: {
    why: "waits for its program's first setup",
    action: label => `Finish the first setup of ${label} on its machine so the waiting turns go on.`,
  },
  machine_offline: {
    why: 'has no machine online',
    action: label => `Bring a machine of ${label} back online so the waiting turns go on.`,
  },
  waiting_machine: {
    why: 'waits for a machine',
    action: label => `Connect a machine to ${label} on the Subscriptions screen so the waiting turns go on.`,
  },
};

function unreadyNoRoomText(home: Plan & { ownerName: string }, reason: UnreadyReason, stuck: Agent[], turns: number): string {
  const { why, action } = UNREADY_WHY[reason];
  return (
    `Hornhoof: the plan ${home.label} (${home.ownerName}) ${why}, and no fallback plan has room for its employees, ` +
    `so ${turns} waiting ${turns === 1 ? 'turn' : 'turns'} cannot run and their work waits: ${stuck.map(a => a.name).join(', ')}. ` +
    action(home.label)
  );
}

/* The orchestrator can read it now: its own plan takes its turns. One held on a plan with no fallback hears nothing it could
   read only once the limit is over; the notice to Operations of a turn held that long stands for it. */
async function readsNow(ctx: Ctx, orchestrator: Agent | undefined): Promise<boolean> {
  if (!orchestrator?.subscriptionId || orchestrator.removedAt) return false;
  const plan = await planOf(ctx, orchestrator.subscriptionId);
  return Boolean(plan && (await hasRoom(ctx, orchestrator, plan, orchestrator.model)));
}

const told = new WeakMap<Ctx, Set<string>>();
function toldIn(ctx: Ctx): Set<string> {
  const seen = told.get(ctx) ?? new Set<string>();
  told.set(ctx, seen);
  return seen;
}

export function clearPlanFallbackNotice(ctx: Ctx): void {
  told.delete(ctx);
}

/* The orchestrator to tell of this hold, while it can read it and has not heard of it, in this run of the server or before. */
async function toTell(ctx: Ctx, home: Plan, caseId: string): Promise<Agent | null> {
  if (toldIn(ctx).has(caseId)) return null;
  const orchestrator = await orchestratorOf(ctx, home.companyId);
  if (!(await readsNow(ctx, orchestrator))) return null;
  const [before] = await ctx.db.select(idOnly(agentEvents)).from(agentEvents).where(sql`${agentEvents.data}->>'failureCase' = ${caseId}`).limit(1);
  if (before) {
    toldIn(ctx).add(caseId);
    return null;
  }
  return orchestrator!;
}

async function ownerName(ctx: Ctx, home: Plan): Promise<string> {
  const [owner] = await ctx.db.select(only(people, 'name')).from(people).where(eq(people.id, home.ownerPersonId));
  return owner?.name ?? '';
}

async function deliverNoRoom(ctx: Ctx, home: Plan, orchestrator: Agent, from: Agent, caseId: string, text: string): Promise<void> {
  toldIn(ctx).add(caseId);
  const turn = { companyId: home.companyId, agentId: orchestrator.id, prompt: text, createdBy: null, message: { personId: null, text, failureCase: caseId, notification: { source: 'limit' as const, tasks: [], detail: { en: home.label } } } };
  /* The orchestrator's own line goes on as it is: it takes the message once the turn it is in goes out. */
  await (orchestrator.id === from.id ? insertTurn(ctx, turn) : enqueueTurn(ctx, turn));
}

/* The orchestrator hears once of a plan whose hold stops work that no fallback can take: once for each hold, by its reset.
   from: the employee it stopped, on the model it runs on that plan. */
async function tellNoRoom(ctx: Ctx, home: Plan, until: string, from: Agent): Promise<void> {
  const caseId = `plan-fallback:${home.id}:${holdMinute(until)}`;
  const orchestrator = await toTell(ctx, home, caseId);
  const stuck = orchestrator ? await stuckOn(ctx, home) : [];
  if (!orchestrator || !stuck.length) return;
  const text = noRoomText({ ...home, ownerName: await ownerName(ctx, home) }, until, stuck, from.model);
  await deliverNoRoom(ctx, home, orchestrator, from, caseId, text);
}

async function unreadyCaseId(ctx: Ctx, home: Plan, reason: UnreadyReason): Promise<string> {
  const [lastDone] = await ctx.db.select(idOnly(jobs)).from(jobs)
    .where(and(eq(jobs.subscriptionId, home.id), eq(jobs.kind, 'conversation'), eq(jobs.status, 'done')))
    .orderBy(desc(jobs.finishedAt))
    .limit(1);
  return `plan-fallback:${home.id}:${reason}:${home.credVersion}:${lastDone?.id ?? 'start'}`;
}

async function tellNoRoomUnready(ctx: Ctx, home: Plan, reason: UnreadyReason, from: Agent): Promise<void> {
  const caseId = await unreadyCaseId(ctx, home, reason);
  const orchestrator = await toTell(ctx, home, caseId);
  if (!orchestrator) return;
  const { stuck, turns } = await stuckOnUnready(ctx, home);
  if (!stuck.length) return;
  const text = unreadyNoRoomText({ ...home, ownerName: await ownerName(ctx, home) }, reason, stuck, turns);
  await deliverNoRoom(ctx, home, orchestrator, from, caseId, text);
}

async function offlineFallbackHold(ctx: Ctx, agent: Agent, kept: Fallback | null, home: Plan): Promise<HomeHold | null> {
  if (!home.fallbacks.length) return null;
  const wait = await planWaitsFor(ctx, agent, home);
  if (wait === 'waiting_machine') return { kind: 'unready', reason: wait };
  if (wait === 'machine_offline' && (kept !== null || !(await reconnecting(ctx, agent.id)))) return { kind: 'unready', reason: wait };
  return null;
}

async function homeHold(ctx: Ctx, { agent, kept, home }: Where): Promise<HomeHold | null> {
  const until = heldUntil(home, agent.kind, homeModel(agent, kept));
  if (until) return { kind: 'timed', until };
  if (home.status === 'needs_login' || home.status === 'needs_setup') return { kind: 'unready', reason: home.status };
  return offlineFallbackHold(ctx, agent, kept, home);
}

/* Between turns: an employee whose plan holds its turns back goes on to the first fallback with room for it, its tasks and
   its waiting turns with it, and comes back to its own plan, model and effort once that plan takes its turns again. A
   person who moved it by hand in between decided where it works, so it stays there. True when it moved. */
export async function fallbackMove(ctx: Ctx, agentId: string): Promise<boolean> {
  const at = await whereItIs(ctx, agentId);
  if (!at) return false;
  const hold = await homeHold(ctx, at);
  if (hold) return goOnOrStay(ctx, at, hold);
  return at.kept ? comeHome(ctx, at.agent, at.home, at.kept) : false;
}

type Where = { agent: Agent; kept: Fallback | null; home: Plan };

/* An employee Hornhoof may move, with the fallback it is on and its own plan. A fallback ends where a person moved it since,
   or where its own plan is gone. */
async function whereItIs(ctx: Ctx, agentId: string): Promise<Where | null> {
  const [agent] = await ctx.db.select().from(agents).where(and(eq(agents.id, agentId), isNull(agents.removedAt)));
  if (!movable(agent)) return null;
  const kept = (await ctx.db.select().from(agentFallbacks).where(eq(agentFallbacks.agentId, agentId)))[0] ?? null;
  const home = await planOf(ctx, kept ? kept.homeSubscriptionId : agent.subscriptionId);
  if (kept && !stillAway(kept, agent, home)) return endFallback(ctx, agentId).then(() => null);
  return home && { agent, kept, home };
}

/* Whether a plan Hornhoof would move the employee to takes its turns now: its own one back from a fallback, or a fallback
   with room. It only looks: it moves no one and ends no fallback (#2454). */
export async function fallbackTakes(ctx: Ctx, agentId: string): Promise<boolean> {
  const [agent] = await ctx.db.select().from(agents).where(and(eq(agents.id, agentId), isNull(agents.removedAt)));
  if (!movable(agent)) return false;
  const kept = (await ctx.db.select().from(agentFallbacks).where(eq(agentFallbacks.agentId, agentId)))[0] ?? null;
  const home = await planOf(ctx, kept ? kept.homeSubscriptionId : agent.subscriptionId);
  if (!home) return false;
  if (kept && agent.subscriptionId !== home.id && (await hasRoom(ctx, agent, home, kept.homeModel))) return true;
  const now = agent.subscriptionId === home.id ? home : await planOf(ctx, agent.subscriptionId);
  return (await firstWithRoom(ctx, agent, home, now, kept)) !== null;
}

/* Hornhoof moves employees that work on a plan, are on and are no one's assistant. */
const movable = (agent: Agent | undefined): agent is Agent & { subscriptionId: string } => Boolean(agent?.subscriptionId) && agent!.kind !== 'assistant' && !agent!.switchedOffAt;

/* Still on the fallback Hornhoof put it on, with its own plan there to go back to. */
const stillAway = (kept: Fallback, agent: Agent, home: Plan | null): boolean => kept.subscriptionId === agent.subscriptionId && home !== null;

async function comeHome(ctx: Ctx, agent: Agent, home: Plan, kept: Fallback): Promise<boolean> {
  return (await hasRoom(ctx, agent, home, kept.homeModel)) && goHome(ctx, agent, kept);
}

/* The fallback it is on, with its wake set for when its own plan's hold ends. */
async function stayingOn(ctx: Ctx, { agent, kept }: Where, hold: HomeHold): Promise<Plan | null> {
  if (!kept) return null;
  if (hold.kind === 'timed') comeBackAt(ctx, agent.id, hold.until);
  return planOf(ctx, kept.subscriptionId);
}

/* While its own plan holds it: it stays on a fallback with room, or goes on to the first other one that has room. */
async function goOnOrStay(ctx: Ctx, at: Where, hold: HomeHold): Promise<boolean> {
  const { agent, home } = at;
  const now = await stayingOn(ctx, at, hold);
  if (now && (await hasRoom(ctx, agent, now, agent.model))) return false;
  const target = await firstWithRoom(ctx, agent, home, now, at.kept);
  if (!target) return noRoom(ctx, { ...agent, model: homeModel(agent, at.kept) }, home, hold);
  const moved = await goOn(ctx, agent, home, at.kept, target);
  if (moved && hold.kind === 'timed') comeBackAt(ctx, agent.id, hold.until);
  return moved;
}

/* Only work the plan really holds back waits: a person's own message still goes past the share set for tasks. */
async function noRoom(ctx: Ctx, agent: Agent, home: Plan, hold: HomeHold): Promise<false> {
  if (hold.kind === 'timed') {
    if (await planHeld(ctx, agent, home)) await tellNoRoom(ctx, home, hold.until, agent);
  } else if ((await queuedTurnsOf(ctx, agent.id)) > 0) {
    await tellNoRoomUnready(ctx, home, hold.reason, agent);
  }
  return false;
}

/* A plan that came to its limit or its share for tasks: everyone on it goes on to a fallback at once, except whoever is in a
   turn now, who goes once that turn ends. */
export async function fallBackFrom(ctx: Ctx, planId: string): Promise<void> {
  const on = await ctx.db.select(idOnly(agents)).from(agents).where(and(eq(agents.subscriptionId, planId), isNull(agents.removedAt), ne(agents.kind, 'assistant'))).orderBy(asc(agents.createdAt));
  for (const { id } of on) await pump(ctx, id);
}

/* Observe the actual assignment, including its current model budget and node. A fallback must still serve this employee. */
async function assignedWorkPlan(ctx: Ctx, companyId: string, holderId: string): Promise<AvailableWorkPlan | null> {
  const [agent] = await ctx.db.select().from(agents).where(and(eq(agents.id, holderId), eq(agents.companyId, companyId), isNull(agents.removedAt)));
  if (!movable(agent)) return null;
  const plan = await planOf(ctx, agent.subscriptionId);
  if (!plan || plan.companyId !== companyId || !(await hasRoom(ctx, agent, plan, agent.model))) return null;
  if (!(await mayRecheckOn(ctx, agent, plan))) return null;
  return { id: plan.id, model: agent.model, label: plan.label };
}

async function mayRecheckOn(ctx: Ctx, agent: Agent, plan: Plan): Promise<boolean> {
  const [kept] = await ctx.db.select().from(agentFallbacks).where(and(eq(agentFallbacks.agentId, agent.id), eq(agentFallbacks.companyId, agent.companyId), eq(agentFallbacks.subscriptionId, plan.id)));
  if (!kept) return (await servingFor(ctx, agent)).some(p => p.id === plan.id);
  const home = await planOf(ctx, kept.homeSubscriptionId);
  return !!home && home.companyId === agent.companyId && (await fallbacksOf(ctx, agent, home)).some(t => t.plan.id === plan.id);
}

async function planNeedsFallback(ctx: Ctx, sub: Plan): Promise<boolean> {
  if (sub.status === 'needs_login' || sub.status === 'needs_setup') return true;
  if (sub.kind !== 'personal' || !sub.fallbacks.length) return false;
  return !(await planNodes(ctx.db, [sub.id])).some(n => takesTurns(ctx, n));
}

async function settleUnreadyPlans(ctx: Ctx): Promise<void> {
  const active = await ctx.db.select().from(subscriptions).where(isNull(subscriptions.removedAt));
  for (const sub of active) if (await planNeedsFallback(ctx, sub)) await fallBackFrom(ctx, sub.id);
}

/* Re-reads an employee's readiness after letting an eligible fallback step in. */
export async function stateAfterFallback(ctx: Ctx, agentId: string): Promise<AgentState> {
  const state = await agentState(ctx, agentId);
  return !state.ready && (await ctx.conversationEffects.beforeDispatch(ctx, agentId)) ? agentState(ctx, agentId) : state;
}

/* Each round of the reconciler: whoever is on a fallback while its own plan takes its turns again comes back between turns,
   also when the wake set for that was lost with a restart of the server, and plans whose sign-in expired or whose machines
   went offline move waiting work onto configured fallbacks. */
export async function settleFallbacks(ctx: Ctx): Promise<void> {
  const away = await ctx.db.select({ agentId: agentFallbacks.agentId, kind: agents.kind, model: agentFallbacks.homeModel, home: subscriptions }).from(agentFallbacks)
    .innerJoin(agents, eq(agents.id, agentFallbacks.agentId)).innerJoin(subscriptions, eq(subscriptions.id, agentFallbacks.homeSubscriptionId));
  for (const { agentId, kind, model, home } of away) {
    if (home.removedAt || (home.status === 'ready' && !heldUntil(home, kind, model))) await pump(ctx, agentId);
  }
  await settleUnreadyPlans(ctx);
  await recheckWorkPlans(ctx, assignedWorkPlan);
}

/* The fallback an employee is on, for its card: its own plan and when that plan's hold ends, as far as it is known now. */
export async function fallbackOf(ctx: Ctx, agent: Pick<Agent, 'id' | 'kind' | 'subscriptionId'>): Promise<{ home: string; until: string | null } | null> {
  const [kept] = await ctx.db.select().from(agentFallbacks).where(eq(agentFallbacks.agentId, agent.id));
  if (!kept || kept.subscriptionId !== agent.subscriptionId) return null;
  const home = await planOf(ctx, kept.homeSubscriptionId);
  return home ? { home: home.id, until: heldUntil(home, agent.kind, kept.homeModel) } : null;
}

/* An employee a person moved by hand stays where they put it. */
export async function endFallback(ctx: Pick<Ctx, 'db'>, agentId: string): Promise<void> {
  await ctx.db.delete(agentFallbacks).where(eq(agentFallbacks.agentId, agentId));
}
