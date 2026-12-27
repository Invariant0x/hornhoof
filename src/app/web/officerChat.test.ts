import { describe, expect, it, vi } from "vitest";
import type { Directory } from "@contract";
import { confirmSubscription, initialTeam, officer } from "../../slices/shared/crew/ui/web";
import { withOfficer, heldChances, holdMore, openingRequestId, resumesOfficerThread, heldDelivery, opensOfficerChat, releaseHeld } from "../../slices/shared/first-officer/ui/web";
import { directScope } from "../../slices/shared/inbox/ui/web";
import { loadChatOf, type ChatNow } from "./officerChat";
import previewSrc from "./preview.tsx?raw";

// Owner's decision: the officer's first message is the selected model's own turn, never a written line. The chat
// shows only what was said; nothing terminal on the home screen; a goal is agreed before any flight.
const linked: Directory = {
  members: [{ id: "mira", kind: "agent", name: "Mira", role: "Officer", subscriptionId: "s" }],
  subscriptions: [{ id: "s", name: "Project", ownerId: "h", provider: "codex", enabled: true, machineId: "x", profileId: "p" }],
  machines: [{ id: "x", name: "Mac", online: true, platform: "macOS" }],
};
const bare: Directory = { members: [{ id: "mira", kind: "agent", name: "Mira", role: "Officer" }], subscriptions: [], machines: [] };

function host(over: Partial<ChatNow> = {}, conversation: { role: "user" | "assistant"; text: string }[] = []) {
  const page = vi.fn(async () => ({ conversation: conversation.map((l) => ({ ...l, senderId: "u", scope: "direct:u" })) }));
  const now: ChatNow = {
    inbox: { page },
    canLink: true,
    confirmed: false,
    owner: true,
    directory: linked,
    officerId: "mira",
    server: { session: { user: { id: "u" } } },
    mission: { thread: { kind: "main" }, serial: 1, restore: vi.fn() },
    sanitizeProjectToolReply: (text) => text,
    ...over,
  };
  return { now, page };
}

