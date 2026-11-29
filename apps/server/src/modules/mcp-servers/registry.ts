import { and, arrayContains, eq } from 'drizzle-orm';
import type { CallToolResult, Tool } from '@modelcontextprotocol/sdk/types.js';
import type { Ctx } from '../../app.js';
import { openGrant } from './grant.js';
import { companyMcpServers as servers } from '../../db/schema.js';
import type { ToolJob } from '../tools/job.js';
import type { Entry, SourceIssue } from '../tools/discovery.js';
import { openRemote, problemOf, ToolProblem, whileActive } from './connection.js';

type Row = typeof servers.$inferSelect;
type Page = { entries: Entry[]; issues: SourceIssue[] };
type Remote = Awaited<ReturnType<typeof openRemote>>;
type Cache = { until: number; page: Promise<Page> };
const caches = new WeakMap<Ctx, Map<string, Cache>>();
export const externalName = (name: unknown): name is string => typeof name === 'string' && name.startsWith('plugin.');
const qualified = (row: Row, tool: string) => `plugin.${row.name}.${tool}`;
const allowed = (row: Row, tool: string) => Object.hasOwn(row.operations, tool);
const open = (ctx: Ctx, row: Row, signal: AbortSignal) => openRemote(row.url, openGrant(row, ctx.config.secret), ctx.config.mcpInternalOrigins, signal);

function entry(row: Row, tool: Tool): Entry {
  return {
    name: qualified(row, tool.name),
    description: tool.description,
    inputSchema: tool.inputSchema,
    ...(tool.outputSchema ? { outputSchema: tool.outputSchema } : {}),
    source: row.name,
    program: row.operations[tool.name]!,
  };
}

async function load(ctx: Ctx, row: Row): Promise<Page> {
  try {
    const remote = await open(ctx, row, AbortSignal.timeout(8500));
    try {
      return { entries: [...remote.tools.values()].filter((t) => allowed(row, t.name)).map((t) => entry(row, t)), issues: [] };
    } finally {
      await remote.close();
    }
  } catch (e) {
    return { entries: [], issues: [{ source: row.name, reason: problemOf(e).reason }] };
  }
}

function cacheOf(ctx: Ctx) {
  let cache = caches.get(ctx);
  if (!cache) {
    cache = new Map();
    caches.set(ctx, cache);
  }
  return cache;
}

function indexed(ctx: Ctx, row: Row): Promise<Page> {
  try {
    openGrant(row, ctx.config.secret);
  } catch {
    return Promise.resolve({ entries: [], issues: [{ source: row.name, reason: 'source_denied' }] });
  }
  const cache = cacheOf(ctx),
    previous = cache.get(row.revision);
  if (previous && previous.until > Date.now()) return previous.page;
  const item = { until: Date.now() + 60_000, page: load(ctx, row) };
  cache.set(row.revision, item);
  if (cache.size > 256) cache.delete(cache.keys().next().value!);
  void item.page.then((page) => {
    if (page.issues.length) item.until = Date.now() + 3000;
  });
  return item.page;
}

/* A program can reuse a live connection, but the agent, company, grant and
   configuration revision are checked again before each remote operation. */
export class RemoteTools {
  private closed = false;
  private readonly live = new Map<string, Remote>();
  constructor(
    private ctx: Ctx,
    private actor: () => Promise<ToolJob>,
  ) {}

  private async visible(source?: string) {
    const job = await this.actor();
    return this.ctx.db
      .select()
      .from(servers)
      .where(and(eq(servers.companyId, job.companyId), arrayContains(servers.agentIds, [job.agentId]), source ? eq(servers.name, source) : undefined));
  }

  async catalog(signal: AbortSignal, names?: string[], source?: string): Promise<Page> {
    if (names && !names.some(externalName)) return { entries: [], issues: [] };
    const wanted = names && new Set(names.filter(externalName).map((n) => n.split('.')[1]));
    const rows = (await this.visible(source)).filter((row) => !wanted || wanted.has(row.name));
    const all: Page = { entries: [], issues: [] };
    const deadline = AbortSignal.any([signal, AbortSignal.timeout(5000)]);
    for (let i = 0; i < rows.length; i += 4) {
      if (deadline.aborted) {
        all.issues.push(...rows.slice(i).map((row) => ({ source: row.name, reason: 'source_unavailable' })));
        break;
      }
      for (const page of await Promise.all(
        rows
          .slice(i, i + 4)
          .map((row) =>
            whileActive(() => indexed(this.ctx, row), deadline).catch(() => ({ entries: [], issues: [{ source: row.name, reason: 'source_unavailable' }] })),
          ),
      )) {
        all.entries.push(...page.entries);
        all.issues.push(...page.issues);
      }
    }
    if (!rows.length) return all;
    /* A slow source may finish discovery after a grant was revoked or replaced. */
    const current = new Set((await this.visible(source)).map((row) => row.revision));
    const granted = new Set(rows.filter((row) => current.has(row.revision)).map((row) => row.name));
    return { entries: all.entries.filter((tool) => granted.has(tool.source)), issues: all.issues.filter((issue) => granted.has(issue.source)) };
  }

  async call(name: string, args: Record<string, unknown>, changes: boolean, signal: AbortSignal): Promise<CallToolResult> {
    const [, source, ...rest] = name.split('.'),
      raw = rest.join('.');
    const [row] = await this.visible(source);
    if (!row || !allowed(row, raw)) throw new ToolProblem('unavailable');
    openGrant(row, this.ctx.config.secret);
    if (row.operations[raw] === 'change' && (!changes || this.ctx.mode.current() !== 'lead')) throw new ToolProblem('changes_required');
    try {
      let remote = this.live.get(row.revision);
      if (!remote) {
        remote = await open(this.ctx, row, signal);
        if (this.closed || signal.aborted) {
          await remote.close();
          throw new ToolProblem('source_unavailable');
        }
        this.live.set(row.revision, remote);
        /* Connecting can take seconds. A grant may have changed meanwhile. */
        if (!(await this.visible(source)).some((current) => current.revision === row.revision)) throw new ToolProblem('unavailable');
      }
      signal.throwIfAborted();
      return await remote.call(raw, args, signal);
    } catch (error) {
      cacheOf(this.ctx).delete(row.revision);
      throw problemOf(error);
    }
  }

  async close() {
    this.closed = true;
    await Promise.all([...this.live.values()].map((c) => c.close()));
    this.live.clear();
  }
}
