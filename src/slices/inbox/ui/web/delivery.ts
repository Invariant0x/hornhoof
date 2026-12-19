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
  | "blocked"
  | "completed"
  | "abandoned";
export type DeliveryKind = "plain" | "dialogue" | "opening" | "plan" | "schedule" | "action" | "command";
export type MailboxStatus = "open" | "busy" | "blocked";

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
  attempts: number;
};

export type BlockedBatch = {
  letterIds: string[];
  reason: string;
  blockedAtMs: number;
  binding: Binding;
  scope: string;
  canResume?: boolean;
};

export type ActiveLeaseSummary = {
  letterIds: string[];
  binding: Binding;
  scope: string;
  claimedAtMs: number;
  expiresAtMs: number;
};

export type InboxPage = {
  recipientId: string;
  status: MailboxStatus;
  letters: InboxLetter[];
  total: number;
  unreadCount: number;
  pendingCount: number;
  blockedCount: number;
  abandonedCount: number;
  more: boolean;
  blocked: BlockedBatch | null;
  activeLease: ActiveLeaseSummary | null;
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
  /** Kept with a plan, schedule or action letter on the server, so it outlives a reload. */
  instruction?: unknown;
};

export type ResumeResult = {
  status: MailboxStatus;
  resumedIds: string[];
};

export type AbandonResult = {
  status: MailboxStatus;
  abandonedIds: string[];
  abandonedAtMs?: number;
};

export type InboxOptions = {
  directory: () => Directory;
  ask: (
    id: string,
    entry: string,
    history: readonly HistoryEntry[],
    signal?: AbortSignal,
    letter?: { requestId: string; hasOverride?: boolean; instruction?: unknown },
  ) => Promise<string>;
  paused?: () => boolean;
  endpoint?: string;
  pollMs?: number;
};

export type InboxController = {
  deliver(request: DeliverRequest): Promise<string>;
  resume(recipientId: string): Promise<ResumeResult>;
  abandon(
    recipientId: string,
    options?: { reason?: string; expectedLetterId?: string },
  ): Promise<AbandonResult>;
  page(
    recipientId: string,
    options?: { before?: string; limit?: number; scope?: string },
  ): Promise<InboxPage>;
  markRead(
    recipientId: string,
    options: { all?: boolean; ids?: string[] },
  ): Promise<{ unreadCount: number }>;
  subscribe(listener: (recipientId: string) => void): () => void;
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
  resolve: (reply: string) => void;
  reject: (error: Error) => void;
  settled: boolean;
  cleanup?: () => void;
};

/** Text of the 503 the server gives a model call that the pause cut after it began (core `REFUSED_STARTED_MESSAGE`). */
const CUT_IN_FLIGHT = "Ход прерван";
const DEFAULT_ENDPOINT = "/api/workspace/inbox";
const DEFAULT_POLL_MS = 400;
const MAX_BUSY_WAIT_MS = 300_000;
const MAX_RECENT_RESULTS = 64;
const MAX_RECENT_RESULT_CHARS = 256 * 1024;
const MAX_ENTRY_CHARS = 16_384;
const MAX_HISTORY_ENTRIES = 200;
const AGENT_ID_RE = /^[a-zA-Z0-9_-]{1,64}$/;

function isValidAgentId(id: string): boolean {
  return AGENT_ID_RE.test(id);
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
      binding: { subscriptionId: "" },
    };
  }
  if (member.kind !== "agent") {
    return {
      available: false,
      reason: "Получатель не является агентом",
      binding: { subscriptionId: "" },
      member,
    };
  }
  const subscriptionId = member.subscriptionId?.trim() ?? "";
  if (!subscriptionId) {
    return {
      available: false,
      reason: "Агенту не назначена подписка",
      binding: { subscriptionId: "" },
      member,
    };
  }
  const sub = directory.subscriptions.find((s) => s.id === subscriptionId);
  const memberMachine = member.machineId?.trim();
  const subMachine = sub?.machineId?.trim();
  const machineId = memberMachine || subMachine || undefined;
  const binding: Binding = {
    subscriptionId,
    ...(sub?.profileId ? { profileId: sub.profileId } : {}),
    ...(machineId ? { machineId } : {}),
  };

  if (!sub) {
    return {
      available: false,
      reason: "Назначенная подписка агента недоступна",
      binding,
      member,
    };
  }
  if (!sub.enabled) {
    return {
      available: false,
      reason: "Подписка агента отключена",
      binding,
      member,
    };
  }
  if (memberMachine && subMachine && memberMachine !== subMachine) {
    return {
      available: false,
      reason: "Машина агента не совпадает с машиной подписки",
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
        binding,
        member,
      };
    }
  }

  return { available: true, binding, member, subscription: sub };
}

