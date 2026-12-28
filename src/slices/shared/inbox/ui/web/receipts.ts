import type { Receipt } from "@contract";
import { told } from "#api";

/** A letter of the recipient's queue as the inbox page lists it: only what the chat and the officer's queue rule read. */
export type QueueLetter = {
  id: string;
  requestId: string;
  sender: { kind: string; id: string };
  scope: string;
  text: string;
  receivedAt: string;
  deliveryState: string;
  deliveryKind?: string;
};

export type StoredLetter = QueueLetter & {
  agentReceipt?: boolean;
  responseText?: string | null;
  errorCode?: string;
  errorSaid?: string;
};

export type InboxForSend = {
  page(
    recipientId: string,
    options?: { limit?: number; scope?: string; queue?: boolean },
  ): Promise<{
    pendingCount?: number;
    letters?: readonly StoredLetter[];
  }>;
};

/** Marks an error as saved: the letter is in the inbox or held locally, so the chat keeps the line without a mark. */
export function savedError(error: unknown): Error & { saved: true } {
  const err = error instanceof Error ? error : new Error("");
  return Object.assign(err, { saved: true as const });
}

export const wasSavedError = (error: unknown): boolean =>
  (error as { saved?: unknown } | null | undefined)?.saved === true;

const isQueuedError = (error: unknown): boolean =>
  (error as { queued?: unknown } | null | undefined)?.queued === true;

/** What a chat, a group and a waiting sender are told of a letter given up unanswered. */
export const takenOff = (): string => told("The letter was taken off processing without a retry.");

/** The words of an abandoned letter: of one whose turn ended nobody knows how, other ones. */
export const closedWords = (letter: { errorCode?: string | null; errorSaid?: string }): string => {
  const words = letter.errorCode === "outcome_unknown" ? told("Nobody can tell how the turn on this letter ended. It is not sent again by itself.") : takenOff();
  return letter.errorSaid ? `${words} ${letter.errorSaid}` : words;
};

/** What the server's own letter record proves: two marks only for a confirmed reply, one for actual delivery, a clock while the letter waits. */
export function receiptOfLetter(
  letter: Pick<StoredLetter, "deliveryState" | "agentReceipt" | "responseText">,
): Receipt | undefined {
  if (letter.deliveryState === "pending") return "deferred";
  if (letter.deliveryState !== "completed" || letter.agentReceipt === false) return undefined;
  return typeof letter.responseText === "string" && letter.responseText.trim() ? "read" : "delivered";
}

async function findLetterByRequest(
  inbox: InboxForSend,
  recipientId: string,
  requestId: string,
  scope: string,
): Promise<StoredLetter | undefined> {
  const page = await inbox.page(recipientId, { limit: 20, scope }).catch(() => undefined);
  const hit = page?.letters?.find((l) => l.requestId === requestId);
  if (hit) return hit;
  if ((page?.pendingCount ?? 0) > 0) {
    const queued = await inbox.page(recipientId, { queue: true, limit: 20 }).catch(() => undefined);
    return queued?.letters?.find((l) => l.requestId === requestId);
  }
  return undefined;
}

/**
 * A new chat send does not cancel, repeat or approve an earlier action in the inbox. `run` is given what it calls once
 * the inbox has the letter; `onSaved` hears of it once, then or from the answer or the letter's own record.
 */
export async function deliverLetter({
  recipientId,
  requestId,
  scope,
  inbox,
  run,
  told,
  onSaved,
}: {
  recipientId: string;
  requestId: string;
  scope: string;
  inbox?: InboxForSend | null;
  run: (taken: () => void) => Promise<string>;
  told?: (receipt: Receipt) => void;
  onSaved?: () => void;
}): Promise<string> {
  let kept = false;
  const saved = () => {
    if (!kept) onSaved?.();
    kept = true;
  };
  try {
    const answer = await run(saved);
    saved();
    told?.(answer.trim() ? "read" : "delivered");
    return answer;
  } catch (error) {
    if (isQueuedError(error)) {
      saved();
      throw savedError(error);
    }
    const stored = inbox && await findLetterByRequest(inbox, recipientId, requestId, scope);
    if (!stored && !kept) throw error;
    saved();
    const receipt = stored && receiptOfLetter(stored);
    if (receipt) told?.(receipt);
    throw savedError(error);
  }
}

/** The server's own letter telling the officer why no plan card opened: its words are shown to nobody. */
export const repairLetter = (requestId?: string): boolean => !!requestId?.startsWith("refused-");
