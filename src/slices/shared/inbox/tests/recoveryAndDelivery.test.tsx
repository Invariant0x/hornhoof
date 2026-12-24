import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import { useInboxDelivery, type HostInboxPorts } from "../ui/web/hostInbox";
import { inboxCopy } from "../ui/web/locale";
import InboxView, {
  createInbox,
  type QueuedDeliveryError,
} from "../ui/web/view";
import { fakeInbox, makeDirectory } from "./fakeServer";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const stubServer = (worker?: (text: string) => string) => {
  const server = fakeInbox(worker);
  vi.stubGlobal("fetch", vi.fn(server.handle));
  return server;
};

const bindA = { subscriptionId: "sub-1", profileId: "prof-1", machineId: "local" };

async function postSend(agent: string, id: string, text: string, binding = bindA) {
  await fetch(`/api/shared/inbox/${agent}/send`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ id, text, sender: { kind: "person", id: "captain", name: "Капитан" }, source: "captain", scope: "direct:captain", binding }),
  });
}

describe("F72 queued errors", () => {
  test("structured paused and unavailable errors", async () => {
    stubServer();
    let paused = true;
    const inbox = createInbox({ directory: () => makeDirectory(), paused: () => paused, ask: async () => "ok" });
    const pausedErr = (await inbox.deliver({ id: "p-1", recipientId: "nav", entry: "Wait", history: [] }).catch((e) => e)) as QueuedDeliveryError;
    expect([pausedErr.code, pausedErr.queued, pausedErr.requestId]).toEqual(["paused", true, "p-1"]);
    paused = false;
    const unavailErr = (await inbox.deliver({ id: "u-1", recipientId: "eng", entry: "Offline", history: [] }).catch((e) => e)) as QueuedDeliveryError;
    expect([unavailErr.code, unavailErr.queued, unavailErr.requestId]).toEqual(["unavailable", true, "u-1"]);
    inbox.dispose();
  });
});

describe("F72 ownerAction distinction and waitingReasonCode", () => {
  for (const [kind, expectedCode] of [
    ["trust", "owner_action_trust"],
    ["login", "owner_action_login"],
    ["terms", "owner_action_terms"],
    [undefined, "owner_action_required"],
  ] as const) {
    test(`kind=${String(kind)} stores and renders ${expectedCode} without blocking`, async () => {
      const server = stubServer();
      const waiting: string[] = [];
      const inbox = createInbox({
        directory: () => makeDirectory(),
        onOwnerAction: (id) => waiting.push(id),
        ask: async () => { throw new ApiError(409, "owner_action_required", undefined, undefined, kind); },
        pollMs: 10,
      });
      void inbox.deliver({ id: `oa-${kind ?? "none"}`, recipientId: "first-officer", entry: "Hold", history: [], hasOverride: true }).catch(() => undefined);
      await vi.waitFor(() => expect(waiting).toEqual(["first-officer"]));
      const page = await inbox.page("first-officer");
      expect([page.status, page.waitingReasonCode]).toEqual(["open", expectedCode]);
      expect(server.boxes.get("first-officer")!.letters[0]?.error).toBeNull();
      inbox.dispose();
    });
  }
});

describe("F72 drain, headMismatch, instructions, and return to the mailbox", () => {
  test("an ordinary letter is never claimed: the tab waits for the server's receipt, cut requests and all", async () => {
    const server = stubServer();
    const tabAsk = vi.fn(async () => "tab-should-not-run");
    const real = globalThis.fetch;
    let claims = 0;
    let looks = 0;
    let cut = false;
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      if (url.endsWith("/claim")) claims++;
      if (url.includes("/page") && !cut) {
        cut = true;
        throw new TypeError("network");
      }
      if (url.includes("/letter/") && ++looks === 2) {
        Object.assign(server.boxes.get("nav")!.letters[0]!, { deliveryState: "completed", agentReceipt: true, responseText: "done" });
      }
      return real(url, init);
    });
    const inbox = createInbox({ directory: () => makeDirectory(), ask: tabAsk, pollMs: 10 });
    await expect(inbox.deliver({ id: "cut-1", recipientId: "nav", entry: "Hi", history: [] })).resolves.toBe("done");
    expect([cut, claims]).toEqual([true, 0]);
    expect(tabAsk).not.toHaveBeenCalled();
    inbox.dispose();
  });

  test("returning during a server lease waits without a second ask and without a claim", async () => {
    const server = stubServer();
    const tabAsk = vi.fn(async () => "tab-should-not-run");
    const real = globalThis.fetch;
    let claims = 0;
    let looks = 0;
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      if (url.endsWith("/claim")) claims++;
      // A cut connection and a restarting server: neither is a failed answer.
      if (url.includes("/letter/") && ++looks === 1) throw new TypeError("network");
      if (url.includes("/letter/") && looks === 2) return Response.json({ error: "starting" }, { status: 502 });
      return real(url, init);
    });
    const inbox = createInbox({ directory: () => makeDirectory(), ask: tabAsk, pollMs: 10 });
    await postSend("nav", "bg-1", "In bg");
    const box = server.boxes.get("nav")!;
    const letter = box.letters[0]!;
    letter.deliveryState = "claimed";
    box.lease = { claimId: "claim-bg", letterIds: [letter.id], binding: letter.binding, scope: letter.scope, claimedAtMs: Date.now(), expiresAtMs: Date.now() + 60_000 };
    const replyPromise = inbox.deliver({ id: "bg-1", recipientId: "nav", entry: "In bg", history: [] });
    setTimeout(() => {
      Object.assign(letter, { deliveryState: "completed", agentReceipt: true, responseText: "background-answer", completedAtMs: Date.now() });
      box.lease = null;
    }, 150);
    expect(await replyPromise).toBe("background-answer");
    expect(tabAsk).not.toHaveBeenCalled();
    expect(claims).toBe(0);
    inbox.dispose();
  });
});

