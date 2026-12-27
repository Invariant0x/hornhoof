import { afterEach, expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { createInbox } from "../ui/web/delivery";

// §29: the inbox keeps a reason's stable code next to its text; the server is told the code.

const directory = (online = true): Directory =>
  ({
    members: [{ id: "nav", name: "Nav", role: "Navigator", kind: "agent", subscriptionId: "sub-1", machineId: "local" }],
    subscriptions: [{ id: "sub-1", profileId: "prof-1", name: "Main", provider: "Codex", ownerId: "captain", machineId: "local", enabled: true }],
    machines: [{ id: "local", name: "Bridge", platform: "linux", online }],
  }) as unknown as Directory;

const binding = { subscriptionId: "sub-1", profileId: "prof-1", machineId: "local" };
const plain = {
  id: "L-1", requestId: "r-1", sender: { kind: "person", id: "captain", name: "Captain" }, kind: "direct", source: "captain",
  scope: "direct:captain", receivedAt: "2026-12-20T00:00:00Z", text: "Hello", agentReceipt: false,
  deliveryState: "pending", binding, responseText: null, completedAtMs: null, attempts: 0,
};
const page = { recipientId: "nav", status: "open", letters: [plain], total: 1, pendingCount: 1, more: false, activeLease: null, conversation: [] };

/** A mailbox that gives one claim and records what `/fail` is told. */
function mailbox(letter: object = plain) {
  const fails: Record<string, unknown>[] = [];
  let claimed = false;
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: unknown, init?: RequestInit) => {
      const path = new URL(String(input), "http://x").pathname;
      const json = (body: unknown) => Response.json(body);
      if (path.endsWith("/send")) return json({ created: true, letter, mailboxStatus: "open" });
      if (path.endsWith("/claim")) {
        if (claimed) return json({ claimed: false, status: "open", batch: null });
        claimed = true;
        return json({ claimed: true, status: "busy", batch: { claimId: "c-1", expiresAtMs: 9e12, binding, scope: "direct:captain", letters: [letter] } });
      }
      if (path.endsWith("/fail")) {
        fails.push(JSON.parse(String(init?.body)));
        return json({ status: "blocked", letterIds: ["L-1"], reason: "x" });
      }
      return json(page);
    }),
  );
  return fails;
}

afterEach(() => vi.unstubAllGlobals());

test("an empty answer is reported with its code next to its text", async () => {
  const fails = mailbox();
  const inbox = createInbox({ directory: () => directory(), ask: async () => "  " });
  await inbox.deliver({ hasOverride: true, id: "r-1", recipientId: "nav", entry: "Hello", history: [] }).catch(() => undefined);
  expect(fails).toHaveLength(1);
  expect(fails[0]).toMatchObject({ reason: "The agent returned an empty answer", reasonCode: "empty_reply", ambiguous: true });
  inbox.dispose();
});

test("a binding that is unavailable before sending is reported with the code of its cause", async () => {
  const fails = mailbox();
  let online = true;
  const inbox = createInbox({
    directory: () => directory(online),
    ask: async () => "never asked",
  });
  // The machine goes offline between the claim and the call.
  const realFetch = globalThis.fetch;
  vi.stubGlobal("fetch", async (input: unknown, init?: RequestInit) => {
    const res = await realFetch(input as RequestInfo, init);
    if (String(input).endsWith("/claim")) online = false;
    return res;
  });
  await inbox.deliver({ hasOverride: true, id: "r-1", recipientId: "nav", entry: "Hello", history: [] }).catch(() => undefined);
  expect(fails[0]).toMatchObject({ reason: "The agent's machine is offline", reasonCode: "machine_offline", ambiguous: false });
  inbox.dispose();
});

test("a letter only this tab can deliver goes back to the queue when the work is paused before it is sent", async () => {
  const fails = mailbox({ ...plain, hasOverride: true });
  const inbox = createInbox({ directory: () => directory(), ask: async () => "never asked" });
  // The pause comes while the tab, its letter claimed, looks whether another one has been answered.
  const paused = new AbortController();
  const realFetch = globalThis.fetch;
  vi.stubGlobal("fetch", async (input: unknown, init?: RequestInit) => {
    if (String(input).includes("/letter/")) paused.abort();
    return realFetch(input as RequestInfo, init);
  });
  const sent = inbox.deliver({ hasOverride: true, id: "r-1", recipientId: "nav", entry: "Hello", history: [], signal: paused.signal });
  await expect(sent).rejects.toThrow();
  await vi.waitFor(() => expect(fails).toHaveLength(1));
  expect(fails[0]).toMatchObject({ reasonCode: "cancelled_before_send", ambiguous: false });
  inbox.dispose();
});
