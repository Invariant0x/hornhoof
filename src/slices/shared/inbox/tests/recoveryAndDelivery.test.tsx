import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import { useInboxDelivery, type HostInboxPorts } from "../ui/web/hostInbox";
import { inboxCopy } from "../ui/web/locale";
import { createInbox } from "../ui/web/delivery";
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

test("F72: a letter to an agent that cannot be asked is in the box, and its error says so", async () => {
  stubServer();
  const inbox = createInbox({ directory: () => makeDirectory(), ask: async () => "ok" });
  const sent = inbox.deliver({ id: "u-1", recipientId: "eng", entry: "Offline", history: [] });
  await expect(sent).rejects.toMatchObject({ code: "unavailable", queued: true });
  inbox.dispose();
});

test("F72: a line that waits for its owner says so in the box, which stays open", async () => {
  stubServer();
  const waiting: string[] = [];
  const inbox = createInbox({
    directory: () => makeDirectory(),
    onOwnerAction: (id) => waiting.push(id),
    ask: async () => { throw new ApiError(409, "owner_action_required"); },
  });
  void inbox.deliver({ id: "oa-1", recipientId: "first-officer", entry: "Hold", history: [], hasOverride: true }).catch(() => undefined);
  await vi.waitFor(() => expect(waiting).toEqual(["first-officer"]));
  const page = await inbox.page("first-officer");
  expect([page.status, page.waitingReasonCode]).toEqual(["open", "owner_action_required"]);
  inbox.dispose();
});

test("one request is held for all the letters a page waits for, and none by a page nobody sees", async () => {
  const server = stubServer();
  const real = globalThis.fetch;
  const open = new Set<AbortSignal>();
  let asked = 0;
  let most = 0;
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    if (!url.includes("after=")) return real(url, init);
    asked++;
    const signal = init!.signal!;
    open.add(signal);
    most = Math.max(most, open.size);
    // Held until the page lets go of it, or for a moment.
    await new Promise<void>((done) => {
      setTimeout(done, 20);
      signal.addEventListener("abort", () => done());
    });
    open.delete(signal);
    return real(url, init);
  });
  const page = Object.assign(new EventTarget(), { hidden: false });
  vi.stubGlobal("document", page);
  const inbox = createInbox({ directory: () => makeDirectory(), ask: async () => "ok" });
  const sent = ["nav", "eng"].map((recipientId) =>
    inbox.deliver({ id: `one-${recipientId}`, recipientId, entry: "Hi", history: [] }).catch(() => undefined),
  );
  await vi.waitFor(() => expect(asked).toBeGreaterThan(2));
  expect(most).toBe(1);
  page.hidden = true;
  await new Promise((done) => setTimeout(done, 100));
  const before = asked;
  await new Promise((done) => setTimeout(done, 100));
  expect(asked).toBe(before);
  page.hidden = false;
  page.dispatchEvent(new Event("visibilitychange"));
  await vi.waitFor(() => expect(asked).toBeGreaterThan(before));
  inbox.dispose();
  await Promise.all(sent);
  expect([...open].every((signal) => signal.aborted)).toBe(true);
  expect(server.boxes.size).toBeGreaterThan(0);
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
    const inbox = createInbox({ directory: () => makeDirectory(), ask: tabAsk });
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
    const inbox = createInbox({ directory: () => makeDirectory(), ask: tabAsk });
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
  test("deduplicates plain calls and keeps full prompts out of durable instructions", async () => {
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
    await api.deliverDirect({ id: "dlg-id", recipientId: "first-officer", entry: "Talk", history: [], source: "captain", senderId: "captain", scope: "direct:captain", instructions: "Direct" });
    expect(server.sentBodies.find((b) => b.id === "dlg-id")?.instruction).toEqual({ kind: "dialogue", instructions: "Direct" });
    await api.deliverOfficerMission({ id: "mission-dlg", recipientId: "first-officer", senderId: "captain", prompt: "Private", visible: "Ask", history: [] });
    expect(server.sentBodies.find((b) => b.id === "mission-dlg")).not.toHaveProperty("instruction");
    api.inbox?.dispose();
  });

  test("a letter to an agent whose computer is off is sent and waits on the server", async () => {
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
    const sent = api.deliverDirect({ id: "away-1", recipientId: "first-officer", entry: "Hi", history: [], onTaken });
    await expect(sent).rejects.toMatchObject({ code: "unavailable", queued: true });
    expect(onTaken).toHaveBeenCalledTimes(1);
    expect(server.sentBodies.map((b) => b.id)).toEqual(["away-1"]);
    api.inbox?.dispose();
  });

  test("ru/en/pt-BR key parity", () => {
    const ruKeys = Object.keys(inboxCopy.ru).sort();
    expect(Object.keys(inboxCopy.en).sort()).toEqual(ruKeys);
    expect(Object.keys(inboxCopy["pt-BR"]).sort()).toEqual(ruKeys);
  });
});
