import { api, apiWrite, ApiError } from "#api";
import type { Connection, Directory, Member } from "@contract";

export {
  resolveRecipient,
  validateHierarchy,
  type HierarchyCheck,
  type RouteResult,
} from "./routing";

export type HistoryEntry = {
  role: "user" | "assistant";
  text: string;
};

export type Binding = {
  subscriptionId: string;
  profileId?: string;
  machineId?: string;
};

export type DeliveryState =
  | "pending"
  | "claimed"
  | "completed"
  | "abandoned";
export type DeliveryKind = "plain" | "dialogue" | "opening" | "plan" | "schedule" | "action" | "command";
export type MailboxStatus = "open" | "busy";
/** §29: the stable codes of the reasons the inbox records; the view has words for each in every language. */
export type InboxReason =
  | "recipient_missing"
  | "not_agent"
  | "no_subscription"
  | "subscription_missing"
  | "subscription_disabled"
  | "machine_mismatch"
  | "machine_offline"
  | "paused"
  | "limit"
  | "cancelled_before_send"
  | "binding_changed_before_send"
  | "binding_changed_during"
  | "empty_reply"
  | "interrupted"
  | "instructions_lost"
  | "owner_action_required"
  | "owner_action_trust"
  | "owner_action_login"
  | "owner_action_terms"
  | "lease_expired"
  | "lease_expired_command";

export type ConversationTurn = {
  letterId: string;
  role: "user" | "assistant";
  text: string;
  at: string;
  senderId: string;
  scope: string;
};

export type InboxParty = {
  kind: string;
  id: string;
  name: string;
  role?: string | null;
  department?: unknown;
};

export type InboxLetter = {
  id: string;
  requestId: string;
  sender: InboxParty;
  kind: string;
  source: string;
  scope: string;
  receivedAt: string;
  text: string;
  unread: boolean;
  agentReceipt: boolean;
  deliveryState: DeliveryState;
  deliveryKind?: DeliveryKind;
  hasOverride?: boolean;
  instruction?: unknown;
  binding: Binding;
  responseText: string | null;
  responseCompacted?: boolean;
  completedAtMs: number | null;
  abandonedAtMs?: number | null;
  error: string | null;
  /** §29: the stable code of `error`, when it has one. */
  errorCode?: string;
  attempts: number;
};

export type ActiveLeaseSummary = {
  letterIds: string[];
  binding: Binding;
  scope: string;
  claimedAtMs: number;
  expiresAtMs: number;
  holder?: string;
  background?: boolean;
};

export type QueuedDeliveryError = Error & {
  code: "paused" | "unavailable";
  queued: true;
  letterId: string;
  requestId: string;
};

export type InboxPage = {
  recipientId: string;
  status: MailboxStatus;
  letters: InboxLetter[];
  total: number;
  unreadCount: number;
  pendingCount: number;
  abandonedCount: number;
  more: boolean;
  activeLease: ActiveLeaseSummary | null;
  headPending?: { id: string; binding: Binding } | null;
  waitingReasonCode?: string;
  conversation: ConversationTurn[];
};

export type DeliverRequest = {
  id: string;
  recipientId: string;
  entry: string;
  history: readonly HistoryEntry[];
  signal?: AbortSignal;
  senderId?: string;
  scope?: string;
  source?: string;
  deliveryKind?: DeliveryKind;
  hasOverride?: boolean;
  /** Private instructions for a durable turn. The server drops them on completion. */
  instruction?: unknown;
  /** Called once the server has the letter; its answer is still to come. */
  onTaken?: () => void;
};

export type InboxOptions = {
  onOwnerAction?: (agentId: string) => void;
  directory: () => Directory;
  ask: (
    id: string,
    entry: string,
    history: readonly HistoryEntry[],
    signal?: AbortSignal,
    letter?: { requestId: string; letterId?: string; hasOverride?: boolean; instruction?: unknown; crewContext?: string },
  ) => Promise<string>;
  paused?: () => boolean;
  endpoint?: string;
  pollMs?: number;
};

export type InboxController = {
  deliver(request: DeliverRequest): Promise<string>;
  page(
    recipientId: string,
    options?: { before?: string; limit?: number; scope?: string; queue?: boolean },
  ): Promise<InboxPage>;
  markRead(
    recipientId: string,
    options: { all?: boolean; ids?: string[] },
  ): Promise<{ unreadCount: number }>;
  subscribe(listener: (recipientId: string) => void): () => void;
  /**
   * The agent's line is `live` again (the host's `Terminal.onState("live")`). Letters held back
   * by a `409 owner_action_required` go out now, once each.
   */
  lineLive(recipientId: string): void;
  dispose(): void;
};

export type ResolvedBinding =
  | {
      available: true;
      binding: Binding;
      member: Member;
      subscription: Connection;
    }
  | {
      available: false;
      reason: string;
      code: InboxReason;
      binding: Binding;
      member?: Member;
    };

type SendResponse = {
  created: boolean;
  letter: InboxLetter;
  mailboxStatus: MailboxStatus;
};

type ClaimBatch = {
  claimId: string;
  expiresAtMs: number;
  binding: Binding;
  scope: string;
  letters: InboxLetter[];
  crewContext?: string;
  /** The request id of the turn, new when the letters are given again. */
  requestId?: string;
};

type ClaimResponse = {
  claimed: boolean;
  status: MailboxStatus;
  batch: ClaimBatch | null;
};

type CompleteResponse = {
  status: MailboxStatus;
  letterIds: string[];
  responseText: string;
  completedAtMs: number;
};

type LetterStatusResponse = {
  id: string;
  deliveryState: DeliveryState;
  responseText: string | null;
  error: string | null;
  mailboxStatus: MailboxStatus;
};