describe("the officer's first words are the model's own", () => {
  it("first run without a provider: the chat is empty, no model is asked and nothing is shown as the agent's", async () => {
    const open = vi.fn(async () => "never");
    const { now, page } = host({ canLink: false, directory: bare, inbox: undefined, server: undefined, open });
    expect(await loadChatOf("mira", () => now)).toEqual([]);
    expect(page).not.toHaveBeenCalled();
    expect(open).not.toHaveBeenCalled();
  });

  it("first run with a ready model: one opening turn, and the chat does not wait for it", async () => {
    const open = vi.fn(() => new Promise<string>(() => {}));
    const { now, page } = host({ open });
    expect(await loadChatOf("mira", () => now)).toEqual([]);
    expect(page).toHaveBeenCalledTimes(1);
    expect(open).toHaveBeenCalledTimes(1);
  });

  it("an opening that did not speak leaves the chat empty, without a bubble from the agent", async () => {
    const { now } = host({ open: vi.fn(async () => "") });
    expect(await loadChatOf("mira", () => now)).toEqual([]);
    const failing = host({ open: vi.fn(async () => Promise.reject(new Error("down"))) });
    expect(await loadChatOf("mira", () => failing.now)).toEqual([]);
  });

  it("a failed read is distinct from a successful empty history and never starts a turn", async () => {
    const open = vi.fn(async () => "");
    const { now, page } = host({ open });
    page.mockRejectedValueOnce(new Error("offline"));
    await expect(loadChatOf("mira", () => now)).rejects.toThrow("offline");
    expect(open).not.toHaveBeenCalled();
    await expect(loadChatOf("mira", () => now)).resolves.toEqual([]);
  });

  // Opened by its address while the host is still starting: the thread moves on during the reading.
  it("a reading overtaken by a change is made again, never kept as an empty chat", async () => {
    const { now, page } = host({ officerId: "other" }, [{ role: "user", text: "Waiting letter" }]);
    const read = page.getMockImplementation()!;
    page.mockImplementationOnce(async () => {
      now.mission.serial += 1;
      return read();
    });
    expect((await loadChatOf("mira", () => ({ ...now, mission: { ...now.mission } }))).map((l) => l.body)).toEqual(["Waiting letter"]);
    expect(page).toHaveBeenCalledTimes(2);
  });

  it("a saved conversation asks no model: a return, a second window or a reload shows the same lines", async () => {
    const open = vi.fn(async () => "never");
    const { now } = host({ open }, [
      { role: "assistant", text: "Where to, captain?" },
      { role: "user", text: "To Mars" },
      { role: "assistant", text: "Mars it is. Why Mars?" },
    ]);
    for (let reload = 0; reload < 3; reload++) {
      const shown = await loadChatOf("mira", () => now);
      expect(shown.map((b) => b.body)).toEqual(["Where to, captain?", "To Mars", "Mars it is. Why Mars?"]);
      expect(shown.filter((b) => b.who === "mira")).toHaveLength(2);
    }
    expect(open).not.toHaveBeenCalled();
  });

  it("the Bridge and the work chat read the one saved line: the second reading finds it and asks nothing", async () => {
    const saved: { role: "user" | "assistant"; text: string }[] = [];
    const open = vi.fn(async () => {
      saved.push({ role: "assistant", text: "What do you want to reach?" });
      return "What do you want to reach?";
    });
    const { now, page } = host({ open });
    page.mockImplementation(async () => ({ conversation: saved.map((l) => ({ ...l, senderId: "u", scope: "direct:u" })) }));
    const bridge = await loadChatOf("mira", () => now);
    const workChat = await loadChatOf("mira", () => now);
    expect(bridge).toEqual([]);
    expect(workChat.map((b) => b.body)).toEqual(["What do you want to reach?"]);
    expect(open).toHaveBeenCalledTimes(1);
  });

  it("another crew member without a provider has no chat to restore, and is never opened", async () => {
    const open = vi.fn(async () => "never");
    const { now } = host({ canLink: false, directory: bare, open });
    expect(await loadChatOf("hugo", () => now)).toEqual([]);
    expect(open).not.toHaveBeenCalled();
  });

  it("opens by itself on the first run, without waiting for a model or a provider", () => {
    const first = { started: true, confirmed: false, prompted: false, hasThread: false, panelOpen: false, officer: true };
    expect(opensOfficerChat(first)).toBe(true);
    expect(opensOfficerChat({ ...first, officer: false })).toBe(false);
    expect(opensOfficerChat({ ...first, confirmed: true })).toBe(false);
    expect(opensOfficerChat({ ...first, prompted: true })).toBe(false);
    expect(opensOfficerChat({ ...first, panelOpen: true })).toBe(false);
  });
});

describe("an answer written while no model is ready", () => {
  it("stays in the chat as the captain's own line, alone and once, with no bubble from the agent", async () => {
    const { now } = host({ canLink: false, directory: bare, inbox: undefined, held: "To Mars" });
    expect(await loadChatOf("mira", () => now)).toEqual([{ who: "me", body: "To Mars", receipt: "deferred" }]);
  });

  it("the captain who wrote first is not opened over: the held answer is the first line", async () => {
    const open = vi.fn(async () => "Never said");
    const { now } = host({ held: "To Mars", open: async () => (await open(), "") });
    expect(await loadChatOf("mira", () => now)).toEqual([{ who: "me", body: "To Mars", receipt: "deferred" }]);
  });

});

describe("two answers written before a model is ready", () => {
  it("go in one letter with both texts, also after a reload between them", async () => {
    const store = new Map<string, unknown>();
    const browser = () => ({ read: (k: string) => store.get(k) ?? null, save: (k: string, v: unknown) => void store.set(k, v) });
    holdMore(browser(), "held", "I want a shop");
    // A reload: nothing but the browser's storage is left.
    holdMore(browser(), "held", "for bicycles");
    const send = vi.fn(async () => {});
    await heldDelivery(send, (text) => releaseHeld(browser(), "held", text))(store.get("held") as string);
    expect(send.mock.calls).toEqual([["I want a shop\n\nfor bicycles"]]);
    expect(store.get("held")).toBeNull();
    expect(previewSrc).toMatch(/setHeld\(holdMore\(\{ read, save \}, heldAt, text\)\)/);
  });
});

