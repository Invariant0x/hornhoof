import type { Directory } from "@contract";
import { conversationOf, mayRestoreThread, mayShowConversation, queueOf, withHeld, withoutOpeningLabel, type QueueState } from "../../slices/shared/first-officer/ui/web";
import { conversationBubbles, directScope, mergeLines, publicLines, savedDirectLines, type ChatLine, type ChatRow, type HistoryEntry, type StoredLetter } from "../../slices/shared/inbox/ui/web";

export type { ChatLine };

/** What the host knows when it loads a chat: read again after every wait, since it may have moved on. */
export type ChatNow = {
  readHistory?: (recipient: string) => Promise<readonly ChatRow[]>;
  inbox?: {
    page(
      recipientId: string,
      options?: { limit?: number; scope?: string; queue?: boolean },
    ): Promise<{
      conversation: readonly ChatRow[];
      pendingCount?: number;
      letters?: readonly StoredLetter[];
    }>;
  } | null;
  canLink: boolean;
  confirmed: boolean;
  owner: boolean;
  directory: Directory;
  officerId?: string;
  server?: { session: { user: { id: string } | null } };
  mission: { thread: Parameters<typeof mayShowConversation>[1]; serial: number; restore(lines: HistoryEntry[], serial: number): void };
  sanitizeProjectToolReply(text: string): string;
  /**
   * The officer's own first turn: asked of the selected model when its chat is empty and nothing stands in the way,
   * answered with the line the inbox saved, or "" when it did not speak. Nothing is shown in its place.
   */
  open?: () => Promise<string>;
  /** Told, after every read of the officer's chat, what captain letters wait to be handed over. */
  queue?: (state: QueueState) => void;
  /** What the captain wrote while no model was ready: shown as their own line until it is delivered. */
  held?: string;
  /** The officer was excluded or dismissed (officerSeat "gone"): no chat, no greeting, never brought back. */
  officerGone?: boolean;
};

function visibleLines(history: readonly ChatRow[], user: string, scope: string, officer: boolean, now: ChatNow) {
  const said = publicLines(conversationOf(history, user, scope), officer, now.sanitizeProjectToolReply);
  return officer ? withoutOpeningLabel(said) : said;
}

const mayShow = (now: ChatNow, id: string) => mayShowConversation(id === now.officerId, now.mission.thread, now.confirmed);

function stillCurrent(first: ChatNow, now: ChatNow, id: string, userId: string, serial: number): boolean {
  return now.inbox === first.inbox && now.readHistory === first.readHistory && now.canLink === first.canLink
    && now.server?.session.user?.id === userId && now.mission.serial === serial && mayShow(now, id)
    && !(id === now.officerId && now.officerGone)
    && now.directory.members.some((m) => m.id === id && m.kind === "agent" && !m.excluded);
}

/**
 * A crew member's saved direct chat, for both Bridge and Communications centre (including when the agent is offline).
 * Shows real inbox receipts on user messages and keeps waiting letters visible with a clock until a reply is confirmed.
 * A reading the host moved on from is made again: an empty answer would be kept as the chat's history.
 */
export async function loadChatOf(id: string, current: () => ChatNow): Promise<ChatLine[]> {
  const first = current();
  const officer = id === first.officerId;
  if ((officer && first.officerGone) || !mayShow(first, id)) return [];
  const quiet = () => (officer ? withHeld([], current().held) : []);
  const user = first.server?.session.user;
  const member = first.directory.members.find((m) => m.id === id && m.kind === "agent" && !m.excluded);
  if (!user || !member) return quiet();
  const serial = first.mission.serial;
  const scope = directScope(user.id);
  if (!first.canLink || !first.inbox) {
    if (!first.readHistory) return quiet();
    const history = await first.readHistory(id);
    const now = current();
    if (!stillCurrent(first, now, id, user.id, serial)) return loadChatOf(id, current);
    const lines = visibleLines(history, user.id, scope, officer, now);
    return conversationBubbles(lines, new Map());
  }
  const page = await first.inbox.page(id, { limit: 50, scope });
  const waits = (page.pendingCount ?? 0) > 0;
  const listed = waits ? await first.inbox.page(id, { queue: true, limit: 20 }) : undefined;
  const queue: QueueState = officer && waits && listed ? queueOf(listed, user.id, scope) : { waiting: [], due: [] };
  const now = current();
  if (!stillCurrent(first, now, id, user.id, serial)) return loadChatOf(id, current);
  if (officer) now.queue?.(queue);
  const byId = new Map<string, StoredLetter>();
  for (const letter of [...(page.letters ?? []), ...(listed?.letters ?? [])]) byId.set(letter.id, letter);
  const lines = visibleLines(page.conversation, user.id, scope, officer, now);
  const extras = savedDirectLines(byId, lines, user.id, scope);
  const merged = mergeLines(lines, conversationBubbles(lines, byId), extras);
  if (!officer) return merged;
  if (mayRestoreThread(true, !!now.mission.thread, now.owner, lines.length)) now.mission.restore(lines.map(({ role, text }) => ({ role, text })), serial);
  if (!lines.length && !extras.length && now.open) {
    // The officer speaks in their own time: the chat is read at once and again when the line is there.
    void now.open().catch(() => "");
    return quiet();
  }
  return withHeld(merged, now.held);
}
