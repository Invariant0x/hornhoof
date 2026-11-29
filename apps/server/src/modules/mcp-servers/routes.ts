import { randomUUID } from 'node:crypto';
import { and, eq, inArray, isNull } from 'drizzle-orm';
import type { FastifyInstance, FastifyRequest } from 'fastify';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { requirePerson } from '../../auth/session.js';
import { agents, companyMcpServers as servers } from '../../db/schema.js';
import { openGrant, sealGrant } from './grant.js';
import { ApiError } from '../../errors.js';
import { endpoint, openRemote, problemOf } from './connection.js';

const alias = z
  .string()
  .regex(/^[a-z][a-z0-9-]{0,31}$/)
  .refine((s) => s !== 'hornhoof');
const operation = z.string().regex(/^[A-Za-z0-9_.-]{1,64}$/);
const address = z.strictObject({ url: z.string().url().max(2048), bearer: z.string().min(1).max(4096).nullable().optional() });
const settings = address.extend({
  revision: z.uuid().optional(),
  agentIds: z.array(z.uuid()).min(1).max(512),
  operations: z.record(operation, z.enum(['read', 'change'])).refine((o) => Object.keys(o).length > 0 && Object.keys(o).length <= 512),
});
async function mcpOwner(req: FastifyRequest, ctx: Ctx) {
  const person = await requirePerson(req, ctx.db);
  if (!person.isOwner || person.via || person.assistant)
    throw new ApiError(403, 'forbidden', 'Only the signed-in company owner can manage MCP servers.', 'not_owner');
  return person;
}

async function preview(ctx: Ctx, company: string, name: string, body: z.infer<typeof address>) {
  try {
    endpoint(body.url, ctx.config.mcpInternalOrigins);
  } catch {
    throw new ApiError(400, 'validation', 'Use an HTTPS endpoint or an internal origin configured for MCP.', 'mcp_address');
  }
  const [before] = await ctx.db
    .select()
    .from(servers)
    .where(and(eq(servers.companyId, company), eq(servers.name, name)));
  const bearer = body.bearer === undefined && before?.url === body.url ? openGrant(before, ctx.config.secret) : (body.bearer ?? null);
  try {
    const remote = await openRemote(body.url, bearer, ctx.config.mcpInternalOrigins, AbortSignal.timeout(8500));
    try {
      const tools = [...remote.tools.values()]
        .filter((t) => operation.safeParse(t.name).success)
        .map((t) => ({ name: t.name, description: t.description?.slice(0, 240) }));
      return { before, bearer, tools };
    } finally {
      await remote.close();
    }
  } catch (error) {
    const denied = problemOf(error).reason === 'source_denied';
    throw new ApiError(
      denied ? 400 : 503,
      denied ? 'validation' : 'unavailable',
      'Check the MCP address, access key and server availability.',
      denied ? 'mcp_denied' : 'mcp_unavailable',
    );
  }
}

const changed = () => new ApiError(409, 'conflict', 'This connection changed. Load the current settings before saving.');

export function companyMcpRoutes(app: FastifyInstance, ctx: Ctx) {
  app.get('/api/company/mcp-servers', async (req) => {
    const me = await mcpOwner(req, ctx);
    const [connections, staff] = await Promise.all([
      ctx.db
        .select({ name: servers.name, url: servers.url, agentIds: servers.agentIds, operations: servers.operations, revision: servers.revision })
        .from(servers)
        .where(eq(servers.companyId, me.companyId))
        .orderBy(servers.name),
      ctx.db
        .select({ id: agents.id, name: agents.name, kind: agents.kind })
        .from(agents)
        .where(and(eq(agents.companyId, me.companyId), isNull(agents.removedAt)))
        .orderBy(agents.name),
    ]);
    return { servers: connections, agents: staff.filter((a) => a.kind !== 'assistant') };
  });
  app.post('/api/company/mcp-servers/preview', async (req) => {
    const me = await mcpOwner(req, ctx);
    const body = address.extend({ name: alias }).parse(req.body);
    return { tools: (await preview(ctx, me.companyId, body.name, body)).tools };
  });
  app.put('/api/company/mcp-servers/:name', async (req) => {
    const me = await mcpOwner(req, ctx);
    const name = alias.parse((req.params as { name: string }).name),
      body = settings.parse(req.body);
    const ids = [...new Set(body.agentIds)];
    const allowed = await ctx.db
      .select({ id: agents.id, kind: agents.kind })
      .from(agents)
      .where(and(eq(agents.companyId, me.companyId), inArray(agents.id, ids), isNull(agents.removedAt)));
    if (allowed.length !== ids.length || allowed.some((a) => a.kind === 'assistant')) throw new ApiError(400, 'validation', 'Choose active company agents.');
    const { before, bearer, tools } = await preview(ctx, me.companyId, name, body);
    if (body.revision && body.revision !== before?.revision) throw changed();
    const offered = new Set(tools.map((t) => t.name));
    if (Object.keys(body.operations).some((key) => !offered.has(key)))
      throw new ApiError(400, 'validation', 'An operation is unavailable. Read the list again.', 'mcp_tool_missing');
    const grant = { companyId: me.companyId, name, url: body.url, agentIds: ids, operations: body.operations, revision: randomUUID() };
    const values = { ...grant, grantEnc: sealGrant(grant, bearer, ctx.config.secret) };
    const saved = before
      ? await ctx.db
          .update(servers)
          .set(values)
          .where(and(eq(servers.id, before.id), eq(servers.revision, before.revision)))
          .returning({ id: servers.id })
      : await ctx.db.insert(servers).values(values).onConflictDoNothing().returning({ id: servers.id });
    if (!saved.length) throw changed();
    return { name };
  });
  app.delete('/api/company/mcp-servers/:name', async (req, reply) => {
    const me = await mcpOwner(req, ctx);
    const name = alias.parse((req.params as { name: string }).name);
    const { revision } = z.object({ revision: z.uuid().optional() }).parse(req.query);
    const target = and(eq(servers.companyId, me.companyId), eq(servers.name, name));
    const removed = await ctx.db
      .delete(servers)
      .where(and(target, revision ? eq(servers.revision, revision) : undefined))
      .returning({ id: servers.id });
    if (revision && !removed.length && (await ctx.db.select({ id: servers.id }).from(servers).where(target)).length) throw changed();
    return reply.code(204).send();
  });
}
