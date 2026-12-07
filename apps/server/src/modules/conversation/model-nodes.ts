import { modelNameOf, modelsFor, type ModelOption, type ProviderId } from '@hornhoof/protocol';
import { eq } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { subscriptions } from '../../db/schema.js';
import { nodeIdentity, type NodeIdentity } from '../nodes/hub.js';
import { planNodes, type NodeRow } from '../nodes/nodes.js';

/* A plan as a turn's model is read on it: its program, and the models its nodes run together. */
export type ModelPlan = { provider: ProviderId; models: ModelOption[] | null };

/* What a node's list may hold, as a node's own report does. */
const MAX_MODELS = 60;

/* The model a turn of the agent runs on the plan: its own while a node of the plan runs it, else the program's Default,
   as on a plan of another program it went to as a fallback. The agent's own model is never changed for it. */
export function turnModel(plan: ModelPlan, model: string | null | undefined): string | null {
  return model && modelsFor(plan.provider, plan.models).some(m => m.id === model) ? model : null;
}

/* A model's name as people read it, or its id when no list names it. */
export const modelName = (plan: ModelPlan, model: string): string => modelNameOf(modelsFor(plan.provider, plan.models), model) ?? model;

const said = (list: ModelOption[] | null | undefined): boolean => Boolean(list?.length);

/* Whether a node's account told the models it runs: one that told none since the server started, or an empty list, is
   unknown. */
export const knowsModels = (ctx: Pick<Ctx, 'hub'>, nodeId: string): boolean => said(ctx.hub.modelsOf(nodeIdentity(nodeId)));

/* Which nodes of a plan run the model, by the list each node's account reported. One that reported none, or an empty
   list, is unknown: it takes the model only while no node of the plan has reported a list, as before nodes told theirs.
   The Default runs on every node (#2146). */
export function runsModel(ctx: Pick<Ctx, 'hub'>, all: readonly NodeRow[], model: string | null): (node: NodeRow) => boolean {
  if (!model) return () => true;
  const lists = new Map(all.map(n => [n.id, ctx.hub.modelsOf(nodeIdentity(n.id))]));
  if (![...lists.values()].some(said)) return () => true;
  return n => lists.get(n.id)?.some(m => m.id === model) ?? false;
}

/* The models a plan runs: every one any of its nodes reported, each node by its last list. While a node of the plan has
   reported nothing since the server started, what the plan ran before stays as well, so a node that is away does not take
   its models from the plan and an agent's turns keep its model and wait for that node. */
export async function planModels(ctx: Pick<Ctx, 'db' | 'hub'>, planId: string, before: ModelOption[] | null): Promise<ModelOption[]> {
  const lists = (await planNodes(ctx.db, [planId])).map(n => ctx.hub.modelsOf(nodeIdentity(n.id)));
  const kept = lists.some(list => list === null) ? (before ?? []) : [];
  const out = new Map<string, ModelOption>();
  for (const m of [...lists.flatMap(list => list ?? []), ...kept]) if (!out.has(m.id)) out.set(m.id, m);
  return [...out.values()].slice(0, MAX_MODELS);
}

/* A node's report of its models: kept for the node, and the plan's list becomes what its nodes run together. */
export async function noteNodeModels(ctx: Pick<Ctx, 'db' | 'hub'>, planId: string, node: NodeIdentity, models: ModelOption[]): Promise<ModelOption[]> {
  ctx.hub.noteModels(node, models);
  const [plan] = await ctx.db.select({ models: subscriptions.models }).from(subscriptions).where(eq(subscriptions.id, planId));
  return planModels(ctx, planId, plan?.models ?? null);
}
