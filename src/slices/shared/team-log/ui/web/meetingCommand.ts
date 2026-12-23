import type { Directory } from "@contract";
import type { Language } from "#locale";
import { clip, MAX_PARTICIPANTS, participants, plain, sensitive, type MeetingAction } from "./meeting";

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

// Each variant maps onto an existing prop: MeetingAction, initialIds,
// initialMessage or DirectedReply. Granting rights and decisions live elsewhere.
export type Command =
  | { kind: "text"; text: string }
  | { kind: "invite"; action: Omit<MeetingAction, "id"> }
  | { kind: "gather"; props: { initialIds: readonly string[] } }
  | { kind: "ask"; props: { initialMessage: string } }
  | { kind: "direct"; reply: { text: string; recipientId: string } }
  /** A question for a decision: who gets it is the inbox's route, never a name in its text. */
  | { kind: "decision"; text: string };
export type Rejection = "empty" | "too_long" | "capacity" | "unknown_action" | "invalid";
export type Parsed = { ok: true; command: Command } | { ok: false; reason: Rejection };

const ok = (command: Command): Parsed => ({ ok: true, command });
const no = (reason: Rejection): Parsed => ({ ok: false, reason });

function ids(value: unknown, known: Set<string>, self?: string): string[] | "capacity" | undefined {
  if (!Array.isArray(value) || !value.length) return;
  if (!value.every((v) => typeof v === "string" && known.has(v) && v !== self)) return;
  const out = [...new Set(value as string[])];
  if (out.length !== value.length) return;
  if (out.length > MAX_PARTICIPANTS) return "capacity";
  return out;
}

function say(value: unknown) {
  if (typeof value !== "string") return;
  const text = plain(value);
  return text && text.length <= MAX_TEXT && !sensitive(text) ? text : undefined;
}

// A plain string is only text. Only a JSON object with an "action" key is
// treated as a command, and then every field is checked against the directory.
export function parseMeetingCommand(
  raw: string,
  directory: Directory,
  senderId?: string,
  leaderIds?: readonly string[],
): Parsed {
  if (typeof raw !== "string") return no("invalid");
  const text = plain(raw);
  if (!text) return no("empty");
  if (text.length > (text[0] === "{" ? MAX_COMMAND_RAW : MAX_RAW)) return no("too_long");
  let data: unknown;
  if (text[0] === "{") {
    try {
      data = JSON.parse(text);
    } catch {
      data = undefined;
    }
  }
  if (!data || typeof data !== "object" || Array.isArray(data) || !("action" in data))
    return text.length > MAX_RAW ? no("too_long") : ok({ kind: "text", text });
  const o = data as Record<string, unknown>;
  const type = o.action;
  if (typeof type !== "string" || !Object.hasOwn(KEYS, type)) return no("unknown_action");
  const allowed: readonly string[] = KEYS[type as keyof typeof KEYS];
  if (Object.keys(o).some((k) => !allowed.includes(k))) return no("invalid");
  const eligible = participants({ directory, leaderIds }).filter((p) => p.route);
  const known = new Set(eligible.map((p) => p.id));
  switch (type) {
    case "invite": {
      const agentIds = ids(o.ids, known, senderId);
      if (agentIds === "capacity") return no("capacity");
      return agentIds ? ok({ kind: "invite", action: { type: "invite", agentIds } }) : no("invalid");
    }
    case "gather": {
      const pool =
        o.to === "all" ? eligible : o.to === "leaders" ? eligible.filter((p) => p.lead) : undefined;
      if (pool) {
        if (!pool.length) return no("invalid");
        if (pool.length > MAX_PARTICIPANTS) return no("capacity");
        return ok({ kind: "gather", props: { initialIds: pool.map((p) => p.id) } });
      }
      const initialIds = ids(o.to, known);
      if (initialIds === "capacity") return no("capacity");
      return initialIds?.length ? ok({ kind: "gather", props: { initialIds } }) : no("invalid");
    }
    case "ask": {
      const initialMessage = say(o.text);
      return initialMessage ? ok({ kind: "ask", props: { initialMessage } }) : no("invalid");
    }
    case "direct": {
      const t = say(o.text);
      const to = typeof o.to === "string" && known.has(o.to) && o.to !== senderId ? o.to : undefined;
      return t && to ? ok({ kind: "direct", reply: { text: t, recipientId: to } }) : no("invalid");
    }
    case "decision": {
      const t = say(o.text);
      return t ? ok({ kind: "decision", text: t }) : no("invalid");
    }
  }
  return no("unknown_action");
}

const TOOLS: Record<Language, { intro: string; roster: string }> = {
  en: {
    intro:
      'Optional tool. Only if useful, reply with ONE JSON object instead of plain text; any other string is plain text and triggers nothing. Actions: {"action":"invite","ids":[ID]} invite colleagues; {"action":"gather","to":"all"|"leaders"|[ID]} gather a meeting; {"action":"ask","text":"..."} one explicit question to the group; {"action":"direct","to":"ID","text":"..."} a clarification from one colleague by ID; {"action":"decision","text":"..."} a question that needs a decision, it goes to your confirmed supervisor or else the acting first officer. Text up to 1000 characters, no secrets. Nothing is chained: you do not take the decision for them.',
    roster: "Colleagues",
  },
  ru: {
    intro:
      'Необязательный инструмент. Только если это полезно, ответь ОДНИМ JSON-объектом вместо текста; любая другая строка остаётся текстом и ничего не запускает. Действия: {"action":"invite","ids":[ID]} пригласить коллег; {"action":"gather","to":"all"|"leaders"|[ID]} собрать совещание; {"action":"ask","text":"..."} один явный вопрос группе; {"action":"direct","to":"ID","text":"..."} уточнение у коллеги по ID; {"action":"decision","text":"..."} вопрос, которому нужно решение: он уйдёт подтверждённому руководителю, иначе действующему старпому. Текст до 1000 символов, без секретов. Цепочек нет: решение за них не принимай.',
    roster: "Коллеги",
  },
  "pt-BR": {
    intro:
      'Ferramenta opcional. Só se for útil, responda com UM objeto JSON em vez de texto; qualquer outra string é só texto e não aciona nada. Ações: {"action":"invite","ids":[ID]} convidar colegas; {"action":"gather","to":"all"|"leaders"|[ID]} reunir; {"action":"ask","text":"..."} uma pergunta explícita ao grupo; {"action":"direct","to":"ID","text":"..."} um esclarecimento com um colega por ID; {"action":"decision","text":"..."} uma pergunta que precisa de decisão: vai ao seu supervisor confirmado, senão ao imediato em exercício. Texto até 1000 caracteres, sem segredos. Sem encadeamento: não decida por eles.',
    roster: "Colegas",
  },
};

export function meetingToolPrompt(directory: Directory, language: Language = "en", senderId?: string) {
  const t = TOOLS[language] ?? TOOLS.en;
  const labels: string[] = [];
  let size = 0;
  let omitted = 0;
  for (const p of participants({ directory })) {
    if (!p.route || p.id === senderId || sensitive(p.id) || sensitive(p.name)) continue;
    const label = JSON.stringify([p.id, clip(plain(p.name), 80)]);
    if (labels.length >= MAX_PARTICIPANTS || size + label.length + 1 > MAX_PROMPT_ROSTER) {
      omitted++;
      continue;
    }
    labels.push(label);
    size += label.length + 1;
  }
  const suffix = omitted ? ` (+${omitted})` : "";
  return [t.intro, labels.length ? t.roster + " · " + labels.join(" ") + suffix : ""]
    .filter(Boolean)
    .join("\n\n");
}
