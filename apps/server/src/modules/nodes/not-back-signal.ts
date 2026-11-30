import type { Ctx } from '../../app.js';
import { companies } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { saying } from '../../locales/index.js';
import { onAgent } from '../conversation/line.js';
import { insertTurn, pump } from '../conversation/queue.js';
import { operationsResponder } from './machine-low-signal.js';
import { nodesNotBack, type NotBack } from './not-back.js';

/* What the minute round does with the nodes that did not come back from an update: screens hear when one shows or goes,
   and Operations hears once each time. Apart from not-back.ts, which the machines' list reads, as this one reaches into
   the queue of turns. */

const told = new WeakMap<object, Map<string, string>>();
const alertedOps = new WeakMap<object, Set<string>>();

const spellOf = (node: NotBack) => `${node.nodeId}@${node.since.toISOString()}`;

const promptOf = (node: NotBack) =>
  `Hornhoof: the ${node.provider ? `${node.provider} node` : 'node without a plan'} on machine ${node.hostname} stopped for an update at ${node.since.toISOString()} and has not come back. ` +
  `The machine may be off, or the node's container cannot reach the company's front there. With your Operations tools, check on that machine that the node's container runs, read its docker logs, and see that it is on the network the front shares with its nodes (<project>_nodes). Running the Hornhoof install command on that machine again puts it back there.`;

async function signalOperations(ctx: Ctx, companyId: string, away: NotBack[]): Promise<void> {
  const sent = alertedOps.get(ctx) ?? new Set<string>();
  alertedOps.set(ctx, sent);
  const due = away.filter(node => !sent.has(spellOf(node)));
  if (!due.length) return;
  const responder = await operationsResponder(ctx, companyId);
  if (!responder) return;
  for (const node of due) {
    const prompt = promptOf(node);
    await onAgent(ctx, responder.id, () =>
      insertTurn(ctx, {
        companyId,
        agentId: responder.id,
        prompt,
        createdBy: null,
        message: {
          personId: null,
          text: prompt,
          notification: { source: 'machine', tasks: [], detail: saying(words => words.notices.nodeNotBack(node.hostname)) },
        },
      }),
    );
    await pump(ctx, responder.id);
    sent.add(spellOf(node));
  }
}

export async function tellOfNodesNotBack(ctx: Ctx): Promise<void> {
  const last = told.get(ctx) ?? new Map<string, string>();
  told.set(ctx, last);
  for (const { id } of await ctx.db.select(idOnly(companies)).from(companies)) {
    const away = await nodesNotBack(ctx, id, new Date(ctx.clock()));
    const state = away.map(spellOf).join();
    if ((last.get(id) ?? '') !== state) {
      last.set(id, state);
      ctx.bus.publish(id, { type: 'requests', machines: true });
    }
    await signalOperations(ctx, id, away);
  }
}
