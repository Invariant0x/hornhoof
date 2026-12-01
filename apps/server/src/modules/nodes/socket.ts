import { createHmac, timingSafeEqual } from 'node:crypto';
import { ACKS_HEADER, TOOLS_HEADER } from '@hornhoof/protocol';
import { and, eq, isNull, or } from 'drizzle-orm';
import type { FastifyInstance, FastifyRequest } from 'fastify';
import type { Ctx } from '../../app.js';
import { cameOverHttps, clientAddress } from '../../auth/tunnel.js';
import { hashToken } from '../../crypto/tokens.js';
import { machines, nodes, people } from '../../db/schema.js';
import { idOnly } from '../../db/selections.js';
import { askerOf, isOwnService, NODE_MARK, NODE_SERVICE, VIA } from '../network/via.js';
import { builtinOf, ownMachine, type NodeIdentity } from './hub.js';

/* Results can be long; anything bigger than this closes the socket. */
const MAX_FRAME = 4 * 1024 * 1024;

function sameKey(given: string, expected: string): boolean {
  const a = Buffer.from(given);
  const b = Buffer.from(expected);
  return a.length === b.length && timingSafeEqual(a, b);
}

/* The built-in node's key of its machine: builtin.<machine id>.<HMAC-SHA256 of the node key over the words below and the
   id>. The node key itself never travels in it. */
const MACHINE_KEY = /^builtin\.([0-9a-f]{32}|[0-9a-f]{64})\.([0-9a-f]{64})$/;

/* The machine a built-in node's key was made for; '' for the bare node key, as a node of a build before sends it; null
   for any other key. */
function builtinMachine(key: string, nodeKey: string): string | null {
  if (sameKey(key, nodeKey)) return '';
  const [, machineId, mac] = MACHINE_KEY.exec(key) ?? [];
  return machineId !== undefined && sameKey(mac!, createHmac('sha256', nodeKey).update(`hornhoof builtin node ${machineId}`).digest('hex')) ? machineId : null;
}

/* The services of this machine's own install that speak with the node key: its built-in node. */
const OWN_SERVICES: readonly string[] = [NODE_SERVICE];
const LOOPBACK = /^(127\.|::1$)/;

/* Whoever kept the node key, as an owner who has since come to see less than the whole company, can make the key of any
   machine, so the way a request came says whose built-in node it is. This machine's own comes from this machine: no peer
   machine passed it on (only a keeper writes that header), it did not come over the public link, and its sender is this
   container itself or one of these services. */
async function fromThisMachine(ctx: Ctx, req: FastifyRequest, services: readonly string[]): Promise<boolean> {
  if (req.headers[VIA] !== undefined || (await cameOverHttps(req, ctx.config))) return false;
  const sender = await clientAddress(req, ctx.config);
  return LOOPBACK.test(sender) || (await Promise.all(services.map(name => isOwnService(name, sender)))).includes(true);
}

/* Another machine's comes over that machine's own peer link, whose certificate the keeper saw, from that machine's node
   service, as its keeper marks it: its front door passes anybody's request over the link too. And only while its owner,
   active, owns the company or sees the whole of it, as one who may hold the company's keys does. */
async function fromThatMachine(ctx: Ctx, req: FastifyRequest, machine: string): Promise<boolean> {
  const asker = await askerOf(req, ctx.config);
  if (!asker || asker.own || req.headers[NODE_MARK] !== '1') return false;
  const holds = and(eq(people.status, 'active'), or(eq(people.isOwner, true), eq(people.scopeKind, 'company')));
  const found = await ctx.db.select(idOnly(machines)).from(machines).innerJoin(people, eq(people.id, machines.personId))
    .where(and(eq(machines.id, asker.machine), eq(machines.networkId, machine), isNull(machines.revokedAt), holds));
  return found.length > 0;
}

/* The built-in node of the machine a key names, '' for this one's, when the request came the way that node's does. */
async function builtinAt(ctx: Ctx, req: FastifyRequest, named: string, services: readonly string[]): Promise<NodeIdentity | null> {
  const own = ownMachine(ctx.config);
  const machine = named || own;
  const there = machine === own ? await fromThisMachine(ctx, req, services) : await fromThatMachine(ctx, req, machine);
  if (there) return builtinOf(machine);
  req.log.warn({ builtinMachine: machine }, "Refused a built-in node's key: the request did not come the way that node's does.");
  return null;
}

/* The built-in node's key, bare as a node from before sends it or made for its machine, or the key a node got at join.
   services: the ones of this install a route takes this machine's node key from. Nodes of removed subscriptions still
   match so they can be told to clean up. */
export async function identify(ctx: Ctx, req: FastifyRequest, services: readonly string[] = OWN_SERVICES): Promise<NodeIdentity | null> {
  const header = req.headers.authorization ?? '';
  const key = header.startsWith('Bearer ') ? header.slice(7).trim() : '';
  if (!key) return null;
  const machine = ctx.config.nodeKey ? builtinMachine(key, ctx.config.nodeKey) : null;
  /* Each machine's built-in node is its own, wherever the server runs: after a switch the old leader's node, reaching the
     new one, is still that machine's. */
  if (machine !== null) return builtinAt(ctx, req, machine, services);
  const keyHash = hashToken(key);
  const [node] = await ctx.db.select(idOnly(nodes)).from(nodes).where(eq(nodes.keyHash, keyHash));
  return node ? { kind: 'node', nodeId: node.id, keyHash } : null;
}

const SOCKET_PATH = '/api/nodes/socket';

export function nodeSocket(app: FastifyInstance, ctx: Ctx): void {
  const identities = new WeakMap<FastifyRequest, NodeIdentity>();
  /* A node keeps each numbered message until it is confirmed only when the server says here that it confirms, and hands
     on what an agent's program sends to its tools with no turn running only when it says it answers that. */
  app.websocketServer.on('headers', (headers: string[], req: { url?: string }) => {
    if (req.url?.split('?')[0] === SOCKET_PATH) headers.push(`${ACKS_HEADER}: 1`, `${TOOLS_HEADER}: 1`);
  });
  app.get(
    SOCKET_PATH,
    {
      websocket: true,
      preValidation: async (req, reply) => {
        const id = await identify(ctx, req);
        if (!id) return reply.code(401).send({ error: { code: 'unauthorized', message: 'Unknown node key.' } });
        identities.set(req, id);
      },
    },
    (socket, req) => ctx.hub.attach(identities.get(req)!, socket),
  );
}

export const SOCKET_OPTIONS = { options: { maxPayload: MAX_FRAME } };
