import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { allowStorageWrites, ApiError, subscribeStorageWait } from "#api";
import type { Directory, Member } from "@contract";
import type { CrewReads, RouteIntent } from "../ui/web/routing";
import InboxView, {
  formatTime,
  createInbox,
  resolveBinding,
  resolveRecipient,
  validateHierarchy,
  waitingWords,
} from "../ui/web/view";
import { fakeInbox, makeDirectory } from "./fakeServer";

function createFakeServer(worker?: (text: string) => string) {
  const { boxes, handle } = fakeInbox(worker);
  const fetchMock = vi.fn(handle);
  vi.stubGlobal("fetch", fetchMock);
  return { boxes, fetchMock };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("hierarchy routing", () => {
  // The crew's own reads, as the host passes them (crew `officerOf`, `goneIds`, `activeAccount`): inbox does not
  // know who the first officer is or what makes an account active, it only asks.
  const crew: CrewReads = {
    officer: (d) => d.members.find((m) => m.id === "mira" && m.kind === "agent"),
    gone: (d) => d.members.filter((m) => m.excluded).map((m) => m.id),
    confirmed: (d, m) => {
      const sub = d.subscriptions.find((s) => s.id === m.subscriptionId);
      return Boolean(sub?.profileId && sub.enabled && d.machines.some((x) => x.online && x.id === sub.machineId));
    },
  };
  const decision: RouteIntent = { kind: "decision" };
  const gone = { at: 1, by: "captain" };

  /** A crew with an acting first officer: lead under the captain, nav under lead, cook under eng (offline). */
  function shipDirectory(change: (members: Member[]) => Member[] = (m) => m): Directory {
    const base = makeDirectory();
    const agent = (id: string, managerId?: string, subscriptionId = "sub-1"): Member => ({
      id,
      name: id,
      role: "Crew",
      kind: "agent",
      subscriptionId,
      ...(managerId ? { managerId } : {}),
    });
    return {
      ...base,
      members: change([
        { id: "captain", name: "Капитан", role: "Капитан", kind: "human" },
        { id: "bosun", name: "Боцман", role: "Боцман", kind: "human" },
        agent("mira"),
        agent("lead", "captain"),
        agent("nav", "lead"),
        agent("eng", undefined, "sub-2"),
        agent("cook", "eng"),
        agent("deck", "bosun"),
      ]),
    };
  }

  test("a clarification goes to any member but oneself, by id or as an explicit clarification", () => {
    const dir = makeDirectory();
    expect(resolveRecipient(dir, "nav", "eng")).toMatchObject({ ok: true, mode: "direct", recipient: { id: "eng" } });
    expect(resolveRecipient(dir, "nav", { kind: "clarification", to: "eng" })).toMatchObject({
      ok: true,
      mode: "direct",
      recipient: { id: "eng" },
    });
    expect(resolveRecipient(dir, "captain", "nav")).toMatchObject({ ok: true, mode: "direct", recipient: { id: "nav" } });
    expect(resolveRecipient(dir, "nav", "nav")).toMatchObject({ ok: false, reason: "self" });
    expect(resolveRecipient(dir, "nav", "nobody")).toMatchObject({ ok: false, reason: "recipient_not_found" });
  });

  test("a clarification is not sent to a member the crew has excluded", () => {
    const dir = shipDirectory((m) => m.map((x) => (x.id === "eng" ? { ...x, excluded: gone } : x)));
    expect(resolveRecipient(dir, "nav", { kind: "clarification", to: "eng" }, crew)).toMatchObject({
      ok: false,
      reason: "recipient_gone",
    });
    expect(resolveRecipient(dir, "nav", "eng", crew)).toMatchObject({ ok: false, reason: "recipient_gone" });
  });

  test("nothing is a decision unless the sender says so: no intent, no route", () => {
    expect(resolveRecipient(shipDirectory(), "nav", undefined, crew)).toMatchObject({ ok: false, reason: "no_intent" });
    expect(resolveRecipient(shipDirectory(), "nav", "  ", crew)).toMatchObject({ ok: false, reason: "no_intent" });
  });

  test("a decision goes to the confirmed direct supervisor", () => {
    expect(resolveRecipient(shipDirectory(), "nav", decision, crew)).toMatchObject({
      ok: true,
      mode: "manager",
      recipient: { id: "lead" },
      chain: ["nav", "lead"],
    });
    // A person supervisor counts as confirmed while aboard (the captain's open question, one place in routing).
    expect(resolveRecipient(shipDirectory(), "lead", decision, crew)).toMatchObject({
      ok: true,
      mode: "manager",
      recipient: { id: "captain" },
    });
  });

  test("without a confirmed supervisor a decision goes to the acting first officer", () => {
    const toMira = { ok: true, mode: "first-officer", recipient: { id: "mira" } };
    // No supervisor at all.
    expect(resolveRecipient(shipDirectory(), "eng", decision, crew)).toMatchObject({ ...toMira, chain: ["eng", "mira"] });
    // The supervisor's account is not active (its machine is offline).
    expect(resolveRecipient(shipDirectory(), "cook", decision, crew)).toMatchObject(toMira);
    // The supervisor was excluded, agent or person.
    const leadGone = shipDirectory((m) => m.map((x) => (x.id === "lead" ? { ...x, excluded: gone } : x)));
    expect(resolveRecipient(leadGone, "nav", decision, crew)).toMatchObject(toMira);
    const bosunGone = shipDirectory((m) => m.map((x) => (x.id === "bosun" ? { ...x, excluded: gone } : x)));
    expect(resolveRecipient(bosunGone, "deck", decision, crew)).toMatchObject(toMira);
    // The supervisor named in the record is not in the crew.
    const lost = shipDirectory((m) => m.filter((x) => x.id !== "bosun"));
    expect(resolveRecipient(lost, "deck", decision, crew)).toMatchObject(toMira);
  });

  test("without an acting first officer a decision has no route, and the officer does not answer itself", () => {
    const miraGone = shipDirectory((m) => m.map((x) => (x.id === "mira" ? { ...x, excluded: gone } : x)));
    expect(resolveRecipient(miraGone, "eng", decision, crew)).toMatchObject({ ok: false, reason: "no_route" });
    const miraOffline = shipDirectory((m) => m.map((x) => (x.id === "mira" ? { ...x, subscriptionId: "sub-2" } : x)));
    expect(resolveRecipient(miraOffline, "eng", decision, crew)).toMatchObject({ ok: false, reason: "no_route" });
    const noMira = shipDirectory((m) => m.filter((x) => x.id !== "mira"));
    expect(resolveRecipient(noMira, "eng", decision, crew)).toMatchObject({ ok: false, reason: "no_route" });
    expect(resolveRecipient(shipDirectory(), "mira", decision, crew)).toMatchObject({ ok: false, reason: "no_route" });
    // Without the crew's reads nothing can be confirmed: no route rather than a guess.
    expect(resolveRecipient(shipDirectory(), "nav", decision)).toMatchObject({ ok: false, reason: "no_route" });
  });

  test("rejects cycles in Member.managerId", () => {
    const dir = makeDirectory({
      members: [
        { id: "a", name: "A", role: "Dev", kind: "agent", managerId: "b" },
        { id: "b", name: "B", role: "Lead", kind: "agent", managerId: "a" },
      ],
    });
    expect(validateHierarchy(dir)).toMatchObject({ ok: false });
    expect(resolveRecipient(dir, "a", decision, crew)).toMatchObject({
      ok: false,
      reason: "cycle",
    });
    expect(resolveRecipient(dir, "nobody", decision, crew)).toMatchObject({ ok: false, reason: "sender_not_found" });
  });
});

describe("inbox delivery controller", () => {
  test("gives its claim back when the page goes away", async () => {
    createFakeServer();
    const served = globalThis.fetch;
    const given: RequestInit[] = [];
    vi.stubGlobal("fetch", (url: string, init?: RequestInit) => {
      if (url.endsWith("/nav/fail") && init) given.push(init);
      return served(url, init);
    });
    let leave!: (event: unknown) => void;
    vi.stubGlobal("addEventListener", (type: string, listener: (event: unknown) => void) => {
      if (type === "pagehide") leave = listener;
    });
    const ask = vi.fn(() => new Promise<string>(() => undefined));
    const inbox = createInbox({ directory: () => makeDirectory(), ask });
    const sent = inbox.deliver({ hasOverride: true, id: "g1", recipientId: "nav", entry: "Hello", history: [], scope: "c" });
    sent.catch(() => undefined);
    await vi.waitFor(() => expect(ask).toHaveBeenCalled());

    leave({ persisted: true });
    expect(given).toHaveLength(0);
    leave({ persisted: false });
    expect(given).toHaveLength(1);
    expect(given[0]?.keepalive).toBe(true);
    expect(JSON.parse(String(given[0]?.body))).toMatchObject({ ambiguous: true });
    inbox.dispose();
  });

  test("queues pending and rejects without fake completion or auto-shift when agent unavailable", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    const ask = vi.fn(() => Promise.resolve("should not run"));

    expect(resolveBinding(dir, "eng")).toMatchObject({ available: false });

    const inbox = createInbox({ directory: () => dir, ask });
    await expect(
      inbox.deliver({
        hasOverride: true,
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

  test("after an ambiguous failure the letter waits and the next one goes on", async () => {
    const server = createFakeServer();
    let attempt = 0;
    const ask = vi.fn(async () => {
      attempt += 1;
      if (attempt === 1) throw new Error("Provider link dropped");
      return "Answer";
    });
    const inbox = createInbox({ directory: () => makeDirectory(), ask });

    await expect(
      inbox.deliver({ hasOverride: true, id: "f1", recipientId: "nav", entry: "Plot jump", history: [] }),
    ).rejects.toThrow("Provider link dropped");
    expect(server.boxes.get("nav")?.letters[0]).toMatchObject({ deliveryState: "pending", agentReceipt: false });
    expect(await inbox.deliver({ hasOverride: true, id: "f2", recipientId: "nav", entry: "Follow-up", history: [] })).toBe("Answer");
    expect(ask).toHaveBeenCalledTimes(2);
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
      hasOverride: true,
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
    expect(server.boxes.get("nav")?.letters[0]?.deliveryState).toBe("pending");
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
      hasOverride: true,
      id: "same-1",
      recipientId: "nav",
      entry: "Hold speed",
      history: [],
    });
    await vi.waitFor(() => expect(askA).toHaveBeenCalledTimes(1));

    // Tab B replays the same delivery while Tab A holds the lease
    const pB = tabB.deliver({
      hasOverride: true,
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
      hasOverride: true,
      id: "cap-1",
      recipientId: "nav",
      senderId: "captain",
      entry: "Plot north course",
      history: [],
    });
    expect(rCap).toBe("Ack: Plot north course");

    const rCrew = await inbox.deliver({
      hasOverride: true,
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
        hasOverride: true,
        id: "bad-1",
        recipientId: "../etc",
        entry: "Hello",
        history: [],
      }),
    ).rejects.toThrow(/получател/i);

    await expect(
      inbox.deliver({
        hasOverride: true,
        id: "bad-2",
        recipientId: "nav",
        senderId: "bad/sender",
        entry: "Hello",
        history: [],
      }),
    ).rejects.toThrow(/отправител/i);

    await expect(
      inbox.deliver({
        hasOverride: true,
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
      hasOverride: true,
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
      expect(server.boxes.get("nav")?.letters[0]?.deliveryState).toBe("pending"),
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
      hasOverride: true,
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
      hasOverride: true,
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

  test("never combines plan/action directives with plain letters and sets aside an orphaned specialized command after reload", async () => {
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
      hasOverride: true,
      id: "m1",
      recipientId: "nav",
      entry: "First plain",
      history: [],
    });
    await vi.waitFor(() => expect(entries).toHaveLength(1));

    const p2 = inbox.deliver({
      hasOverride: true,
      id: "act-1",
      recipientId: "nav",
      entry: "Execute action",
      history: [],
      deliveryKind: "action",
    });
    const p3 = inbox.deliver({
      hasOverride: true,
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

    const reloadedAsk = vi.fn(async (_id: string, entry: string) => `Done: ${entry}`);
    const reloaded = createInbox({ directory: () => dir, ask: reloadedAsk });
    expect(
      await reloaded.deliver({ hasOverride: true, id: "m3", recipientId: "nav", entry: "Hello after reload", history: [] }),
    ).toBe("Done: Hello after reload");
    // The command without its instruction is never asked; the letter behind it goes on.
    expect(reloadedAsk).toHaveBeenCalledTimes(1);
    expect(box.letters.find((l) => l.id === "L-orphan")?.deliveryState).toBe("pending");

    inbox.dispose();
    reloaded.dispose();
  });

  test("respects paused state and exposes filtered direct conversation via page", async () => {
    createFakeServer((text) => (text === "Emit JSON" ? "{\"plan\":true}" : `Ans: ${text}`));
    const dir = makeDirectory();
    let isPaused = false;
    const ask = vi.fn(async () => "MUST NOT RUN");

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
      hasOverride: true,
      id: "c3",
      recipientId: "nav",
      entry: "Prepare plan",
      history: [],
      deliveryKind: "plan",
    });

    // Pause blocks new execution without calling ask
    isPaused = true;
    await expect(
      inbox.deliver({
        hasOverride: true,
        id: "c4",
        recipientId: "nav",
        entry: "While paused",
        history: [],
      }),
    ).rejects.toThrow(/паузе/i);
    const p = await inbox.page("nav");
    expect(p.conversation.map((t) => ({ role: t.role, text: t.text }))).toEqual([
      { role: "user", text: "Course check" },
      { role: "assistant", text: "Ans: Course check" },
    ]);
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
      hasOverride: true,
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
          hasOverride: true,
          id: "race-2",
          recipientId: "nav",
          entry: "Fail in B",
          history: [],
          scope: "s:b",
        });
        pB3 = tabB.deliver({
          hasOverride: true,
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
      hasOverride: true,
      id: "race-1",
      recipientId: "nav",
      entry: "From A",
      history: [],
      scope: "s:a",
    });

    expect(await pB1).toBe("Done by A");
    await expect(pB2).rejects.toThrow("Tab B provider error");
    expect(await pB3).toBe("B:Queued behind fail");
    expect(askA).toHaveBeenCalledTimes(1);
    expect(askB).toHaveBeenCalledTimes(2);

    tabA.dispose();
    tabB.dispose();
  });

  test("never asks for a letter whose every sender gave up", async () => {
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
      hasOverride: true,
      id: "h-1",
      recipientId: "nav",
      entry: "First",
      history: [],
      scope: "s:main",
    });
    await vi.waitFor(() => expect(seenHistories).toHaveLength(1));

    const abortLast = new AbortController();
    const p2 = inbox.deliver({
      hasOverride: true,
      id: "h-2",
      recipientId: "nav",
      entry: "Live queued",
      history: [{ role: "user", text: "Live history" }],
      scope: "s:main",
    });
    const p3 = inbox.deliver({
      hasOverride: true,
      id: "h-3",
      recipientId: "nav",
      entry: "Aborted queued",
      history: [{ role: "user", text: "Stale aborted history" }],
      scope: "s:main",
      signal: abortLast.signal,
    });

    // Another queued letter whose ONLY waiter aborts before claim
    const abortSolo = new AbortController();
    const pSolo = inbox.deliver({
      hasOverride: true,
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
    expect(await p2).toBe("OK:Live queued");
    // Wait briefly to confirm the aborted letters did not trigger an implicit paid ask call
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
    allowStorageWrites(/^\/api\/shared\/inbox\/[^?#]+$/);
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
        hasOverride: true,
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
      inbox.deliver({ hasOverride: true, id: "p503", recipientId: "nav", entry: "Course check", history: [] }),
    ).rejects.toThrow(/пауз/);
    const fails = server.fetchMock.mock.calls
      .filter(([u]) => String(u).endsWith("/fail"))
      .map(([, init]) => JSON.parse(String(init?.body)));
    expect(fails).toHaveLength(1);
    expect(fails[0].ambiguous).toBe(false);
    // After the resume the same letter is delivered again without anyone confirming anything.
    const reply = await inbox.deliver({
      hasOverride: true,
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
      inbox.deliver({ hasOverride: true, id: "cut1", recipientId: "nav", entry: "Course check", history: [] }),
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
      inbox.deliver({ hasOverride: true, id: "pause-1", recipientId: "nav", entry: "Course check", history: [] }),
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
  test("a letter's time is written in the language of the screen, not of the browser", () => {
    expect(formatTime("2026-12-23T23:32:00Z", "ru")).toMatch(/^\d\d:32$/);
    expect(formatTime("2026-12-23T23:32:00Z", "en")).toMatch(/[AP]M$/);
  });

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
    expect(html).toMatch(/<button[^>]*aria-haspopup="listbox"[^>]*><span[^>]*>(Старпом|Штурман)</);
  });
});

describe("inbox claims refused by the server (F72-b)", () => {
  test("F72-b: a queued letter whose binding no longer matches ends the claim loop with a clear refusal instead of 409 forever", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    const ask = vi.fn(async () => "MUST NOT RUN");
    const inbox = createInbox({ directory: () => dir, ask });
    // The letter was queued while the agent had no subscription; it is bound to another subscription than the agent has now.
    const box = { letters: [] as unknown[], lease: null, waiting: new Set<string>() };
    server.boxes.set("nav", box as never);
    box.letters.push({
      id: "L-old",
      requestId: "old-1",
      sender: { kind: "person", id: "captain", name: "Капитан" },
      kind: "message",
      source: "captain",
      scope: "direct:captain",
      receivedAt: new Date(1_700_000_010_000).toISOString(),
      text: "Queued under the old subscription",
      unread: true,
      agentReceipt: false,
      deliveryState: "pending",
      deliveryKind: "plain",
      hasOverride: false,
      binding: { subscriptionId: "sub-old", profileId: "prof-old", machineId: "local" },
      responseText: null,
      completedAtMs: null,
      abandonedAtMs: null,
      error: null,
      attempts: 0,
    });
    const claims = () =>
      server.fetchMock.mock.calls.filter(
        ([u]) => String(u).endsWith("/nav/claim"),
      ).length;
    await expect(
      inbox.deliver({ hasOverride: true, id: "new-1", recipientId: "nav", entry: "Hello", history: [] }),
    ).rejects.toThrow("Профиль агента изменился");
    expect(ask).not.toHaveBeenCalled();
    expect(claims()).toBeLessThanOrEqual(4);
    // What the user keeps: the reason above (the sender sees it) and the letters still queued, none lost, none moved.
    expect(box.letters.map((l) => (l as { deliveryState: string }).deliveryState)).toEqual(["pending", "pending"]);
    const after = claims();
    await new Promise((r) => setTimeout(r, 300));
    expect(claims()).toBe(after);
    inbox.dispose();
  });

  test("F72-b: a single refused claim on an open mailbox (a race with another tab) does not end the loop and the letter is delivered", async () => {
    const server = createFakeServer();
    const dir = makeDirectory();
    const real = server.fetchMock.getMockImplementation()!;
    let refused = 0;
    server.fetchMock.mockImplementation(async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input).endsWith("/nav/claim") && refused === 0) {
        refused += 1;
        return new Response(JSON.stringify({ error: "Агент занят другой вкладкой" }), {
          status: 409,
          headers: { "Content-Type": "application/json" },
        });
      }
      return real(input, init);
    });
    const ask = vi.fn(async (_id: string, entry: string) => `Reply: ${entry}`);
    const inbox = createInbox({ directory: () => dir, ask });
    await expect(
      inbox.deliver({ hasOverride: true, id: "race-1", recipientId: "nav", entry: "Hello", history: [] }),
    ).resolves.toBe("Reply: Hello");
    expect(refused).toBe(1);
    expect(ask).toHaveBeenCalledTimes(1);
    inbox.dispose();
  });
});

describe("inbox delivery while the agent's line waits for its owner (contract 3b)", () => {
  const ownerAction = () => new ApiError(409, "owner_action_required");
  const failBodies = (server: ReturnType<typeof createFakeServer>) =>
    server.fetchMock.mock.calls
      .filter(([u]) => String(u).endsWith("/fail"))
      .map(([, init]) => JSON.parse(String(init?.body)));

  test("409 owner_action_required keeps the letter queued without an error; the line back to live sends it once", async () => {
    const server = createFakeServer();
    let calls = 0;
    const ask = vi.fn(async () => {
      calls += 1;
      if (calls === 1) throw ownerAction();
      return "Hello, captain";
    });
    const notifyOwner = vi.fn();
    const inbox = createInbox({ directory: () => makeDirectory(), ask, onOwnerAction: notifyOwner });
    let outcome: { ok: true; reply: string } | { ok: false; error: unknown } | undefined;
    void inbox
      .deliver({ hasOverride: true, id: "first-1", recipientId: "nav", entry: "Welcome aboard", history: [] })
      .then((reply) => (outcome = { ok: true, reply }), (error) => (outcome = { ok: false, error }));
    await vi.waitFor(() => expect(failBodies(server)).toHaveLength(1));
    await new Promise((r) => setTimeout(r, 30));
    // Not confirmed, not blocked, no error for the journal: the letter just waits in the queue.
    expect(failBodies(server)[0].ambiguous).toBe(false);
    expect(outcome).toBeUndefined();
    expect(notifyOwner).toHaveBeenCalledExactlyOnceWith("nav");
    const box = server.boxes.get("nav");
    expect(box?.letters[0]?.deliveryState).toBe("pending");
    expect(box?.letters[0]?.error ?? null).toBeNull();
    expect(ask).toHaveBeenCalledTimes(1);

    inbox.lineLive("nav");
    await vi.waitFor(() => expect(outcome).toEqual({ ok: true, reply: "Hello, captain" }));
    inbox.lineLive("nav");
    await new Promise((r) => setTimeout(r, 30));
    expect(ask).toHaveBeenCalledTimes(2);
    const sends = server.fetchMock.mock.calls.filter(([u]) => String(u).endsWith("/send"));
    expect(sends).toHaveLength(1);
    expect(server.boxes.get("nav")?.letters.map((l) => l.deliveryState)).toEqual(["completed"]);
    inbox.dispose();
  });

  test("a letter sent while the line waits is not tried until it is live; then each goes once", async () => {
    const server = createFakeServer();
    let calls = 0;
    const ask = vi.fn(async (_id: string, entry: string) => {
      calls += 1;
      if (calls === 1) throw ownerAction();
      return `re: ${entry}`;
    });
    const inbox = createInbox({ directory: () => makeDirectory(), ask });
    const first = inbox.deliver({ hasOverride: true, id: "w-1", recipientId: "nav", entry: "One", history: [] });
    await vi.waitFor(() => expect(failBodies(server)).toHaveLength(1));
    const second = inbox.deliver({ hasOverride: true, id: "w-2", recipientId: "nav", entry: "Two", history: [] });
    await new Promise((r) => setTimeout(r, 30));
    expect(ask).toHaveBeenCalledTimes(1);
    inbox.lineLive("nav");
    await expect(first).resolves.toContain("One");
    await expect(second).resolves.toContain("Two");
    expect(server.boxes.get("nav")?.letters.every((l) => l.deliveryState === "completed")).toBe(true);
    expect(failBodies(server)).toHaveLength(1);
    inbox.dispose();
  });

  test("live that arrives while the refused call is still in flight is not lost", async () => {
    const server = createFakeServer();
    let inbox!: ReturnType<typeof createInbox>;
    let calls = 0;
    const ask = vi.fn(async () => {
      calls += 1;
      if (calls === 1) {
        inbox.lineLive("nav");
        throw ownerAction();
      }
      return "Hello again";
    });
    inbox = createInbox({ directory: () => makeDirectory(), ask });
    await expect(
      inbox.deliver({ hasOverride: true, id: "race-1", recipientId: "nav", entry: "Welcome", history: [] }),
    ).resolves.toBe("Hello again");
    expect(ask).toHaveBeenCalledTimes(2);
    expect(failBodies(server)).toHaveLength(1);
    inbox.dispose();
  });
});

describe("inbox claims refused by the server: refusals that are not in a row (F72-b review)", () => {
  test("open → busy → open does not end the loop: the open refusals were not consecutive and the letter is delivered", async () => {
    const server = createFakeServer();
    const real = server.fetchMock.getMockImplementation()!;
    let refused = 0;
    let shownBusy = false;
    server.fetchMock.mockImplementation(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith("/nav/claim") && refused < 3) {
        refused += 1;
        return new Response(JSON.stringify({ error: "Привязка письма не совпадает" }), {
          status: 409,
          headers: { "Content-Type": "application/json" },
        });
      }
      const res = await real(input, init);
      // The second refusal meets another tab's lease: the mailbox reads busy only then.
      if (refused === 2 && !shownBusy && url.includes("/nav/page")) {
        shownBusy = true;
        const page = await res.json();
        return new Response(JSON.stringify({ ...page, status: "busy" }), {
          status: 200,
          headers: { "Content-Type": "application/json" },
        });
      }
      return res;
    });
    const ask = vi.fn(async (_id: string, entry: string) => `Reply: ${entry}`);
    const inbox = createInbox({ directory: () => makeDirectory(), ask, pollMs: 20 });
    await expect(
      inbox.deliver({ hasOverride: true, id: "obo-1", recipientId: "nav", entry: "Hello", history: [] }),
    ).resolves.toBe("Reply: Hello");
    expect(refused).toBe(3);
    expect(ask).toHaveBeenCalledTimes(1);
    inbox.dispose();
  });
});

test("a waiting letter shows its words and the names of its files, not their lines", () => {
  const line = "[[hh-file:" + "a".repeat(32) + ":39:text/markdown:crew-note.md]]";
  expect(waitingWords("Notes\n" + line)).toBe("Notes\ncrew-note.md");
  expect(waitingWords(line)).toBe("crew-note.md");
});