type Waiter = {
  letterId: string;
  history: readonly HistoryEntry[];
  signal?: AbortSignal;
  possiblyRemote?: boolean;
  /** Only this tab can deliver the letter: its full prompt is here and nowhere else. */
  own: boolean;
  resolve: (reply: string) => void;
  reject: (error: Error) => void;
  settled: boolean;
  cleanup?: () => void;
};

/** Text of the 503 the server gives a model call that the pause cut after it began (core `REFUSED_STARTED_MESSAGE`). */
const CUT_IN_FLIGHT = "Ход прерван";
/** The chat's 409 while the agent's line waits for its owner (a consent screen): nothing was asked. */
const OWNER_ACTION_REQUIRED = "owner_action_required";

const LIMIT_RETRY_MS = 60_000;

/** The server's stable code of a refusal (§29), kept with the reason it gave. */
function serverCode(err: unknown): string | undefined {
  return err instanceof ApiError ? err.code : undefined;
}

function isOwnerActionRequired(err: unknown): boolean {
  if (!(err instanceof ApiError) || err.status !== 409) return false;
  const code: unknown = "code" in err ? err.code : undefined;
  return code === OWNER_ACTION_REQUIRED || err.message === OWNER_ACTION_REQUIRED;
}

function ownerActionReasonCode(err: unknown): InboxReason {
  const raw =
    err && typeof err === "object"
      ? "kind" in err && typeof err.kind === "string"
        ? err.kind
        : err instanceof ApiError && typeof err.reason === "string"
          ? err.reason
          : undefined
      : undefined;
  if (raw === "trust") return "owner_action_trust";
  if (raw === "login") return "owner_action_login";
  if (raw === "terms") return "owner_action_terms";
  return OWNER_ACTION_REQUIRED;
}

const DEFAULT_ENDPOINT = "/api/shared/inbox";
const DEFAULT_POLL_MS = 400;
/** How often the tab looks at its letter while the server has the agent busy. */
const WATCH_MS = 2_000;
const MAX_RECENT_RESULTS = 64;
const MAX_RECENT_RESULT_CHARS = 256 * 1024;
const MAX_ENTRY_CHARS = 16_384;
const MAX_HISTORY_ENTRIES = 240;
const AGENT_ID_RE = /^[a-zA-Z0-9_-]{1,64}$/;

function isValidAgentId(id: string): boolean {
  return AGENT_ID_RE.test(id);
}

/** The server derives the reader and the direct scope from the current session. */
export async function readDirectHistory(recipientId: string) {
  if (!isValidAgentId(recipientId)) throw new Error("Invalid recipient");
  return api<ConversationTurn[]>(DEFAULT_ENDPOINT + "/" + recipientId + "/history");
}

function hasDisallowedControl(text: string): boolean {
  for (let i = 0; i < text.length; i += 1) {
    const code = text.charCodeAt(i);
    if (
      (code < 0x20 && code !== 0x09 && code !== 0x0a && code !== 0x0d) ||
      code === 0x7f
    ) {
      return true;
    }
  }
  return false;
}

function validateHistory(history: readonly HistoryEntry[]): HistoryEntry[] {
  if (!Array.isArray(history)) {
    throw new Error("История диалога должна быть списком сообщений");
  }
  if (history.length > MAX_HISTORY_ENTRIES) {
    throw new Error("История диалога превышает допустимую длину");
  }
  const normalized: HistoryEntry[] = [];
  for (const item of history) {
    if (!item || typeof item !== "object") {
      throw new Error("Некорректная запись в истории диалога");
    }
    if (item.role !== "user" && item.role !== "assistant") {
      throw new Error("В истории допускаются только публичные реплики user и assistant");
    }
    if (typeof item.text !== "string") {
      throw new Error("Текст реплики в истории должен быть строкой");
    }
    const text = item.text.trim();
    if (!text || text.length > MAX_ENTRY_CHARS || hasDisallowedControl(text)) {
      throw new Error("Некорректный текст в истории диалога");
    }
    normalized.push({ role: item.role, text });
  }
  return normalized;
}

export function resolveBinding(
  directory: Directory,
  recipientId: string,
): ResolvedBinding {
  const member = directory.members.find((m) => m.id === recipientId);
  if (!member) {
    return {
      available: false,
      reason: "Получатель не найден в составе команды",
      code: "recipient_missing",
      binding: { subscriptionId: "" },
    };
  }
  if (member.kind !== "agent") {
    return {
      available: false,
      reason: "Получатель не является агентом",
      code: "not_agent",
      binding: { subscriptionId: "" },
      member,
    };
  }
  const subscriptionId = member.subscriptionId?.trim() ?? "";
  if (!subscriptionId) {
    return {
      available: false,
      reason: "Агенту не назначена подписка",
      code: "no_subscription",
      binding: { subscriptionId: "" },
      member,
    };
  }
  const sub = directory.subscriptions.find((s) => s.id === subscriptionId);
  const memberMachine = member.machineId?.trim();
  const subMachine = sub?.machineId?.trim();
  const machineId = memberMachine || subMachine || undefined;
  // F45: an agent on a reserve keeps its letters under its own subscription, so those sent before the move, during
  // the stay and after the return all match. A reserve replaced since then does not. Only the queue's key: who is
  // asked and whether it can be asked stays with the current subscription.
  const home = directory.subscriptions.find((s) => s.id === member.homeSubscriptionId && s.reserveId === subscriptionId);
  const owner = home ?? sub;
  const binding: Binding = {
    subscriptionId: home?.id ?? subscriptionId,
    ...(owner?.profileId ? { profileId: owner.profileId } : {}),
    ...(machineId ? { machineId } : {}),
  };

  if (!sub) {
    return {
      available: false,
      reason: "Назначенная подписка агента недоступна",
      code: "subscription_missing",
      binding,
      member,
    };
  }
  if (!sub.enabled) {
    return {
      available: false,
      reason: "Подписка агента отключена",
      code: "subscription_disabled",
      binding,
      member,
    };
  }
  if (memberMachine && subMachine && memberMachine !== subMachine) {
    return {
      available: false,
      reason: "Машина агента не совпадает с машиной подписки",
      code: "machine_mismatch",
      binding,
      member,
    };
  }
  if (machineId) {
    const machine = directory.machines.find((m) => m.id === machineId);
    if (!machine || !machine.online) {
      return {
        available: false,
        reason: "Машина агента не в сети",
        code: "machine_offline",
        binding,
        member,
      };
    }
  }

  return { available: true, binding, member, subscription: sub };
}

