import type { ProviderId } from '@hornhoof/protocol';
import { and, eq, isNotNull, isNull, ne, sql } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import { companies, machines, nodes, subscriptions } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { saying } from '../../locales/index.js';
import { onAgent } from '../conversation/line.js';
import { insertTurn, pump } from '../conversation/queue.js';
import { nodeDrain } from '../updates/drain-state.js';
import { nodeIdentity } from './hub.js';
import { operationsResponder } from './machine-low-signal.js';
import { liveNode } from './nodes.js';

/* A node moves to the server's build only when an updater on its computer asks the server to let its work end: on another
   computer the updater of the server's nodes there, which looks every few minutes, or that computer's own core. One that
   still runs another version than the server, connected and with nobody asking, this long after the server or the node
   started, was not asked for. The server cannot reach that updater itself, so Operations hears of it, once for each
   version of the server. The time counts on the server's clock: from the later of the server's start and the node's, and
   the node's start as it says it only until the server first saw it behind, so a node whose clock runs ahead, or one that
   starts again and again on its old version, is told of all the same. */
const BEHIND_MS = 20 * 60_000;
/* A version as a release names it, and a machine's name as one goes into words for Operations: what the node or its
   machine says that is not of this form goes in as no version or no name, so it adds no words of its own. */
const VERSION = /^[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,6}(?:[-+][A-Za-z0-9.]{1,20})?$/;
const HOST_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,62}$/;

type Behind = { nodeId: string; machineId: string; hostname: string; provider: ProviderId | null; version: string };

const alerted = new WeakMap<object, Set<string>>();
/* When the server first saw each node online and behind, by node and the server's version: what the node says of its own
   version neither starts the count again nor adds a word of Operations'. */
const firstSeen = new WeakMap<object, Map<string, number>>();
const spell = (ctx: Ctx, node: { nodeId: string }) => `${node.nodeId}>${ctx.config.version}`;

function seenSince(ctx: Ctx, key: string, now: number): number {
  const seen = firstSeen.get(ctx) ?? new Map<string, number>();
  firstSeen.set(ctx, seen);
  if (!seen.has(key)) seen.set(key, now);
  return seen.get(key)!;
}

async function nodesBehind(ctx: Ctx, companyId: string, now: number): Promise<Behind[]> {
  const rows = await ctx.db
    .select({ nodeId: nodes.id, machineId: machines.id, hostname: machines.hostname, provider: subscriptions.provider, version: nodes.version, startedAt: sql<string | null>`${nodes.boot}->>'startedAt'` })
    .from(nodes)
    .innerJoin(machines, eq(machines.id, nodes.machineId))
    .leftJoin(subscriptions, eq(subscriptions.id, nodes.subscriptionId))
    .where(and(eq(nodes.companyId, companyId), liveNode, isNull(machines.revokedAt), isNotNull(nodes.version), ne(nodes.version, ctx.config.version)));
  return rows.flatMap(({ startedAt, provider, version, ...node }) => {
    const identity = nodeIdentity(node.nodeId);
    if (!ctx.hub.isOnline(identity)) return [];
    const first = seenSince(ctx, spell(ctx, node), now);
    if (nodeDrain(ctx, identity)) return [];
    const since = Math.max(ctx.startedAt.getTime(), Math.min(Date.parse(startedAt ?? '') || 0, first));
    return now - since >= BEHIND_MS ? [{ ...node, provider: provider as ProviderId | null, version: String(version) }] : [];
  });
}

const versionOf = (node: Behind): string | null => (VERSION.test(node.version) ? node.version : null);
const hostOf = (node: Behind): string | null => (HOST_NAME.test(node.hostname) ? node.hostname : null);

const promptOf = (node: Behind, server: string) =>
  `Hornhoof: the ${node.provider ? `${node.provider} node` : 'node without a plan'} on machine ${hostOf(node) ?? node.machineId} still runs ${versionOf(node) ?? 'a version it names in no form of a release'} while the server runs ${server}, and no updater asked the server to move it. ` +
  `A node moves only when an updater on its computer asks: on another computer the updater of this server's nodes (a container named hornhoof-updater- and 12 characters of the hash of the server's address), which looks every few minutes, or that computer's own core of the company, which moves its nodes to its own build. ` +
  `With your Operations tools, see on that machine that this updater runs and reaches the server, and read its log and nodes.log in its control folder for why it did not move the node. Running the Hornhoof install command for the node there again moves it.`;

async function signalOperations(ctx: Ctx, companyId: string, behind: Behind[], sent: Set<string>): Promise<void> {
  const due = behind.filter(node => !sent.has(spell(ctx, node)));
  const responder = due.length ? await operationsResponder(ctx, companyId) : null;
  if (!responder) return;
  for (const node of due) {
    const prompt = promptOf(node, ctx.config.version);
    await onAgent(ctx, responder.id, () =>
      insertTurn(ctx, {
        companyId,
        agentId: responder.id,
        prompt,
        createdBy: null,
        message: { personId: null, text: prompt, notification: { source: 'machine', tasks: [], detail: saying(words => words.notices.nodeBehind(hostOf(node) ?? words.notices.machineNoName, versionOf(node) ?? words.notices.versionUnknown)) } },
      }),
    );
    /* Told once the turn is kept: a pump that fails after it adds no second turn of the same node. */
    sent.add(spell(ctx, node));
    await pump(ctx, responder.id);
  }
}

/* What the minute round does with the nodes that did not catch up with the server's version. */
export async function tellOfNodesBehind(ctx: Ctx): Promise<void> {
  const sent = alerted.get(ctx) ?? new Set<string>();
  alerted.set(ctx, sent);
  for (const { id } of await ctx.db.select(idOnly(companies)).from(companies)) {
    await signalOperations(ctx, id, await nodesBehind(ctx, id, ctx.clock()), sent);
  }
}
