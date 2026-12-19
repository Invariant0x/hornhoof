/** The officer's prompt: its own role text and the instructions of its skills, blank parts left out. */
export function officerInstructions(rolePrompt: string, skillBlocks: string): string {
  return [rolePrompt, skillBlocks].filter(Boolean).join("\n\n");
}

type Thread = {
  kind: string;
  parent?: unknown;
  selected?: unknown;
  plan?: unknown;
  draft?: unknown;
  history?: readonly unknown[];
};

/** Whether the officer may open the first conversation: an untouched main thread, the owner, linked, running, not yet confirmed. */
export function mayOpenOfficer(
  thread: Thread | undefined,
  state: { prompt: string; owner: boolean; canLink: boolean; paused: boolean; confirmed: boolean; typed: number },
): boolean {
  return !(
    !state.prompt ||
    !thread ||
    thread.kind !== "main" ||
    thread.parent ||
    thread.selected ||
    thread.plan ||
    thread.draft ||
    thread.history?.length ||
    !state.owner ||
    !state.canLink ||
    state.paused ||
    state.confirmed ||
    state.typed
  );
}

/** Whether a saved conversation may be shown now: the officer's only on an unconfirmed main thread without a draft. */
export function mayShowConversation(isOfficer: boolean, thread: Thread | undefined, confirmed: boolean): boolean {
  if (!isOfficer) return true;
  return !thread || (thread.kind === "main" && !thread.draft && !confirmed);
}

/** What preparing the plan does when asked: nothing, a refusal (paused, unlinked) or go ahead. */
export function prepareGate(state: {
  hasThread: boolean;
  hasOfficer: boolean;
  busy: boolean;
  preparing: boolean;
  canPrepare: boolean;
  paused: boolean;
  linked: boolean;
}): "skip" | "paused" | "unavailable" | "go" {
  if (!state.hasThread || !state.hasOfficer || state.busy || state.preparing || !state.canPrepare) return "skip";
  if (state.paused) return "paused";
  if (!state.linked) return "unavailable";
  return "go";
}

/** The conversation lines of this captain in this scope (direct chat): only own, text-bearing letters. */
export function conversationOf<T extends { senderId?: string; scope?: string; text?: unknown }>(
  conversation: readonly T[],
  userId: string,
  scope: string,
): T[] {
  return conversation.filter((r) => r.senderId === userId && r.scope === scope && typeof r.text === "string");
}

/** The chat bubbles of public history lines: the captain's as `me`, the others' as the officer's. */
export function bubbles(lines: readonly { role: string; text: string }[]): { who: "mira" | "me"; body: string }[] {
  return lines.map((l) => ({ who: l.role === "user" ? ("me" as const) : ("mira" as const), body: l.text }));
}

/** Whether the saved lines replace the open mission thread: the officer's own, an owner, a thread, and lines. */
export function mayRestoreThread(isOfficer: boolean, hasThread: boolean, owner: boolean, lines: number): boolean {
  return isOfficer && hasThread && owner && lines > 0;
}

/** Whether the officer starts the conversation by itself: linked, connected, not yet confirmed, started, once, no panel. */
export function mayAutoStart(state: {
  canLink: boolean;
  connected: boolean;
  confirmed: boolean;
  started: boolean;
  prompted: boolean;
  hasThread: boolean;
  panelOpen: boolean;
}): boolean {
  return state.canLink && state.connected && !state.confirmed && state.started && !state.prompted && !state.hasThread && !state.panelOpen;
}

/** Whether a reply is part of the opening dialogue: an unconfirmed main thread that has no draft yet. */
export function isDialogue(confirmed: boolean, thread: { kind: string; draft?: unknown } | undefined): boolean {
  return !confirmed && thread?.kind === "main" && !thread.draft;
}

/** Whether the mission buttons show: a thread with something to prepare, preparing, a plan, or an accepted purpose. */
export function hasMissionButtons(state: {
  thread: { plan?: unknown } | undefined;
  canPrepare: boolean;
  preparing: boolean;
  confirmed: boolean;
}): boolean {
  return Boolean(state.thread && (state.canPrepare || state.preparing || state.thread.plan || state.confirmed));
}

/** The response schema asked for a plan: only a local model is held to the closed grammar of the proposal. */
export function planSchemaFor<K extends string, S>(provider: string, kind: K, schema: (kind: K) => S): S | undefined {
  return provider === "Local model" ? schema(kind) : undefined;
}

/** Whether the mailbox is blocked on exactly the one letter that failed (a mission letter), so it can be unblocked. */
export function blockedOnly(
  blocked: { scope?: string; letterIds: readonly string[] } | null | undefined,
  attempted: string,
): boolean {
  return blocked?.scope === "mission" && blocked.letterIds.length === 1 && blocked.letterIds[0] === attempted;
}
