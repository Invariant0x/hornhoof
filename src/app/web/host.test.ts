import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import indexHtml from "./index.html?raw";
import accessSrc from "./Access.tsx?raw";
import previewStyles from "./preview.module.css";
import previewSrc from "./preview.tsx?raw";
import type { Directory } from "@contract";
import { emptyBoard, purposeAfterBrief } from "../../slices/shared/goals/ui/web";
import { createChatActions } from "./actions";
import { stableRequestId } from "../../slices/shared/inbox/ui/web";
import { sanitizePublicHistory, useHostInbox } from "./delivery";
import { useExecution } from "./execution";
import { cleanReloadParam, isChunkLoadError } from "./ShellBoundary";
import { words } from "./words";
import { consentWords, planConsent, refusalText } from "../../slices/shared/team-log/ui/web";
import { officerWords } from "../../slices/shared/first-officer/ui/web";
import { boardWords } from "../../slices/shared/goals/ui/web";
import { taskWords } from "../../slices/shared/assignments/ui/web";

const { parseChatAction, parseMeetingTurnReply } = createChatActions([]);

function makeDirectory(): Directory {
  return {
    machines: [
      { id: "local", name: "Keel", platform: "Docker", online: true, ownerId: "captain" },
      { id: "offline-box", name: "Remote", platform: "Linux", online: false, ownerId: "captain" },
    ],
    subscriptions: [
      {
        id: "sub-1",
        name: "Codex",
        provider: "Codex",
        ownerId: "captain",
        machineId: "local",
        profileId: "prof-1",
        enabled: true,
      },
      {
        id: "sub-off",
        name: "Disabled",
        provider: "Claude",
        ownerId: "captain",
        machineId: "local",
        profileId: "prof-off",
        enabled: false,
      },
    ],
    members: [
      { id: "captain", kind: "human", name: "Captain", role: "Captain" },
      {
        id: "mira",
        kind: "agent",
        name: "Avery",
        role: "Coordinator",
        subscriptionId: "sub-1",
        machineId: "local",
        skills: ["mission-display"],
      },
      {
        id: "watcher",
        kind: "agent",
        name: "Nora",
        role: "Operations",
        subscriptionId: "sub-1",
        machineId: "local",
        managerId: "mira",
        skills: ["ops-task-watch"],
      },
      {
        id: "offline-agent",
        kind: "agent",
        name: "Soren",
        role: "Analyst",
        subscriptionId: "sub-off",
        machineId: "local",
        skills: ["ops-task-watch"],
      },
    ],
  };
}

// Inbox server stand-in: holds claims until `batch` letters are sent, then
// hands them out newest first, so processing order differs from sending order.
function stubInbox(batch: number, crewContext?: string) {
  const sentBodies: Array<Record<string, unknown>> = [];
  const queue: Array<Record<string, unknown>> = [];
  const activeClaims = new Map<string, string>();
  let releaseBatch!: () => void;
  const batchSent = new Promise<void>((resolve) => {
    releaseBatch = resolve;
  });

  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: string | URL, init?: RequestInit) => {
      const url = String(input);
      const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : {};
      if (url.endsWith("/send")) {
        sentBodies.push(body);
        const letter = {
          id: `ltr_${String(body.id)}`,
          requestId: String(body.id),
          sender: body.sender ?? { kind: "person", id: "captain", name: "Captain" },
          kind: "direct",
          source: String(body.source ?? "captain"),
          scope: String(body.scope ?? "mission"),
          receivedAt: "2026-01-01T00:00:00.000Z",
          text: String(body.text),
          unread: true,
          agentReceipt: false,
          deliveryState: "pending",
          deliveryKind: body.deliveryKind,
          hasOverride: body.hasOverride,
          binding: body.binding,
          responseText: null,
          completedAtMs: null,
          error: null,
          attempts: 0,
        };
        queue.push(letter);
        if (queue.length === batch) releaseBatch();
        return Response.json({ created: true, letter, mailboxStatus: "open" });
      }
      if (url.endsWith("/claim")) {
        if (sentBodies.length < batch) await batchSent;
        await new Promise((resolve) => setTimeout(resolve, 0));
        const next = queue.pop();
        if (!next) return Response.json({ claimed: false, status: "open", batch: null });
        const claimId = `claim_${String(next.requestId)}`;
        activeClaims.set(claimId, String(next.id));
        return Response.json({
          claimed: true,
          status: "busy",
          batch: {
            claimId,
            expiresAtMs: Date.now() + 60_000,
            binding: next.binding,
            scope: next.scope,
            letters: [next],
            crewContext,
          },
        });
      }
      if (url.endsWith("/complete")) {
        const letterId = activeClaims.get(String(body.claimId)) ?? "";
        return Response.json({
          status: "open",
          letterIds: [letterId],
          responseText: String(body.responseText ?? ""),
          completedAtMs: Date.now(),
        });
      }
      if (url.startsWith("/api/shared/skills/prompt")) {
        return Response.json({
          agentId: "mira",
          language: "en",
          included: [],
          excludedBlockIds: [],
          compiledText: "",
        });
      }
      throw new Error(`unexpected fetch: ${url}`);
    }),
  );
  return sentBodies;
}

