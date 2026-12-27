import type { Directory } from "@contract";
import { clip, MAX_PARTICIPANTS, participants, plain } from "./meeting";

const MAX_RAW = 4000;
const MAX_COMMAND_RAW = 16000;
const MAX_TEXT = 1000;
const MAX_PROMPT_ROSTER = 2400;
const KEYS = {
  invite: ["action", "ids"],
  gather: ["action", "to"],
  ask: ["action", "text"],
  direct: ["action", "to", "text"],
  decision: ["action", "text"],
} as const;

export type Command =
  | { kind: "text"; text: string }
  | { kind: "invite"; agentIds: string[] }
  | { kind: "gather"; initialIds: string[] }
  | { kind: "ask"; text: string }
  | { kind: "direct"; text: string; recipientId: string }
  /** A question for a decision: who gets it is the inbox's route, never a name in its text. */
  | { kind: "decision"; text: string };

function ids(value: unknown, known: Set<string>, self?: string): string[] | undefined {
  if (!Array.isArray(value) || !value.length || value.length > MAX_PARTICIPANTS) return;
  if (!value.every((v) => typeof v === "string" && known.has(v) && v !== self)) return;
  const out = [...new Set(value as string[])];
  return out.length === value.length ? out : undefined;
}

function say(value: unknown) {
  if (typeof value !== "string") return;
  const text = plain(value);
  return text && text.length <= MAX_TEXT ? text : undefined;
}

// A plain string is only text. Only a JSON object with an "action" key is
// treated as a command, and then every field is checked against the directory.
export function parseMeetingCommand(
  raw: string,
  directory: Directory,
  senderId?: string,
  leaderIds?: readonly string[],
): Command | undefined {
  const text = plain(raw);
  if (!text || text.length > (text[0] === "{" ? MAX_COMMAND_RAW : MAX_RAW)) return;
  let data: Record<string, unknown> | undefined;
  if (text[0] === "{") {
    try {
      data = JSON.parse(text);
    } catch {
      data = undefined;
    }
  }
  if (!data || !("action" in data)) return text.length > MAX_RAW ? undefined : { kind: "text", text };
  const type = data.action;
  if (typeof type !== "string" || !Object.hasOwn(KEYS, type)) return;
  const allowed: readonly string[] = KEYS[type as keyof typeof KEYS];
  if (Object.keys(data).some((k) => !allowed.includes(k))) return;
  const eligible = participants({ directory, leaderIds }).filter((p) => p.route);
  const known = new Set(eligible.map((p) => p.id));
  const said = say(data.text);
  switch (type) {
    case "invite": {
      const agentIds = ids(data.ids, known, senderId);
      return agentIds && { kind: "invite", agentIds };
    }
    case "gather": {
      const { to } = data;
      const pool = to === "all" ? eligible : to === "leaders" ? eligible.filter((p) => p.lead) : undefined;
      const initialIds = ids(pool ? pool.map((p) => p.id) : to, known);
      return initialIds && { kind: "gather", initialIds };
    }
    case "direct": {
      const { to } = data;
      return said && typeof to === "string" && known.has(to) && to !== senderId
        ? { kind: "direct", text: said, recipientId: to }
        : undefined;
    }
    case "ask":
    case "decision":
      return said ? { kind: type, text: said } : undefined;
  }
}

const TOOLS_INTRO =
  'Optional tool. To act, reply with ONE JSON object instead of plain text; any other string is plain text and triggers nothing. Actions: {"action":"invite","ids":[ID]} invite colleagues; {"action":"gather","to":"all"|"leaders"|[ID]} gather a meeting; {"action":"ask","text":"..."} one explicit question to the group; {"action":"direct","to":"ID","text":"..."} a clarification from one colleague by ID; {"action":"decision","text":"..."} a question that needs a decision, it goes to your confirmed supervisor or else the acting first officer. Text up to 1000 characters.';

export function meetingToolPrompt(directory: Directory, senderId?: string) {
  const labels: string[] = [];
  let size = 0;
  let omitted = 0;
  for (const p of participants({ directory })) {
    if (!p.route || p.id === senderId) continue;
    const label = JSON.stringify([p.id, clip(plain(p.name), 80)]);
    if (labels.length >= MAX_PARTICIPANTS || size + label.length + 1 > MAX_PROMPT_ROSTER) {
      omitted++;
      continue;
    }
    labels.push(label);
    size += label.length + 1;
  }
  const suffix = omitted ? ` (+${omitted})` : "";
  return [TOOLS_INTRO, labels.length ? "Colleagues · " + labels.join(" ") + suffix : ""]
    .filter(Boolean)
    .join("\n\n");
}
