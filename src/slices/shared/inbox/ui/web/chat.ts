import type { Receipt } from "@contract";
import type { HistoryEntry } from "./delivery";
import { sanitizePublicHistory } from "./hostInbox";
import { publicLine } from "./read";
import { repairLetter, receiptOfLetter, type StoredLetter } from "./receipts";

// How the saved conversation and the letters of the inbox become the lines of a chat.

/** A row of the conversation as the inbox page or the project's history lists it. */
export type ChatRow = HistoryEntry & { senderId?: string; scope?: string; letterId?: string; at?: string };
/** A chat line as the Bridge and WorkChat show it; `id` is the letter it belongs to (READ), `receipt` only from real inbox facts. */
export type ChatLine = { who: "mira" | "me"; body: string; id?: string; receipt?: Receipt; at?: number };

/** A public line of the conversation before it becomes a chat line. */
export type PublicLine = { role: "user" | "assistant"; text: string; id?: string; at?: string };

const PUBLIC_KINDS: ReadonlySet<string | undefined> = new Set([undefined, "plain", "dialogue"]);
const ACTIVE_STATES: ReadonlySet<string> = new Set(["pending", "claimed"]);
const CONVERSATION_WINDOW = 20;

const parseTime = (value: string | undefined): number | undefined => {
  if (!value) return undefined;
  const ms = Date.parse(value);
  return Number.isFinite(ms) ? ms : undefined;
};

const timed = (value: string | undefined): { at?: number } => {
  const at = parseTime(value);
  return at === undefined ? {} : { at };
};

/** The public lines of a direct chat with their letter IDs and timestamps; agents' replies cleaned as on a card (`publicLine`). */
export function publicLines(rows: readonly ChatRow[], officer: boolean, sanitizeProjectToolReply: (text: string) => string): PublicLine[] {
  return rows.flatMap((row) =>
    sanitizePublicHistory([row]).map((line) => ({
      ...line,
      text: line.role === "assistant" ? publicLine(line.text, officer, sanitizeProjectToolReply) : line.text,
      id: row.letterId,
      at: row.at,
    })),
  );
}

/** Conversation bubbles with real receipts from matched assistant replies or inbox letter records; never invented. */
export function conversationBubbles(lines: readonly PublicLine[], byId: ReadonlyMap<string, StoredLetter>): ChatLine[] {
  const repliedIds = new Set(lines.filter((l) => l.role === "assistant" && l.id && l.text.trim()).map((l) => l.id!));
  return lines.map((line) => {
    const who = line.role === "user" ? ("me" as const) : ("mira" as const);
    const meta = line.id ? byId.get(line.id) : undefined;
    const receipt = who === "me" && line.id ? (repliedIds.has(line.id) ? "read" : meta ? receiptOfLetter(meta) : undefined) : undefined;
    return { who, body: line.text, ...timed(line.at), ...(line.id ? { id: line.id } : {}), ...(receipt ? { receipt } : {}) };
  });
}

/** Saved direct-scope letters absent from `conversation` (waiting or reply-less completed). */
export function savedDirectLines(
  byId: ReadonlyMap<string, StoredLetter>,
  lines: readonly PublicLine[],
  userId: string,
  scope: string,
): Array<{ line: ChatLine; at?: number }> {
  const shownIds = new Set(lines.map((l) => l.id).filter((id): id is string => !!id));
  const firstAt = lines.length >= CONVERSATION_WINDOW ? parseTime(lines[0]?.at) : undefined;
  const kept = [...byId.values()]
    .filter((l) => {
      if (l.deliveryState === "abandoned" || repairLetter(l.requestId) || shownIds.has(l.id) || l.sender.kind !== "person" || l.sender.id !== userId || l.scope !== scope) return false;
      if (!PUBLIC_KINDS.has(l.deliveryKind) || !l.text.trim()) return false;
      if (ACTIVE_STATES.has(l.deliveryState)) return true;
      return firstAt === undefined || (parseTime(l.receivedAt) ?? Infinity) >= firstAt;
    })
    .sort((a, b) => (parseTime(a.receivedAt) ?? 0) - (parseTime(b.receivedAt) ?? 0));
  return kept.flatMap((letter) => {
    const body = sanitizePublicHistory([{ role: "user", text: letter.text }])[0]?.text ?? "";
    if (!body) return [];
    const receipt = receiptOfLetter(letter);
    return [{ line: { who: "me" as const, body, id: letter.id, ...timed(letter.receivedAt), ...(receipt ? { receipt } : {}) }, at: parseTime(letter.receivedAt) }];
  });
}

/** Combines conversation lines and saved extras, keeping each turn with its reply when timestamps are present. */
export function mergeLines(lines: readonly PublicLine[], bubbles: readonly ChatLine[], extras: readonly { line: ChatLine; at?: number }[]): ChatLine[] {
  if (!extras.length) return [...bubbles];
  if (!lines.length || !lines.every((l) => parseTime(l.at) !== undefined)) return [...bubbles, ...extras.map((e) => e.line)];
  const blocks: Array<{ at: number; items: ChatLine[] }> = [];
  for (let i = 0; i < bubbles.length; i++) {
    const at = parseTime(lines[i]?.at) ?? 0;
    const item = bubbles[i]!;
    const prev = blocks.at(-1);
    if (prev && item.who === "mira" && item.id && prev.items.some((p) => p.who === "me" && p.id === item.id)) {
      prev.items.push(item);
    } else {
      blocks.push({ at, items: [item] });
    }
  }
  const out: ChatLine[] = [];
  let bi = 0;
  let ei = 0;
  while (bi < blocks.length || ei < extras.length) {
    const nextExtra = extras[ei];
    const nextBlock = blocks[bi];
    if (!nextExtra || (nextBlock && nextBlock.at <= (nextExtra.at ?? Infinity))) {
      out.push(...nextBlock!.items);
      bi++;
    } else {
      out.push(nextExtra.line);
      ei++;
    }
  }
  return out;
}