describe("host structured actions and consent", () => {
  it("uses the same confirmed officer for a decision in chat and at a meeting", () => {
    const dir = makeDirectory();
    const raw = JSON.stringify({ action: "decision", text: "Proceed?" });
    const ask = () => parseChatAction(raw, dir, "watcher", "status?", "q1");
    const expected = { kind: "consent", proposal: { kind: "direct", recipientId: "mira", text: "Proceed?" } };
    expect(ask()).toMatchObject(expected);
    const sender = dir.members.find((member) => member.id === "watcher")!;
    sender.managerId = "offline-agent";
    expect(ask()).toMatchObject(expected);
    expect(parseMeetingTurnReply(raw, dir, "watcher", dir.members, "chat")).toMatchObject({
      ok: true, reply: { recipientId: "mira", text: "Proceed?" },
    });
    const removed = createChatActions(["mira"]);
    expect(removed.parseChatAction(raw, dir, "watcher", "status?", "q2")).toEqual({ kind: "refused", reason: "no_route" });
    sender.managerId = "captain";
    expect(ask()).toMatchObject({ kind: "to_person", recipientId: "captain", text: "Proceed?" });
    sender.managerId = "offline-agent";
    dir.members.find((member) => member.id === "mira")!.excluded = { at: 1, by: "captain" };
    expect(ask()).toEqual({ kind: "refused", reason: "no_route" });
  });

  it("requires a fresh confirmation after a supervisor changes and explains it in each locale", () => {
    const dir = makeDirectory();
    const { consentPorts, parseChatAction: parse } = createChatActions([]);
    const raw = JSON.stringify({ action: "decision", text: "Proceed?" });
    const pending = parse(raw, dir, "watcher", "status?", "q3");
    if (pending.kind !== "consent") throw new Error("Expected a decision proposal");
    const plan = () => planConsent(pending.proposal, dir, [], consentPorts);
    expect(plan()).toEqual({ kind: "direct", recipientId: "mira" });
    dir.members.find((m) => m.id === "watcher")!.managerId = "captain";
    const refused = plan();
    expect(refused).toEqual({ kind: "unavailable", reason: "route_changed" });
    for (const words of Object.values(consentWords)) {
      expect(refusalText(refused, words, "unavailable")).toEqual(words.routeChanged);
    }
  });

  it("maps valid structured actions to explicit consent proposals validated against directory", () => {
    const dir = makeDirectory();

    const plainReply = parseChatAction("All clear.", dir, "mira", "status?", "req_1");
    expect(plainReply).toEqual({ kind: "text", text: "All clear." });

    const scheduleConsent = parseChatAction(
      JSON.stringify({ action: "schedule", order: "Review open tasks", minutes: 30 }),
      dir,
      "watcher",
      "Check tasks every 30 minutes",
      "req_2",
    );
    expect(scheduleConsent).toEqual({
      kind: "consent",
      proposal: {
        kind: "schedule",
        id: "req_2",
        actorId: "watcher",
        userInstruction: "Check tasks every 30 minutes",
        order: "Review open tasks",
        minutes: 30,
        at: undefined,
        timeZone: undefined,
      },
    });

    const directConsent = parseChatAction(
      JSON.stringify({ action: "direct", to: "watcher", text: "Please check queue." }),
      dir,
      "mira",
      "Ping Nora",
      "req_3",
    );
    expect(directConsent).toEqual({
      kind: "consent",
      proposal: {
        kind: "direct",
        id: "req_3",
        actorId: "mira",
        recipientId: "watcher",
        text: "Please check queue.",
      },
    });

    // Disconnected colleague must not be routed
    const offlineDirect = parseChatAction(
      JSON.stringify({ action: "direct", to: "offline-agent", text: "Hello" }),
      dir,
      "mira",
      "Ping Soren",
      "req_4",
    );
    expect(offlineDirect).toEqual({ kind: "invalid" });

    // Unknown JSON action must be rejected
    const unknown = parseChatAction(
      JSON.stringify({ action: "shell", cmd: "ls" }),
      dir,
      "mira",
      "run ls",
      "req_5",
    );
    expect(unknown).toEqual({ kind: "invalid" });
  });

  it("directs meeting turns only on explicit JSON direct command to an active participant", () => {
    const dir = makeDirectory();
    const participants = [
      { id: "mira", name: "Avery" },
      { id: "watcher", name: "Nora" },
    ];

    expect(parseMeetingTurnReply("Looks good to me.", dir, "mira", participants, "chat")).toEqual({
      ok: true,
      reply: "Looks good to me.",
    });

    expect(
      parseMeetingTurnReply(
        JSON.stringify({ action: "direct", to: "watcher", text: "Can you verify the logs?" }),
        dir,
        "mira",
        participants,
        "chat",
      ),
    ).toEqual({
      ok: true,
      reply: { text: "Can you verify the logs?", recipientId: "watcher" },
    });

    // Summary mode does not route follow-up hops
    expect(
      parseMeetingTurnReply(
        JSON.stringify({ action: "direct", to: "watcher", text: "Summary line" }),
        dir,
        "mira",
        participants,
        "summary",
      ),
    ).toEqual({
      ok: true,
      reply: "Summary line",
    });

    // Group gather/invite actions inside a meeting turn are rejected
    expect(
      parseMeetingTurnReply(
        JSON.stringify({ action: "gather", to: "all" }),
        dir,
        "mira",
        participants,
        "chat",
      ),
    ).toEqual({ ok: false });
  });

  it("generates stable deduplication IDs per turn and sanitizes public history", () => {
    const a = stableRequestId("chat", "mira", "u1_0_", "hello");
    const b = stableRequestId("chat", "mira", "u1_0_", "hello");
    const c = stableRequestId("chat", "mira", "u1_2_hi", "hello");
    expect(a).toBe(b);
    expect(a).not.toBe(c);
    expect(a).toMatch(/^[a-zA-Z0-9_-]{1,64}$/);

    const clean = sanitizePublicHistory([
      { role: "user", text: "  Hello\x00 world \r\n" },
      { role: "assistant", text: "   " },
      { role: "assistant", text: "Ready." },
    ]);
    expect(clean).toEqual([
      { role: "user", text: "Hello world" },
      { role: "assistant", text: "Ready." },
    ]);
  });

  it("wires the plan card and the meeting call contract in the sources", () => {
    expect(previewSrc).toContain("if (comms.plan && !confirmed) mission.take(comms.plan);");
    expect(previewSrc).toContain("started: inFlight");
    expect(previewSrc).toContain("flightStarted={inFlight}");
    expect(previewSrc).toContain("hosted ? 0 : readFlightSeconds()");
    expect(previewSrc).toContain("started && confirmed && !!purpose.title.trim()");
    // F75: pause and resume are offered from the server's decision (only the local owner), never from `owner`,
    // so a remote owner does not get a pause button that does nothing.
    expect(previewSrc).toContain("canPause={inFlight && clock.canControl}");
    expect(previewSrc).toContain("onResume={clock.canControl ? () => clock.request(false) : undefined}");
    expect(previewSrc).not.toContain("owner && clock.ready");
    expect(previewSrc).toContain("connectSubscription={!connected && canLink");
    expect(previewSrc).not.toContain("mission.thread?.history?.length");
    expect(previewSrc).not.toContain("${history.length}_${lastLine");

    // Meeting dedupe ID stays stable and displayMessage stays clean user/task text (the delivery rules: inbox/tests/hostInbox.source.test.ts)

    // No duplicated CTA .connect rule left over in preview.module.css
    expect("connect" in previewStyles).toBe(false);
    expect(previewStyles.discussion).toBeDefined();
  });

  it("binds two opaque private prompts with identical visible text to their IDs under reversed inbox processing", async () => {
    const dir = makeDirectory();
    const calls: Array<{ prompt: string; display?: string }> = [];
    const sentBodies = stubInbox(2);

    let host!: ReturnType<typeof useHostInbox>;
    const execution = {
      ask: vi.fn(async () => "unexpected"),
      call: vi.fn(async (_account, _person, prompt: string, _history, display?: string) => {
        calls.push({ prompt, display });
        return `reply:${prompt}`;
      }),
    };
    function Probe() {
      host = useHostInbox({ parseMeetingTurnReply, enabled: true, paused: false, directory: dir, execution });
      return null;
    }
    renderToStaticMarkup(createElement(Probe));

    try {
      const p1 = host.deliverOfficerMission({
        id: "req_alpha",
        recipientId: "mira",
        prompt: "OPAQUE_PROMPT_ALPHA_71c9",
        visible: "Proceed",
        history: [],
      });
      const p2 = host.deliverOfficerMission({
        id: "req_beta",
        recipientId: "mira",
        prompt: "OPAQUE_PROMPT_BETA_28e4",
        visible: "Proceed",
        history: [],
      });
      const [reply1, reply2] = await Promise.all([p1, p2]);

      expect(sentBodies).toHaveLength(2);
      for (const sent of sentBodies) {
        expect(sent.text).toBe("Proceed");
        expect(sent.hasOverride).toBe(true);
        expect(sent.deliveryKind).toBe("command");
        expect(JSON.stringify(sent)).not.toContain("OPAQUE_PROMPT_");
      }
      expect(calls).toEqual([
        { prompt: "OPAQUE_PROMPT_BETA_28e4", display: "Proceed" },
        { prompt: "OPAQUE_PROMPT_ALPHA_71c9", display: "Proceed" },
      ]);
      expect(reply1).toBe("reply:OPAQUE_PROMPT_ALPHA_71c9");
      expect(reply2).toBe("reply:OPAQUE_PROMPT_BETA_28e4");
      expect(execution.ask).not.toHaveBeenCalled();
    } finally {
      host.inbox?.dispose();
      vi.unstubAllGlobals();
    }
  });

  it("keeps private prompts out of the inbox", async () => {
    const sentBodies = stubInbox(5);
    const execution = {
      ask: vi.fn(async (..._args: unknown[]) => "asked"),
      call: vi.fn(async (..._args: unknown[]) => "called"),
    };
    let host!: ReturnType<typeof useHostInbox>;
    function Probe() {
      host = useHostInbox({ parseMeetingTurnReply, enabled: true, paused: false, directory: makeDirectory(), execution });
      return null;
    }
    renderToStaticMarkup(createElement(Probe));
    const officer = { recipientId: "mira", history: [], senderId: "captain" };
    try {
      await Promise.all([
        host.deliverOfficerMission({ ...officer, id: "plan", prompt: "HIDDEN_PLAN", visible: "Prepare" }),
        host.deliverOfficerMission({ ...officer, id: "talk", prompt: "HIDDEN_TALK", visible: "Next?", dialogue: true }),
        host.deliverOfficerMission({ ...officer, id: "hello", prompt: "HIDDEN_HELLO", visible: "Hi", opening: true }),
        host.deliverMeeting({
          ...officer,
          id: "standup",
          entry: "HIDDEN_MEETING",
          publicText: "Status?",
          mode: "reply",
          scope: "meeting:standup",
          participants: [{ id: "mira", name: "Avery" }],
        }),
        host.deliverDirect({ ...officer, id: "chat", entry: "Any news?", source: "captain", scope: "direct:captain" }),
      ]);
      const called = execution.call.mock.calls.map((args) => String(args[2]).split("\n").pop());
      expect(called.sort()).toEqual(["HIDDEN_HELLO", "HIDDEN_MEETING", "HIDDEN_PLAN", "HIDDEN_TALK"]);
      // Arbitrary chat takes the ordinary ask path.
      expect(execution.ask.mock.calls.map((args) => args[1])).toEqual(["Any news?"]);
      // The shared inbox keeps public text and routing only.
      expect(sentBodies).toHaveLength(5);
      for (const sent of sentBodies) {
        for (const key of Object.keys(sent))
          expect(["binding", "deliveryKind", "hasOverride", "id", "scope", "sender", "source", "text"]).toContain(key);
        expect(JSON.stringify(sent)).not.toMatch(/HIDDEN_/);
      }
    } finally {
      host.inbox?.dispose();
      vi.unstubAllGlobals();
    }
  });

  it("keeps the files of the captain's letter at the end of the officer's prompt", async () => {
    stubInbox(1, "CREW_CONTEXT");
    const execution = {
      ask: vi.fn(async (..._args: unknown[]) => "asked"),
      call: vi.fn(async (..._args: unknown[]) => "called"),
    };
    let host!: ReturnType<typeof useHostInbox>;
    function Probe() {
      host = useHostInbox({ parseMeetingTurnReply, enabled: true, paused: false, directory: makeDirectory(), execution });
      return null;
    }
    renderToStaticMarkup(createElement(Probe));
    // The model's server takes a file from the last lines only; anything written after them hides it.
    const prompt = `PROMPT\n\n[[hh-file:${"a".repeat(32)}:806:application%2Fpdf:brief.pdf]]`;
    try {
      await host.deliverOfficerMission({ recipientId: "mira", history: [], senderId: "captain", id: "plan", prompt, visible: "Бриф", dialogue: true });
      expect(execution.call.mock.calls[0]![2]).toBe(`CREW_CONTEXT\n\n${prompt}`);
    } finally {
      host.inbox?.dispose();
      vi.unstubAllGlobals();
    }
  });

  it("sends the meeting reply with its own request id, so a repeat is answered from the saved reply", async () => {
    stubInbox(1);
    const execution = {
      ask: vi.fn(async (..._args: unknown[]) => "asked"),
      call: vi.fn(async (..._args: unknown[]) => "called"),
    };
    let host!: ReturnType<typeof useHostInbox>;
    function Probe() {
      host = useHostInbox({ parseMeetingTurnReply, enabled: true, paused: false, directory: makeDirectory(), execution });
      return null;
    }
    renderToStaticMarkup(createElement(Probe));
    const meeting = {
      recipientId: "mira",
      history: [],
      senderId: "captain",
      id: "line-1",
      entry: "HIDDEN",
      publicText: "Status?",
      mode: "reply" as const,
      scope: "meeting:x",
      participants: [{ id: "mira", name: "Avery" }],
    };
    try {
      const first = await host.deliverMeeting(meeting);
      const again = await host.deliverMeeting(meeting);
      // The repeat is answered by the saved letter: the model is asked once, under the reply's own id.
      expect(execution.call.mock.calls.map((args) => args[6])).toEqual(["meeting_line-1"]);
      expect(again).toEqual(first);
    } finally {
      host.inbox?.dispose();
      vi.unstubAllGlobals();
    }
  });

  it("passes no fixed first officer portrait to the entry screens", () => {
    // Entry screens pass no fixed first officer portrait
    expect(accessSrc).not.toMatch(/portrait\s*=/);
    expect(previewSrc).toContain('portrait=""');
    expect(previewSrc).not.toMatch(/<Intro[\s\S]*?portrait=/);
  });
});