export function sameBinding(a: Binding, b: Binding): boolean {
  return (
    a.subscriptionId === b.subscriptionId &&
    (a.profileId ?? "") === (b.profileId ?? "") &&
    (a.machineId ?? "") === (b.machineId ?? "")
  );
}

function makeQueuedError(
  message: string,
  code: "paused" | "unavailable",
  letter: InboxLetter,
): QueuedDeliveryError {
  return Object.assign(new Error(message), {
    code,
    queued: true as const,
    letterId: letter.id,
    requestId: letter.requestId,
  });
}

function makeAbortError(message = "Доставка отменена"): Error {
  const err = new Error(message);
  err.name = "AbortError";
  return err;
}

function errorMessage(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message.trim()) {
    return error.message.trim();
  }
  return fallback;
}

function senderFromDirectory(
  directory: Directory,
  senderId?: string,
): { party?: InboxParty; defaultSource: string } {
  const trimmed = senderId?.trim();
  if (trimmed) {
    if (!isValidAgentId(trimmed)) {
      throw new Error("Некорректный идентификатор отправителя");
    }
    const member = directory.members.find((m) => m.id === trimmed);
    if (member) {
      return {
        party: {
          kind: member.kind === "agent" ? "agent" : "person",
          id: member.id,
          name: member.name,
          role: member.role,
          department: member.department ?? null,
        },
        defaultSource: member.kind === "agent" ? "colleague" : "captain",
      };
    }
    return {
      party: { kind: "person", id: trimmed, name: trimmed },
      defaultSource: "direct",
    };
  }
  const human = directory.members.find((m) => m.kind === "human");
  if (human) {
    return {
      party: {
        kind: "person",
        id: human.id,
        name: human.name,
        role: human.role,
        department: human.department ?? null,
      },
      defaultSource: "captain",
    };
  }
  return {
    defaultSource: "captain",
  };
}

function isSpecializedLetter(letter: InboxLetter): boolean {
  return Boolean(
    letter.hasOverride ||
      (letter.deliveryKind !== undefined && letter.deliveryKind !== "plain"),
  );
}

type BatchAbort = { controller: AbortController; release: () => void };

/** One controller for a batch: aborted when the client is disposed or when every waiter of the batch gave up. */
function linkBatchAbort(disposed: AbortSignal, all: readonly Waiter[], active: readonly Waiter[]): BatchAbort {
  const controller = new AbortController();
  const cleanup: (() => void)[] = [];
  const onDispose = () => controller.abort();
  disposed.addEventListener("abort", onDispose, { once: true });
  cleanup.push(() => disposed.removeEventListener("abort", onDispose));
  const signals = active.map((w) => w.signal).filter((sig): sig is AbortSignal => sig !== undefined);
  if (active.length === 0 && all.length > 0) {
    controller.abort();
  } else if (signals.length > 0 && signals.length === active.length) {
    const checkAllAborted = () => {
      if (signals.every((sig) => sig.aborted)) controller.abort();
    };
    checkAllAborted();
    for (const sig of signals) {
      sig.addEventListener("abort", checkAllAborted, { once: true });
      cleanup.push(() => sig.removeEventListener("abort", checkAllAborted));
    }
  }
  return { controller, release: () => cleanup.forEach((fn) => fn()) };
}

/** What the agent is told about the batch: the request id of its one letter (with its instruction), or of the batch. */
function letterInfoFor(letter: InboxLetter): { requestId: string; hasOverride?: boolean; instruction?: unknown } {
  return {
    requestId: letter.requestId,
    ...(letter.hasOverride ? { hasOverride: true } : {}),
    ...(letter.instruction === undefined ? {} : { instruction: letter.instruction }),
  };
}

