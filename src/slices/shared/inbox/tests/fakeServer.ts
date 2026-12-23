import type { Directory } from "@contract";
import type { Binding, ConversationTurn, DeliveryKind, InboxLetter, InboxPage } from "../ui/web/view";

// The in-memory inbox server behind `view.test.tsx`: moved out of that file as is, no new logic.
// It imports nothing from vitest (only `*.test.*` files may): `view.test.tsx` wraps `handle` in `vi.fn` and stubs `fetch`.

export function makeDirectory(overrides?: Partial<Directory>): Directory {
  return {
    members: [
      { id: "captain", name: "Капитан", role: "Капитан", kind: "human" },
      {
        id: "first-officer",
        name: "Старпом",
        role: "Старший помощник",
        kind: "agent",
        subscriptionId: "sub-1",
        machineId: "local",
        managerId: "captain",
      },
      {
        id: "nav",
        name: "Штурман",
        role: "Навигатор",
        kind: "agent",
        subscriptionId: "sub-1",
        machineId: "local",
        managerId: "first-officer",
      },
      {
        id: "eng",
        name: "Механик",
        role: "Инженер",
        kind: "agent",
        subscriptionId: "sub-2",
        machineId: "remote-1",
      },
    ],
    subscriptions: [
      {
        id: "sub-1",
        profileId: "prof-1",
        name: "Main",
        provider: "Codex",
        ownerId: "captain",
        machineId: "local",
        enabled: true,
      },
      {
        id: "sub-2",
        profileId: "prof-2",
        name: "Backup",
        provider: "Codex",
        ownerId: "captain",
        machineId: "remote-1",
        enabled: false,
      },
    ],
    machines: [
      { id: "local", name: "Bridge", platform: "linux", online: true },
      { id: "remote-1", name: "Engine", platform: "linux", online: false },
    ],
    ...overrides,
  };
}

type StoredBox = {
  letters: InboxLetter[];
  lease: {
    claimId: string;
    letterIds: string[];
    binding: Binding;
    scope: string;
    claimedAtMs: number;
    expiresAtMs: number;
  } | null;
  /** Failed letters that wait for their time. */
  waiting: Set<string>;
  waitingReasonCode?: string;
};

const DEFAULT_LEASE_TTL_MS = 290_000;
const MIN_LEASE_TTL_MS = 1_000;
const MAX_LEASE_TTL_MS = 300_000;

function isPlainLetter(letter: InboxLetter): boolean {
  return (
    !letter.hasOverride &&
    (letter.deliveryKind === undefined || letter.deliveryKind === "plain")
  );
}

function inferKind(
  explicit: DeliveryKind | undefined,
  source: string,
  scope: string,
): DeliveryKind {
  if (explicit && explicit !== "plain") return explicit;
  const s = source.toLowerCase();
  const sc = scope.toLowerCase();
  if (s === "plan" || s === "prepare" || sc.startsWith("plan:")) return "plan";
  if (s === "schedule" || sc.startsWith("schedule:")) return "schedule";
  if (s === "action" || sc.startsWith("action:")) return "action";
  if (s === "command" || s === "internal" || sc.startsWith("command:")) {
    return "command";
  }
  return explicit ?? "plain";
}

function looksLikeJsonOrInstructions(text: string): boolean {
  const t = text.trim();
  const unwrapped =
    t.startsWith("```") && t.endsWith("```") && t.includes("\n")
      ? t.slice(t.indexOf("\n") + 1, -3).trim()
      : t;
  if (unwrapped.startsWith("{") || unwrapped.startsWith("[")) {
    try {
      const parsed = JSON.parse(unwrapped);
      if (parsed && typeof parsed === "object") return true;
    } catch {
      // Plain text starting with brace.
    }
  }
  const lower = t.toLowerCase();
  return (
    lower.includes("<instructions>") ||
    lower.includes("<system>") ||
    lower.startsWith("system:") ||
    lower.startsWith("instructions:")
  );
}

function sameBinding(a: Binding, b: Binding): boolean {
  return (
    a.subscriptionId === b.subscriptionId &&
    (a.profileId ?? "") === (b.profileId ?? "") &&
    (a.machineId ?? "") === (b.machineId ?? "")
  );
}

