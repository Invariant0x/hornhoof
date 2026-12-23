import type { Directory, Member, Receipt } from "@contract";
import type { QueueLetter } from "../../../inbox/ui/web";
import { mission } from "./missionCopy";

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

const OFFICER = "mira";

/**
 * Where the officer's chat stands in this crew: `present` (the officer is aboard), `seat` (nobody holds the
 * officer's id, as after a skipped welcome: the officer may be seated without a subscription), or `gone`
 * (excluded on the server, dismissed through the airlock, or the id is someone else's: never brought back).
 */
export function officerSeat(directory: Directory, gone: readonly string[]): "present" | "seat" | "gone" {
  if (gone.includes(OFFICER)) return "gone";
  const member = directory.members.find((m) => m.id === OFFICER);
  if (!member) return "seat";
  return member.kind === "agent" && !member.excluded ? "present" : "gone";
}

/**
 * The crew with its officer aboard. Only an empty seat is filled, with the officer the host makes (no
 * subscription); otherwise the same directory comes back and nothing is made. A subscription connected later
 * binds this same officer, so the held answer and the thread stay one.
 */
export function withOfficer(directory: Directory, gone: readonly string[], make: () => Member): Directory {
  if (officerSeat(directory, gone) !== "seat") return directory;
  const { subscriptionId: _s, machineId: _m, ...officer } = make();
  return { ...directory, members: [...directory.members, { ...officer, id: OFFICER }] };
}

/** Whether a saved conversation may be shown now: the officer's only on an unconfirmed main thread, an unapproved plan or not. */
export function mayShowConversation(isOfficer: boolean, thread: Thread | undefined, confirmed: boolean): boolean {
  if (!isOfficer) return true;
  return !thread || (thread.kind === "main" && !confirmed);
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

export type OfficerBubble = { who: "mira" | "me"; body: string; receipt?: Receipt };

/** Why the officer's model cannot speak yet. */
export type NotReady = "pause" | "session" | "subscription" | "disabled" | "profile" | "machine";

/**
 * Whether the officer's model can take a turn now, and if not, the first thing in the way. Nothing is shown as the
 * officer's words while it cannot; offline state is shown by the contact's offline indicator.
 */
export function officerReadiness(state: {
  directory: Directory;
  canLink: boolean;
  paused: boolean;
}): { ready: true } | { ready: false; reason: NotReady } {
  const no = (reason: NotReady) => ({ ready: false as const, reason });
  if (state.paused) return no("pause");
  if (!state.canLink) return no("session");
  const { directory } = state;
  const officer = directory.members.find((m) => m.id === OFFICER && m.kind === "agent");
  const account = directory.subscriptions.find((s) => !!officer?.subscriptionId && s.id === officer.subscriptionId);
  if (!account) return no("subscription");
  if (!account.enabled) return no("disabled");
  if (!account.profileId?.trim()) return no("profile");
  if (!directory.machines.some((m) => m.online && m.id === account.machineId)) return no("machine");
  return { ready: true };
}

/**
 * Whether the officer's model opens the conversation now: a ready model, a first unconfirmed main thread with
 * nothing in it, no saved line, nothing the captain wrote or holds, and no opening already under way. The captain
 * who writes first is answered on the merits instead.
 */
export function mayOpenOfficer(state: {
  ready: boolean;
  thread: Thread | undefined;
  confirmed: boolean;
  lines: number;
  held: boolean;
  typed: boolean;
  opening: boolean;
}): boolean {
  const { thread } = state;
  const empty =
    !!thread &&
    thread.kind === "main" &&
    !thread.parent &&
    !thread.selected &&
    !thread.plan &&
    !thread.draft &&
    !thread.history?.length;
  return state.ready && !state.confirmed && empty && state.lines === 0 && !state.held && !state.typed && !state.opening;
}

const OPENING_LABELS: ReadonlySet<string> = new Set(Object.values(mission).map((words) => words.opening.trim()));

/**
 * The saved lines without the routing label of the officer's own first turn. The label only names that letter in the
 * inbox; it is never the captain's line and never a bubble, in any language, and the model's answer to it stays.
 */
export function withoutOpeningLabel<T extends { role: string; text: string }>(lines: readonly T[]): T[] {
  return lines.filter((line, i) => !(line.role === "user" && OPENING_LABELS.has(line.text.trim()) && lines[i + 1]?.role === "assistant"));
}

/** Whether an answer the captain wrote while no model was ready may go now: once, to a reachable, running, unconfirmed officer. */
export function mayDeliverHeld(state: {
  held: boolean;
  canLink: boolean;
  connected: boolean;
  paused: boolean;
  confirmed: boolean;
  busy: boolean;
}): boolean {
  return state.held && state.canLink && state.connected && !state.paused && !state.confirmed && !state.busy;
}

/** Whether the saved lines replace the open mission thread: the officer's own, an owner, a thread, and lines. */
export function mayRestoreThread(isOfficer: boolean, hasThread: boolean, owner: boolean, lines: number): boolean {
  return isOfficer && hasThread && owner && lines > 0;
}

/** Whether a reply is part of the opening dialogue: an unconfirmed main thread, before and after a plan is proposed. */
export function isDialogue(confirmed: boolean, thread: { kind: string; draft?: unknown } | undefined): boolean {
  return !confirmed && thread?.kind === "main";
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

/** What the captain's own letters in the first officer's queue say: lines of theirs that still wait, and due letters. */
export type QueueState = {
  /** The captain's own waiting letters of the conversation, oldest first; they are shown as the captain's lines. */
  waiting: Array<{ id: string; text: string }>;
  /**
   * The captain's letters that wait, oldest first. The inbox keeps no instructions for them,
   * so their sender hands each one over again under its own request id, all of them before the first is answered.
   */
  due: Array<{ requestId: string; text: string; scope: string }>;
};

const WAITING = new Set(["pending", "claimed"]);

/**
 * Reads the captain's part of the officer's queue from a page of the inbox (`queue` mode lists letters that still
 * wait). Their letters of the chat's scope are shown as theirs; the pending ones are due for handover under their
 * own request ids.
 */
export function queueOf(
  page: { letters?: readonly QueueLetter[] },
  userId: string,
  scope: string,
): QueueState {
  const mine = (page.letters ?? []).filter(
    (l) => l.sender.kind === "person" && l.sender.id === userId && WAITING.has(l.deliveryState) && (l.scope === scope || l.scope === "mission"),
  );
  const said = mine.filter((l) => l.deliveryKind !== "opening" && l.text.trim()).sort((a, b) => Date.parse(a.receivedAt) - Date.parse(b.receivedAt));
  const waiting = said.filter((l) => l.scope === scope).map((l) => ({ id: l.id, text: l.text.trim() }));
  const due = said.filter((l) => l.deliveryState === "pending").map((l) => ({ requestId: l.requestId, text: l.text.trim(), scope: l.scope }));
  return { waiting, due };
}