describe("host copy hygiene", () => {
  it("keeps localized host words free of hardcoded person names", () => {
    for (const dict of [words, consentWords, officerWords, boardWords, taskWords].flatMap((copy) => Object.values(copy))) {
      for (const value of Object.values(dict)) {
        expect(value).not.toMatch(/\b(?:Mira|Мира|Миры)\b/u);
      }
    }
  });
});

describe("shell startup fallback, fragment preservation and boundary helpers", () => {
  it("strips obsolete launch parameters while preserving single-use URL fragments", () => {
    expect(cleanReloadParam("https://ship.local/?v=0.3.3#/crew")).toBe("/crew");
    expect(cleanReloadParam("https://ship.local/#/crew/subscriptions")).toBe("/crew/subscriptions");
    expect(cleanReloadParam("file:///Downloads/bridge.html#/crew")).toBeNull();
    expect(cleanReloadParam("https://ship.local/?v=0.3.3#login=abc")).toBe("/#login=abc");
    expect(cleanReloadParam("https://ship.local/?reloadBuild=1700#invite=abc123")).toBe("/#invite=abc123");
    expect(cleanReloadParam("https://ship.local/?foo=1&reloadBuild=1700#login=secret")).toBe(
      "/?foo=1#login=secret",
    );
    expect(cleanReloadParam("https://ship.local/#login=secret")).toBeNull();
  });

  it("classifies lazy chunk and preload failures without false positives", () => {
    expect(isChunkLoadError(new Error("Failed to fetch dynamically imported module: /assets/x.js"))).toBe(
      true,
    );
    expect(isChunkLoadError(new TypeError("Importing a module script failed."))).toBe(true);
    expect(isChunkLoadError(new Error("Unable to preload CSS for /assets/x.css"))).toBe(true);
    expect(isChunkLoadError(new Error("Regular render bug"))).toBe(false);
  });

  it("keeps root index.html offline-safe with noscript and startup deadline and keeps preview free of legacy portrait/bridge casts", () => {
    expect(indexHtml).toContain("<noscript>");
    expect(indexHtml).toContain("hh-center");
    expect(indexHtml).toContain("DEADLINE_MS");
    expect(indexHtml.replaceAll("http://www.w3.org/2000/svg", "")).not.toMatch(/https?:\/\//i);

    expect(accessSrc).not.toContain("mira.png");
    expect(previewSrc).not.toContain("mira.png");
    expect(previewSrc).not.toContain("HostBridge");
    expect(previewSrc).not.toContain("LEGACY_FLIGHT_KEY");
    expect(previewSrc).toContain("onSendToPhone");
  });
});

describe("host chat calls", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
    vi.resetModules();
  });

  it("passes the request id of a letter to the paid chat call, so a repeat can be answered without the model", async () => {
    const dir = makeDirectory();
    const bodies: Array<{ message?: string; requestId?: string }> = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: string | URL, init?: RequestInit) => {
        const url = String(input);
        if (url.startsWith("/api/shared/skills/prompt")) {
          return Response.json({ agentId: "mira", language: "en", included: [], excludedBlockIds: [], compiledText: "" });
        }
        if (url === "/api/shared/providers/chat") {
          bodies.push(JSON.parse(String(init?.body ?? "{}")));
          return Response.json({ reply: "Done." });
        }
        throw new Error(`Unexpected URL: ${url}`);
      }),
    );
    let exec!: ReturnType<typeof useExecution>;
    function Probe() {
      exec = useExecution({
        server: { localOwner: true } as unknown as Parameters<typeof useExecution>[0]["server"],
        directory: dir,
        purpose: { title: "Ship launch", result: "Ready", tasks: [], board: emptyBoard() },
        confirmed: true,
        paused: false,
      });
      return null;
    }
    renderToStaticMarkup(createElement(Probe));
    try {
      await exec.ask("mira", "Status check", [], undefined, "", undefined, "letter-7");
      await exec.ask("mira", "Status check", [], undefined, "", undefined, "letter-7");
      await exec.ask("mira", "No letter", []);
      await expect(exec.ask("mira", "Too long", [], undefined, "", undefined, "x".repeat(81))).rejects.toThrow();
      expect(bodies.map((b) => b.requestId)).toEqual(["letter-7", "letter-7", undefined]);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("injects real First Officer blocks once + F06 blocks, drops disabled blocks, and fails closed on prompt error before charging", async () => {
    const dir = makeDirectory();
    const mira = dir.members.find((m) => m.id === "mira")!;
    mira.skills = [
      "mission-dialogue",
      "mission-scope",
      "mission-research",
      "mission-team",
      "mission-display",
    ];
    let blockEnabled = true;
    let promptShouldFail = false;
    const chatMessages: string[] = [];

    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: string | URL, init?: RequestInit) => {
        const url = String(input);
        if (url.startsWith("/api/shared/skills/prompt")) {
          if (promptShouldFail) {
            return Response.json({ error: "Skills store unavailable" }, { status: 500 });
          }
          const parsed = new URL(url, "http://127.0.0.1");
          const agentId = parsed.searchParams.get("agentId");
          const text =
            agentId === "mira" && blockEnabled
              ? "## Docking Guard\n- [instruction] Evidence note: CITE_LIVE_BLOCK_505"
              : "";
          return Response.json({
            agentId,
            language: "en",
            included: [],
            excludedBlockIds: blockEnabled ? [] : ["blk-505"],
            compiledText: text,
          });
        }
        if (url === "/api/shared/providers/chat") {
          const body = JSON.parse(String(init?.body ?? "{}")) as { message?: string };
          chatMessages.push(body.message ?? "");
          return Response.json({ reply: "Acknowledged." });
        }
        throw new Error(`Unexpected URL: ${url}`);
      }),
    );

    let exec!: ReturnType<typeof useExecution>;
    function Probe() {
      exec = useExecution({
        server: { localOwner: true } as unknown as Parameters<typeof useExecution>[0]["server"],
        directory: dir,
        purpose: { title: "Ship launch", result: "Ready", tasks: [], board: emptyBoard() },
        confirmed: true,
        paused: false,
      });
      return null;
    }
    renderToStaticMarkup(createElement(Probe));

    try {
      // 1. Standard 5 First Officer blocks appear once (no duplication) + enabled F06 block enters real call.
      await exec.ask("mira", "Status check", []);
      expect(chatMessages).toHaveLength(1);
      expect(chatMessages[0]!.split("Goal discovery").length - 1).toBe(1);
      expect(chatMessages[0]!.split("Ambition and milestones").length - 1).toBe(1);
      expect(chatMessages[0]!.split("Review supplied materials").length - 1).toBe(1);
      expect(chatMessages[0]!.split("Team design").length - 1).toBe(1);
      expect(chatMessages[0]!.split("Project dashboard").length - 1).toBe(1);
      expect(chatMessages[0]).toContain("CITE_LIVE_BLOCK_505");

      // 2. Disabling one standard block (mission-scope) and the F06 block removes both immediately.
      mira.skills = ["mission-dialogue", "mission-research", "mission-team", "mission-display"];
      blockEnabled = false;
      await exec.ask("mira", "Second check", []);
      expect(chatMessages).toHaveLength(2);
      expect(chatMessages[1]).not.toContain("Ambition and milestones");
      expect(chatMessages[1]).not.toContain("CITE_LIVE_BLOCK_505");

      // 3. Prompt fetch failure fails closed: visible error thrown, ZERO paid /providers/chat call sent.
      promptShouldFail = true;
      await expect(exec.ask("mira", "Third check", [])).rejects.toThrow("Skills store unavailable");
      expect(chatMessages).toHaveLength(2);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("enforces host pause on team updates, resets projectSkills/departmentNames on !server/!owner, preloads departments, preserves state on error, and leaves the team panel free of game and department management", () => {
    expect(previewSrc).toMatch(/function updateTeam\(input: Directory\)\s*\{\s*if \(paused\) return;/);
    expect(previewSrc).toMatch(
      /if \(!server \|\| !owner\)\s*\{\s*setProjectSkills\(\[\]\);\s*setProjectSkillsError\(false\);\s*setDepartments\(\[\]\);\s*return;\s*\}/,
    );
    expect(previewSrc).toMatch(/listProjectSkillBlocks\(ctrl\.signal\)[\s\S]*setProjectSkillsError\(true\)/);
    expect(previewSrc).not.toMatch(/listProjectSkillBlocks\(ctrl\.signal\)[\s\S]*?catch\([\s\S]*?setProjectSkills\(\[\]\)/);
    expect(previewSrc).toMatch(/fetchDepartments\(ctrl\.signal\)[\s\S]*setDepartments\(state\.departments\)/);
    expect(previewSrc).toMatch(/const departmentNames = useMemo\(\(\) => departments\.map\(\(d\) => d\.name\), \[departments\]\)/);
    expect(previewSrc).toContain("t.skillsLoadFailed");
    expect(previewSrc).not.toMatch(/<Skills\b/);
    expect(previewSrc).not.toMatch(/departmentsPanel=|lifePanel=|<Departments\b/);
    expect(previewSrc).toContain("deckContacts={bridgeContacts}");
  });
});

describe("F07/F54 host wiring", () => {
  it("wires owner={owner} into Assignments and forwards skillLibrary into useExecution", () => {
    expect(previewSrc).toMatch(/<Assignments[\s\S]*owner=\{owner\}/);
    expect(previewSrc).toMatch(/useExecution\(\{[\s\S]*skillLibrary:\s*\(\)\s*=>\s*skillLibraryRef\.current/);
    expect(previewSrc).toContain("skillLibraryRef.current = skillLibrary;");
  });

  it("wires goalContinuationRule into confirmed officer chat and purposeAfterBrief preserves accepted tasks while appending new rated tasks", () => {
    expect(previewSrc).toContain("isOfficer ? goalContinuationRule(directory) : \"\"");
    const existingAcc = {
      id: "acc:4:ship:old",
      acceptedBy: "captain",
      acceptedAt: 500,
      resultHash: "hash-old",
      outputAgentId: "watcher",
      outputAt: 400,
      difficulty: 6,
      goalId: "g1",
      contributions: [{ memberId: "watcher", share: 100 }],
    };
    const existingTask = {
      id: "old",
      goalId: "g1",
      title: "Completed baseline",
      detail: "Already accepted",
      ownerIds: ["watcher"],
      status: "done" as const,
      difficulty: 6,
      acceptance: existingAcc,
    };
    const newTask = {
      id: "new-1",
      goalId: "g2",
      title: "Next voyage step",
      detail: "Plan next phase",
      ownerIds: ["mira"],
      status: "pending" as const,
      difficulty: 8,
      acceptanceCriteria: "Approved outline",
    };
    const next = purposeAfterBrief(
      { title: "Initial goal", result: "Done", subgoals: [{ id: "g1", title: "Phase 1", reason: "r1" }], tasks: [existingTask], board: emptyBoard() },
      [existingTask],
      { title: "Continuation", result: "Next", subgoals: [{ id: "g2", title: "Phase 2", reason: "r2" }], tasks: [newTask] },
      false,
    );
    expect(next.tasks).toHaveLength(2);
    expect(next.tasks[0]!.acceptance).toEqual(existingAcc);
    expect(next.tasks[1]!.difficulty).toBe(8);
    expect(next.tasks[1]!.acceptanceCriteria).toBe("Approved outline");
  });
});
