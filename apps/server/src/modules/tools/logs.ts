import { randomUUID } from 'node:crypto';
import { Writable } from 'node:stream';
import type { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { KEPT_LOGS, type KeptLogAsk, type KeptLogs, type NodeMessage } from '@hornhoof/protocol';
import { cleanDiagnostic } from '@hornhoof/protocol/redaction';
import { and, eq, isNull, sql } from 'drizzle-orm';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { machines, nodes, subscriptions } from '../../db/schema.js';
import { keyOf, nodeIdentity, type NodeIdentity } from '../nodes/hub.js';

const KEPT_LINES = 400;
const MAX_ANSWER = 30_000;
const NODE_WAIT_MS = 10_000;

const say = (text: string, isError = false) => ({ content: [{ type: 'text' as const, text }], ...(isError ? { isError } : {}) });

/* The server's log as it goes out to the container's, with its last lines kept for the orchestrator to read. */
const kept: string[] = [];
export const serverLog = new Writable({
  write(chunk: Buffer, _encoding, done) {
    process.stdout.write(chunk);
    for (const line of chunk.toString('utf8').split('\n')) if (line) kept.push(line);
    kept.splice(0, Math.max(0, kept.length - KEPT_LINES));
    done();
  },
});

type Answer = Extract<NodeMessage, { type: 'node.log' }>;

/* The asks for a node's log that wait for its answer, by their id. */
const asked = new Map<string, { node: string; done(answer: Answer | null): void }>();

/* A node's log as it asked for it; true when the message was this one. */
export function nodeLogArrived(id: NodeIdentity, msg: NodeMessage): boolean {
  if (msg.type !== 'node.log') return false;
  const ask = asked.get(msg.requestId);
  if (ask?.node === keyOf(id)) ask.done(msg);
  return true;
}

function nodeLog(ctx: Ctx, nodeId: string, saved?: KeptLogAsk): Promise<Answer | null> {
  const requestId = randomUUID();
  return new Promise(resolve => {
    const done = (answer: Answer | null) => {
      clearTimeout(timer);
      asked.delete(requestId);
      resolve(answer);
    };
    const timer = setTimeout(() => done(null), NODE_WAIT_MS);
    asked.set(requestId, { node: nodeId, done });
    if (!ctx.hub.send(nodeIdentity(nodeId), { type: 'node.log.read', requestId, ...(saved ? { saved } : {}) })) done(null);
  });
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
/* The name of a node's container, as the installer gives it: its program and the start of the node's id. A replaced one
   bears -old- and a number after it. */
const CONTAINER = /^hornhoof-([a-z]+)-([0-9a-f]{8})(?:-old-[A-Za-z0-9_]+)?$/;

/* The company's nodes the words name: by the node's id, or by the name of its container. */
async function nodesNamed(ctx: Ctx, companyId: string, node: string) {
  const container = CONTAINER.exec(node);
  if (!UUID.test(node) && !container) return [];
  const named = container
    ? and(sql`${nodes.id}::text like ${`${container[2]}%`}`, container[1] === 'machine' ? isNull(nodes.subscriptionId) : sql`${subscriptions.provider} = ${container[1]}`)
    : eq(nodes.id, node);
  return ctx.db
    .select({ id: nodes.id, hostname: machines.hostname })
    .from(nodes)
    .innerJoin(machines, eq(machines.id, nodes.machineId))
    .leftJoin(subscriptions, eq(subscriptions.id, nodes.subscriptionId))
    .where(and(eq(nodes.companyId, companyId), named));
}

/* What the node said of the log it kept, for the one who asked. */
function keptText(hostname: string, index: number, saved: KeptLogs | undefined) {
  if (!saved) return say(`The node on ${hostname} runs a build older than the server's, which keeps no logs of its replaced containers.`, true);
  if (!saved.log) return say(`The node on ${hostname} keeps ${saved.count} log${saved.count === 1 ? '' : 's'} of its replaced containers, so none is number ${index}.`, true);
  const { at, container, size, from, text } = saved.log;
  const back = from > 0 ? ` The part before it: the same with before: ${from}.` : ' This is its start.';
  return say(`Node on ${hostname}, kept log ${index} of ${saved.count}: container ${container}, kept ${at}, ${size} bytes; from byte ${from}.${back}\n${text}`);
}

/* The orchestrator sees how Hornhoof runs right now, as it reads in source how it is made. */
export function registerLogsTool(server: McpServer, ctx: Ctx, job: { companyId: string }): void {
  server.registerTool(
    'logs',
    {
      description:
        "The last lines of Hornhoof's own log: the server's, or with node, that node's, asked of it now; with saved, a log the node kept of a container of its own that an update replaced, as it was before it went. Use it with source and database to see how something runs right now and why it went wrong. " +
        'Which machines and nodes there are, their versions and when each was last seen: api /api/machines and /api/updates, or database (machines, nodes, node_connections).',
      inputSchema: {
        node: z.string().max(80).optional().describe("A node's id, from api /api/machines or the nodes table, or the name of its container on its machine, as hornhoof-claude-1c07dac4."),
        saved: z.number().int().min(1).max(KEPT_LOGS).optional().describe(`With node: instead of its live log, the log it kept of a container of its own that an update replaced, 1 the newest. A node keeps ${KEPT_LOGS} at most, for 7 days, masked as its live log.`),
        before: z.number().int().min(0).optional().describe('With saved: the part that ends where the last answer began, to read further back.'),
      },
    },
    async ({ node, saved, before }) => {
      if (!node) return say(cleanDiagnostic(`Server ${ctx.config.version} (${ctx.config.commit}):\n${kept.join('\n')}`).slice(-MAX_ANSWER));
      const found = await nodesNamed(ctx, job.companyId, node);
      if (found.length !== 1) return say(found.length ? `${node} names ${found.length} nodes of this company: ${found.map(n => `${n.id} on ${n.hostname}`).join(', ')}. Name one by its id.` : `This company has no node ${node}. api /api/machines lists its machines and their nodes.`, true);
      const { id, hostname } = found[0]!;
      const answer = await nodeLog(ctx, id, saved ? { index: saved, ...(before !== undefined ? { before } : {}) } : undefined);
      if (answer === null) return say(`The node on ${hostname} did not answer: it is not connected now, or it runs a build older than the server's.`, true);
      if (saved) return keptText(hostname, saved, answer.saved);
      return say(`Node on ${hostname}:\n${answer.log}`);
    },
  );
}