describe("F72 hostInbox and localization parity", () => {
  test("deduplicates plain calls and keeps full prompts out of durable plan and dialogue instructions", async () => {
    const server = stubServer(() => "server-reply");
    const ask = vi.fn(async () => "host-reply");
    const ports: HostInboxPorts = {
      activeAccount: (d, m) => d.subscriptions.find((s) => s.id === m?.subscriptionId && s.enabled),
      agentContext: () => "",
      meetingToolPrompt: () => "",
      parseMeetingTurnReply: (raw) => ({ ok: true, reply: raw }),
      messages: { paused: "paused", cancelled: "cancelled", failed: "failed", unavailable: "unavailable", noAccess: "noAccess" },
    };
    let api!: ReturnType<typeof useInboxDelivery>;
    function Probe() {
      api = useInboxDelivery({ enabled: true, paused: false, directory: makeDirectory(), execution: { ask, call: vi.fn(async () => "call-reply") }, ports });
      return null;
    }
    renderToStaticMarkup(<LocaleProvider initial="ru"><Probe /></LocaleProvider>);
    expect(await Promise.all([
      api.deliverDirect({ id: "dup-plain", recipientId: "first-officer", entry: "Hi", history: [] }),
      api.deliverDirect({ id: "dup-plain", recipientId: "first-officer", entry: "Hi", history: [] }),
    ])).toEqual(["server-reply", "server-reply"]);
    expect(server.sentBodies.filter((b) => b.id === "dup-plain")).toHaveLength(1);
    expect(ask).not.toHaveBeenCalled();
    await api.deliverDirect({ id: "plan-id", recipientId: "first-officer", entry: "Plan", history: [], source: "system", instructions: "Do plan" });
    await api.deliverDirect({ id: "dlg-id", recipientId: "first-officer", entry: "Talk", history: [], source: "captain", senderId: "captain", scope: "direct:captain", instructions: "Direct" });
    await api.deliverOfficerMission({ id: "cmd-id", recipientId: "first-officer", prompt: "Secret", visible: "Run", history: [] });
    expect(server.sentBodies.find((b) => b.id === "plan-id")?.instruction).toEqual({ kind: "plan", instructions: "Do plan" });
    expect(server.sentBodies.find((b) => b.id === "dlg-id")?.instruction).toEqual({ kind: "dialogue", instructions: "Direct" });
    await api.deliverOfficerMission({ id: "mission-dlg", recipientId: "first-officer", senderId: "captain", prompt: "Private", visible: "Ask", history: [], dialogue: true });
    expect(server.sentBodies.find((b) => b.id === "mission-dlg")).not.toHaveProperty("instruction");
    expect(server.sentBodies.find((b) => b.id === "cmd-id")).not.toHaveProperty("instruction");
    api.inbox?.dispose();
  });

  test("a plain letter to an agent whose computer is off is sent and waits; one with instructions is refused", async () => {
    const server = stubServer();
    const ports: HostInboxPorts = {
      // The computer is off: there is no account to ask now.
      activeAccount: () => undefined,
      agentContext: () => "",
      meetingToolPrompt: () => "",
      parseMeetingTurnReply: (raw) => ({ ok: true, reply: raw }),
      messages: { paused: "paused", cancelled: "cancelled", failed: "failed", unavailable: "unavailable", noAccess: "noAccess" },
    };
    const on = makeDirectory();
    const off: Directory = { ...on, machines: on.machines.map((m) => ({ ...m, online: false })) };
    let api!: ReturnType<typeof useInboxDelivery>;
    function Probe() {
      api = useInboxDelivery({ enabled: true, paused: false, directory: off, execution: { ask: vi.fn(async () => ""), call: vi.fn(async () => "") }, ports });
      return null;
    }
    renderToStaticMarkup(<LocaleProvider initial="ru"><Probe /></LocaleProvider>);
    const onTaken = vi.fn();
    const error = (await api.deliverDirect({ id: "away-1", recipientId: "first-officer", entry: "Hi", history: [], onTaken }).catch((e) => e)) as QueuedDeliveryError;
    expect([error.code, error.queued, onTaken.mock.calls.length]).toEqual(["unavailable", true, 1]);
    expect(server.sentBodies.map((b) => b.id)).toEqual(["away-1"]);
    await expect(api.deliverDirect({ id: "away-2", recipientId: "first-officer", entry: "Hi", history: [], instructions: "Do plan" })).rejects.toThrow("unavailable");
    expect(server.sentBodies).toHaveLength(1);
    api.inbox?.dispose();
  });

  test("ru/en/pt-BR key parity and key panel states render", () => {
    const ruKeys = Object.keys(inboxCopy.ru).sort();
    expect(Object.keys(inboxCopy.en).sort()).toEqual(ruKeys);
    expect(Object.keys(inboxCopy["pt-BR"]).sort()).toEqual(ruKeys);
    const dir: Directory = makeDirectory();
    expect(renderToStaticMarkup(<LocaleProvider initial="ru"><InboxView directory={dir} paused /></LocaleProvider>)).toContain("Старпом");
  });
});
