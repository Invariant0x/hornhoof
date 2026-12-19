import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { allowStorageWrites, ApiError, subscribeStorageWait } from "#api";
import type { Directory } from "@contract";
import InboxView, {
  createInbox,
  resolveBinding,
  resolveRecipient,
  validateHierarchy,
  type Binding,
  type ConversationTurn,
  type DeliveryKind,
  type InboxLetter,
  type InboxPage,
} from "../ui/web/view";

function makeDirectory(overrides?: Partial<Directory>): Directory {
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
  blocked: {
    letterIds: string[];
    reason: string;
    blockedAtMs: number;
    binding: Binding;
    scope: string;
    canResume: boolean;
  } | null;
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

function createFakeServer() {
  const boxes = new Map<string, StoredBox>();
  let seq = 0;

  function boxFor(recipient: string): StoredBox {
    let b = boxes.get(recipient);
    if (!b) {
      b = { letters: [], lease: null, blocked: null };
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

  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const rawUrl = typeof input === "string" ? input : input.toString();
    const url = new URL(rawUrl, "http://localhost");
    const prefix = "/api/workspace/inbox/";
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
          mailboxStatus: box.blocked ? "blocked" : box.lease ? "busy" : "open",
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
        mailboxStatus: box.blocked ? "blocked" : box.lease ? "busy" : "open",
      });
    }

    if (action === "claim") {
      if (box.blocked) {
        return jsonRes(409, { error: "Ящик заблокирован", code: "blocked" });
      }
      if (box.lease) {
        return jsonRes(409, { error: "Агент занят", code: "busy" });
      }
      const pending = box.letters.filter(
        (l) => !l.agentReceipt && l.deliveryState !== "abandoned",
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
      const headPlain = isPlainLetter(head);
      const chosen: InboxLetter[] = [];
      for (const l of pending.slice(0, 16)) {
        if (
          l.deliveryState !== "pending" ||
          !sameBinding(l.binding, head.binding) ||
          l.scope !== head.scope ||
          l.sender.id !== head.sender.id ||
          (chosen.length > 0 && (!headPlain || !isPlainLetter(l)))
        ) {
          break;
        }
        chosen.push(l);
        if (!headPlain) break;
      }
      if (chosen.length === 0) {
        return jsonRes(200, { claimed: false, status: "open", batch: null });
      }
      const claimId = `claim-${++seq}`;
      const ttlMs = Math.min(
        MAX_LEASE_TTL_MS,
        Math.max(MIN_LEASE_TTL_MS, Number(body.ttlMs ?? DEFAULT_LEASE_TTL_MS)),
      );
      for (const l of chosen) {
        l.deliveryState = "claimed";
        l.attempts += 1;
      }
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
      if (body.ambiguous !== false) {
        const canResume = lease.letterIds.every((lid) => {
          const l = box.letters.find((x) => x.id === lid);
          return !l || isPlainLetter(l);
        });
        for (const lid of lease.letterIds) {
          const l = box.letters.find((x) => x.id === lid);
          if (l && !l.agentReceipt && l.deliveryState !== "abandoned") {
            l.deliveryState = "blocked";
            l.error = body.reason;
          }
        }
        box.blocked = {
          letterIds: lease.letterIds,
          reason: body.reason,
          blockedAtMs: Date.now(),
          binding: lease.binding,
          scope: lease.scope,
          canResume,
        };
        return jsonRes(200, {
          status: "blocked",
          letterIds: lease.letterIds,
          reason: body.reason,
          canResume,
        });
      }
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

    if (action === "resume") {
      if (!body.approved) return jsonRes(400, { error: "approval required" });
      const resumedIds: string[] = [];
      if (box.blocked) {
        if (!box.blocked.canResume) {
          return jsonRes(409, {
            error:
              "Нельзя возобновить спецкоманду без исходных инструкций. Снимите пакет без повтора.",
            code: "cannot_resume_specialized",
          });
        }
        for (const lid of box.blocked.letterIds) {
          const l = box.letters.find((x) => x.id === lid);
          if (l && !l.agentReceipt && l.deliveryState !== "abandoned") {
            l.deliveryState = "pending";
            l.error = null;
            resumedIds.push(lid);
          }
        }
        box.blocked = null;
      }
      return jsonRes(200, { status: "open", resumedIds });
    }

    if (action === "abandon") {
      if (!body.approved) return jsonRes(400, { error: "approval required" });
      if (box.lease) return jsonRes(409, { error: "busy", code: "busy" });
      const abandonedIds: string[] = [];
      const now = Date.now();
      const reason = body.reason ?? "Снято владельцем без повтора";
      if (box.blocked) {
        for (const lid of box.blocked.letterIds) {
          const l = box.letters.find((x) => x.id === lid);
          if (l && !l.agentReceipt && l.deliveryState !== "abandoned") {
            l.deliveryState = "abandoned";
            l.responseText = null;
            l.completedAtMs = null;
            l.abandonedAtMs = now;
            l.error = reason;
            abandonedIds.push(lid);
          }
        }
        box.blocked = null;
      }
      return jsonRes(200, { status: "open", abandonedIds, abandonedAtMs: now });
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
      const page: InboxPage = {
        recipientId: recipient,
        status: box.blocked ? "blocked" : box.lease ? "busy" : "open",
        letters: reversed.slice(0, limit).map((l) => ({ ...l })),
        total: box.letters.length,
        unreadCount: box.letters.filter((l) => l.unread).length,
        pendingCount: box.letters.filter(
          (l) => l.deliveryState === "pending" || l.deliveryState === "claimed",
        ).length,
        blockedCount: box.letters.filter((l) => l.deliveryState === "blocked")
          .length,
        abandonedCount: box.letters.filter(
          (l) => l.deliveryState === "abandoned",
        ).length,
        more: reversed.length > limit,
        blocked: box.blocked,
        activeLease: box.lease
          ? {
              letterIds: box.lease.letterIds,
              binding: box.lease.binding,
              scope: box.lease.scope,
              claimedAtMs: box.lease.claimedAtMs,
              expiresAtMs: box.lease.expiresAtMs,
            }
          : null,
        conversation: conversation.slice(-20),
      };
      return jsonRes(200, page);
    }

    if (action === "letter") {
      const lid = decodeURIComponent(parts[2] ?? "");
      const l = box.letters.find((x) => x.id === lid);
      if (!l) return jsonRes(404, { error: "not found" });
      return jsonRes(200, {
        id: l.id,
        deliveryState: l.deliveryState,
        responseText: l.responseText,
        error: l.error,
        mailboxStatus: box.blocked ? "blocked" : box.lease ? "busy" : "open",
      });
    }

    return jsonRes(404, { error: "unknown action" });
  });

  vi.stubGlobal("fetch", fetchMock);
  return { boxes, fetchMock };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("hierarchy routing", () => {
  test("advises optional managerId without hardcoded fallback and allows any direct routing", () => {
    const dir = makeDirectory();

    const toManager = resolveRecipient(dir, "nav");
    expect(toManager).toMatchObject({
      ok: true,
      mode: "manager",
      recipient: { id: "first-officer" },
    });

    // Without managerId, no hardcoded role/name fallback or autoprompt is applied
    const noManager = resolveRecipient(dir, "eng");
    expect(noManager).toMatchObject({
      ok: false,
      reason: "no_manager",
    });

    // Any direct routing is allowed regardless of hierarchy
    const direct = resolveRecipient(dir, "nav", "eng");
    expect(direct).toMatchObject({
      ok: true,
      mode: "direct",
      recipient: { id: "eng" },
    });

    const captainDirect = resolveRecipient(dir, "captain", "nav");
    expect(captainDirect).toMatchObject({
      ok: true,
      mode: "direct",
      recipient: { id: "nav" },
    });

    expect(resolveRecipient(dir, "nav", "nav")).toMatchObject({
      ok: false,
      reason: "self",
    });
  });

  test("rejects cycles in Member.managerId", () => {
    const dir = makeDirectory({
      members: [
        { id: "a", name: "A", role: "Dev", kind: "agent", managerId: "b" },
        { id: "b", name: "B", role: "Lead", kind: "agent", managerId: "a" },
      ],
    });
    expect(validateHierarchy(dir)).toMatchObject({ ok: false });
    expect(resolveRecipient(dir, "a")).toMatchObject({
      ok: false,
      reason: "cycle",
    });
  });
});

describe("inbox delivery controller", () => {
  test("starts first message immediately, aggregates compatible queued messages, and isolates conversations", async () => {
    createFakeServer();
    const dir = makeDirectory();
    let releaseFirst!: (text: string) => void;
    const calls: { id: string; entry: string }[] = [];

    const ask = vi.fn((id: string, entry: string) => {
      calls.push({ id, entry });
      if (calls.length === 1) {
        return new Promise<string>((resolve) => {
          releaseFirst = resolve;
        });
      }
      return Promise.resolve(`Reply for: ${entry}`);
    });

    const inbox = createInbox({ directory: () => dir, ask });

    const p1 = inbox.deliver({
      id: "d1",
      recipientId: "nav",
      entry: "First",
      history: [],
      scope: "conv-A",
    });

    // Wait for first message to start immediately
    await vi.waitFor(() => expect(calls.length).toBe(1));
    expect(calls[0]?.entry).toBe("First");

    // Queue two compatible messages (conv-A) and one independent conversation (conv-B)
    const p2 = inbox.deliver({
      id: "d2",
      recipientId: "nav",
      entry: "Second A",
      history: [{ role: "user", text: "First" }],
      scope: "conv-A",
    });
    const p3 = inbox.deliver({
      id: "d3",
      recipientId: "nav",
      entry: "Third A",
      history: [{ role: "user", text: "Second A" }],
      scope: "conv-A",
    });
    const p4 = inbox.deliver({
      id: "d4",
      recipientId: "nav",
      entry: "Separate B",
      history: [],
      scope: "conv-B",
    });

    // Give sends time to hit server while d1 holds lease
    await new Promise((r) => setTimeout(r, 20));
    expect(calls.length).toBe(1);

    releaseFirst("Done 1");

    const [r1, r2, r3, r4] = await Promise.all([p1, p2, p3, p4]);
    expect(r1).toBe("Done 1");
    expect(r2).toBe("Reply for: Second A\n\nThird A");
    expect(r3).toBe("Reply for: Second A\n\nThird A");
    expect(r4).toBe("Reply for: Separate B");
    expect(calls.map((c) => c.entry)).toEqual([
      "First",
      "Second A\n\nThird A",
      "Separate B",
    ]);

    // Idempotent replay of completed delivery does not invoke ask again
    const replay = await inbox.deliver({
      id: "d1",
      recipientId: "nav",
      entry: "First",
      history: [],
      scope: "conv-A",
    });
    expect(replay).toBe("Done 1");
    expect(calls.length).toBe(3);

    inbox.dispose();
  });

  test("gives a batch of several letters one stable request id, whatever their order", async () => {
    createFakeServer();
    const dir = makeDirectory();
    const seen: Array<string | undefined> = [];
    let release!: (text: string) => void;
    const ask = vi.fn(
      (_id: string, entry: string, _h: unknown, _s?: AbortSignal, letter?: { requestId: string }) => {
        seen.push(letter?.requestId);
        if (seen.length === 1) return new Promise<string>((resolve) => (release = resolve));
        return Promise.resolve(`Reply for: ${entry}`);
      },
    );
    const inbox = createInbox({ directory: () => dir, ask });
    const first = inbox.deliver({ id: "b0", recipientId: "nav", entry: "First", history: [], scope: "c" });
    await vi.waitFor(() => expect(seen.length).toBe(1));
    const two = inbox.deliver({ id: "b2", recipientId: "nav", entry: "Two", history: [], scope: "c" });
    const one = inbox.deliver({ id: "b1", recipientId: "nav", entry: "One", history: [], scope: "c" });
    release("ok");
    await Promise.all([first, two, one]);
    expect(seen[0]).toBe("b0");
    const key = seen[1] ?? "";
    expect(key).toMatch(/^batch-[0-9a-f]{64}$/);
    expect(key.length).toBeLessThanOrEqual(80);
    inbox.dispose();
    // the same two letters in the other order give the same key
    const bytes = new TextEncoder().encode(["b1", "b2"].sort().join("\n"));
    const hash = Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)), (b) =>
      b.toString(16).padStart(2, "0"),
    ).join("");
    expect(key).toBe(`batch-${hash}`);
  });

  test("queues pending and rejects without fake completion or auto-shift when agent unavailable", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    const ask = vi.fn(() => Promise.resolve("should not run"));

    expect(resolveBinding(dir, "eng")).toMatchObject({ available: false });

    const inbox = createInbox({ directory: () => dir, ask });
    await expect(
      inbox.deliver({
        id: "u1",
        recipientId: "eng",
        entry: "Check boilers",
        history: [],
      }),
    ).rejects.toThrow(/очеред/i);

    expect(ask).not.toHaveBeenCalled();
    const box = server.boxes.get("eng");
    expect(box?.letters).toHaveLength(1);
    expect(box?.letters[0]?.deliveryState).toBe("pending");
    expect(box?.letters[0]?.binding.subscriptionId).toBe("sub-2");
    inbox.dispose();
  });

  test("blocks on ambiguous failure without silent retry until explicit resume", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    let attempt = 0;
    const ask = vi.fn(async () => {
      attempt += 1;
      if (attempt === 1) throw new Error("Provider link dropped");
      return "Recovered response";
    });

    const inbox = createInbox({ directory: () => dir, ask });

    await expect(
      inbox.deliver({
        id: "f1",
        recipientId: "nav",
        entry: "Plot jump",
        history: [],
      }),
    ).rejects.toThrow("Provider link dropped");

    expect(server.boxes.get("nav")?.blocked).not.toBeNull();
    expect(server.boxes.get("nav")?.letters[0]?.agentReceipt).toBe(false);

    // Subsequent delivery must not silently retry while blocked
    await expect(
      inbox.deliver({
        id: "f2",
        recipientId: "nav",
        entry: "Follow-up",
        history: [],
      }),
    ).rejects.toThrow(/заблокирован/i);
    expect(ask).toHaveBeenCalledTimes(1);

    // Explicit resume unblocks and processes pending letters
    const resumed = await inbox.resume("nav");
    expect(resumed.status).toBe("open");
    expect(ask).toHaveBeenCalledTimes(2);
    expect(server.boxes.get("nav")?.letters[0]?.deliveryState).toBe("completed");
    expect(server.boxes.get("nav")?.letters[0]?.responseText).toBe(
      "Recovered response",
    );
    inbox.dispose();
  });

  test("does not confirm letter if profile binding shifts mid-flight", async () => {
    const server = createFakeServer();
    let dir = makeDirectory();
    let finishAsk!: (text: string) => void;
    const ask = vi.fn(
      () =>
        new Promise<string>((resolve) => {
          finishAsk = resolve;
        }),
    );

    const inbox = createInbox({ directory: () => dir, ask });
    const p = inbox.deliver({
      id: "shift-1",
      recipientId: "nav",
      entry: "Course check",
      history: [],
    });

    await vi.waitFor(() => expect(ask).toHaveBeenCalledTimes(1));

    // Shift recipient profile while request is in-flight
    dir = makeDirectory({
      subscriptions: [
        {
          id: "sub-1",
          profileId: "prof-CHANGED",
          name: "Main",
          provider: "Codex",
          ownerId: "captain",
          machineId: "local",
          enabled: true,
        },
      ],
    });
    finishAsk("Late reply");

    await expect(p).rejects.toThrow(/изменились/i);
    expect(server.boxes.get("nav")?.letters[0]?.agentReceipt).toBe(false);
    expect(server.boxes.get("nav")?.blocked).not.toBeNull();
    inbox.dispose();
  });

  test("prevents simultaneous tabs from processing the same batch", async () => {
    createFakeServer();
    const dir = makeDirectory();
    let releaseTabA!: (text: string) => void;
    const askA = vi.fn(
      () =>
        new Promise<string>((resolve) => {
          releaseTabA = resolve;
        }),
    );
    const askB = vi.fn(async () => "Tab B should not run");

    const tabA = createInbox({ directory: () => dir, ask: askA, pollMs: 25 });
    const tabB = createInbox({ directory: () => dir, ask: askB, pollMs: 25 });

    const pA = tabA.deliver({
      id: "same-1",
      recipientId: "nav",
      entry: "Hold speed",
      history: [],
    });
    await vi.waitFor(() => expect(askA).toHaveBeenCalledTimes(1));

    // Tab B replays the same delivery while Tab A holds the lease
    const pB = tabB.deliver({
      id: "same-1",
      recipientId: "nav",
      entry: "Hold speed",
      history: [],
    });

    await new Promise((r) => setTimeout(r, 60));
    expect(askB).not.toHaveBeenCalled();

    releaseTabA("Holding 12 knots");
    const [rA, rB] = await Promise.all([pA, pB]);
    expect(rA).toBe("Holding 12 knots");
    expect(rB).toBe("Holding 12 knots");
    expect(askB).not.toHaveBeenCalled();

    tabA.dispose();
    tabB.dispose();
  });

  test("delivers directly for explicit recipientId from captain or crew member without private prompts", async () => {
    const server = createFakeServer();
    const dir = makeDirectory({
      members: [
        { id: "captain", name: "Капитан", role: "Капитан", kind: "human" },
        {
          id: "nav",
          name: "Штурман",
          role: "Навигатор",
          kind: "agent",
          subscriptionId: "sub-1",
          machineId: "local",
          prompt: "PRIVATE_SYSTEM_PROMPT",
          customSkills: [{ id: "s1", label: "S", instruction: "SECRET" }],
        },
        {
          id: "peer",
          name: "Радист",
          role: "Связь",
          kind: "agent",
          subscriptionId: "sub-1",
          machineId: "local",
          prompt: "PEER_PRIVATE_PROMPT",
        },
      ],
    });
    const ask = vi.fn(async (_id: string, entry: string) => `Ack: ${entry}`);
    const inbox = createInbox({ directory: () => dir, ask });

    const rCap = await inbox.deliver({
      id: "cap-1",
      recipientId: "nav",
      senderId: "captain",
      entry: "Plot north course",
      history: [],
    });
    expect(rCap).toBe("Ack: Plot north course");

    const rCrew = await inbox.deliver({
      id: "crew-1",
      recipientId: "nav",
      senderId: "peer",
      entry: "Share beacon frequency",
      history: [{ role: "user", text: "Ping" }],
    });
    expect(rCrew).toBe("Ack: Share beacon frequency");

    // Verify no private prompt/customSkills leaked into /send requests
    const sendBodies = server.fetchMock.mock.calls
      .filter(([u]) => String(u).endsWith("/send"))
      .map(([, init]) => String(init?.body ?? ""));
    expect(sendBodies.length).toBe(2);
    for (const raw of sendBodies) {
      expect(raw).not.toContain("PRIVATE_SYSTEM_PROMPT");
      expect(raw).not.toContain("PEER_PRIVATE_PROMPT");
      expect(raw).not.toContain("SECRET");
    }

    inbox.dispose();
  });

  test("validates agent IDs and rejects non-public history entries", async () => {
    createFakeServer();
    const dir = makeDirectory();
    const ask = vi.fn(async () => "ok");
    const inbox = createInbox({ directory: () => dir, ask });

    await expect(
      inbox.deliver({
        id: "bad-1",
        recipientId: "../etc",
        entry: "Hello",
        history: [],
      }),
    ).rejects.toThrow(/получател/i);

    await expect(
      inbox.deliver({
        id: "bad-2",
        recipientId: "nav",
        senderId: "bad/sender",
        entry: "Hello",
        history: [],
      }),
    ).rejects.toThrow(/отправител/i);

    await expect(
      inbox.deliver({
        id: "bad-3",
        recipientId: "nav",
        entry: "Hello",
        history: [
          {
            role: "system" as unknown as "user",
            text: "hidden instruction",
          },
        ],
      }),
    ).rejects.toThrow(/публичные/i);

    expect(ask).not.toHaveBeenCalled();
    inbox.dispose();
  });

  test("cancelling in-flight delivery aborts without confirming agent receipt", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    const ctrl = new AbortController();
    const ask = vi.fn(
      (_id: string, _entry: string, _history: readonly unknown[], signal?: AbortSignal) =>
        new Promise<string>((_resolve, reject) => {
          signal?.addEventListener("abort", () => reject(new Error("Aborted")), {
            once: true,
          });
        }),
    );

    const inbox = createInbox({ directory: () => dir, ask });
    const p = inbox.deliver({
      id: "cancel-1",
      recipientId: "nav",
      entry: "Long task",
      history: [],
      signal: ctrl.signal,
    });

    await vi.waitFor(() => expect(ask).toHaveBeenCalledTimes(1));
    ctrl.abort();

    await expect(p).rejects.toThrow(/отменен|Aborted/i);
    await vi.waitFor(() =>
      expect(server.boxes.get("nav")?.blocked).not.toBeNull(),
    );
    expect(server.boxes.get("nav")?.letters[0]?.agentReceipt).toBe(false);
    inbox.dispose();
  });

  test("replaying an old completed letter with compacted response does not re-run ask", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    const ask = vi.fn(async () => "Initial reply");
    const inbox = createInbox({ directory: () => dir, ask });

    const first = await inbox.deliver({
      id: "old-1",
      recipientId: "nav",
      entry: "Archive me",
      history: [],
    });
    expect(first).toBe("Initial reply");

    // Simulate server compacting the old completed response body
    const stored = server.boxes.get("nav")?.letters[0];
    if (stored) {
      stored.responseText = null;
      stored.responseCompacted = true;
    }

    // Fresh controller without local recentResults cache replays the same id
    const freshInbox = createInbox({ directory: () => dir, ask });
    const replayed = await freshInbox.deliver({
      id: "old-1",
      recipientId: "nav",
      entry: "Archive me",
      history: [],
    });
    expect(replayed).toBe("");
    expect(ask).toHaveBeenCalledTimes(1);

    inbox.dispose();
    freshInbox.dispose();
  });

  test("abandons failed specialized command without blind resume, replay, or losing pending letters", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    let calls = 0;
    const ask = vi.fn(async (_id: string, entry: string) => {
      calls += 1;
      if (calls === 1) throw new Error("Provider timeout");
      return `Reply: ${entry}`;
    });

    const inbox = createInbox({ directory: () => dir, ask });

    await expect(
      inbox.deliver({
        id: "plan-1",
        recipientId: "first-officer",
        entry: "Prepare plan",
        history: [],
        deliveryKind: "plan",
        hasOverride: true,
      }),
    ).rejects.toThrow("Provider timeout");
    expect(ask).toHaveBeenCalledWith(
      "first-officer",
      "Prepare plan",
      [],
      expect.any(AbortSignal),
      { requestId: "plan-1", hasOverride: true },
    );

    // Queue another plain letter while blocked
    await expect(
      inbox.deliver({
        id: "chat-2",
        recipientId: "first-officer",
        entry: "Quick status",
        history: [],
      }),
    ).rejects.toThrow(/заблокирован/i);

    // Blind resume of specialized command is rejected
    await expect(inbox.resume("first-officer")).rejects.toThrow(/спецкоманду/i);
    expect(ask).toHaveBeenCalledTimes(1);

    // Explicit abandon clears block without calling ask or faking response
    const abandoned = await inbox.abandon("first-officer");
    expect(abandoned.status).toBe("open");
    expect(abandoned.abandonedIds).toHaveLength(1);
    expect(ask).toHaveBeenCalledTimes(1);

    // Second abandon is idempotent
    const abandonedAgain = await inbox.abandon("first-officer");
    expect(abandonedAgain.abandonedIds).toEqual([]);

    // Replaying abandoned ID does not re-run ask; conflicting text fails with 409
    await expect(
      inbox.deliver({
        id: "plan-1",
        recipientId: "first-officer",
        entry: "Prepare plan",
        history: [],
        deliveryKind: "plan",
      }),
    ).rejects.toThrow(/снято/i);
    await expect(
      inbox.deliver({
        id: "plan-1",
        recipientId: "first-officer",
        entry: "Changed text",
        history: [],
      }),
    ).rejects.toThrow();
    expect(ask).toHaveBeenCalledTimes(1);

    // Exact original record preserved as abandoned without agentReceipt or response
    const p = await inbox.page("first-officer");
    const planRecord = p.letters.find((l) => l.requestId === "plan-1");
    expect(planRecord).toMatchObject({
      text: "Prepare plan",
      deliveryState: "abandoned",
      agentReceipt: false,
      responseText: null,
    });
    expect(p.abandonedCount).toBe(1);
    expect(p.pendingCount).toBe(1);
    expect(p.conversation).toEqual([]);

    // Remaining pending plain letter is NOT lost and completes on next deliver
    const nextReply = await inbox.deliver({
      id: "chat-3",
      recipientId: "first-officer",
      entry: "Second note",
      history: [],
    });
    expect(nextReply).toBe("Reply: Quick status\n\nSecond note");
    expect(ask).toHaveBeenCalledTimes(2);
    expect(server.boxes.get("first-officer")?.letters.find((l) => l.requestId === "chat-2")?.deliveryState).toBe("completed");

    inbox.dispose();
  });

  test("never combines plan/action directives with plain letters and blocks orphaned specialized commands after reload", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    let releaseFirst!: (text: string) => void;
    const entries: string[] = [];
    const ask = vi.fn((_id: string, entry: string) => {
      entries.push(entry);
      if (entries.length === 1) {
        return new Promise<string>((resolve) => {
          releaseFirst = resolve;
        });
      }
      return Promise.resolve(`Done: ${entry}`);
    });

    const inbox = createInbox({ directory: () => dir, ask });
    const p1 = inbox.deliver({
      id: "m1",
      recipientId: "nav",
      entry: "First plain",
      history: [],
    });
    await vi.waitFor(() => expect(entries).toHaveLength(1));

    const p2 = inbox.deliver({
      id: "act-1",
      recipientId: "nav",
      entry: "Execute action",
      history: [],
      deliveryKind: "action",
    });
    const p3 = inbox.deliver({
      id: "m2",
      recipientId: "nav",
      entry: "Second plain",
      history: [],
    });
    await new Promise((r) => setTimeout(r, 20));
    releaseFirst("OK 1");

    await Promise.all([p1, p2, p3]);
    expect(entries).toEqual(["First plain", "Execute action", "Second plain"]);

    // Simulate reload with an orphaned pending specialized command on disk (no live waiter)
    const box = server.boxes.get("nav")!;
    box.letters.push({
      id: "L-orphan",
      requestId: "orphan-plan",
      sender: { kind: "person", id: "captain", name: "Капитан" },
      kind: "message",
      source: "plan",
      scope: "direct:captain",
      receivedAt: new Date(1_700_000_099_000).toISOString(),
      text: "Prepare plan",
      unread: true,
      agentReceipt: false,
      deliveryState: "pending",
      deliveryKind: "plan",
      hasOverride: true,
      binding: { subscriptionId: "sub-1", profileId: "prof-1", machineId: "local" },
      responseText: null,
      completedAtMs: null,
      abandonedAtMs: null,
      error: null,
      attempts: 0,
    });

    const reloadedAsk = vi.fn(async () => "MUST NOT RUN");
    const reloaded = createInbox({ directory: () => dir, ask: reloadedAsk });
    await expect(
      reloaded.deliver({
        id: "m3",
        recipientId: "nav",
        entry: "Hello after reload",
        history: [],
      }),
    ).rejects.toThrow(/заблокирован|инструкции/i);
    expect(reloadedAsk).not.toHaveBeenCalled();
    expect(box.blocked?.canResume).toBe(false);

    inbox.dispose();
    reloaded.dispose();
  });

  test("respects paused state while allowing abandon and exposes filtered direct conversation via page", async () => {
    createFakeServer();
    const dir = makeDirectory();
    let isPaused = false;
    const ask = vi.fn(async (_id: string, entry: string) => {
      if (entry === "Emit JSON") return "{\"plan\":true}";
      return `Ans: ${entry}`;
    });

    const inbox = createInbox({
      directory: () => dir,
      ask,
      paused: () => isPaused,
    });

    await inbox.deliver({
      id: "c1",
      recipientId: "nav",
      entry: "Course check",
      history: [],
    });
    await inbox.deliver({
      id: "c2",
      recipientId: "nav",
      entry: "Emit JSON",
      history: [],
    });
    await inbox.deliver({
      id: "c3",
      recipientId: "nav",
      entry: "Prepare plan",
      history: [],
      deliveryKind: "plan",
    });

    // Pause blocks new deliver/resume execution without calling ask
    isPaused = true;
    await expect(
      inbox.deliver({
        id: "c4",
        recipientId: "nav",
        entry: "While paused",
        history: [],
      }),
    ).rejects.toThrow(/паузе/i);
    await expect(inbox.resume("nav")).rejects.toThrow(/паузе/i);
    // Abandon remains allowed while paused
    const ab = await inbox.abandon("nav");
    expect(ab.status).toBe("open");

    const p = await inbox.page("nav");
    expect(p.conversation.map((t) => ({ role: t.role, text: t.text }))).toEqual([
      { role: "user", text: "Course check" },
      { role: "assistant", text: "Ans: Course check" },
    ]);
    inbox.dispose();
  });

  test("handles sustained multi-sender queue over MAX_PULL_BATCH, parallel available recipient, and repeated IDs", async () => {
    createFakeServer();
    const dir = makeDirectory();
    let releaseNavFirst!: (text: string) => void;
    const navCalls: { entry: string; letter?: { requestId: string; hasOverride?: boolean } }[] = [];
    const foCalls: string[] = [];

    const ask = vi.fn(
      (
        id: string,
        entry: string,
        _history: readonly unknown[],
        _signal?: AbortSignal,
        letter?: { requestId: string; hasOverride?: boolean },
      ) => {
        if (id === "first-officer") {
          foCalls.push(entry);
          return Promise.resolve(`FO:${entry}`);
        }
        navCalls.push({ entry, letter });
        if (navCalls.length === 1) {
          return new Promise<string>((resolve) => {
            releaseNavFirst = resolve;
          });
        }
        return Promise.resolve(`NAV:${entry.split("\n\n").length}`);
      },
    );

    const inbox = createInbox({ directory: () => dir, ask, pollMs: 20 });

    // Start nav busy on message 0
    const pNav0 = inbox.deliver({
      id: "nav-0",
      recipientId: "nav",
      entry: "Hold 0",
      history: [],
      scope: "direct:captain",
    });
    await vi.waitFor(() => expect(navCalls).toHaveLength(1));

    // Queue 20 plain captain messages (> MAX_PULL_BATCH=16), a retry of nav-0 & nav-5,
    // a colleague message, and an isolated specialized override command.
    const queuedNav: Promise<string>[] = [];
    for (let i = 1; i <= 20; i += 1) {
      queuedNav.push(
        inbox.deliver({
          id: `nav-${i}`,
          recipientId: "nav",
          entry: `Msg ${i}`,
          history: [{ role: "user", text: `Prev ${i}` }],
          scope: "direct:captain",
        }),
      );
    }
    const pRetryInFlight = inbox.deliver({
      id: "nav-0",
      recipientId: "nav",
      entry: "Hold 0",
      history: [],
      scope: "direct:captain",
    });
    const pRetryQueued = inbox.deliver({
      id: "nav-5",
      recipientId: "nav",
      entry: "Msg 5",
      history: [{ role: "user", text: "Prev 5" }],
      scope: "direct:captain",
    });
    const pColleague = inbox.deliver({
      id: "col-1",
      recipientId: "nav",
      senderId: "first-officer",
      entry: "Colleague ping",
      history: [],
      scope: "direct:first-officer",
    });
    const pOverride = inbox.deliver({
      id: "ovr-1",
      recipientId: "nav",
      entry: "Override directive",
      history: [],
      scope: "direct:captain",
      deliveryKind: "command",
      hasOverride: true,
    });

    // In parallel while nav is busy, first-officer processes immediately
    const foReplies = await Promise.all([
      inbox.deliver({
        id: "fo-1",
        recipientId: "first-officer",
        entry: "Ready 1",
        history: [],
        scope: "s:1",
      }),
      inbox.deliver({
        id: "fo-2",
        recipientId: "first-officer",
        entry: "Ready 2",
        history: [],
        scope: "s:2",
      }),
    ]);
    expect(foReplies).toEqual(["FO:Ready 1", "FO:Ready 2"]);
    expect(foCalls).toEqual(["Ready 1", "Ready 2"]);
    expect(navCalls).toHaveLength(1);

    // Release nav and drain all batches (> MAX_PULL_BATCH)
    releaseNavFirst("NAV:0");
    const [r0, rRetry0, rRetry5, rCol, rOvr, ...rQueued] = await Promise.all([
      pNav0,
      pRetryInFlight,
      pRetryQueued,
      pColleague,
      pOverride,
      ...queuedNav,
    ]);
    expect(r0).toBe("NAV:0");
    expect(rRetry0).toBe("NAV:0");
    expect(rRetry5).toBe("NAV:16");
    expect(rQueued.slice(0, 16).every((r) => r === "NAV:16")).toBe(true);
    expect(rQueued.slice(16).every((r) => r === "NAV:4")).toBe(true);
    expect(rCol).toBe("NAV:1");
    expect(rOvr).toBe("NAV:1");
    // Batches: 1 (nav-0) + 16 (nav-1..16) + 4 (nav-17..20) + 1 (col-1) + 1 (ovr-1)
    expect(navCalls).toHaveLength(5);
    expect(navCalls[4]?.letter).toEqual({
      requestId: "ovr-1",
      hasOverride: true,
    });

    inbox.dispose();
  });

  test("handles two-tab busy-to-open race and mid-queue failure without rejecting completed or hanging queued waiters", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    let releaseTabA!: (text: string) => void;
    const askA = vi.fn(
      () =>
        new Promise<string>((resolve) => {
          releaseTabA = resolve;
        }),
    );
    const askB = vi.fn(async (_id: string, entry: string) => {
      if (entry === "Fail in B") {
        throw new Error("Tab B provider error");
      }
      return `B:${entry}`;
    });

    const tabA = createInbox({ directory: () => dir, ask: askA, pollMs: 20 });
    const tabB = createInbox({ directory: () => dir, ask: askB, pollMs: 20 });

    const pA = tabA.deliver({
      id: "race-1",
      recipientId: "nav",
      entry: "From A",
      history: [],
      scope: "s:a",
    });
    await vi.waitFor(() => expect(askA).toHaveBeenCalledTimes(1));

    // Intercept Tab B's /page?limit=1 right after its 409 busy on /claim so Tab A completes
    // and closes BEFORE /page?limit=1 responds (reproduces the busy->open race!).
    const baseFetch = server.fetchMock.getMockImplementation()!;
    let injectedRace = false;
    let pB2!: Promise<string>;
    let pB3!: Promise<string>;
    server.fetchMock.mockImplementation(async (input, init) => {
      const url = typeof input === "string" ? input : input.toString();
      if (!injectedRace && url.includes("/nav/page?limit=1")) {
        injectedRace = true;
        releaseTabA("Done by A");
        await pA;
        tabA.dispose();
        // Queue race-2 (will fail in Tab B) and race-3 behind it (must not hang!)
        pB2 = tabB.deliver({
          id: "race-2",
          recipientId: "nav",
          entry: "Fail in B",
          history: [],
          scope: "s:b",
        });
        pB3 = tabB.deliver({
          id: "race-3",
          recipientId: "nav",
          entry: "Queued behind fail",
          history: [],
          scope: "s:c",
        });
        await vi.waitFor(() =>
          expect(server.boxes.get("nav")?.letters).toHaveLength(3),
        );
      }
      return baseFetch(input, init);
    });

    // Tab B retries race-1 while Tab A holds the lease
    const pB1 = tabB.deliver({
      id: "race-1",
      recipientId: "nav",
      entry: "From A",
      history: [],
      scope: "s:a",
    });

    expect(await pB1).toBe("Done by A");
    await expect(pB2).rejects.toThrow("Tab B provider error");
    await expect(pB3).rejects.toThrow(/заблокирован/i);
    expect(askA).toHaveBeenCalledTimes(1);
    expect(askB).toHaveBeenCalledTimes(1);

    tabA.dispose();
    tabB.dispose();
  });

  test("excludes aborted queued waiter from batch history and prevents implicit paid call when all batch waiters abort", async () => {
    createFakeServer();
    const dir = makeDirectory();
    let releaseFirst!: (text: string) => void;
    const seenHistories: { entry: string; history: readonly unknown[] }[] = [];
    const ask = vi.fn(
      (_id: string, entry: string, history: readonly unknown[]) => {
        seenHistories.push({ entry, history });
        if (seenHistories.length === 1) {
          return new Promise<string>((resolve) => {
            releaseFirst = resolve;
          });
        }
        return Promise.resolve(`OK:${entry}`);
      },
    );

    const inbox = createInbox({ directory: () => dir, ask, pollMs: 20 });

    const p1 = inbox.deliver({
      id: "h-1",
      recipientId: "nav",
      entry: "First",
      history: [],
      scope: "s:main",
    });
    await vi.waitFor(() => expect(seenHistories).toHaveLength(1));

    const abortLast = new AbortController();
    const p2 = inbox.deliver({
      id: "h-2",
      recipientId: "nav",
      entry: "Live queued",
      history: [{ role: "user", text: "Live history" }],
      scope: "s:main",
    });
    const p3 = inbox.deliver({
      id: "h-3",
      recipientId: "nav",
      entry: "Aborted queued",
      history: [{ role: "user", text: "Stale aborted history" }],
      scope: "s:main",
      signal: abortLast.signal,
    });

    // Separate queued batch whose ONLY waiter aborts before claim
    const abortSolo = new AbortController();
    const pSolo = inbox.deliver({
      id: "h-solo",
      recipientId: "nav",
      entry: "Never send me",
      history: [],
      scope: "s:solo",
      signal: abortSolo.signal,
    });

    await new Promise((r) => setTimeout(r, 20));
    abortLast.abort();
    abortSolo.abort();
    await expect(p3).rejects.toThrow(/отменен/i);
    await expect(pSolo).rejects.toThrow(/отменен/i);

    releaseFirst("Done 1");
    expect(await p1).toBe("Done 1");
    expect(await p2).toBe("OK:Live queued\n\nAborted queued");
    // Wait briefly to confirm solo aborted batch did not trigger an implicit paid ask call
    await new Promise((r) => setTimeout(r, 30));
    expect(seenHistories).toHaveLength(2);
    expect(seenHistories[1]?.history).toEqual([
      { role: "user", text: "Live history" },
    ]);

    inbox.dispose();
  });
});

