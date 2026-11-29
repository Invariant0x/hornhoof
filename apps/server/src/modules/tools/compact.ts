import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { InMemoryTransport } from '@modelcontextprotocol/sdk/inMemory.js';
import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { CallToolResultSchema, type CallToolResult, type Tool } from '@modelcontextprotocol/sdk/types.js';
import { z } from 'zod';
import { runToolProgram } from './program.js';

type Args = Record<string, unknown>;
type Make = (name: string | null, args?: Args, department?: string, single?: boolean) => Promise<McpServer>;
const nameSchema = z.string().min(1).max(100);
const programReads = new Set(['company', 'tasks', 'task', 'turns', 'agents', 'failures', 'test_run', 'work_run', 'notebook', 'improvements', 'machines', 'backlog', 'merge_conflicts', 'approval_policy', 'list_agents', 'list_requests', 'who_am_i']);
const programChanges = new Set(['remember', 'rewrite_note', 'comment', 'inbox_mark', 'add_tasks', 'create_task', 'update_task']);
type Options = { orchestrator?: boolean; company?: boolean; journal?: boolean; protectProgram?: (server: McpServer) => void };
const reserved = new Set(['search', 'execute', 'find_tool', 'use_tool']);
const text = (value: string, error = false): CallToolResult => ({ content: [{ type: 'text', text: value }], ...(error ? { isError: true } : {}) });

/* Use the SDK on both sides so an inner call goes through the original handler's
   validation, permissions and result serialization just like a direct client. */
async function withClient<T>(server: McpServer, fn: (client: Client) => Promise<T>): Promise<T> {
  const [local, remote] = InMemoryTransport.createLinkedPair();
  const client = new Client({ name: 'hornhoof-catalog', version: '1' });
  try {
    await server.connect(remote);
    await client.connect(local);
    return await fn(client);
  } finally { await client.close(); await server.close(); }
}

function discover(tools: Tool[], query: string, name: string | undefined, offset: number, company: boolean) {
  function mode(name: string) {
    if (programReads.has(name)) return 'read';
    return company && programChanges.has(name) ? 'change' : false;
  }
  const catalog = tools.filter(tool => !reserved.has(tool.name));
  if (name) {
    const tool = catalog.find(tool => tool.name === name);
    return tool ? text(JSON.stringify({ ...tool, program: mode(name) })) : text('No such tool is available to you.', true);
  }
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = catalog.filter(t => words.every(word => (t.name + ' ' + t.description).toLowerCase().includes(word)))
    .sort((a, b) => a.name.localeCompare(b.name));
  const matches = found.slice(offset, offset + 12).map(t => ({ name: t.name, description: t.description?.split(/(?<=\.)\s/)[0]?.slice(0, 180), program: mode(t.name) }));
  return text(JSON.stringify({ matches, next: offset + matches.length < found.length ? offset + matches.length : null }));
}

export function compactRequest(body: unknown, legacy: boolean): boolean {
  const rpc = body as { method?: string; params?: { name?: string } } | null;
  return (!legacy && (rpc?.method === 'initialize' || rpc?.method === 'tools/list')) || (rpc?.method === 'tools/call' && ['search', 'execute'].includes(rpc.params?.name ?? ''));
}

export function compactTools(make: Make, options: Options = {}): McpServer {
  const server = new McpServer({ name: 'hornhoof', version: '1' }, {
    instructions: 'Use search to discover operations available to you. Use execute for a single operation or to combine supported operations in JavaScript.',
  });
  server.registerTool('search', {
    description: 'Find your Hornhoof tools by keyword. Supply an exact name for its input schema; next is the offset of the next page.',
    inputSchema: { query: z.string().max(200).optional(), name: nameSchema.optional(), offset: z.number().int().nonnegative().default(0) },
  }, async ({ query, name, offset }) => withClient(await make(null), async client => {
    if (name && options.orchestrator && !reserved.has(name)) {
      const found = await client.callTool({ name: 'find_tool', arguments: { name } });
      const first = CallToolResultSchema.parse(found).content[0];
      if (!found.isError && first?.type === 'text') {
        const detail = JSON.parse(first.text) as Tool;
        return discover([detail], '', name, 0, true);
      }
    }
    const { tools } = await client.listTools();
    return discover(tools, query ?? '', name, offset, Boolean(options.company));
  }));
  options.protectProgram?.(server);
  server.registerTool('execute', {
    description: 'Call one discovered tool with name and arguments. Or supply JavaScript code with return and synchronous call(name, args) to combine up to 16 operations marked program by search. For changes set changes=true. Earlier successful changes remain if a later step fails. Return JSON. Example: return call("tasks").length;',
    _meta: { delegatesTool: true, secretCommand: true },
    inputSchema: { name: nameSchema.optional(), arguments: z.record(z.string(), z.unknown()).optional(), department: z.uuid().optional(), changes: z.boolean().optional(), requestKey: z.uuid().optional().describe('Stable retry key for a program making changes over a direct connection.'), code: z.string().min(1).max(8192).optional() },
  }, async (input, extra) => {
    const { name, arguments: args, department, code } = input;
    const signal = code === undefined ? extra.signal : AbortSignal.any([extra.signal, AbortSignal.timeout(30_000)]);
    const invoke = async (operation: string, given: Args, single: boolean) => {
      signal.throwIfAborted();
      if (reserved.has(operation)) return text('Choose a tool returned by search.', true);
      const target = options.orchestrator ? { name: 'use_tool', arguments: { name: operation, arguments: given, department } } : { name: operation, arguments: given };
      return withClient(await make(operation, given, department, single), async client =>
        CallToolResultSchema.parse(await client.callTool(target, undefined, { signal })));
    };
    if (name && code === undefined && input.changes === undefined) return invoke(name, args ?? {}, true);
    if (!code || name !== undefined || args !== undefined) return text('Give either a tool name and its arguments, or code.', true);
    if (input.changes && !options.journal) return text('For changes on a company turn, send a requestKey UUID or use a journaled connection. Assistant keys use single calls for changes.', true);
    const completed: string[] = [];
    let pending: string | undefined;
    try {
      const value = await runToolProgram(code, async (operation, given) => {
        if (!programReads.has(operation) && !(input.changes && programChanges.has(operation))) {
          throw new Error('Choose an operation marked for programs in search. Enable changes for edits.');
        }
        pending = operation;
        const answer = await invoke(operation, given, false);
        if (answer.isError) throw new Error(`The tool ${operation} declined the call. Check its schema and permissions.`);
        completed.push(operation);
        pending = undefined;
        const content = answer.content[0];
        if (content?.type !== 'text') throw new Error('The tool did not return text.');
        try { return JSON.parse(content.text); } catch { return content.text; }
      }, signal);
      return text(value);
    } catch (error) {
      const reason = error instanceof Error ? error.message : 'Tool program failed.';
      const inspect = pending && programChanges.has(pending) ? ` Check ${pending} before repeating it.` : '';
      return text(`${reason} Completed calls: ${completed.join(', ') || 'none'}.${inspect}`, true);
    }
  });
  return server;
}
