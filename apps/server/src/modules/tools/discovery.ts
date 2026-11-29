import type { Tool } from '@modelcontextprotocol/sdk/types.js';
import { z } from 'zod';
import { runToolProgram } from './program.js';

export const toolName = z.string().min(1).max(128);
export type Mode = 'read' | 'change' | false;
export type Entry = Tool & { source: string; program: Mode; department?: string };
export type SourceIssue = { source: string; reason: string };
export const searchInput = {
  source: z.string().max(32).optional(),
  query: z.string().trim().max(200).optional(),
  name: toolName.optional(),
  names: z.array(toolName).min(1).max(16).optional(),
  offset: z.number().int().nonnegative().default(0),
  result: z.enum(['schemas', 'value']).optional(),
  code: z.string().min(1).max(8192).optional(),
};
export type Search = z.infer<z.ZodObject<typeof searchInput>>;
const reply = (value: unknown, error = false) => ({ content: [{ type: 'text' as const, text: JSON.stringify(value) }], ...(error ? { isError: true } : {}) });

function rank(tool: Entry, query: string, words: string[]) {
  const name = tool.name.toLowerCase();
  if (name === query || name.split('.').at(-1) === query) return 0;
  if (words.every((word) => name.includes(word))) return 1;
  const fields = [...Object.keys(tool.inputSchema.properties ?? {}), ...Object.keys(tool.outputSchema?.properties ?? {})];
  const detail = [name, tool.source, tool.description ?? '', ...fields].join(' ').toLowerCase();
  return words.every((word) => detail.includes(word)) ? 2 : 3;
}

function selected(catalog: Entry[], names: string[], issues: SourceIssue[]) {
  const byName = new Map(catalog.map((t) => [t.name, t]));
  const matches: Entry[] = [],
    unavailable: string[] = [];
  for (const name of new Set(names)) {
    const tool = byName.get(name);
    if (tool) matches.push(tool);
    else unavailable.push(name);
  }
  const result = {
    matches,
    unavailable,
    issues,
    ...(unavailable.length ? { suggestion: issues.length ? 'check_source' : 'search_for_an_alternative' } : {}),
  };
  return JSON.stringify(result).length <= 65_536
    ? reply(result)
    : reply({ reason: 'selection_too_large', next: 'Request fewer full schemas at once.' }, true);
}

export async function discover(catalog: Entry[], issues: SourceIssue[], input: Search, signal: AbortSignal) {
  if (input.result && !input.code) return reply({ reason: 'invalid_search', next: 'Use result with code.' }, true);
  if ([input.name, input.query, input.code, input.names].filter((v) => v !== undefined).length > 1)
    return reply({ reason: 'ambiguous_search', next: 'Choose name, names, query or code.' }, true);
  if (input.name) {
    const tool = catalog.find((t) => t.name === input.name);
    if (tool && JSON.stringify(tool).length > 65_536)
      return reply({ reason: 'selection_too_large', next: 'Use code with result=value to return the needed schema fields.' }, true);
    return tool ? reply(tool) : reply({ reason: 'unavailable', unavailable: [input.name], issues }, true);
  }
  if (input.names) return selected(catalog, input.names, issues);
  if (input.code) {
    try {
      const json = await runToolProgram(input.code, null, signal, catalog);
      const value = JSON.parse(json);
      if (input.result === 'value') return reply({ value, issues });
      const names = z.array(toolName).max(16).safeParse(value);
      return names.success
        ? selected(catalog, names.data, issues)
        : reply({ reason: 'invalid_selection', next: 'Return an array of at most 16 tool names.' }, true);
    } catch {
      return reply({ reason: 'search_program_failed', next: 'Use catalog only, return tool names, or use query or names.' }, true);
    }
  }
  const query = (input.query ?? '').toLowerCase(),
    words = query.split(/\s+/).filter(Boolean);
  const ranked = catalog
    .map((tool) => ({ tool, score: rank(tool, query, words) }))
    .filter((r) => r.score < 3)
    .sort((a, b) => a.score - b.score || a.tool.name.localeCompare(b.tool.name));
  const matches = ranked
    .slice(input.offset, input.offset + 12)
    .map(({ tool: t }) => ({ name: t.name, source: t.source, description: t.description?.split(/(?<=\.)\s/)[0]?.slice(0, 180), program: t.program }));
  const next = input.offset + matches.length;
  return reply({
    matches,
    next: next < ranked.length ? next : null,
    issues,
    ...(!ranked.length ? { suggestion: issues.length ? 'check_source' : 'try_broader_query' } : {}),
  });
}