describe("written while the officer's first turn runs", () => {
  it("is held, not refused, and goes once after it: the chance is still unspent", async () => {
    expect(previewSrc).toMatch(/if \(!canLink \|\| !subscription \|\| \(officerBusyRef\.current && !confirmed\)\) return hold\(input\);/);
    const chances = heldChances();
    chances.observe(true);
    const state = { held: true, canLink: true, connected: true, paused: false };
    expect(chances.take({ ...state, busy: true })).toBe(false);
    expect(chances.take({ ...state, busy: false })).toBe(true);
    expect(chances.take({ ...state, busy: false })).toBe(false);
  });
});

describe("the host wiring", () => {
  it("a member's letter to the officer goes to the server, never into the held answer that only the captain sends", () => {
    expect(previewSrc).toMatch(/const member = !!server\?\.session\.user && !canLink;/);
    expect(previewSrc).toMatch(/seat === "present" && !member\s+\?/);
  });

  it("no written greeting, no unblock button, and no technical readiness notice survive in the host", () => {
    expect(previewSrc).not.toMatch(/greeting|scripted/i);
    expect(previewSrc).toMatch(/mission\.open\(/);
    expect(previewSrc).toMatch(/id: openingId,\s+opening: true,/);
    expect(previewSrc).toMatch(/officerReadiness\(\{ directory, canLink, paused \}\)/);
    expect(previewSrc).toMatch(/notice=""/);
    expect(previewSrc).not.toMatch(/officerNotice|unblockInbox|queueNote|prepareBlocked|t\.unblock|t\.heldNote/);
  });

  it("the home screen has nothing terminal: no setup, no terminal button, no connecting note", () => {
    expect(previewSrc).not.toMatch(/continueSetup|inspectTerminal|t\.connecting|connectionStatus|checkGreeting|awaitGreeting/);
  });

  it("opens the officer's chat on the first run and always gives the Bridge the chat loader", () => {
    expect(previewSrc).toMatch(/opensOfficerChat\(\{/);
    expect(previewSrc).toMatch(/dispatch\(\{ view: "talk", id: officerId \}\)/);
    expect(previewSrc).toMatch(/loadConversation=\{loadConversation\}\s+agentReply=/);
    expect(previewSrc).toMatch(/loadChatOf\(id, \(\) => restoreRef\.current\)/);
  });

  it("holds an answer without a model and sends it once when the officer can answer", () => {
    expect(previewSrc).toMatch(/chances\.take\(\{ held: true, canLink, connected, paused, busy:/);
    expect(previewSrc).toMatch(/scope: "held:" \+ sendingAt\.current/);
    // The goal approved meanwhile (from Telegram, or by the answer it waited for): it goes as a plain letter.
    expect(previewSrc).toMatch(/askRef\.current = confirmed\s+\? \(text, idOf\) => sendChat\(officerId, text, \[\], idOf\(text\)\)/);
    expect(previewSrc).not.toMatch(/if \(!canLink \|\| !subscription\) throw Error\(t\.unavailable\)/);
  });
});

describe("a held answer after a refusal, a new thread start and another captain", () => {
  it("the host gives a held answer its chance on the model becoming available, not on the officer's busy flag", () => {
    expect(previewSrc).toMatch(/heldKey\(server\?\.session\.user\?\.id\)/);
    expect(previewSrc).toMatch(/chances\.observe\(/);
    expect(previewSrc).toMatch(/chances\.take\(/);
    expect(previewSrc).toMatch(/releaseHeld\(/);
  });
});

describe("a skipped welcome still has its officer to talk to", () => {
  const seated = () => {
    const captainOnly = initialTeam();
    return withOfficer(captainOnly, [], () => officer("ru", captainOnly));
  };

  it("skip → the officer's chat is empty without a provider, and no model is asked", async () => {
    const directory = seated();
    expect(directory.members.filter((m) => m.id === "mira")).toHaveLength(1);
    const { now, page } = host({ canLink: false, directory, inbox: undefined, server: undefined, officerGone: false });
    expect(opensOfficerChat({ started: true, confirmed: false, prompted: false, hasThread: false, panelOpen: false, officer: true })).toBe(true);
    expect(await loadChatOf("mira", () => now)).toEqual([]);
    expect(page).not.toHaveBeenCalled();
  });

  it("an excluded or dismissed officer does not come back: no chat, nothing to hold", async () => {
    const excluded = { ...linked, members: [{ ...linked.members[0]!, excluded: { at: 1, by: "captain" } }] };
    expect(withOfficer(excluded, [], () => officer("ru", excluded))).toBe(excluded);
    expect(withOfficer(initialTeam(), ["mira"], () => officer("ru", initialTeam())).members.some((m) => m.id === "mira")).toBe(false);
    const { now, page } = host({ directory: excluded, officerGone: true, held: "To Mars" });
    expect(await loadChatOf("mira", () => now)).toEqual([]);
    expect(page).not.toHaveBeenCalled();
    expect(opensOfficerChat({ started: true, confirmed: false, prompted: false, hasThread: false, panelOpen: false, officer: false })).toBe(false);
  });

  it("after connecting: the same officer, the same thread, and the held answer goes once", () => {
    const before = seated();
    const account = { id: "s", name: "Project", ownerId: "h", provider: "codex", enabled: true, machineId: "x" } as const;
    const { directory: after, bind } = confirmSubscription({ ...before, machines: linked.machines }, account, "p", "ru");
    expect(bind).toBe(true);
    const officers = after.members.filter((m) => m.id === "mira");
    expect(officers).toHaveLength(1);
    expect(officers[0]!.name).toBe(before.members.find((m) => m.id === "mira")!.name);
    expect(officers[0]!.subscriptionId).toBe("s");
    const chances = heldChances();
    const state = { held: true, canLink: true, paused: false, busy: false };
    chances.observe(false);
    expect(chances.take({ ...state, connected: false })).toBe(false);
    chances.observe(true);
    expect(chances.take({ ...state, connected: true })).toBe(true);
    expect(chances.take({ ...state, connected: true })).toBe(false);
  });

  it("the host seats the officer once in finish, before saving, and keys the chat on the seat", () => {
    expect(previewSrc).toMatch(/withOfficer\(data, dismissed, \(\) => officer\(language, data\)\)/);
    expect(previewSrc).toMatch(/officerSeat\(directory, gone\)/);
    expect(previewSrc).toMatch(/officerGone: seat === "gone"/);
    expect(previewSrc).toMatch(/officer: seat === "present"/);
  });
});

describe("one attempt of the captain is one request id", () => {
  it("the host takes its turn keys from the attempt on every send path and clears them when answered or saved", () => {
    expect(previewSrc).not.toMatch(/stableRequestId\("(?:chat|direct|mission)", [^)]*nextTurnKey\(\)/);
    expect(previewSrc.match(/attemptTurnKey\(/g)?.length).toBeGreaterThanOrEqual(3);
    expect(previewSrc.match(/attemptAnswered\(/g)?.length).toBeGreaterThanOrEqual(4);
    expect(previewSrc).toMatch(/deliverLetter\(/);
    // What is held goes again after a reload, so its key outlives the taking of the letter.
    expect(previewSrc).toMatch(/\.current\(text, \(\) => id\)\s/);
  });
});

describe("the officer's first turn has one stable request id", () => {
  it("is the same for the officer and the captain on every call, never from a turn counter", () => {
    expect(openingRequestId("mira", "u")).toBe(openingRequestId("mira", "u"));
    expect(openingRequestId("mira", "u")).not.toBe(openingRequestId("mira", "v"));
    expect(openingRequestId("mira", "u")).not.toBe(openingRequestId("dev", "u"));
    expect(openingRequestId("mira", "u")).toMatch(/^opening_/);
    expect(previewSrc).not.toMatch(/openingRequestId\([^)]*nextTurnKey/);
  });

  it("the label of the opening letter is not shown as a line of the captain's", async () => {
    const lines = [
      { role: "user" as const, text: "Старпом открывает разговор" },
      { role: "assistant" as const, text: "Куда летим, капитан?" },
    ];
    const { now } = host({}, lines);
    expect((await loadChatOf("mira", () => now)).map((b) => [b.who, b.body])).toEqual([["mira", "Куда летим, капитан?"]]);
    // Another member's chat is left as it was said.
    const other = host({ directory: { ...linked, members: [...linked.members, { id: "dev", kind: "agent", name: "Dana", role: "Dev", subscriptionId: "s" }] } }, lines);
    expect((await loadChatOf("dev", () => other.now)).map((b) => b.body)).toContain("Старпом открывает разговор");
  });
});

describe("the captain's letters in a stopped queue", () => {
  const letter = (id: string, over: Record<string, unknown> = {}) => ({
    id,
    requestId: `mission_${id}`,
    sender: { kind: "person", id: "u" },
    scope: directScope("u"),
    text: `Letter ${id}`,
    receivedAt: `2026-12-21T10:0${id.length}:00Z`,
    deliveryState: "pending",
    ...over,
  });
  const stopped = {
    pendingCount: 2,
    letters: [letter("a", { deliveryState: "pending", receivedAt: "2026-12-21T10:00:00Z" }), letter("b", { deliveryState: "pending", receivedAt: "2026-12-21T10:01:00Z" })],
  };
  /** An inbox whose page answers the chat read and the queue read; `told` collects what the host is told of the queue. */
  const queued = (page: Record<string, unknown>, over: Partial<ChatNow> = {}) => {
    const told: unknown[] = [];
    const inbox = {
      page: vi.fn(async (_id: string, options?: { queue?: boolean }) => ({ conversation: [], ...page, ...(options?.queue ? {} : { letters: [] }) })),
    };
    const base = host().now;
    const now: ChatNow = { ...base, inbox: inbox as unknown as ChatNow["inbox"], queue: (state) => told.push(state), ...over };
    return { now, told, inbox };
  };

  it("a waiting letter stays visible without a delivered or read check", async () => {
    const { now } = queued({ letters: [letter("a", { deliveryState: "pending" })], pendingCount: 1 });
    const lines = await loadChatOf("mira", () => now);
    expect(lines).toHaveLength(1);
    expect(lines[0]?.receipt).toBe("deferred");
  });

  it("every waiting message has the clock", async () => {
    const open = vi.fn(async () => "never");
    const { now, told } = queued(stopped, { open });
    const shown = await loadChatOf("mira", () => now);
    expect(shown.map((b) => [b.who, b.body, b.id, b.receipt])).toEqual([
      ["me", "Letter a", "a", "deferred"],
      ["me", "Letter b", "b", "deferred"],
    ]);
    expect(told).toEqual([{ waiting: [{ id: "a", text: "Letter a" }, { id: "b", text: "Letter b" }], due: ["a", "b"].map((id) => ({ requestId: `mission_${id}`, text: `Letter ${id}`, scope: directScope("u") })) }]);
    // The captain wrote first: nothing opens over their letter.
    expect(open).not.toHaveBeenCalled();
  });

  it("after a reload the same letters and the same state come back, and nothing is sent", async () => {
    const { now, told, inbox } = queued(stopped);
    const first = await loadChatOf("mira", () => now);
    const again = await loadChatOf("mira", () => now);
    expect(again).toEqual(first);
    expect(told[1]).toEqual(told[0]);
    expect(inbox.page.mock.calls.every(([, options]) => !options || Object.keys(options).every((k) => ["limit", "scope", "queue"].includes(k)))).toBe(true);
  });

  it("a queue that runs again tells so, and the letters answered are no longer lines of waiting", async () => {
    const { now, told } = queued({ blocked: null, pendingCount: 0, letters: [] });
    expect(await loadChatOf("mira", () => now)).toEqual([]);
    expect(told).toEqual([{ waiting: [], due: [] }]);
  });

  it("the waiting letters follow what was said, before a held answer", async () => {
    const { now } = queued({ ...stopped, conversation: [{ role: "assistant", text: "Where to?", senderId: "u", scope: directScope("u"), letterId: "o" }] }, { held: "Held" });
    expect((await loadChatOf("mira", () => now)).map((b) => b.body)).toEqual(["Where to?", "Letter a", "Letter b", "Held"]);
  });

  it("another crew member's chat does not read or tell the officer's queue", async () => {
    const { now, told, inbox } = queued(stopped);
    await loadChatOf("hugo", () => now);
    expect(told).toEqual([]);
    expect(inbox.page.mock.calls.some(([, options]) => options?.queue)).toBe(false);
  });

  /** A stopped queue with the captain's letter "a" blocked, sent by the mission path with a kept attempt. */
  it("the host hands due letters over quietly, recovers from blocked queues without resume, and shows no queue banners", () => {
    expect(previewSrc).toMatch(/if \(state\.due\.length\) setDue\(state\.due\);/);
    expect(previewSrc).toMatch(/mission\.handOver\(/);
    expect(previewSrc).toMatch(/sendChat\(mira\.id, letter\.text, said, letter\.requestId\)/);
    expect(previewSrc).not.toMatch(/inbox\.resume\(/);
    expect(previewSrc).toMatch(/queue: applyQueue,/);
    expect(previewSrc).toMatch(/deliverLetter\(/);
  });
});

describe("a released first turn lets the officer open again, once", () => {
  it("the host derives the first turn's id from the inbox before asking", () => {
    expect(previewSrc).toMatch(/openingRequestId\(mira\.id, userId, releasedOpening\(letters, userId\)\)/);
  });
});

describe("a return in the same browser before the goal is approved", () => {
  const back = { confirmed: false, started: true, prompted: true, hasThread: false, panelOpen: false, officer: true, owner: true };

  it("resumes the officer's thread without opening the chat again", () => {
    expect(resumesOfficerThread(back)).toBe(true);
    expect(resumesOfficerThread({ ...back, panelOpen: true })).toBe(true);
    expect(opensOfficerChat(back)).toBe(false);
  });

  it("not after approval, not over an open thread, not for a gone officer or another person, not before the first open", () => {
    for (const over of [{ confirmed: true }, { hasThread: true }, { officer: false }, { owner: false }, { started: false }, { prompted: false }]) {
      expect(resumesOfficerThread({ ...back, ...over })).toBe(false);
    }
  });

  it("the saved conversation goes into the resumed thread on reading the chat, and no first turn is asked again", async () => {
    const restore = vi.fn();
    const open = vi.fn(async () => "never");
    const { now } = host({ open }, [{ role: "assistant", text: "Where to?" }, { role: "user", text: "To Mars" }]);
    now.mission = { thread: { kind: "main" }, serial: 2, restore };
    await loadChatOf("mira", () => now);
    expect(restore).toHaveBeenCalledExactlyOnceWith([{ role: "assistant", text: "Where to?" }, { role: "user", text: "To Mars" }], 2);
    expect(open).not.toHaveBeenCalled();
  });

  it("the host resumes it and hands letters over after approval without queue complaint banners", () => {
    expect(previewSrc).toMatch(/resumesOfficerThread\(\{ confirmed, started, owner, prompted: prompted\.current/);
    expect(previewSrc).toMatch(/if \(!confirmed && !mission\.thread && due\.some/);
    expect(previewSrc).toMatch(/mission\.thread\?\.history \?\? \(await savedLines\(userId\)\)/);
  });
});

describe("a member reads the same box as the captain", () => {
  it("shows their replies and their waiting letter on both surfaces without starting a turn", async () => {
    const line = { senderId: "u", scope: "direct:u", role: "assistant" as const };
    const conversation = [
      { ...line, text: "Welcome" },
      { ...line, text: "Other", senderId: "another" },
      { ...line, text: "Private", scope: "direct:another" },
      { ...line, role: "user" as const, text: "Ready?", letterId: "t" },
      { ...line, text: "Yes", letterId: "t" },
    ];
    const waiting = { id: "w", requestId: "r", text: "Still there?", scope: "direct:u", deliveryState: "pending", deliveryKind: "plain", sender: { kind: "person", id: "u" } };
    const page = vi.fn(async () => ({ conversation, pendingCount: 1, letters: [waiting] }));
    const open = vi.fn(async () => "duplicate");
    const { now } = host({ canLink: false, inbox: { page } as never, open });
    for (const screen of ["bridge", "centre"]) {
      const lines = await loadChatOf("mira", () => now);
      expect(lines.map(l => l.body), screen).toEqual(["Welcome", "Ready?", "Yes", "Still there?"]);
      expect(lines[1]?.receipt).toBe("read");
    }
    expect(now.mission.restore).not.toHaveBeenCalled();
    expect(open).not.toHaveBeenCalled();
  });
  it("drops a late response after the account changes", async () => {
    const page = async () => ({ conversation: [{ senderId: "u", scope: "direct:u", role: "assistant" as const, text: "Private" }] });
    const { now } = host({ canLink: false, inbox: { page } });
    const pending = loadChatOf("mira", () => now);
    now.server = { session: { user: { id: "another" } } };
    expect(await pending).toEqual([]);
  });
});