describe("inbox storage retry", () => {
  test("retries /complete after one 507 with the same claimId and reply, asking once", async () => {
    allowStorageWrites(/^\/api\/workspace\/inbox\/[^?#]+$/);
    const server = createFakeServer();
    const baseFetch = server.fetchMock.getMockImplementation()!;
    let failed = false;
    server.fetchMock.mockImplementation(async (input, init) => {
      if (String(input).endsWith("/complete") && !failed) {
        failed = true;
        return new Response(JSON.stringify({ error: "storage full" }), {
          status: 507,
          headers: { "Content-Type": "application/json" },
        });
      }
      return baseFetch(input, init);
    });
    const statuses: boolean[] = [];
    const unsubscribe = subscribeStorageWait((w) => statuses.push(w));
    const ask = vi.fn(async () => "Direct reply");
    const inbox = createInbox({ directory: () => makeDirectory(), ask });
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      const p = inbox.deliver({
        id: "retry-1",
        recipientId: "nav",
        entry: "Direct note",
        history: [],
      });
      let result: string | undefined;
      void p.then((r) => {
        result = r;
      });
      for (let i = 0; i < 5 && result === undefined; i += 1) {
        await vi.advanceTimersByTimeAsync(1000);
      }
      expect(await p).toBe("Direct reply");
    } finally {
      vi.useRealTimers();
      unsubscribe();
      inbox.dispose();
    }
    const bodies = (suffix: string) =>
      server.fetchMock.mock.calls
        .filter(([u]) => String(u).endsWith(suffix))
        .map(([, init]) => JSON.parse(String(init?.body)));
    expect(bodies("/send")).toHaveLength(1);
    const completes = bodies("/complete");
    expect(completes).toHaveLength(2);
    expect(completes[1].claimId).toBe(completes[0].claimId);
    expect(completes[1].responseText).toBe(completes[0].responseText);
    expect(completes[1].responseText).toBe("Direct reply");
    expect(ask).toHaveBeenCalledTimes(1);
    expect(statuses).toEqual([false, true, false]);
    expect(server.boxes.get("nav")?.letters[0]?.deliveryState).toBe("completed");
  });
});

describe("inbox pause", () => {
  test("a 503 paused from the chat sends the letter back to the queue, not to the owner's confirmation", async () => {
    const server = createFakeServer();
    let calls = 0;
    const ask = vi.fn(async () => {
      calls += 1;
      if (calls === 1) throw new ApiError(503, "Работа на паузе");
      return "Answer after the pause";
    });
    const inbox = createInbox({ directory: () => makeDirectory(), ask });
    await expect(
      inbox.deliver({ id: "p503", recipientId: "nav", entry: "Course check", history: [] }),
    ).rejects.toThrow(/пауз/);
    const fails = server.fetchMock.mock.calls
      .filter(([u]) => String(u).endsWith("/fail"))
      .map(([, init]) => JSON.parse(String(init?.body)));
    expect(fails).toHaveLength(1);
    expect(fails[0].ambiguous).toBe(false);
    expect(server.boxes.get("nav")?.blocked).toBeNull();
    // After the resume the same letter is delivered again without anyone confirming anything.
    const reply = await inbox.deliver({
      id: "p503",
      recipientId: "nav",
      entry: "Course check",
      history: [],
    });
    expect(reply).toBe("Answer after the pause");
    expect(ask).toHaveBeenCalledTimes(2);
    inbox.dispose();
  });

  test("a 503 that says the call was cut in flight waits for the owner: ambiguous, not requeued", async () => {
    const server = createFakeServer();
    const ask = vi.fn(async () => {
      throw new ApiError(503, "Работа на паузе. Ход прерван");
    });
    const inbox = createInbox({ directory: () => makeDirectory(), ask });
    await expect(
      inbox.deliver({ id: "cut1", recipientId: "nav", entry: "Course check", history: [] }),
    ).rejects.toThrow();
    const fails = server.fetchMock.mock.calls
      .filter(([u]) => String(u).endsWith("/fail"))
      .map(([, init]) => JSON.parse(String(init?.body)));
    expect(fails).toHaveLength(1);
    expect(fails[0].ambiguous).toBe(true);
    expect(ask).toHaveBeenCalledTimes(1);
    inbox.dispose();
  });

  test("an answer that arrives while the client knows about the pause goes to /complete, not to /fail", async () => {
    const server = createFakeServer();
    const baseFetch = server.fetchMock.getMockImplementation()!;
    let paused = false;
    server.fetchMock.mockImplementation(async (input, init) => {
      if (paused && String(input).endsWith("/complete")) {
        // The server parks the answer and refuses to confirm it until the work is resumed.
        return new Response(JSON.stringify({ error: "Работа на паузе", code: "paused", parked: true }), {
          status: 503,
          headers: { "Content-Type": "application/json" },
        });
      }
      return baseFetch(input, init);
    });
    const ask = vi.fn(async () => {
      paused = true;
      return "Paid answer";
    });
    const inbox = createInbox({ directory: () => makeDirectory(), ask, paused: () => paused });
    await expect(
      inbox.deliver({ id: "pause-1", recipientId: "nav", entry: "Course check", history: [] }),
    ).rejects.toThrow(/ответ сохранён/);
    const urls = server.fetchMock.mock.calls.map(([u]) => String(u));
    const completes = server.fetchMock.mock.calls
      .filter(([u]) => String(u).endsWith("/complete"))
      .map(([, init]) => JSON.parse(String(init?.body)));
    expect(completes).toHaveLength(1);
    expect(completes[0].responseText).toBe("Paid answer");
    expect(urls.some((u) => u.endsWith("/fail"))).toBe(false);
    expect(ask).toHaveBeenCalledTimes(1);
    inbox.dispose();
  });
});

describe("InboxView", () => {
  test("renders compact empty state without demo messages", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <InboxView />
      </LocaleProvider>,
    );
    expect(html).toContain("Выберите агента");
    expect(html).not.toContain("demo");
  });

  test("renders agent selector from directory without demo messages", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <InboxView directory={makeDirectory()} />
      </LocaleProvider>,
    );
    expect(html).toContain("Старпом");
    expect(html).toContain("Штурман");
  });
});
