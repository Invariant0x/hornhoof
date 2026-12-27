/** Joins prompt parts with a blank line between them; empty parts are left out. */
export function joinPrompts(...parts: readonly string[]): string {
  return parts.filter(Boolean).join("\n\n");
}

/** The history sent with a chat turn: the log's non-blank lines, mine as the user's, the others' as the assistant's. */
export function historyFromLog(
  log: readonly { who: string; body?: string }[],
): { role: "user" | "assistant"; text: string }[] {
  return log
    .filter((l) => Boolean(l.body?.trim()))
    .map((l) => ({ role: l.who === "me" ? ("user" as const) : ("assistant" as const), text: l.body! }));
}

/** The scope of a captain's direct chats in the mailbox; a signed-out captain is just "captain". */
export const directScope = (userId: string | undefined) => `direct:${userId ?? "captain"}`;