function sameBinding(a: Binding, b: Binding): boolean {
  return (
    a.subscriptionId === b.subscriptionId &&
    (a.profileId ?? "") === (b.profileId ?? "") &&
    (a.machineId ?? "") === (b.machineId ?? "")
  );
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

/** One key for a batch: the same letters always give the same key, whatever their order. */
async function batchRequestId(requestIds: readonly string[]): Promise<string> {
  const bytes = new TextEncoder().encode([...requestIds].sort().join("\n"));
  const hash = new Uint8Array(await globalThis.crypto.subtle.digest("SHA-256", bytes));
  const hex = Array.from(hash, (b) => b.toString(16).padStart(2, "0")).join("");
  return `batch-${hex}`.slice(0, 80);
}

function combineBatchEntries(letters: readonly InboxLetter[]): string {
  if (letters.length === 1) {
    return letters[0]?.text ?? "";
  }
  return letters.map((l) => l.text).join("\n\n");
}

function isSpecializedLetter(letter: InboxLetter): boolean {
  return Boolean(
    letter.hasOverride ||
      (letter.deliveryKind !== undefined && letter.deliveryKind !== "plain"),
  );
}

export function createInbox(options: InboxOptions): InboxController {
  const endpoint = (options.endpoint ?? DEFAULT_ENDPOINT).replace(/\/+$/, "");
  const pollMs = Math.max(20, options.pollMs ?? DEFAULT_POLL_MS);
  const holder = `tab-${Math.random().toString(36).slice(2, 10)}`;

  let disposed = false;
  const disposeController = new AbortController();
  const listeners = new Set<(recipientId: string) => void>();
  const draining = new Map<string, Promise<void>>();
  const waitersByRecipient = new Map<string, Map<string, Waiter[]>>();
  const recentResults = new Map<string, string>();
  let recentResultChars = 0;
  const activeTimers = new Set<ReturnType<typeof setTimeout>>();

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
    opts?: { before?: string; limit?: number; scope?: string },
  ): Promise<InboxPage> {
    if (!isValidAgentId(recipientId)) {
      throw new Error("Некорректный идентификатор получателя");
    }
    const params = new URLSearchParams();
    if (opts?.before) params.set("before", opts.before);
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
        } else if (
          st.deliveryState === "blocked" ||
          st.mailboxStatus === "blocked"
        ) {
          settleWaiters(recipientId, [lid], {
            ok: false,
            error: new Error(
              st.error ??
                "Почтовый ящик заблокирован после сбоя. Требуется явное возобновление или снятие без повтора.",
            ),
          });
        } else {
          stillPending = true;
        }
      } catch (err) {
        settleWaiters(recipientId, [lid], {
          ok: false,
          error:
            err instanceof Error
              ? err
              : new Error("Не удалось проверить статус доставки"),
        });
      }
    }
    return stillPending;
  }

  async function settleBlockedQueueWaiters(
    recipientId: string,
    batchLetterIds: readonly string[],
    batchError: Error,
  ): Promise<void> {
    settleWaiters(recipientId, batchLetterIds, { ok: false, error: batchError });
    if (hasWaiters(recipientId)) {
      await syncWaitersFromServer(recipientId);
      if (hasWaiters(recipientId)) {
        rejectAllWaiters(
          recipientId,
          new Error(
            "Почтовый ящик заблокирован после сбоя. Требуется явное возобновление или снятие без повтора.",
          ),
        );
      }
    }
  }

  async function reportFail(
    recipientId: string,
    claimId: string,
    reason: string,
    ambiguous: boolean,
  ): Promise<void> {
    try {
      await api(recipientPath(recipientId, "/fail"), {
        method: "POST",
        body: JSON.stringify({ claimId, reason, ambiguous }),
      });
    } catch {
      // Lease TTL expiry will also transition the mailbox to blocked without silent retry.
    }
    notify(recipientId);
  }

  function startDrain(recipientId: string): Promise<void> {
    const existing = draining.get(recipientId);
    if (existing) return existing;

    let shouldRecheckWaiters = false;
    const run = (async () => {
      let busyElapsedMs = 0;
      let sawExternalActivity = false;
      let lastLeaseKey = "";
      while (!disposed) {
        if (options.paused?.()) {
          rejectAllWaiters(
            recipientId,
            new Error("Работа на паузе. Сообщение остаётся в очереди."),
          );
          notify(recipientId);
          return;
        }
        const resolved = resolveBinding(options.directory(), recipientId);
        if (!resolved.available) {
          rejectAllWaiters(
            recipientId,
            new Error(`${resolved.reason}. Сообщение остаётся в очереди.`),
          );
          notify(recipientId);
          return;
        }

        let claimRes: ClaimResponse;
        try {
          claimRes = await apiWrite<ClaimResponse>(
            recipientPath(recipientId, "/claim"),
            {
              method: "POST",
              body: JSON.stringify({
                binding: resolved.binding,
                holder,
              }),
            },
          );
        } catch (err) {
          if (err instanceof ApiError && err.status === 409) {
            sawExternalActivity = true;
            let statusPage: InboxPage | null = null;
            try {
              statusPage = await page(recipientId, { limit: 1 });
            } catch {
              // Fall through with original 409 error.
            }
            if (statusPage?.status === "busy") {
              const leaseKey = statusPage.activeLease
                ? `${statusPage.activeLease.claimedAtMs}:${statusPage.activeLease.letterIds.join(",")}`
                : "";
              if (leaseKey && leaseKey !== lastLeaseKey) {
                lastLeaseKey = leaseKey;
                busyElapsedMs = 0;
              }
              busyElapsedMs += pollMs;
              const pending = await syncWaitersFromServer(recipientId);
              if (!pending || busyElapsedMs >= MAX_BUSY_WAIT_MS) {
                if (hasWaiters(recipientId)) {
                  rejectAllWaiters(
                    recipientId,
                    new Error(
                      "Агент занят в другой вкладке. Сообщение остаётся в очереди.",
                    ),
                  );
                }
                return;
              }
              try {
                await sleep(pollMs);
              } catch {
                return;
              }
              continue;
            }
            if (statusPage?.status === "open") {
              busyElapsedMs += pollMs;
              const pending = await syncWaitersFromServer(recipientId);
              if (busyElapsedMs >= MAX_BUSY_WAIT_MS) {
                if (hasWaiters(recipientId)) {
                  rejectAllWaiters(recipientId, err);
                }
                notify(recipientId);
                return;
              }
              if (!pending && statusPage.pendingCount === 0) {
                notify(recipientId);
                return;
              }
              continue;
            }
            await syncWaitersFromServer(recipientId);
            rejectAllWaiters(recipientId, err);
            notify(recipientId);
            return;
          }
          rejectAllWaiters(
            recipientId,
            err instanceof Error ? err : new Error("Сбой захвата очереди"),
          );
          notify(recipientId);
          return;
        }

        busyElapsedMs = 0;
        lastLeaseKey = "";
        if (!claimRes.claimed || !claimRes.batch) {
          await syncWaitersFromServer(recipientId);
          notify(recipientId);
          shouldRecheckWaiters = true;
          return;
        }

        const batch = claimRes.batch;
        const letterIds = batch.letters.map((l) => l.id);
        notify(recipientId);

        const remoteCandidates = collectRemoteCandidateIds(
          recipientId,
          new Set(letterIds),
          sawExternalActivity,
        );
        if (remoteCandidates.size > 0) {
          await syncWaitersFromServer(recipientId, remoteCandidates);
        }

        const batchWaiters = collectBatchWaiters(recipientId, letterIds);
        const activeBatchWaiters = batchWaiters.filter((w) => !w.settled);
        if (
          batch.letters.some(isSpecializedLetter) &&
          activeBatchWaiters.length === 0
        ) {
          const reason =
            "Исходные инструкции спецкоманды недоступны после перезагрузки. Снимите без повтора.";
          await reportFail(recipientId, batch.claimId, reason, true);
          await settleBlockedQueueWaiters(
            recipientId,
            letterIds,
            new Error(reason),
          );
          return;
        }
        const history: readonly HistoryEntry[] =
          activeBatchWaiters.length > 0
            ? (activeBatchWaiters[activeBatchWaiters.length - 1]?.history ?? [])
            : [];

        const batchController = new AbortController();
        const abortCleanup: (() => void)[] = [];
        const onDispose = () => batchController.abort();
        disposeController.signal.addEventListener("abort", onDispose, {
          once: true,
        });
        abortCleanup.push(() =>
          disposeController.signal.removeEventListener("abort", onDispose),
        );

        if (activeBatchWaiters.length === 0 && batchWaiters.length > 0) {
          batchController.abort();
        } else {
          const waiterSignals = activeBatchWaiters
            .map((w) => w.signal)
            .filter((s): s is AbortSignal => s !== undefined);
          if (
            waiterSignals.length > 0 &&
            waiterSignals.length === activeBatchWaiters.length
          ) {
            const checkAllAborted = () => {
              if (waiterSignals.every((s) => s.aborted)) {
                batchController.abort();
              }
            };
            checkAllAborted();
            for (const sig of waiterSignals) {
              sig.addEventListener("abort", checkAllAborted, { once: true });
              abortCleanup.push(() =>
                sig.removeEventListener("abort", checkAllAborted),
              );
            }
          }
        }

        const preCheck = resolveBinding(options.directory(), recipientId);
        if (
          disposed ||
          options.paused?.() ||
          batchController.signal.aborted ||
          !preCheck.available ||
          !sameBinding(preCheck.binding, batch.binding)
        ) {
          for (const fn of abortCleanup) fn();
          const reason = options.paused?.()
            ? "Работа на паузе"
            : batchController.signal.aborted
              ? "Доставка отменена до отправки"
              : !preCheck.available
                ? preCheck.reason
                : "Профиль или машина агента изменились до отправки";
          await reportFail(recipientId, batch.claimId, reason, false);
          settleWaiters(recipientId, letterIds, {
            ok: false,
            error: batchController.signal.aborted
              ? makeAbortError(reason)
              : new Error(reason),
          });
          if (hasWaiters(recipientId)) {
            await syncWaitersFromServer(recipientId);
            if (hasWaiters(recipientId)) {
              rejectAllWaiters(recipientId, new Error(reason));
            }
          }
          return;
        }

        const entry = combineBatchEntries(batch.letters);
        const onlyLetter =
          batch.letters.length === 1 ? batch.letters[0] : undefined;
        const letterInfo = onlyLetter
          ? {
              requestId: onlyLetter.requestId,
              ...(onlyLetter.hasOverride ? { hasOverride: true } : {}),
              ...(onlyLetter.instruction === undefined ? {} : { instruction: onlyLetter.instruction }),
            }
          : { requestId: await batchRequestId(batch.letters.map((l) => l.requestId)) };
        let reply: string;
        try {
          reply = await options.ask(
            recipientId,
            entry,
            history,
            batchController.signal,
            letterInfo,
          );
        } catch (err) {
          for (const fn of abortCleanup) fn();
          // 503 from the chat is the company pause: the work did not start, or its answer is
          // kept under the same request id and a repeat is free. The letter goes back to the
          // queue by itself; the owner confirms nothing.
          // A call the pause cut in flight (its text says so) is paid for and its result is
          // unknown: it falls through to the ambiguous failure below, and only the owner's
          // "continue" sends it again.
          if (
            err instanceof ApiError &&
            err.status === 503 &&
            !err.message.includes(CUT_IN_FLIGHT)
          ) {
            const reason = "Работа на паузе. Сообщение остаётся в очереди.";
            await reportFail(recipientId, batch.claimId, reason, false);
            settleWaiters(recipientId, letterIds, { ok: false, error: new Error(reason) });
            if (hasWaiters(recipientId)) {
              await syncWaitersFromServer(recipientId);
              if (hasWaiters(recipientId)) rejectAllWaiters(recipientId, new Error(reason));
            }
            return;
          }
          const reason = errorMessage(err, "Неопределённый сбой ответа агента");
          await reportFail(recipientId, batch.claimId, reason, true);
          await settleBlockedQueueWaiters(
            recipientId,
            letterIds,
            err instanceof Error ? err : new Error(reason),
          );
          return;
        }

        for (const fn of abortCleanup) fn();

        const trimmedReply = typeof reply === "string" ? reply.trim() : "";
        const postCheck = resolveBinding(options.directory(), recipientId);
        // A pause alone is not a reason to drop the answer: it is already paid for. It goes to
        // `complete` and the server keeps it (parks it) until the work is resumed.
        if (
          disposed ||
          batchController.signal.aborted ||
          !trimmedReply ||
          !postCheck.available ||
          !sameBinding(postCheck.binding, batch.binding)
        ) {
          const reason = !trimmedReply
            ? "Агент вернул пустой ответ"
            : batchController.signal.aborted || disposed
              ? "Обработка прервана до подтверждения"
              : "Профиль или машина агента изменились во время обработки";
          await reportFail(recipientId, batch.claimId, reason, true);
          await settleBlockedQueueWaiters(
            recipientId,
            letterIds,
            new Error(reason),
          );
          return;
        }

        try {
          const completed = await apiWrite<CompleteResponse>(
            recipientPath(recipientId, "/complete"),
            {
              signal: batchController.signal,
              method: "POST",
              body: JSON.stringify({
                claimId: batch.claimId,
                responseText: trimmedReply,
                binding: batch.binding,
              }),
            },
          );
          settleWaiters(recipientId, letterIds, {
            ok: true,
            reply: completed.responseText,
          });
          notify(recipientId);
        } catch (err) {
          const reason = errorMessage(
            err,
            "Не удалось сохранить ответ агента в почтовый ящик",
          );
          // 503 from `complete` means "paused": the server has parked the answer and confirms it
          // on the next claim after the resume. Failing the claim here would throw it away.
          if (err instanceof ApiError && err.status === 503) {
            const kept = new Error("Работа на паузе; ответ сохранён и будет подтверждён после возобновления");
            settleWaiters(recipientId, letterIds, { ok: false, error: kept });
            if (hasWaiters(recipientId)) {
              await syncWaitersFromServer(recipientId);
              if (hasWaiters(recipientId)) rejectAllWaiters(recipientId, kept);
            }
            return;
          }
          await reportFail(recipientId, batch.claimId, reason, true);
          await settleBlockedQueueWaiters(
            recipientId,
            letterIds,
            err instanceof Error ? err : new Error(reason),
          );
          return;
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

    if (options.paused?.()) {
      throw new Error("Работа на паузе. Сообщение поставлено в очередь.");
    }

    if (!resolved.available) {
      throw new Error(`${resolved.reason}. Сообщение поставлено в очередь.`);
    }

    if (sent.mailboxStatus === "blocked") {
      throw new Error(
        "Почтовый ящик заблокирован после сбоя. Требуется явное возобновление или снятие без повтора.",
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

  async function resume(recipientId: string): Promise<ResumeResult> {
    if (disposed) {
      throw new Error("Почтовый клиент остановлен");
    }
    if (!isValidAgentId(recipientId)) {
      throw new Error("Некорректный идентификатор получателя");
    }
    if (options.paused?.()) {
      throw new Error("Работа на паузе");
    }
    const res = await api<ResumeResult>(
      recipientPath(recipientId, "/resume"),
      {
        method: "POST",
        body: JSON.stringify({ approved: true }),
      },
    );
    notify(recipientId);
    const resolved = resolveBinding(options.directory(), recipientId);
    if (resolved.available && !options.paused?.()) {
      await startDrain(recipientId);
      try {
        const after = await page(recipientId, { limit: 1 });
        return { status: after.status, resumedIds: res.resumedIds };
      } catch {
        return res;
      }
    }
    return res;
  }

  async function abandon(
    recipientId: string,
    opts?: { reason?: string; expectedLetterId?: string },
  ): Promise<AbandonResult> {
    if (disposed) {
      throw new Error("Почтовый клиент остановлен");
    }
    if (!isValidAgentId(recipientId)) {
      throw new Error("Некорректный идентификатор получателя");
    }
    const reason = opts?.reason?.trim();
    const expectedLetterId = opts?.expectedLetterId?.trim();
    const res = await api<AbandonResult>(
      recipientPath(recipientId, "/abandon"),
      {
        method: "POST",
        body: JSON.stringify({
          approved: true,
          ...(reason ? { reason } : {}),
          ...(expectedLetterId !== undefined ? { expectedLetterId } : {}),
        }),
      },
    );
    if (res.abandonedIds.length > 0) {
      settleWaiters(recipientId, res.abandonedIds, {
        ok: false,
        error: new Error(reason || "Письмо снято с обработки без повтора."),
      });
    }
    notify(recipientId);
    return res;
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
    resume,
    abandon,
    page,
    markRead,
    subscribe,
    dispose,
  };
}
