import type { Limits } from '@hornhoof/protocol';
import { and, asc, eq, inArray } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import type { Db } from '../../db/client.js';
import { nodes, planAccountLimits, subscriptions } from '../../db/schema.js';
import { nodeIdentity, type NodeHub } from '../nodes/hub.js';
import { liveNode } from '../nodes/nodes.js';
import { budgetUntil, limitUntil, modelLimitUntil } from './limits.js';

/* The programs whose quota counts by the account a node runs on (#2149): Codex, whose provider confirms the account of
   each reading. A plan of every other program, and a company key, keeps one quota for all its nodes, as before. */
const BY_ACCOUNT = new Set<string>(['codex']);
export type QuotaPlan = { provider?: string | null; kind?: string | null };
export const countsByAccount = (plan: QuotaPlan): boolean => plan.kind === 'personal' && BY_ACCOUNT.has(plan.provider ?? '');

/* The account a node's quota counts to: the one its provider confirmed, else the node alone, whose quota no other node
   shares on a match nobody confirmed. */
const OWN = 'node:';
export const quotaAccount = (node: { id: string; accountKey: string | null }): string => node.accountKey ?? `${OWN}${node.id}`;
/* Whether the provider confirmed this account, so other nodes on it may share its quota. */
export const confirmedQuota = (account: string): boolean => !account.startsWith(OWN);

/* The account the quota of this node counts to. */
export async function nodeQuotaAccount(db: Db, nodeId: string): Promise<string> {
  const [node] = await db.select({ id: nodes.id, accountKey: nodes.accountKey }).from(nodes).where(eq(nodes.id, nodeId));
  return quotaAccount(node ?? { id: nodeId, accountKey: null });
}

/* The account a reading of this node of the plan counts to, or null on a plan that keeps one quota. */
export async function readingAccount(db: Db, planId: string, nodeId: string): Promise<string | null> {
  const [plan] = await db.select({ provider: subscriptions.provider, kind: subscriptions.kind }).from(subscriptions).where(eq(subscriptions.id, planId));
  return plan && countsByAccount(plan) ? nodeQuotaAccount(db, nodeId) : null;
}

/* An account the plan's nodes run on, the nodes on it, and the last it said of its limits; none yet before a reading. */
export type AccountQuota = { account: string; nodeIds: string[]; limits: Limits | null; limitsUpdatedAt: Date | null };
type Kept = Pick<AccountQuota, 'limits' | 'limitsUpdatedAt'>;

/* The quota of each account the plan's nodes run on now, by its oldest node first. */
export async function planQuotas(db: Db, planId: string): Promise<AccountQuota[]> {
  const on = await db.select({ id: nodes.id, accountKey: nodes.accountKey }).from(nodes).where(and(eq(nodes.subscriptionId, planId), liveNode)).orderBy(asc(nodes.createdAt), asc(nodes.id));
  const accounts = new Map<string, string[]>();
  for (const node of on) accounts.set(quotaAccount(node), [...(accounts.get(quotaAccount(node)) ?? []), node.id]);
  const rows = accounts.size
    ? await db.select().from(planAccountLimits).where(and(eq(planAccountLimits.subscriptionId, planId), inArray(planAccountLimits.accountKey, [...accounts.keys()])))
    : [];
  return [...accounts].map(([account, nodeIds]) => {
    const row = rows.find(r => r.accountKey === account);
    return { account, nodeIds, limits: row?.limits ?? null, limitsUpdatedAt: row?.limitsUpdatedAt ?? null };
  });
}

const accountRow = (planId: string, account: string) => and(eq(planAccountLimits.subscriptionId, planId), eq(planAccountLimits.accountKey, account));

async function keptOf(db: Db, planId: string, account: string): Promise<Kept | undefined> {
  const [row] = await db.select({ limits: planAccountLimits.limits, limitsUpdatedAt: planAccountLimits.limitsUpdatedAt }).from(planAccountLimits).where(accountRow(planId, account));
  return row;
}

async function keep(db: Db, planId: string, account: string, set: { limits?: Limits; limitsUpdatedAt: Date }): Promise<void> {
  const [plan] = await db.select({ companyId: subscriptions.companyId }).from(subscriptions).where(eq(subscriptions.id, planId));
  if (!plan) return;
  await db
    .insert(planAccountLimits)
    .values({ companyId: plan.companyId, subscriptionId: planId, accountKey: account, limits: set.limits ?? null, limitsUpdatedAt: set.limitsUpdatedAt })
    .onConflictDoUpdate({ target: [planAccountLimits.subscriptionId, planAccountLimits.accountKey], set });
}

/* The last reading kept under each key: a plan's id, or a plan's and an account's. */
const lastReadings = new WeakMap<Ctx, Map<string, string>>();

/* What a reading changes of limits kept under this key. A plan may refuse a turn while its numbers say it has room. A
   reading that moved nothing since then says nothing of that refusal, so the hold it left stays until its time, as fresh
   as the reading. */
export async function readingChange(ctx: Ctx, key: string, reading: Limits, now: Date, kept: () => Promise<Kept | undefined>): Promise<{ limits?: Limits; limitsUpdatedAt: Date }> {
  const seen = lastReadings.get(ctx) ?? new Map<string, string>();
  lastReadings.set(ctx, seen);
  const said = JSON.stringify(reading);
  const unmoved = seen.get(key) === said;
  seen.set(key, said);
  if (unmoved) {
    const before = await kept();
    if (limitUntil(before?.limits ?? null, before?.limitsUpdatedAt ?? null, now.getTime())) return { limitsUpdatedAt: now };
  }
  return { limits: reading, limitsUpdatedAt: now };
}