export function createInbox(options: InboxOptions): InboxController {
  const endpoint = (options.endpoint ?? DEFAULT_ENDPOINT).replace(/\/+$/, "");
  const pollMs = Math.max(20, options.pollMs ?? DEFAULT_POLL_MS);
  const watchMs = options.pollMs === undefined ? WATCH_MS : pollMs;
  const holder = `tab-${Math.random().toString(36).slice(2, 10)}`;

  let disposed = false;
  const disposeController = new AbortController();
  const listeners = new Set<(recipientId: string) => void>();
  const draining = new Map<string, Promise<void>>();
  const waitersByRecipient = new Map<string, Map<string, Waiter[]>>();
  const recentResults = new Map<string, string>();
  let recentResultChars = 0;
  const activeTimers = new Set<ReturnType<typeof setTimeout>>();
  // Recipients whose line waits for its owner, and how many times each line was reported live.
  const waitingForOwner = new Set<string>();
  const retryingAtLimit = new Set<string>();
  // The claims this page holds, by claim id. A page that goes away gives them back at once, so that the agent
  // does not stand for the length of the lease; whether its turn went on is asked before a repeat.
  const holding = new Map<string, { recipientId: string; opening: boolean }>();
  function giveBack(event: Event) {
    // A page kept for the way back would send its answer into a claim it has given back.
    if ((event as PageTransitionEvent).persisted) return;
    for (const [claimId, { recipientId, opening }] of holding) {
      void api(recipientPath(recipientId, "/fail"), {
        method: "POST",
        keepalive: true,
        // Nobody else has the instruction of a greeting; the other commands a new page hands over itself.
        body: JSON.stringify({ claimId, reason: "Вкладка закрыта", ambiguous: true, ...(opening ? { reasonCode: "instructions_lost" } : {}) }),
      }).catch(() => undefined);
    }
    holding.clear();
  }
  globalThis.addEventListener?.("pagehide", giveBack);
  const liveSignals = new Map<string, number>();

  function notify(recipientId: string) {
    for (const listener of listeners) {
      try {
        listener(recipientId);
      } catch {
        // Isolate subscriber errors from delivery queue.
      }
    }
  }

  function recordResult(letterId: string, reply: string) {
    const prev = recentResults.get(letterId);
    if (prev !== undefined) {
      recentResultChars -= prev.length;
      recentResults.delete(letterId);
    }
    if (reply.length > MAX_RECENT_RESULT_CHARS) {
      return;
    }
    recentResults.set(letterId, reply);
    recentResultChars += reply.length;
    while (
      recentResults.size > MAX_RECENT_RESULTS ||
      recentResultChars > MAX_RECENT_RESULT_CHARS
    ) {
      const oldest = recentResults.keys().next().value;
      if (oldest === undefined) break;
      const oldVal = recentResults.get(oldest);
      if (oldVal !== undefined) recentResultChars -= oldVal.length;
      recentResults.delete(oldest);
    }
  }

  function sleep(ms: number, signal?: AbortSignal): Promise<void> {
    if (disposed || signal?.aborted) {
      return Promise.reject(makeAbortError());
    }
    return new Promise((resolve, reject) => {
      const onAbort = () => {
        clearTimeout(timer);
        activeTimers.delete(timer);
        reject(makeAbortError());
      };
      const timer = setTimeout(() => {
        activeTimers.delete(timer);
        signal?.removeEventListener("abort", onAbort);
        disposeController.signal.removeEventListener("abort", onAbort);
        resolve();
      }, ms);
      activeTimers.add(timer);
      signal?.addEventListener("abort", onAbort, { once: true });
      disposeController.signal.addEventListener("abort", onAbort, {
        once: true,
      });
    });
  }

  function addWaiter(recipientId: string, waiter: Waiter) {
    let byLetter = waitersByRecipient.get(recipientId);
    if (!byLetter) {
      byLetter = new Map();
      waitersByRecipient.set(recipientId, byLetter);
    }
    let list = byLetter.get(waiter.letterId);
    if (!list) {
      list = [];
      byLetter.set(waiter.letterId, list);
    }
    list.push(waiter);
  }

  function takeWaiters(recipientId: string, letterId: string): Waiter[] {
    const byLetter = waitersByRecipient.get(recipientId);
    if (!byLetter) return [];
    const list = byLetter.get(letterId) ?? [];
    byLetter.delete(letterId);
    if (byLetter.size === 0) {
      waitersByRecipient.delete(recipientId);
    }
    return list;
  }

  function settleWaiters(
    recipientId: string,
    letterIds: readonly string[],
    outcome: { ok: true; reply: string } | { ok: false; error: Error },
  ) {
    for (const lid of letterIds) {
      if (outcome.ok) {
        recordResult(lid, outcome.reply);
      }
      const list = takeWaiters(recipientId, lid);
      for (const w of list) {
        if (w.settled) continue;
        w.settled = true;
        w.cleanup?.();
        if (outcome.ok) w.resolve(outcome.reply);
        else w.reject(outcome.error);
      }
    }
  }

  function rejectAllWaiters(recipientId: string, error: Error) {
    const byLetter = waitersByRecipient.get(recipientId);
    if (!byLetter) return;
    const ids = [...byLetter.keys()];
    settleWaiters(recipientId, ids, { ok: false, error });
  }

  function hasWaiters(recipientId: string): boolean {
    const byLetter = waitersByRecipient.get(recipientId);
    if (!byLetter) return false;
    for (const list of byLetter.values()) {
      if (list.some((w) => !w.settled)) return true;
    }
    return false;
  }

  /** Whether somebody waits for a letter the server cannot deliver. Only then does the tab claim. */
  function hasOwnWaiters(recipientId: string): boolean {
    const byLetter = waitersByRecipient.get(recipientId);
    return !!byLetter && [...byLetter.values()].some((list) => list.some((w) => w.own && !w.settled));
  }

  function collectRemoteCandidateIds(
    recipientId: string,
    excludeIds: ReadonlySet<string>,
    includeAll: boolean,
  ): Set<string> {
    const byLetter = waitersByRecipient.get(recipientId);
    const out = new Set<string>();
    if (!byLetter) return out;
    for (const [lid, list] of byLetter) {
      if (excludeIds.has(lid)) continue;
      if (list.some((w) => !w.settled && (includeAll || w.possiblyRemote))) {
        out.add(lid);
      }
    }
    return out;
  }

  function collectBatchWaiters(
    recipientId: string,
    letterIds: readonly string[],
  ): Waiter[] {
    const byLetter = waitersByRecipient.get(recipientId);
    if (!byLetter) return [];
    const result: Waiter[] = [];
    for (const lid of letterIds) {
      const list = byLetter.get(lid);
      if (list) result.push(...list);
    }
    return result;
  }

  function recipientPath(recipientId: string, suffix: string): string {
    return `${endpoint}/${encodeURIComponent(recipientId)}${suffix}`;
  }

  async function page(
    recipientId: string,
    opts?: { before?: string; limit?: number; scope?: string; queue?: boolean },
  ): Promise<InboxPage> {
    if (!isValidAgentId(recipientId)) {
      throw new Error("Некорректный идентификатор получателя");
    }
    const params = new URLSearchParams();
    if (opts?.before) params.set("before", opts.before);
    if (opts?.queue) params.set("queue", "true");
    if (opts?.limit !== undefined) params.set("limit", String(opts.limit));
    if (opts?.scope) params.set("scope", opts.scope);
    const qs = params.toString();
    const res = await api<InboxPage>(
      recipientPath(recipientId, `/page${qs ? `?${qs}` : ""}`),
    );
    return {
      ...res,
      abandonedCount: res.abandonedCount ?? 0,
      conversation: Array.isArray(res.conversation) ? res.conversation : [],
    };
  }

  async function markRead(
    recipientId: string,
    opts: { all?: boolean; ids?: string[] },
  ): Promise<{ unreadCount: number }> {
    if (!isValidAgentId(recipientId)) {
      throw new Error("Некорректный идентификатор получателя");
    }
    const res = await api<{ unreadCount: number }>(
      recipientPath(recipientId, "/read"),
      {
        method: "POST",
        body: JSON.stringify({
          all: Boolean(opts.all),
          ids: opts.ids ?? [],
        }),
      },
    );
    notify(recipientId);
    return res;
  }

  async function syncWaitersFromServer(
    recipientId: string,
    onlyLetterIds?: ReadonlySet<string>,
  ): Promise<boolean> {
    const byLetter = waitersByRecipient.get(recipientId);
    if (!byLetter || byLetter.size === 0) return false;
    let stillPending = false;
    for (const lid of Array.from(byLetter.keys())) {
      if (onlyLetterIds && !onlyLetterIds.has(lid)) {
        continue;
      }
      const list = byLetter.get(lid);
      if (!list || list.every((w) => w.settled)) {
        continue;
      }
      try {
        const st = await api<LetterStatusResponse>(
          recipientPath(recipientId, `/letter/${encodeURIComponent(lid)}`),
        );
        if (st.deliveryState === "completed") {
          settleWaiters(recipientId, [lid], {
            ok: true,
            reply: st.responseText ?? recentResults.get(lid) ?? "",
          });
        } else if (st.deliveryState === "abandoned") {
          settleWaiters(recipientId, [lid], {
            ok: false,
            error: new Error(
              st.error ?? "Письмо снято с обработки без повтора.",
            ),
          });
        } else {
          stillPending = true;
        }
      } catch (err) {
        // Only "no such letter" ends the wait: a cut request or a restarting server says nothing of it.
        if (err instanceof ApiError && err.status === 404) {
          settleWaiters(recipientId, [lid], { ok: false, error: err });
        } else {
          stillPending = true;
        }
      }
    }
    return stillPending;
  }

  async function reportFail(
    recipientId: string,
    claimId: string,
    reason: string,
    ambiguous: boolean,
    code?: string,
  ): Promise<void> {
    try {
      await api(recipientPath(recipientId, "/fail"), {
        method: "POST",
        body: JSON.stringify({ claimId, reason, ambiguous, ...(code ? { reasonCode: code } : {}) }),
      });
    } catch {
      // An expired lease puts the letters back in the queue.
    }
    notify(recipientId);
  }

  type DrainState = { ownerNotified?: boolean; openConflicts: number; external: boolean; leaseKey: string };
  /** How the drain loop goes on after a step: claim the next batch, or end. */
  type Step = "next" | "stop";

  function stopWaiters(recipientId: string, error: Error): Step {
    rejectAllWaiters(recipientId, error);
    notify(recipientId);
    return "stop";
  }

  /** Rejects the waiters that are still waiting once the server's view is read again. */
  async function rejectRemaining(recipientId: string, error: Error): Promise<void> {
    if (!hasWaiters(recipientId)) return;
    await syncWaitersFromServer(recipientId);
    if (hasWaiters(recipientId)) rejectAllWaiters(recipientId, error);
  }

  /** Looks, without claiming and with no end, until nothing is waited for, or until the agent is free again
   * and a letter of this tab's own is due. */
  async function waitWhileBusy(recipientId: string, status: InboxPage | null, s: DrainState): Promise<Step> {
    // Only refusals in a row on an open mailbox end the loop: a busy one breaks the row.
    s.openConflicts = 0;
    let seen: InboxPage | null = status;
    const over = async () => {
      await syncWaitersFromServer(recipientId);
      if (hasWaiters(recipientId)) return false;
      notify(recipientId);
      return true;
    };
    if (await over()) return "stop";
    do {
      if (seen?.waitingReasonCode && !s.ownerNotified) {
        s.ownerNotified = true;
        options.onOwnerAction?.(recipientId);
      }
      const lease = seen?.activeLease;
      const leaseKey = lease ? `${lease.claimedAtMs}:${lease.letterIds.join(",")}` : "";
      if (leaseKey && leaseKey !== s.leaseKey) {
        s.leaseKey = leaseKey;
        notify(recipientId);
      }
      try {
        await sleep(watchMs);
      } catch {
        return "stop";
      }
      // A cut request says nothing of the agent: look again.
      seen = await page(recipientId, { limit: 1, queue: true }).catch(() => null);
      if (await over()) return "stop";
    } while (!disposed && (!seen || seen.status === "busy" || !hasOwnWaiters(recipientId)));
    return "next";
  }

  async function retryOpenMailbox(recipientId: string, status: InboxPage, err: ApiError, s: DrainState): Promise<Step> {
    // The mailbox is open and holds a letter, yet the claim is refused twice in a row: the head letter
    // is bound to another profile or machine (the server never moves it over by itself). Repeating
    // the claim cannot change that: end the loop with the server's reason and keep the letter queued.
    s.openConflicts += 1;
    if (s.openConflicts >= 2 && status.pendingCount > 0) {
      if (hasWaiters(recipientId)) rejectAllWaiters(recipientId, err);
      notify(recipientId);
      return "stop";
    }
    const pending = await syncWaitersFromServer(recipientId);
    if (!pending && status.pendingCount === 0) {
      notify(recipientId);
      return "stop";
    }
    return "next";
  }

  async function onClaimConflict(recipientId: string, err: ApiError, s: DrainState): Promise<Step> {
    s.external = true;
    // Without the page nothing is known of the mailbox: look again.
    const status = await page(recipientId, { limit: 1 }).catch(() => null);
    if (!status || status.status === "busy") return waitWhileBusy(recipientId, status, s);
    if (status.status === "open") return retryOpenMailbox(recipientId, status, err, s);
    await syncWaitersFromServer(recipientId);
    return stopWaiters(recipientId, err);
  }

  /** Claims the next batch: the server's answer, or how the loop goes on after a refusal. */
  async function claimNext(recipientId: string, s: DrainState): Promise<ClaimResponse | Step> {
    if (options.paused?.()) return stopWaiters(recipientId, new Error("Работа на паузе. Сообщение остаётся в очереди."));
    const resolved = resolveBinding(options.directory(), recipientId);
    if (!resolved.available) return stopWaiters(recipientId, new Error(`${resolved.reason}. Сообщение остаётся в очереди.`));
    // An ordinary letter is the server's: the tab only waits for its receipt.
    if (hasWaiters(recipientId) && !hasOwnWaiters(recipientId)) {
      s.external = true;
      return waitWhileBusy(recipientId, null, s);
    }
    try {
      const claimed = await apiWrite<ClaimResponse>(recipientPath(recipientId, "/claim"), {
        method: "POST",
        body: JSON.stringify({ binding: resolved.binding, holder, preferServer: true }),
      });
      // A durable letter stays with the server even if the tab closes before the reply.
      // Wait at the ordinary polling interval and stop as soon as its receipt is visible.
      if (!claimed.claimed && hasWaiters(recipientId)) {
        s.external = true;
        const status = await page(recipientId, { limit: 1, queue: true }).catch(() => null);
        return waitWhileBusy(recipientId, status, s);
      }
      s.openConflicts = 0;
      return claimed;
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) return onClaimConflict(recipientId, err, s);
      // A cut request (the tab's network, the tunnel) says nothing of the letter either.
      if (!(err instanceof ApiError) || err.status === 502 || err.status === 504) return waitWhileBusy(recipientId, null, s);
      return stopWaiters(recipientId, err instanceof Error ? err : new Error("Сбой захвата очереди"));
    }
  }

  async function refusedBeforeSend(recipientId: string, batch: ClaimBatch, letterIds: readonly string[], abort: BatchAbort): Promise<boolean> {
    const preCheck = resolveBinding(options.directory(), recipientId);
    const aborted = abort.controller.signal.aborted;
    if (!disposed && !options.paused?.() && !aborted && preCheck.available && sameBinding(preCheck.binding, batch.binding)) return false;
    abort.release();
    const [reason, code]: [string, InboxReason] = options.paused?.()
      ? ["Работа на паузе", "paused"]
      : aborted
        ? ["Доставка отменена до отправки", "cancelled_before_send"]
        : !preCheck.available
          ? [preCheck.reason, preCheck.code]
          : ["Профиль или машина агента изменились до отправки", "binding_changed_before_send"];
    await reportFail(recipientId, batch.claimId, reason, false, code);
    settleWaiters(recipientId, letterIds, { ok: false, error: aborted ? makeAbortError(reason) : new Error(reason) });
    await rejectRemaining(recipientId, new Error(reason));
    return true;
  }

  /**
   * The line waits for its owner: the agent was not asked. The letters go back to the queue
   * unconfirmed and their senders keep waiting, with no error to report; the line's return to live
   * sends them. A live that came during the refused call is not waited for again.
   */
  async function waitForOwner(
    recipientId: string,
    claimId: string,
    liveBefore: number,
    reasonCode: InboxReason = OWNER_ACTION_REQUIRED,
  ): Promise<Step> {
    await reportFail(recipientId, claimId, OWNER_ACTION_REQUIRED, false, reasonCode);
    if ((liveSignals.get(recipientId) ?? 0) !== liveBefore) return "next";
    waitingForOwner.add(recipientId);
    options.onOwnerAction?.(recipientId);
    return "stop";
  }

  /** F45: asks the queue again in a minute, as long as somebody still waits; a move to the reserve keeps the binding,
   * so the letter goes there. Under another binding nothing is asked until it is the letter's own again. */
  function retryAtLimit(recipientId: string, binding: ClaimBatch["binding"]) {
    if (disposed || retryingAtLimit.has(recipientId)) return;
    retryingAtLimit.add(recipientId);
    const timer = setTimeout(() => {
      activeTimers.delete(timer);
      retryingAtLimit.delete(recipientId);
      if (!hasWaiters(recipientId)) return;
      const now = resolveBinding(options.directory(), recipientId);
      if (now.available && sameBinding(now.binding, binding)) void startDrain(recipientId);
      else retryAtLimit(recipientId, binding);
    }, LIMIT_RETRY_MS);
    activeTimers.add(timer);
  }

  /** The agent's reply, or how the loop goes on once the failure is handled. */
  async function askAgent(recipientId: string, batch: ClaimBatch, letterIds: readonly string[], history: readonly HistoryEntry[], abort: BatchAbort): Promise<{ reply: string } | Step> {
    // The server hands a tab one letter: what goes together is what it delivers itself.
    const letter = batch.letters[0]!;
    const letterInfo = letterInfoFor(letter);
    // A repeat goes under a new request id; what the tab kept for the letter stays under the letter's own.
    const given = batch.requestId ? { ...letterInfo, requestId: batch.requestId, letterId: letterInfo.requestId } : letterInfo;
    const turn = batch.crewContext ? { ...given, crewContext: batch.crewContext } : given;
    const liveBefore = liveSignals.get(recipientId) ?? 0;
    let reply: string;
    try {
      reply = await options.ask(recipientId, letter.text, history, abort.controller.signal, turn);
    } catch (err) {
      abort.release();
      if (isOwnerActionRequired(err)) {
        return waitForOwner(recipientId, batch.claimId, liveBefore, ownerActionReasonCode(err));
      }
      // F45: at the threshold the letter goes back to the queue unconfirmed and its sender keeps waiting. The
      // server refuses before any model is asked, so a repeat is not a second paid turn.
      if (err instanceof ApiError && err.status === 429 && err.code === "subscription_cap") {
        await reportFail(recipientId, batch.claimId, "Порог подписки для проекта достигнут", false, "limit");
        retryAtLimit(recipientId, batch.binding);
        return "stop";
      }
      // 503 from the chat is the company pause: the work did not start, or its answer is
      // kept under the same request id and a repeat is free. The letter goes back to the
      // queue by itself; the owner confirms nothing.
      // A call the pause cut in flight (its text says so) is paid for and its result is
      // unknown: it falls through to the ambiguous failure below, and only the owner's
      // "continue" sends it again.
      // The line is still busy with another turn: nothing was sent.
      if (err instanceof ApiError && err.status === 409 && err.code === "busy") {
        await reportFail(recipientId, batch.claimId, err.message, false);
        retryAtLimit(recipientId, batch.binding);
        return "stop";
      }
      if (err instanceof ApiError && err.status === 503 && !err.message.includes(CUT_IN_FLIGHT)) {
        const reason = "Работа на паузе. Сообщение остаётся в очереди.";
        await reportFail(recipientId, batch.claimId, reason, false, "paused");
        settleWaiters(recipientId, letterIds, { ok: false, error: new Error(reason) });
        await rejectRemaining(recipientId, new Error(reason));
        return "stop";
      }
      const reason = errorMessage(err, "Неопределённый сбой ответа агента");
      await reportFail(recipientId, batch.claimId, reason, true, serverCode(err));
      settleWaiters(recipientId, letterIds, { ok: false, error: err instanceof Error ? err : new Error(reason) });
      return "next";
    }
    abort.release();
    return { reply: typeof reply === "string" ? reply.trim() : "" };
  }

  async function refusedAfterReply(recipientId: string, batch: ClaimBatch, letterIds: readonly string[], reply: string, signal: AbortSignal): Promise<boolean> {
    const postCheck = resolveBinding(options.directory(), recipientId);
    // A pause alone is not a reason to drop the answer: it is already paid for. It goes to
    // `complete` and the server keeps it (parks it) until the work is resumed.
    if (!disposed && !signal.aborted && reply && postCheck.available && sameBinding(postCheck.binding, batch.binding)) return false;
    const [reason, code]: [string, InboxReason] = !reply
      ? ["Агент вернул пустой ответ", "empty_reply"]
      : signal.aborted || disposed
        ? ["Обработка прервана до подтверждения", "interrupted"]
        : ["Профиль или машина агента изменились во время обработки", "binding_changed_during"];
    await reportFail(recipientId, batch.claimId, reason, true, code);
    settleWaiters(recipientId, letterIds, { ok: false, error: new Error(reason) });
    return true;
  }

  async function completeBatch(recipientId: string, batch: ClaimBatch, letterIds: readonly string[], reply: string, signal: AbortSignal): Promise<Step> {
    try {
      const completed = await apiWrite<CompleteResponse>(recipientPath(recipientId, "/complete"), {
        signal,
        method: "POST",
        body: JSON.stringify({ claimId: batch.claimId, responseText: reply, binding: batch.binding }),
      });
      settleWaiters(recipientId, letterIds, { ok: true, reply: completed.responseText });
      notify(recipientId);
      return "next";
    } catch (err) {
      const reason = errorMessage(err, "Не удалось сохранить ответ агента в почтовый ящик");
      // 503 from `complete` means "paused": the server has parked the answer and confirms it
      // on the next claim after the resume. Failing the claim here would throw it away.
      if (err instanceof ApiError && err.status === 503) {
        const kept = new Error("Работа на паузе; ответ сохранён и будет подтверждён после возобновления");
        settleWaiters(recipientId, letterIds, { ok: false, error: kept });
        await rejectRemaining(recipientId, kept);
        return "stop";
      }
      await reportFail(recipientId, batch.claimId, reason, true, serverCode(err));
      settleWaiters(recipientId, letterIds, { ok: false, error: err instanceof Error ? err : new Error(reason) });
      return "next";
    }
  }

  /** Delivers one claimed batch; "next" only once its answer is completed. */
  async function deliverBatch(recipientId: string, batch: ClaimBatch, external: boolean): Promise<Step> {
    const letterIds = batch.letters.map((l) => l.id);
    notify(recipientId);
    const remoteCandidates = collectRemoteCandidateIds(recipientId, new Set(letterIds), external);
    if (remoteCandidates.size > 0) await syncWaitersFromServer(recipientId, remoteCandidates);
    const batchWaiters = collectBatchWaiters(recipientId, letterIds);
    const active = batchWaiters.filter((w) => !w.settled);
    if (
      batch.letters.some((l) => isSpecializedLetter(l) && l.instruction === undefined) &&
      active.length === 0
    ) {
      const reason = "Исходные инструкции спецкоманды недоступны после перезагрузки.";
      await reportFail(recipientId, batch.claimId, reason, true, "instructions_lost");
      settleWaiters(recipientId, letterIds, { ok: false, error: new Error(reason) });
      return "next";
    }
    const history: readonly HistoryEntry[] = active.length > 0 ? (active[active.length - 1]?.history ?? []) : [];
    const abort = linkBatchAbort(disposeController.signal, batchWaiters, active);
    if (await refusedBeforeSend(recipientId, batch, letterIds, abort)) return "stop";
    const asked = await askAgent(recipientId, batch, letterIds, history, abort);
    if (typeof asked === "string") return asked;
    const { reply } = asked;
    if (await refusedAfterReply(recipientId, batch, letterIds, reply, abort.controller.signal)) return "stop";
    return completeBatch(recipientId, batch, letterIds, reply, abort.controller.signal);
  }

  function startDrain(recipientId: string): Promise<void> {
    const existing = draining.get(recipientId);
    if (existing) return existing;
    // The queue stays as it is until the line is live again (lineLive).
    if (waitingForOwner.has(recipientId)) return Promise.resolve();

    let shouldRecheckWaiters = false;
    const run = (async () => {
      const s: DrainState = { openConflicts: 0, external: false, leaseKey: "" };
      while (!disposed) {
        const claimed = await claimNext(recipientId, s);
        if (claimed === "stop") return;
        if (claimed === "next") continue;
        s.leaseKey = "";
        if (!claimed.claimed || !claimed.batch) {
          await syncWaitersFromServer(recipientId);
          notify(recipientId);
          shouldRecheckWaiters = true;
          return;
        }
        const { claimId } = claimed.batch;
        holding.set(claimId, { recipientId, opening: claimed.batch.letters.some((l) => l.deliveryKind === "opening") });
        try {
          if ((await deliverBatch(recipientId, claimed.batch, s.external)) === "stop") return;
        } finally {
          holding.delete(claimId);
        }
      }
    })().finally(() => {
      draining.delete(recipientId);
      if (!disposed && shouldRecheckWaiters && hasWaiters(recipientId)) {
        void startDrain(recipientId);
      }
    });

    draining.set(recipientId, run);
    return run;
  }

  async function deliver(request: DeliverRequest): Promise<string> {
    if (disposed) {
      throw new Error("Почтовый клиент остановлен");
    }
    if (request.signal?.aborted) {
      throw makeAbortError();
    }
    if (!isValidAgentId(request.recipientId)) {
      throw new Error("Некорректный идентификатор получателя");
    }
    const entry = typeof request.entry === "string" ? request.entry.trim() : "";
    if (!entry || entry.length > MAX_ENTRY_CHARS || hasDisallowedControl(entry)) {
      throw new Error("Текст письма должен быть непустым публичным сообщением");
    }
    const safeHistory = validateHistory(request.history);

    const dir = options.directory();
    const resolved = resolveBinding(dir, request.recipientId);
    if (!resolved.member || resolved.member.kind !== "agent") {
      throw new Error(
        resolved.available
          ? "Получатель недоступен"
          : resolved.reason,
      );
    }

    const { party, defaultSource } = senderFromDirectory(dir, request.senderId);
    const source = request.source?.trim() || defaultSource;
    const scope = request.scope?.trim() || (party ? `direct:${party.id}` : undefined);

    const sent = await apiWrite<SendResponse>(
      recipientPath(request.recipientId, "/send"),
      {
        signal: request.signal,
        method: "POST",
        body: JSON.stringify({
          id: request.id,
          text: entry,
          ...(party ? { sender: party } : {}),
          source,
          ...(scope ? { scope } : {}),
          ...(request.deliveryKind ? { deliveryKind: request.deliveryKind } : {}),
          ...(request.hasOverride ? { hasOverride: true } : {}),
          ...(request.instruction === undefined ? {} : { instruction: request.instruction }),
          binding: resolved.binding,
        }),
      },
    );

    notify(request.recipientId);

    if (sent.letter.deliveryState === "completed") {
      const reply =
        sent.letter.responseText ?? recentResults.get(sent.letter.id) ?? "";
      if (sent.letter.responseText !== null) {
        recordResult(sent.letter.id, sent.letter.responseText);
      }
      return reply;
    }

    if (sent.letter.deliveryState === "abandoned") {
      throw new Error(
        sent.letter.error ??
          "Письмо снято с обработки без повтора и не было обработано.",
      );
    }

    request.onTaken?.();

    if (options.paused?.()) {
      throw makeQueuedError(
        "Работа на паузе. Сообщение поставлено в очередь.",
        "paused",
        sent.letter,
      );
    }

    if (!resolved.available) {
      throw makeQueuedError(
        `${resolved.reason}. Сообщение поставлено в очередь.`,
        "unavailable",
        sent.letter,
      );
    }

    const cached = recentResults.get(sent.letter.id);
    if (cached !== undefined) {
      return cached;
    }

    return new Promise<string>((resolve, reject) => {
      const waiter: Waiter = {
        letterId: sent.letter.id,
        history: safeHistory,
        signal: request.signal,
        possiblyRemote: !sent.created || sent.mailboxStatus === "busy",
        own:
          request.instruction === undefined &&
          (!!request.hasOverride || (!!request.deliveryKind && request.deliveryKind !== "plain")),
        resolve,
        reject,
        settled: false,
      };
      if (request.signal) {
        const onAbort = () => {
          if (waiter.settled) return;
          waiter.settled = true;
          waiter.cleanup?.();
          reject(makeAbortError());
        };
        if (request.signal.aborted) {
          onAbort();
          return;
        }
        request.signal.addEventListener("abort", onAbort, { once: true });
        waiter.cleanup = () =>
          request.signal?.removeEventListener("abort", onAbort);
      }

      addWaiter(request.recipientId, waiter);
      void startDrain(request.recipientId);
    });
  }

  function lineLive(recipientId: string): void {
    if (disposed || !isValidAgentId(recipientId)) return;
    liveSignals.set(recipientId, (liveSignals.get(recipientId) ?? 0) + 1);
    if (waitingForOwner.delete(recipientId)) void startDrain(recipientId);
  }

  function subscribe(listener: (recipientId: string) => void): () => void {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }

  function dispose(): void {
    if (disposed) return;
    disposed = true;
    globalThis.removeEventListener?.("pagehide", giveBack);
    disposeController.abort();
    for (const timer of activeTimers) {
      clearTimeout(timer);
    }
    activeTimers.clear();
    for (const recipientId of Array.from(waitersByRecipient.keys())) {
      rejectAllWaiters(recipientId, makeAbortError("Почтовый клиент остановлен"));
    }
    listeners.clear();
  }

  return {
    deliver,
    page,
    markRead,
    subscribe,
    lineLive,
    dispose,
  };
}
