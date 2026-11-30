import Fastify from 'fastify';
import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { StreamableHTTPServerTransport } from '@modelcontextprotocol/sdk/server/streamableHttp.js';
import { CallToolResultSchema } from '@modelcontextprotocol/sdk/types.js';
import { eq } from 'drizzle-orm';
import { expect, it, onTestFinished } from 'vitest';
import { z } from 'zod';
import { hashToken } from '../src/crypto/tokens.js';
import { agents, companyMcpServers, jobs, subscriptions } from '../src/db/schema.js';
import { as, invitePerson, listen, setUpCompany, testApp } from './helpers.js';

it('connects a company MCP URL and discovers, combines, validates and revokes its tools', async () => {
  const source = Fastify();
  let revokeDuringCall: (() => Promise<void>) | undefined;
  let down = false,
    wrong = false,
    hidden = false,
    calls = 0,
    listings = 0;
  source.post('/mcp', async (req, reply) => {
    if (req.headers.authorization !== 'Bearer endpoint-test-key') return reply.code(403).send();
    const input = req.body as { method: string; params?: { arguments?: { number?: number } } };
    if (input.method === 'tools/call' && input.params?.arguments?.number === 99) {
      calls++;
      req.raw.socket.destroy();
      return;
    }
    if (down) return reply.code(503).send();
    const rpc = req.body as { id: number; method: string; params?: { name?: string } };
    if (rpc.method === 'tools/list') {
      listings++;
      const cursor = (req.body as { params?: { cursor?: string } }).params?.cursor;
      if (!cursor)
        return {
          jsonrpc: '2.0',
          id: rpc.id,
          result: {
            tools: hidden
              ? []
              : [
                  {
                    name: 'lookup',
                    description: 'Look up an order by number.',
                    inputSchema: { type: 'object', properties: { number: { type: 'number' } }, required: ['number'] },
                    outputSchema: { type: 'object', properties: { total: { type: 'number' } }, required: ['total'] },
                  },
                ],
            nextCursor: 'last',
          },
        };
      return { jsonrpc: '2.0', id: rpc.id, result: { tools: [{ name: 'ungranted', inputSchema: { type: 'object' } }] } };
    }
    if (wrong && rpc.method === 'tools/call') {
      calls++;
      return { jsonrpc: '2.0', id: rpc.id, result: { content: [{ type: 'text', text: 'Looks successful' }], structuredContent: { total: 'bad' } } };
    }
    const service = new McpServer({ name: 'orders', version: '1' });
    if (!hidden)
      service.registerTool(
        'lookup',
        { description: 'Look up an order by number.', inputSchema: { number: z.number() }, outputSchema: { total: z.number() } },
        async ({ number }) => {
          calls++;
          if (revokeDuringCall) {
            const revoke = revokeDuringCall;
            revokeDuringCall = undefined;
            await revoke();
          }
          if (number < 0) return { isError: true, content: [{ type: 'text', text: 'Declined' }] };
          return { content: [{ type: 'text', text: 'display summary' }], structuredContent: { total: wrong ? 'invalid' : number * 2 } };
        },
      );
    const transport = new StreamableHTTPServerTransport({ sessionIdGenerator: undefined, enableJsonResponse: true });
    reply.hijack();
    reply.raw.on('close', () => {
      void transport.close();
      void service.close();
    });
    await service.connect(transport);
    await transport.handleRequest(req.raw, reply.raw, req.body);
  });
  const url = await source.listen({ port: 0, host: '127.0.0.1' });
  onTestFinished(() => source.close());
  const { app, db } = await testApp({ MCP_INTERNAL_ORIGINS: url });
  const owner = await setUpCompany(app);
  await listen(app);
  const [agent] = await db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
  const [plan] = await db.select().from(subscriptions);
  const token = 'company-mcp-test-token-0123456789abcdef';
  await db.insert(jobs).values({
    companyId: agent!.companyId,
    agentId: agent!.id,
    subscriptionId: plan!.id,
    status: 'running',
    kind: 'conversation',
    prompt: 'orders',
    timeoutMs: 30000,
    toolTokenHash: hashToken(token),
  });
  const settings = { bearer: 'endpoint-test-key', url: url + '/mcp', agentIds: [agent!.id], operations: { lookup: 'read' } };
  const path = '/api/company/mcp-servers/orders';
  const member = await invitePerson(app, owner, { name:'Company member',email:'member@example.test',access:{whole:true} });
  for (const request of [
    {method:'GET',url:'/api/company/mcp-servers'}, {method:'POST',url:'/api/company/mcp-servers/preview',payload:{name:'orders',url:settings.url}},
    {method:'PUT',url:path,payload:settings}, {method:'DELETE',url:path},
  ] as const) expect((await app.inject({...request,...as(member)})).statusCode).toBe(403);
  expect((await app.inject({ method: 'PUT', url: path, payload: settings })).statusCode).toBe(401);
  expect((await app.inject({ method: 'PUT', url: path, ...as(owner), payload: settings })).statusCode).toBe(200);
  async function call(name: string, args: Record<string, unknown>, actorToken = token) {
    const res = await app.inject({
      method: 'POST',
      url: '/mcp',
      headers: { authorization: 'Bearer ' + actorToken, accept: 'application/json, text/event-stream' },
      payload: { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } },
    });
    return CallToolResultSchema.parse(res.json().result);
  }
  const body = (r: Awaited<ReturnType<typeof call>>) => (r.content[0]?.type === 'text' ? r.content[0].text : '');
  const stale = await app.inject({ method: 'DELETE', url: path + '?revision=d2b461a6-657c-400c-8ce2-8ce3e98f19fc', ...as(owner) });
  expect(stale.statusCode).toBe(409);
  const method = 'plugin.orders.lookup';
  const lookup = () => call('search', { names: [method, 'tasks', 'not_installed'] });
  const other = 'unassigned-employee-test-token-0123456789';
  const [worker] = await db.insert(agents).values({ companyId: agent!.companyId, kind: 'worker', name: 'Catalog test', model: '' }).returning();
  await db.insert(jobs).values({
    companyId: agent!.companyId,
    agentId: worker!.id,
    subscriptionId: plan!.id,
    kind: 'conversation',
    status: 'running',
    prompt: 'lookup',
    timeoutMs: 30000,
    toolTokenHash: hashToken(other),
  });
  const prior = listings;
  expect(JSON.parse(body(await call('search', { names: [method] }, other))).unavailable).toEqual([method]);
  expect((await call('execute', { name: method, arguments: { number: 1 } }, other)).isError).toBe(true);
  expect(listings).toBe(prior);
  const denied = await app.inject({ method: 'PUT', url: path, ...as(owner), payload: { ...settings, bearer: 'rejected-key' } });
  expect(denied.statusCode).toBe(400);
  expect((await app.inject({ method: 'GET', url: '/api/company/mcp-servers', ...as(owner) })).body).not.toContain('endpoint-test-key');
  const found = JSON.parse(body(await lookup()));
  expect(found.unavailable).toEqual(['not_installed']);
  const afterFirst = listings;
  await lookup();
  expect(listings).toBe(afterFirst);
  expect(found.matches.map((t: { name: string }) => t.name)).toEqual([method, 'tasks']);
  const picked = JSON.parse(
    body(await call('search', { code: "return catalog.filter(t => t.source === 'orders' && t.inputSchema.properties.number).map(t => t.name);" })),
  );
  expect(picked.matches[0]).toMatchObject({ name: method, program: 'read' });
  expect(
    JSON.parse(
      body(await call('execute', { code: `const offset=call('tasks').length; return [1,2,3].map(i => call('${method}',{number:i+offset}).total);` })),
    ),
  ).toEqual([2, 4, 6]);
  const badInput = await call('execute', { code: `return call('${method}', {number:"invalid"});` });
  expect(badInput.structuredContent).toMatchObject({ reason: 'invalid_arguments', completed: [] });
  expect(calls).toBe(3);
  for (const number of [-1, 1]) {
    wrong = number > 0;
    const result = await call('execute', { code: `call('${method}',{number:${number}}); return call('${method}',{number:9});` });
    expect(result.isError).toBe(true);
    expect(result.structuredContent).toMatchObject({ reason: number < 0 ? 'tool_refused' : 'invalid_result', operation: method, completed: [] });
  }
  expect(calls).toBe(5);
  wrong = false;
  hidden = true;
  const gone = await call('execute', { code: `return call('${method}',{number:1});` });
  expect(gone.structuredContent).toMatchObject({ reason: 'unavailable', operation: method });
  hidden = false;
  down = true;
  expect((await call('execute', { name: method, arguments: { number: 1 } })).isError).toBe(true);
  const partial = JSON.parse(body(await lookup()));
  expect(partial.matches.map((t: { name: string }) => t.name)).toEqual(['tasks']);
  expect(partial.issues).toContainEqual({ source: 'orders', reason: 'source_unavailable' });
  down = false;
  const approved = { ...settings, operations: { lookup: 'change' } };
  expect((await app.inject({ method: 'PUT', url: path, ...as(owner), payload: approved })).statusCode).toBe(200);
  const edit = {
    requestKey: '86572f77-b5ef-4f39-aa9c-c6be6157c049',
    changes: true,
    code: `call('${method}',{number:3}); return call('${method}',{number:-1});`,
  };
  const first = await call('execute', edit);
  expect(first.structuredContent).toMatchObject({ reason: 'tool_refused', completed: [method], inspectBeforeRetry: true });
  expect(await call('execute', edit)).toEqual(first);
  expect(calls).toBe(7);
  const interrupted = {
    ...edit,
    requestKey: '96a42edb-da16-41a1-90f4-b0e9658e6386',
    code: `call('${method}',{number:99}); return call('${method}',{number:2});`,
  };
  const unknown = await call('execute', interrupted);
  expect(unknown.structuredContent).toMatchObject({ reason: 'source_unavailable', inspectBeforeRetry: true, next: 'inspect_before_retry' });
  expect(await call('execute', interrupted)).toEqual(unknown);
  expect(calls).toBe(8);
  revokeDuringCall = async () => {
    expect((await app.inject({ method: 'DELETE', url: path, ...as(owner) })).statusCode).toBe(204);
  };
  const revoked = await call('execute', {
    ...edit,
    requestKey: '428fd271-e086-42ef-b1ee-ceab15b6e1b2',
    code: `call('${method}',{number:1}); return call('${method}',{number:2});`,
  });
  expect(revoked.structuredContent).toMatchObject({ reason: 'unavailable', completed: [method] });
  expect(calls).toBe(9);
  expect((await app.inject({ method: 'PUT', url: path, ...as(owner), payload: approved })).statusCode).toBe(200);
  await db
    .update(companyMcpServers)
    .set({ operations: { lookup: 'read' } })
    .where(eq(companyMcpServers.name, 'orders'));
  expect((await call('execute', { name: method, arguments: { number: 1 } })).structuredContent).toMatchObject({ reason: 'source_denied' });
  expect(calls).toBe(9);
  expect((await app.inject({ method: 'DELETE', url: path, ...as(owner) })).statusCode).toBe(204);
  expect((await call('execute', { name: method, arguments: { number: 1 } })).isError).toBe(true);
  expect(JSON.parse(body(await lookup())).unavailable).toContain(method);
});
