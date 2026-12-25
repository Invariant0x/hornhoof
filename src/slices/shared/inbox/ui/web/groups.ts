import { ApiError, api } from "#api";
import { currentLanguage } from "#locale";
import { inboxCopy } from "./locale";
import type { GroupMessage, GroupMessages } from "@contract";

/**
 * The client of the crew lounge, custom groups and department groups for the host (`handoff20/agents/groups-contract.md` §2). Lines come in the
 * shape of `GroupMessage` of `@contract`, the type the chat draws, built here field by field.
 */
export type { GroupMessage, GroupMessages };
/** The outside services a group line can come from. */
export type Via = NonNullable<GroupMessage["via"]>;
export const CREW_GROUP_ID = "crew";
export type Group = { name: string; members: readonly string[] };
export type GroupDraft = { name: string; members?: readonly string[]; departmentIds?: readonly string[] };
export type GroupOptions = {
  endpoint?: string;
  /** `loadGroup` reads only the lines that came after this one. */
  after?: string;
};

/** A refusal of the server: `message` and `code` are its machine code (`not_member`, `paused`, …). */
export class GroupError extends Error {
  constructor(
    readonly code: string,
    readonly status: number,
  ) {
    super(code);
    this.name = "GroupError";
  }
}

const DEFAULT_ENDPOINT = "/api/shared/inbox";

type Row = Record<string, unknown>;
const record = (v: unknown): v is Row => !!v && typeof v === "object" && !Array.isArray(v);
const text = (v: unknown): v is string => typeof v === "string";
const rows = (v: unknown): Row[] => (Array.isArray(v) ? v.filter(record) : []);
const via = (v: unknown): v is Via => v === "telegram" || v === "slack";

async function call(path: string, init?: RequestInit): Promise<Row> {
  try {
    const value: unknown = await api<unknown>(path, init);
    if (!record(value)) throw new GroupError("bad_response", 200);
    return value;
  } catch (error) {
    if (error instanceof ApiError) throw new GroupError(error.code ?? `http_${error.status}`, error.status);
    throw error;
  }
}

function base(options: GroupOptions, id?: string): string {
  const root = (options.endpoint ?? DEFAULT_ENDPOINT).replace(/\/+$/, "");
  return id === undefined ? `${root}/groups` : `${root}/groups/${encodeURIComponent(id)}/messages`;
}

function author(row: Row, body: string): GroupMessage | undefined {
  if (row.who === "me") return { who: "me", body };
  if (row.who === "agent" && text(row.agentId)) return { who: "agent", agentId: row.agentId, body };
  // A person's line carries the server's personId; without one it is left out, no id is made up.
  if (row.who === "person" && text(row.personId) && text(row.name))
    return { who: "person", personId: row.personId, name: row.name, body };
  return undefined;
}

/** One line of the server in the chat's shape; a line of an unknown kind is left out. */
function message(row: Row): GroupMessage | undefined {
  const line = text(row.body) && row.body.trim() ? author(row, row.body) : undefined;
  if (!line) return undefined;
  const at = typeof row.at === "number" ? { at: row.at } : {};
  return { ...line, ...at, ...(text(row.id) ? { id: row.id } : {}), ...(via(row.via) ? { via: row.via } : {}) };
}

function messages(rowsOf: Row[]): GroupMessages {
  return rowsOf.flatMap((row) => message(row) ?? []);
}

/** Create from a selection of agents and/or whole departments, without creating a department. */
export async function createGroup(draft: GroupDraft, options: GroupOptions = {}): Promise<Group & { id: string }> {
  const group = await call(base(options), { method: "POST", body: JSON.stringify(draft) });
  if (!text(group.id) || !text(group.name) || !Array.isArray(group.members)) throw new GroupError("bad_response", 200);
  return { id: group.id, name: group.name, members: group.members.filter(text) };
}

/** Only the groups the project shows this viewer, keyed by group ID. */
export async function listGroups(options: GroupOptions = {}): Promise<Record<string, Group>> {
  const answer = await call(base(options));
  const out: Record<string, Group> = {};
  for (const g of rows(answer.groups)) {
    if (!text(g.id) || !text(g.name)) continue;
    // The lounge is the server's own group: the page names it in its language.
    const name = g.id === CREW_GROUP_ID ? inboxCopy[currentLanguage()].from.lounge : g.name;
    out[g.id] = { name, members: Array.isArray(g.members) ? g.members.filter(text) : [] };
  }
  return out;
}

/** The latest lines of a group, oldest first, or those after `after`. A line that left the history gives the latest. */
export async function loadGroup(id: string, options: GroupOptions = {}): Promise<GroupMessages & { writing?: string[] }> {
  const path = base(options, id);
  const read = async (query: string) => {
    const answer = await call(path + query);
    const writing = Array.isArray(answer.writing) ? answer.writing.filter(text) : [];
    return Object.assign(messages(rows(answer.messages)), writing.length ? { writing } : {});
  };
  if (!options.after) return read("");
  try {
    return await read(`?after=${encodeURIComponent(options.after)}`);
  } catch (error) {
    if (error instanceof GroupError && error.code === "cursor_gone") return read("");
    throw error;
  }
}

/**
 * Posts the message and gives it back as the server saved it. The answers are lines of the group like any other:
 * the open chat reads them as they come. `history` is the server's to keep, so it is not sent.
 */
export async function sendGroup(
  id: string,
  body: string,
  _history: GroupMessages,
  clientId: string,
  options: GroupOptions = {},
): Promise<GroupMessages> {
  const posted = await call(base(options, id), { method: "POST", body: JSON.stringify({ text: body, clientId }) });
  return messages(rows([posted.message]));
}
