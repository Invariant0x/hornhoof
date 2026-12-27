import { describe, expect, it, vi } from "vitest";
import type { Directory } from "@contract";
import { directScope, type StoredLetter } from "../../slices/shared/inbox/ui/web";
import { loadChatOf, type ChatNow } from "./officerChat";
import previewSrc from "./preview.tsx?raw";

// F08 / F54 quiet queue, real receipts on reopen (including offline agents), and safe recovery from blocked queues.

const scope = directScope("u");
const onlineDir: Directory = {
  members: [
    { id: "mira", name: "Mira", kind: "agent", role: "Officer", subscriptionId: "s" },
    { id: "kai", name: "Kai", kind: "agent", role: "Engineer", subscriptionId: "s" },
  ],
  subscriptions: [{ id: "s", name: "Main", provider: "codex", profileId: "p", machineId: "m", enabled: true, ownerId: "u" }],
  machines: [{ id: "m", name: "Mac", platform: "macOS", online: true }],
};
const offlineDir: Directory = {
  ...onlineDir,
  machines: [{ id: "m", name: "Mac", platform: "macOS", online: false }],
};

const letter = (id: string, over: Partial<StoredLetter> = {}): StoredLetter => ({
  id,
  requestId: `chat_${id}`,
  sender: { kind: "person", id: "u" },
  scope,
  text: `Message ${id}`,
  receivedAt: "2026-12-21T10:00:00Z",
  deliveryState: "pending",
  agentReceipt: false,
  responseText: null,
  ...over,
});

describe("reopen uses real inbox associations for both officer and other agents", () => {
  const host = (
    pageData: {
      conversation?: Array<{ letterId?: string; role: "user" | "assistant"; text: string; at?: string; senderId?: string; scope?: string }>;
      letters?: StoredLetter[];
      blocked?: { reason: string; letterIds: string[] } | null;
      pendingCount?: number;
    },
    directory = onlineDir,
  ): ChatNow => ({
    inbox: {
      page: vi.fn(async (_id: string, options?: { queue?: boolean }) => ({
        conversation: options?.queue ? [] : (pageData.conversation ?? []).map((r) => ({ senderId: "u", scope, ...r })),
        blocked: pageData.blocked ?? null,
        pendingCount: pageData.pendingCount ?? 0,
        letters: pageData.letters ?? [],
      })),
    },
    canLink: true,
    confirmed: true,
    owner: true,
    directory,
    officerId: "mira",
    server: { session: { user: { id: "u" } } },
    mission: { thread: undefined, serial: 1, restore: vi.fn() },
    sanitizeProjectToolReply: (text) => text,
  });

  it("restores read, delivered, and waiting messages and one taken off unanswered, in chronological order", async () => {
    const now = host({
      conversation: [
        { letterId: "l1", role: "user", text: "First", at: "2026-12-21T10:00:00Z" },
        { letterId: "l1", role: "assistant", text: "Done first", at: "2026-12-21T10:00:05Z" },
        { letterId: "l4", role: "user", text: "Fourth", at: "2026-12-21T10:03:00Z" },
        { letterId: "l4", role: "assistant", text: "Done fourth", at: "2026-12-21T10:03:05Z" },
      ],
      letters: [
        letter("l1", { receivedAt: "2026-12-21T10:00:00Z", deliveryState: "completed", agentReceipt: true, responseText: "Done first" }),
        letter("l2", { receivedAt: "2026-12-21T10:01:00Z", deliveryState: "abandoned", text: "Failed earlier" }),
        letter("l3", { receivedAt: "2026-12-21T10:02:00Z", deliveryState: "completed", agentReceipt: true, responseText: null, text: "Acked without reply" }),
        letter("l4", { receivedAt: "2026-12-21T10:03:00Z", deliveryState: "completed", agentReceipt: true, responseText: "Done fourth" }),
        letter("l5", { receivedAt: "2026-12-21T10:04:00Z", deliveryState: "pending", text: "Still waiting" }),
        letter("op", { receivedAt: "2026-12-21T09:59:00Z", deliveryState: "abandoned", deliveryKind: "opening", text: "The first officer opens the conversation" }),
        letter("cmd", { receivedAt: "2026-12-21T10:02:30Z", deliveryState: "pending", scope: "mission", deliveryKind: "command", text: "Prepare plan" }),
      ],
      pendingCount: 1,
    });

    for (const agent of ["mira", "kai"]) {
      const lines = await loadChatOf(agent, () => now);
      expect(lines.map((l) => [l.who, l.body, l.receipt]), agent).toEqual([
        ["me", "First", "read"],
        ["mira", "Done first", undefined],
        ["me", "Failed earlier", undefined],
        ["mira", "The letter was taken off processing without a retry.", undefined],
        ["me", "Acked without reply", "delivered"],
        ["me", "Fourth", "read"],
        ["mira", "Done fourth", undefined],
        ["me", "Still waiting", "deferred"],
      ]);
    }
  });

  it("batched replies mark every completed letter in the batch as read via inbox letters metadata", async () => {
    const now = host({
      conversation: [
        { letterId: "b1", role: "user", text: "Part one", at: "2026-12-21T10:00:00Z" },
        { letterId: "b2", role: "user", text: "Part two", at: "2026-12-21T10:00:01Z" },
        { letterId: "b1", role: "assistant", text: "Got both", at: "2026-12-21T10:00:05Z" },
      ],
      letters: [
        letter("b1", { deliveryState: "completed", agentReceipt: true, responseText: "Got both" }),
        letter("b2", { deliveryState: "completed", agentReceipt: true, responseText: "Got both" }),
      ],
    });
    const lines = await loadChatOf("kai", () => now);
    expect(lines.map((l) => [l.who, l.id, l.receipt])).toEqual([
      ["me", "b1", "read"],
      ["me", "b2", "read"],
      ["mira", "b1", undefined],
    ]);
  });

  it("reopening an offline agent keeps saved messages and receipts intact without asking a model", async () => {
    const now = host(
      {
        conversation: [
          { letterId: "a1", role: "user", text: "Status?", at: "2026-12-21T10:00:00Z" },
          { letterId: "a1", role: "assistant", text: "Green.", at: "2026-12-21T10:00:02Z" },
        ],
        letters: [letter("a2", { receivedAt: "2026-12-21T10:01:00Z", deliveryState: "pending", text: "Check again" })],
      },
      offlineDir,
    );
    const lines = await loadChatOf("kai", () => now);
    expect(lines.map((l) => [l.who, l.body, l.receipt])).toEqual([
      ["me", "Status?", "read"],
      ["mira", "Green.", undefined],
      ["me", "Check again", "deferred"],
    ]);
  });
});

describe("the host shows no queue complaint", () => {
  it("host preview renders no queue complaint, no unblock button, and no technical officer notice", () => {
    expect(previewSrc).not.toMatch(/unblockInbox|prepareBlocked|queueNote|officerNotice|notReadyKey|openFailed/);
    expect(previewSrc).toContain('notice=""');
  });
});