/* What sums a plan up: its database, and the nodes on the line now. */
type Sums = Pick<Ctx, 'db'> & { hub: Pick<NodeHub, 'isReady'> };

/* A reading of the account a node of the plan runs on: its own quota, and the plan's, which speaks for its freest. */
export async function noteAccountReading(ctx: Ctx, planId: string, account: string, reading: Limits, now: Date): Promise<void> {
  await keep(ctx.db, planId, account, await readingChange(ctx, `${planId}\n${account}`, reading, now, () => keptOf(ctx.db, planId, account)));
  await sumUpPlan(ctx, planId, now.getTime());
}

/* A turn the account refused for its limit: refuse says what its limits are after it, or null when it was no refusal. */
export async function noteAccountRefusal(ctx: Sums, planId: string, account: string, refuse: (limits: Limits | null) => Limits | null, now: Date): Promise<boolean> {
  const held = refuse((await keptOf(ctx.db, planId, account))?.limits ?? null);
  if (!held) return false;
  await keep(ctx.db, planId, account, { limits: held, limitsUpdatedAt: now });
  await sumUpPlan(ctx, planId, now.getTime());
  return true;
}

/* Until when an account holds turns back, at its limit or past the share set for tasks; none when it does not. */
const holdOf = (q: Kept, budget: number | null, now: number): number => {
  const until = limitUntil(q.limits, q.limitsUpdatedAt, now) ?? budgetUntil(q.limits, budget, q.limitsUpdatedAt, now);
  return until ? Date.parse(until) : 0;
};
const fullest = (q: Kept): number => Math.max(0, ...(q.limits?.windows ?? []).map(w => w.utilization ?? 0));

/* The freest of the plan's accounts: one that holds no turn back, else the one that lets them go first; of those alike, the
   one with the most room left. */
export function freestQuota<T extends Kept>(quotas: T[], budget: number | null, now = Date.now()): T | null {
  const order = (a: T, b: T) => holdOf(a, budget, now) - holdOf(b, budget, now) || fullest(a) - fullest(b);
  return [...quotas].sort(order)[0] ?? null;
}

/* Whether a node on the account takes turns now: on the line and past its hello. The last reading of an account whose
   machines are all away is no room anybody can use, so it frees no plan (#2149). */
const onLine = (hub: Sums['hub'], q: AccountQuota): boolean => q.nodeIds.some(id => hub.isReady(nodeIdentity(id)));

/* The plan's limits as its freest account on the line has them. A plan whose quota counts by account holds turns back only
   while every account its nodes on the line run on does, until the first lets them go, so the queue, fallbacks and an
   agent's state read the plan as before (#2149). A plan with no node on the line keeps what it had. */
export async function sumUpPlan(ctx: Sums, planId: string, now = Date.now()): Promise<void> {
  const [plan] = await ctx.db.select({ budget: subscriptions.budget, limits: subscriptions.limits, limitsUpdatedAt: subscriptions.limitsUpdatedAt }).from(subscriptions).where(eq(subscriptions.id, planId));
  if (!plan) return;
  const freest = freestQuota((await heldUnread(ctx.db, planId, plan, now)).filter(q => onLine(ctx.hub, q)), plan.budget, now);
  if (freest) await ctx.db.update(subscriptions).set({ limits: freest.limits, limitsUpdatedAt: freest.limitsUpdatedAt }).where(eq(subscriptions.id, planId));
}

/* The plan's accounts, where one with no reading of its own keeps the plan's hold while that is ahead, as after a merge that
   carried no quota of an account. The plan held turns back only while every account was at its limit, so a row that is
   missing never starts one over before its time or its probe; the account's own next reading says what it has. Once the
   plan's hold is over, an account never read is unknown and holds nothing back. */
async function heldUnread(db: Db, planId: string, plan: Kept, now: number): Promise<AccountQuota[]> {
  const quotas = await planQuotas(db, planId);
  if (!plan.limits || !limitUntil(plan.limits, plan.limitsUpdatedAt, now)) return quotas;
  const hold = { limits: plan.limits, limitsUpdatedAt: plan.limitsUpdatedAt ?? new Date(now) };
  for (const q of quotas.filter(q => !q.limitsUpdatedAt)) await keep(db, planId, q.account, hold);
  return quotas.map(q => (q.limitsUpdatedAt ? q : { ...q, ...hold }));
}

/* Which nodes of the plan have room for a turn on that model: on a plan whose quota counts by account, none whose account
   is at its limit; on any other, all of them. The share set for tasks stays the plan's, as a person's own words go past
   it. */
export async function nodesWithQuota(db: Db, plan: QuotaPlan & { id: string }, model: string | null | undefined): Promise<(nodeId: string) => boolean> {
  if (!countsByAccount(plan)) return () => true;
  const held = new Set((await planQuotas(db, plan.id)).filter(q => modelLimitUntil(q, model ?? null)).flatMap(q => q.nodeIds));
  return nodeId => !held.has(nodeId);
}
