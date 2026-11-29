import { expect, it } from 'vitest';
import { discover, type Entry } from '../src/modules/tools/discovery.js';

it('selects tools by source, schema and mode from 2500 operations in one request', async () => {
  const tools: Entry[] = Array.from({ length: 2500 }, (_, i) => ({
    name: `plugin.orders.op${i}`,
    source: 'orders',
    program: i % 500 === 0 ? 'read' : 'change',
    description: 'An order operation.',
    inputSchema: { type: 'object', properties: { email: { type: 'string' } } },
  }));
  const code = "return catalog.filter(t=>t.source==='orders' && t.inputSchema.properties.email && t.program==='read').map(t=>t.name);";
  const search = async (script: string, result?: 'value') =>
    JSON.parse((await discover(tools, [], { code: script, offset: 0, result }, new AbortController().signal)).content[0]!.text);
  const answer = await search(code);
  expect(answer.matches.map((t: Entry) => t.name)).toEqual([0, 500, 1000, 1500, 2000].map((i) => 'plugin.orders.op' + i));
  expect(JSON.stringify(answer).length).toBeLessThan(JSON.stringify(tools).length / 100);
  expect(await search("return catalog.find(t=>t.name.endsWith('.op2499')).inputSchema.properties.email.type;", 'value')).toEqual({
    value: 'string',
    issues: [],
  });
  expect(await search('return catalog.map(t=>t.name);')).toMatchObject({ reason: 'invalid_selection' });
});

it('does not permit a private MCP endpoint unless the administrator allows its exact origin', async () => {
  const { endpoint } = await import('../src/modules/mcp-servers/connection.js');
  expect(() => endpoint('http://127.0.0.1:9000/mcp', [])).toThrow('source_denied');
  expect(() => endpoint('http://127.0.0.1:9001/mcp', ['http://127.0.0.1:9000'])).toThrow('source_denied');
  expect(endpoint('http://127.0.0.1:9000/mcp', ['http://127.0.0.1:9000']).pathname).toBe('/mcp');
  expect(() => endpoint('https://person:password@host.example/mcp', [])).toThrow();
});
