import { ApiError, api } from "#api";
import { currentLanguage } from "#locale";
import { inboxCopy } from "./locale";
import { send, talk, type Letter } from "./box";
import type { GroupMessage, GroupMessages, Sent } from "@contract";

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

const GROUPS = "/api/shared/inbox/groups";

type Row = Record<string, unknown>;
const record = (v: unknown): v is Row => !!v && typeof v === "object" && !Array.isArray(v);
const text = (v: unknown): v is string => typeof v === "string";
const rows = (v: unknown): Row[] => (Array.isArray(v) ? v.filter(record) : []);

/** A refusal by the server's machine code, which the chat has words for. */
async function coded<T>(asked: Promise<T>): Promise<T> {
  try {
    return await asked;
  } catch (error) {
    if (error instanceof ApiError) throw new GroupError(error.code ?? `http_${error.status}`, error.status);
    throw error;
  }
}

async function call(path: string, init?: RequestInit): Promise<Row> {
  const value: unknown = await coded(api<unknown>(path, init));
  if (!record(value)) throw new GroupError("bad_response", 200);
  return value;
}

/** Create from a selection of agents and/or whole departments, without creating a department. */
export async function createGroup(draft: GroupDraft): Promise<Group & { id: string }> {
  const group = await call(GROUPS, { method: "POST", body: JSON.stringify(draft) });
  if (!text(group.id) || !text(group.name) || !Array.isArray(group.members)) throw new GroupError("bad_response", 200);
  return { id: group.id, name: group.name, members: group.members.filter(text) };
}

/** Only the groups the project shows this viewer, keyed by group ID. */
export async function listGroups(): Promise<Record<string, Group>> {
  const answer = await call(GROUPS);
  const out: Record<string, Group> = {};
  for (const g of rows(answer.groups)) {
    if (!text(g.id) || !text(g.name)) continue;
    // The lounge is the server's own group: the page names it in its language.
    const name = g.id === CREW_GROUP_ID ? inboxCopy[currentLanguage()].from.lounge : g.name;
    out[g.id] = { name, members: Array.isArray(g.members) ? g.members.filter(text) : [] };
  }
  return out;
}

/** Said to the group and to nobody in it by name. */
const toAll = (letter: Letter) => letter.to.length === 1 && { toAll: true };

/** One letter of a group in the chat's shape. The person's own are those the server marks as from them. */
function line(letter: Letter, me: string | undefined): GroupMessage {
  const via = letter.via && letter.via !== "app" ? { via: letter.via } : {};
  const said = { body: letter.text, at: letter.at, id: letter.id, ...via };
  if (letter.from.kind === "agent") return { who: "agent", agentId: letter.from.id, ...said };
  if (letter.from.id === me) return { who: "me", ...said, ...toAll(letter) };
  return { who: "person", personId: letter.from.id, name: letter.from.name, ...said };
}

/** The latest lines of a group, oldest first. */
export async function loadGroup(id: string, me?: string): Promise<GroupMessages> {
  return (await coded(talk("group:" + id))).letters.filter((l) => l.text).map((l) => line(l, me));
}

/** Posts the message and gives back what the server saved of it. */
export async function sendGroup(id: string, body: string, _history: GroupMessages, clientId: string): Promise<Sent> {
  const letter = await coded(send(["group:" + id], body, clientId));
  return { id: letter.id, at: letter.at, ...toAll(letter) };
}
