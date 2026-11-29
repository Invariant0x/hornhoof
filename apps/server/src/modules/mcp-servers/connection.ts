import { lookup } from 'node:dns/promises';
import { isIP } from 'node:net';
import { Agent, fetch as upstream } from 'undici';
import { Client as McpClient } from '@modelcontextprotocol/sdk/client/index.js';
import { StreamableHTTPClientTransport } from '@modelcontextprotocol/sdk/client/streamableHttp.js';
import { CallToolResultSchema, ListToolsResultSchema, type Tool } from '@modelcontextprotocol/sdk/types.js';
import { AjvJsonSchemaValidator } from '@modelcontextprotocol/sdk/validation/ajv';
import { internalAddress, isPublicAddress, pinned } from '../subscriptions/api-models.js';

export type Problem =
  | 'source_unavailable'
  | 'source_denied'
  | 'invalid_catalog'
  | 'invalid_arguments'
  | 'invalid_result'
  | 'tool_refused'
  | 'unavailable'
  | 'single_call_only'
  | 'changes_required';
export class ToolProblem extends Error {
  constructor(readonly reason: Problem) {
    super(reason);
  }
}

export function endpoint(raw: string, trusted: readonly string[]): URL {
  const url = new URL(raw);
  const internal = trusted.includes(url.origin);
  if (
    (url.protocol !== 'https:' && !(internal && url.protocol === 'http:')) ||
    url.username ||
    url.password ||
    url.search ||
    url.hash ||
    (!internal && internalAddress(url, []))
  )
    throw new ToolProblem('source_denied');
  return url;
}

/* Check every resolved address and give only those addresses to the socket.
   The remote service never receives the company's own HTTP headers. */
export async function whileActive<T>(work: () => Promise<T>, signal: AbortSignal): Promise<T> {
  signal.throwIfAborted();
  let stop: () => void;
  try {
    return await Promise.race([
      work(),
      new Promise<never>((_, reject) => {
        stop = () => reject(new ToolProblem('source_unavailable'));
        signal.addEventListener('abort', stop, { once: true });
      }),
    ]);
  } finally {
    signal.removeEventListener('abort', stop!);
  }
}

async function dispatcher(url: URL, trusted: readonly string[], signal: AbortSignal) {
  const host = url.hostname.replace(/^\[|\]$/g, '');
  const addresses = isIP(host) ? [host] : (await whileActive(() => lookup(host, { all: true }), signal)).map((a) => a.address);
  if (!addresses.length || (!trusted.includes(url.origin) && !addresses.every(isPublicAddress))) throw new ToolProblem('source_denied');
  return new Agent({ connect: { lookup: pinned(addresses) } });
}

async function catalog(client: McpClient, signal: AbortSignal) {
  const tools = new Map<string, Tool>(),
    cursors = new Set<string>();
  let cursor: string | undefined,
    size = 0;
  do {
    const page = await client.request({ method: 'tools/list', params: cursor ? { cursor } : {} }, ListToolsResultSchema, { signal });
    for (const tool of page.tools) {
      size += JSON.stringify(tool).length;
      if (tools.has(tool.name) || tools.size >= 4096 || size > 4_194_304) throw new ToolProblem('invalid_catalog');
      tools.set(tool.name, tool);
    }
    cursor = page.nextCursor;
    if (cursor && (cursors.has(cursor) || cursors.size >= 64)) throw new ToolProblem('invalid_catalog');
    if (cursor) cursors.add(cursor);
  } while (cursor);
  return tools;
}

export async function openRemote(raw: string, bearer: string | null, trusted: readonly string[], parent: AbortSignal) {
  const url = endpoint(raw, trusted);
  const agent = await dispatcher(url, trusted, AbortSignal.any([parent, AbortSignal.timeout(8000)]));
  const client = new McpClient({ name: 'hornhoof', version: '1' });
  const transport = new StreamableHTTPClientTransport(url, {
    requestInit: { headers: bearer ? { authorization: `Bearer ${bearer}` } : {} },
    fetch: async (input, init) => {
      if (String(input) !== url.href) throw new ToolProblem('source_denied');
      const signal = AbortSignal.any([parent, AbortSignal.timeout(8000), ...(init?.signal ? [init.signal] : [])]);
      if (init?.body != null && typeof init.body !== 'string') throw new ToolProblem('invalid_arguments');
      const res = await upstream(url, {
        method: init?.method,
        headers: Object.fromEntries(new Headers(init?.headers)),
        body: init?.body,
        dispatcher: agent,
        redirect: 'error',
        signal,
      });
      const headers = Object.fromEntries(res.headers);
      if (!res.body) return new Response(null, { status: res.status, headers });
      let bytes = 0;
      const body = res.body.pipeThrough(
        new TransformStream<Uint8Array, Uint8Array>({
          transform(chunk, controller) {
            bytes += chunk.byteLength;
            if (bytes > 4_194_304) throw new ToolProblem('invalid_result');
            controller.enqueue(chunk);
          },
        }),
      );
      return new Response(body, { status: res.status, headers });
    },
  });
  const close = async () => {
    try {
      if (transport.sessionId && !parent.aborted) await transport.terminateSession();
    } catch {
      /* A disconnected peer may already have discarded its session. */
    } finally {
      await client.close().catch(() => {});
      await agent.destroy();
    }
  };
  try {
    const signal = AbortSignal.any([parent, AbortSignal.timeout(8000)]);
    await client.connect(transport, { signal });
    const tools = await catalog(client, signal);
    const validator = new AjvJsonSchemaValidator();
    return {
      tools,
      close,
      async call(name: string, args: Record<string, unknown>, stop: AbortSignal) {
        const tool = tools.get(name);
        if (!tool) throw new ToolProblem('unavailable');
        if (!validator.getValidator(tool.inputSchema)(args).valid) throw new ToolProblem('invalid_arguments');
        if (tool.execution?.taskSupport === 'required') throw new ToolProblem('tool_refused');
        const result = await client.request({ method: 'tools/call', params: { name, arguments: args } }, CallToolResultSchema, {
          signal: stop,
          timeout: 8000,
        });
        if (result.isError) throw new ToolProblem('tool_refused');
        /* Validate against the chosen tool across every catalog page. The SDK's
           automatic output validator cache only describes its last list page. */
        if (tool.outputSchema && (!result.structuredContent || !validator.getValidator(tool.outputSchema)(result.structuredContent).valid))
          throw new ToolProblem('invalid_result');
        return result;
      },
    };
  } catch (e) {
    await close();
    throw e;
  }
}

export function problemOf(error: unknown): ToolProblem {
  if (error instanceof ToolProblem) return error;
  const code = (error as { code?: unknown } | null)?.code;
  if (code === 401 || code === 403) return new ToolProblem('source_denied');
  if (code === -32602) return new ToolProblem('invalid_arguments');
  if ((error instanceof Error && (error.name === 'ZodError' || error.name === 'SyntaxError')) || code === -32600) return new ToolProblem('invalid_result');
  if (code === -32603) return new ToolProblem('tool_refused');
  if (code === -32601) return new ToolProblem('unavailable');
  return new ToolProblem('source_unavailable');
}
