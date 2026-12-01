import type { ProviderId } from '@hornhoof/protocol';
import { and, eq, isNull, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { machines, nodes, subscriptions } from '../../db/schema.js';
import { nodeIdentity } from './hub.js';
import { liveNode } from './nodes.js';

/* A node that said it stopped for an update and has not come back. The installer starts it again right away, so what
   keeps it away is most likely its way to the company's front, as a firewall on its computer, which the node cannot say
   itself. Read from the node's own last word and its link, so no round or restart of the server makes a second spell; the
   time the server was off is not the node's. */
const NOT_BACK_MS = 5 * 60_000;

export type NotBack = { nodeId: string; machineId: string; hostname: string; provider: ProviderId | null; since: Date };

export async function nodesNotBack(ctx: Pick<Ctx, 'db' | 'hub' | 'startedAt'>, companyId: string, now: Date): Promise<NotBack[]> {
  const rows = await ctx.db
    .select({ nodeId: nodes.id, machineId: nodes.machineId, hostname: machines.hostname, provider: subscriptions.provider, stoppedAt: sql<string | null>`${nodes.boot}->'stopped'->>'at'`, lastSeenAt: nodes.lastSeenAt })
    .from(nodes)
    .innerJoin(machines, eq(machines.id, nodes.machineId))
    .leftJoin(subscriptions, eq(subscriptions.id, nodes.subscriptionId))
    .where(and(eq(nodes.companyId, companyId), liveNode, isNull(machines.revokedAt), sql`${nodes.boot}->'stopped'->>'reason' in ('hornhoof_update', 'node_update')`));
  return rows
    .flatMap(({ stoppedAt, lastSeenAt, provider, ...node }) => {
      const since = stoppedAt ? new Date(stoppedAt) : lastSeenAt;
      if (!since || ctx.hub.isOnline(nodeIdentity(node.nodeId))) return [];
      if (now.getTime() - Math.max(since.getTime(), ctx.startedAt.getTime()) < NOT_BACK_MS) return [];
      return [{ ...node, provider: provider as ProviderId | null, since }];
    })
    .toSorted((a, b) => a.since.getTime() - b.since.getTime());
}