/** `worker` answers for the server: a letter it can deliver is answered when the tab looks at it. */
export function fakeInbox(worker?: (text: string) => string) {
  const boxes = new Map<string, StoredBox>();
  const sentBodies: Record<string, unknown>[] = [];
  let seq = 0;

  function boxFor(recipient: string): StoredBox {
    let b = boxes.get(recipient);
    if (!b) {
      b = { letters: [], lease: null, waiting: new Set() };
      boxes.set(recipient, b);
    }
    return b;
  }

  function jsonRes(status: number, body: unknown): Response {
    return new Response(JSON.stringify(body), {
      status,
      headers: { "Content-Type": "application/json" },
    });
  }

  const handle = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const rawUrl = typeof input === "string" ? input : input.toString();
    const url = new URL(rawUrl, "http://localhost");
    const prefix = "/api/shared/inbox/";
    if (!url.pathname.startsWith(prefix)) {
      return jsonRes(404, { error: "not found" });
    }
    const parts = url.pathname.slice(prefix.length).split("/");
    const recipient = decodeURIComponent(parts[0] ?? "");
    const action = parts[1] ?? "";
    const box = boxFor(recipient);
    const body =
      init?.body && typeof init.body === "string" ? JSON.parse(init.body) : {};

    if (action === "send") {
      sentBodies.push(body);
      const sender = body.sender ?? {
        kind: "person",
        id: "session-user",
        name: "Session User",
      };
      const existing = box.letters.find(
        (l) => l.requestId === body.id && l.sender.id === sender.id,
      );
      if (existing) {
        if (existing.text !== body.text.trim()) {
          return jsonRes(409, { error: "conflict" });
        }
        return jsonRes(200, {
          created: false,
          letter: { ...existing },
          mailboxStatus: box.lease ? "busy" : "open",
        });
      }
      seq += 1;
      const source = body.source ?? "captain";
      const scope = body.scope ?? `direct:${sender.id}`;
      const deliveryKind = inferKind(body.deliveryKind, source, scope);
      const letter: InboxLetter = {
        id: `L-${seq}`,
        requestId: body.id,
        sender,
        kind: "message",
        source,
        scope,
        receivedAt: new Date(1_700_000_000_000 + seq * 1000).toISOString(),
        text: body.text.trim(),
        unread: true,
        agentReceipt: false,
        deliveryState: "pending",
        deliveryKind,
        hasOverride: Boolean(body.hasOverride),
        ...(body.instruction !== undefined ? { instruction: body.instruction } : {}),
        binding: body.binding,
        responseText: null,
        completedAtMs: null,
        abandonedAtMs: null,
        error: null,
        attempts: 0,
      };
      box.letters.push(letter);
      return jsonRes(201, {
        created: true,
        letter: { ...letter },
        mailboxStatus: box.lease ? "busy" : "open",
      });
    }

    if (action === "claim") {
      if (box.lease) {
        return jsonRes(409, { error: "Агент занят", code: "busy" });
      }
      const pending = box.letters.filter(
        (l) => !l.agentReceipt && l.deliveryState !== "abandoned" && !box.waiting.has(l.id),
      );
      if (pending.length === 0) {
        return jsonRes(200, { claimed: false, status: "open", batch: null });
      }
      const head = pending[0]!;
      if (!sameBinding(head.binding, body.binding)) {
        return jsonRes(409, {
          error: "Профиль агента изменился",
          code: "binding_mismatch",
        });
      }
      // As the server: what it can deliver itself is not handed to a tab that asks it to.
      if (body.preferServer && (isPlainLetter(head) || head.instruction !== undefined)) {
        return jsonRes(200, { claimed: false, status: "open", batch: null });
      }
      const chosen = [head];
      const claimId = `claim-${++seq}`;
      const ttlMs = Math.min(
        MAX_LEASE_TTL_MS,
        Math.max(MIN_LEASE_TTL_MS, Number(body.ttlMs ?? DEFAULT_LEASE_TTL_MS)),
      );
      for (const l of chosen) {
        l.deliveryState = "claimed";
        l.attempts += 1;
      }
      box.waitingReasonCode = undefined;
      box.lease = {
        claimId,
        letterIds: chosen.map((l) => l.id),
        binding: head.binding,
        scope: head.scope,
        claimedAtMs: Date.now(),
        expiresAtMs: Date.now() + ttlMs,
      };
      return jsonRes(200, {
        claimed: true,
        status: "busy",
        batch: {
          claimId,
          expiresAtMs: box.lease.expiresAtMs,
          binding: head.binding,
          scope: head.scope,
          letters: chosen.map((l) => ({ ...l })),
        },
      });
    }

    if (action === "complete") {
      if (!box.lease || box.lease.claimId !== body.claimId) {
        return jsonRes(409, { error: "invalid claim" });
      }
      if (!sameBinding(box.lease.binding, body.binding)) {
        return jsonRes(409, { error: "binding mismatch" });
      }
      const now = Date.now();
      for (const lid of box.lease.letterIds) {
        const l = box.letters.find((x) => x.id === lid);
        if (l) {
          l.deliveryState = "completed";
          l.agentReceipt = true;
          l.responseText = body.responseText;
          l.completedAtMs = now;
          l.error = null;
        }
      }
      const letterIds = box.lease.letterIds;
      box.lease = null;
      box.waitingReasonCode = undefined;
      return jsonRes(200, {
        status: "open",
        letterIds,
        responseText: body.responseText,
        completedAtMs: now,
      });
    }

    if (action === "fail") {
      if (!box.lease || box.lease.claimId !== body.claimId) {
        return jsonRes(409, { error: "invalid claim" });
      }
      const lease = box.lease;
      box.lease = null;
      // As the server does: the letters go back to the queue and are tried later.
      if (body.ambiguous !== false) for (const lid of lease.letterIds) box.waiting.add(lid);
      box.waitingReasonCode =
        typeof body.reasonCode === "string" && body.reasonCode.startsWith("owner_action_")
          ? body.reasonCode
          : undefined;
      for (const lid of lease.letterIds) {
        const l = box.letters.find((x) => x.id === lid);
        if (l && !l.agentReceipt) {
          l.deliveryState = "pending";
          l.error = null;
        }
      }
      return jsonRes(200, {
        status: "open",
        letterIds: lease.letterIds,
        reason: body.reason,
      });
    }

    if (action === "read") {
      const targetIds = new Set<string>(body.ids ?? []);
      for (const l of box.letters) {
        if (body.all || targetIds.has(l.id)) {
          l.unread = false;
        }
      }
      const unreadCount = box.letters.filter((l) => l.unread).length;
      return jsonRes(200, { unreadCount });
    }

    if (action === "page") {
      const limit = Number(url.searchParams.get("limit") ?? "20");
      const scopeFilter = url.searchParams.get("scope");
      const reversed = [...box.letters].reverse();
      const conversation: ConversationTurn[] = [];
      for (const l of box.letters) {
        if (
          l.deliveryState !== "completed" ||
          l.responseCompacted ||
          !l.responseText ||
          !isPlainLetter(l) ||
          l.sender.kind !== "person" ||
          !["captain", "direct"].includes(l.source.toLowerCase()) ||
          (scopeFilter && l.scope !== scopeFilter) ||
          looksLikeJsonOrInstructions(l.text) ||
          looksLikeJsonOrInstructions(l.responseText)
        ) {
          continue;
        }
        conversation.push(
          {
            letterId: l.id,
            role: "user",
            text: l.text,
            at: l.receivedAt,
            senderId: l.sender.id,
            scope: l.scope,
          },
          {
            letterId: l.id,
            role: "assistant",
            text: l.responseText,
            at: new Date(l.completedAtMs ?? Date.now()).toISOString(),
            senderId: l.sender.id,
            scope: l.scope,
          },
        );
      }
      const status = box.lease ? "busy" : "open";
      const head =
        status === "open"
          ? box.letters.find((l) => !l.agentReceipt && l.deliveryState === "pending" && !box.waiting.has(l.id))
          : undefined;
      const page: InboxPage = {
        recipientId: recipient,
        status,
        letters: reversed.slice(0, limit).map((l) => ({ ...l })),
        total: box.letters.length,
        unreadCount: box.letters.filter((l) => l.unread).length,
        pendingCount: box.letters.filter(
          (l) => l.deliveryState === "pending" || l.deliveryState === "claimed",
        ).length,
        abandonedCount: box.letters.filter(
          (l) => l.deliveryState === "abandoned",
        ).length,
        more: reversed.length > limit,
        activeLease: box.lease
          ? {
              letterIds: box.lease.letterIds,
              binding: box.lease.binding,
              scope: box.lease.scope,
              claimedAtMs: box.lease.claimedAtMs,
              expiresAtMs: box.lease.expiresAtMs,
            }
          : null,
        headPending: head ? { id: head.id, binding: head.binding } : null,
        ...(status === "open" && box.waitingReasonCode
          ? { waitingReasonCode: box.waitingReasonCode }
          : {}),
        conversation: conversation.slice(-20),
      };
      return jsonRes(200, page);
    }

    if (action === "letter") {
      const lid = decodeURIComponent(parts[2] ?? "");
      const l = box.letters.find((x) => x.id === lid);
      if (!l) return jsonRes(404, { error: "not found" });
      if (worker && !box.lease && l.deliveryState === "pending" && (isPlainLetter(l) || l.instruction !== undefined)) {
        Object.assign(l, { deliveryState: "completed", agentReceipt: true, responseText: worker(l.text), completedAtMs: Date.now() });
      }
      return jsonRes(200, {
        id: l.id,
        deliveryState: l.deliveryState,
        responseText: l.responseText,
        error: l.error,
        mailboxStatus: box.lease ? "busy" : "open",
      });
    }

    return jsonRes(404, { error: "unknown action" });
  };

  return { boxes, sentBodies, handle };
}
