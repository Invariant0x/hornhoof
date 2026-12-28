import { createElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { useCentreGroups } from "./centreGroups";
import centreGroupsSrc from "./centreGroups.ts?raw";
import { unlistedGroups, useCommsHost } from "./delivery";
import deliverySrc from "./delivery.ts?raw";
import * as chats from "../../slices/shared/inbox/ui/web";
import previewSrc from "./preview.tsx?raw";

const inbox = vi.hoisted(() => ({
  loadGroup: vi.fn(async (_id: string) => []),
  sendGroup: vi.fn(async (_id: string, _text: string, _history: unknown[], _clientId: string) => []),
}));
// The services' slices as the host sees them: Telegram gives a connector in the state of `states`, Slack none; a panel
// says which it is.
const { mark, states } = vi.hoisted(() => {
  const states: Record<"telegram" | "slack", string | undefined> = { telegram: "ready", slack: undefined };
  return {
    states,
    mark: (id: "telegram" | "slack") => ({
      useConnector: ({ open }: { paused?: boolean; open: () => void }) => {
        const state = states[id];
        return state ? { id, label: id, Logo: () => null, state, open } : undefined;
      },
      ConnectPanel: ({ paused }: { paused?: boolean }) => `panel ${id}, paused ${String(paused)}`,
    }),
  };
});
vi.mock("../../slices/shared/telegram/ui/web", () => mark("telegram"));
vi.mock("../../slices/shared/slack/ui/web", () => mark("slack"));
// The server's summary, as far as the host has it.
const served = vi.hoisted(() => ({ summary: undefined as { reach?: readonly string[] } | undefined }));
vi.mock("../../slices/shared/inbox/ui/web", async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  ...inbox,
  useInboxSummary: () => ({ summary: served.summary, refresh: () => {}, read: async () => true }),
}));

// READ + U3 in the host: the one summary per user, and what the Bridge, the worldless tabs and WorkChat take from it.
type Deps = Parameters<typeof useCommsHost>[0];
type Log = Parameters<Deps["sendChat"]>[2];

function hostOf(deps: Deps) {
  let host: ReturnType<typeof useCommsHost> | undefined;
  function Probe() {
    host = useCommsHost(deps);
    return null;
  }
  renderToStaticMarkup(createElement(Probe));
  if (!host) throw Error("the hook did not run");
  return host;
}

function setup(workId?: string, user = true, groupId?: string) {
  const sendChat = vi.fn<Deps["sendChat"]>(async () => "agent");
  const officerReply = vi.fn<(text: string) => Promise<string>>(async () => "officer");
  const selectWorkId = vi.fn<(id: string | undefined) => void>();
  const closeMeeting = vi.fn<() => void>();
  const openGroup = vi.fn<(id: string | undefined) => void>();
  const openService = vi.fn<(service: "telegram" | "slack" | undefined) => void>();
  const actions: ReactNode = "actions";
  const server = user ? { session: { user: { id: "u1", name: "Cap" } } } : { session: {} };
  const deps = {
    canLink: true,
    server,
    mira: { id: "mira" },
    workId,
    bridgeContacts: { mira: {}, kai: {}, lea: {} },
    groups: { list: { ops: { name: "Ops", members: ["kai"] } }, id: groupId, open: openGroup },
    paused: false,
    connect: { service: undefined, open: openService },
    selectWorkId,
    closeMeeting,
    sendChat,
    officerReply,
    actions,
    readLine: (_: string, text: string) => text,
  };
  return { deps, sendChat, officerReply, selectWorkId, closeMeeting, openGroup, openService, actions };
}

describe("useCommsHost: the messenger's host", () => {
  it("one user's chat: the key is the user, else local; one read for the Bridge and WorkChat", () => {
    const { deps } = setup("kai");
    const host = hostOf(deps);
    expect(host.key).toBe("u1");
    expect(hostOf(setup("kai", false).deps).key).toBe("local");
    expect(host.bridge.onReadConversation).toBe(host.workChat.onReadConversation);
    expect(host.workChat.fresh).toBeUndefined();
  });

  it("officer's lines go to the officer, the others through the chat, both forwarding receipt callbacks; the actions only in the officer's dialog", async () => {
    const { deps, sendChat, officerReply, actions } = setup("mira");
    const host = hostOf(deps);
    const log: Log = [];
    const told = vi.fn();
    await expect(host.workChat.onSend("mira", "hi", log, told)).resolves.toBe("officer");
    await expect(host.workChat.onSend("kai", "hi", log, told)).resolves.toBe("agent");
    await expect(host.reply("kai", "ping", log, told)).resolves.toBe("agent");
    expect(officerReply).toHaveBeenCalledWith("hi", told);
    expect(sendChat).toHaveBeenCalledWith("kai", "hi", log, told);
    expect(sendChat).toHaveBeenCalledWith("kai", "ping", log, told);
    expect(host.workChat.actions).toBe(actions);
    expect(hostOf(setup("kai").deps).workChat.actions).toBeUndefined();
  });

  it("refreshes the same summary after either officer chat or a regular reply, including a saved failure", async () => {
    const refresh = vi.fn();
    const summary = vi.spyOn(chats, "useInboxSummary").mockReturnValue({ summary: undefined, refresh, read: vi.fn() });
    try {
      const { deps, officerReply } = setup("mira");
      const host = hostOf({ ...deps, officerRevision: "1:4" });
      expect(host.workChat.revision).toBe("1:4");
      expect(hostOf({ ...deps, officerRevision: "1:4", workId: "kai" }).workChat.revision).toBeUndefined();
      expect(hostOf({ ...setup("mira", true, "ops").deps, officerRevision: "1:4" }).workChat.revision).toBeUndefined();
      await host.officerReply?.("bridge");
      await host.reply("kai", "hi", []);
      officerReply.mockRejectedValueOnce({ saved: true });
      await expect(host.workChat.onSend("mira", "chat", [])).rejects.toMatchObject({ saved: true });
      expect(refresh).toHaveBeenCalledTimes(3);
      expect(officerReply).toHaveBeenCalledTimes(2);
    } finally {
      summary.mockRestore();
    }
  });

  it("a contact picked closes the meeting; an opened direct dialog is the contact; files in every direct dialog, the officer's too, and in a department group", () => {
    const { deps, selectWorkId, closeMeeting } = setup("kai");
    const chat = hostOf(deps).workChat;
    chat.onSelectThread({ kind: "direct", id: "kai" });
    expect(closeMeeting).toHaveBeenCalledTimes(1);
    chat.onDialog({ kind: "direct", id: "lea" });
    expect(selectWorkId.mock.calls).toEqual([["kai"], ["lea"]]);
    expect(chat.filesIn({ kind: "direct", id: "kai" })).toBe(true);
    expect(chat.filesIn({ kind: "direct", id: "mira" })).toBe(true);
    expect(chat.filesIn({ kind: "group", id: "ops" })).toBe(true);
  });

  it("only a connected user gets actual media ports for their thread", () => {
    const { deps } = setup("kai");
    const ports = hostOf(deps).workChat.media;
    expect(ports?.url("direct:kai", "a".repeat(32))).toMatch(/\/media\/a{32}$/);
    expect(ports?.delivery).toBeTypeOf("function");
    // A file the project already has is attached from its list or by its address, without sending it again.
    expect(ports?.files).toBeTypeOf("function");
    expect(ports?.take).toBeTypeOf("function");
    expect(ports?.link?.("/api/shared/message-media/direct%3Akai/media/" + "a".repeat(32))?.thread).toBe("direct:kai");
    expect(hostOf(setup("kai", false).deps).workChat.media).toBeUndefined();
    // A member attaches files of their own; the files of the project stay the captain's.
    const members = hostOf({ ...deps, canLink: false }).workChat.media;
    expect(members?.upload).toBeDefined();
    expect([members?.files, members?.take]).toEqual([undefined, undefined]);
  });

  it("Preview takes the summary, the reply and WorkChat's props from useCommsHost only", () => {
    expect(previewSrc).not.toContain("useInboxSummary(");
    expect(previewSrc.match(/useCommsHost\(/g)).toHaveLength(1);
    expect(deliverySrc).toMatch(/useInboxSummary\(!!p\.server\?\.session\.user, userId,/);
    expect(deliverySrc).toContain("fresh: freshFor(summary, workContact),");
    const bridge = previewSrc.slice(previewSrc.indexOf("<Bridge"), previewSrc.indexOf("onCrewHold="));
    expect(bridge).toContain("agentReply={comms.reply}");
    expect(bridge).toContain("{...comms.bridge}");
    expect(previewSrc).toMatch(/<WorldlessNav[\s\S]*?unread=\{comms\.unread\}[\s\S]*?\/>/);
    const chat = previewSrc.slice(previewSrc.indexOf("<WorkChat"), previewSrc.indexOf("meeting={", previewSrc.indexOf("<WorkChat")));
    // A reset memory, or a server that is back, reads the thread again and keeps every draft.
    expect(chat).toContain("key={comms.key}");
    expect(chat).toContain('revision={(comms.workChat.revision ?? "") + resetVersion + (server?.lost ?? "")}');
    expect(chat).not.toContain("selectedId=");
    expect(chat).toContain("{...comms.workChat}");
    expect(chat).not.toContain("onSend=");
    expect(chat).not.toContain("media=");
  });
});

describe("useCommsHost: the groups of the Communications centre", () => {
  it("`selected` is only the thread the address names; the picked contact (the address's, else the officer, else the first) is `selectedId`", () => {
    const named = hostOf(setup("kai").deps).workChat;
    expect(named.selected).toEqual({ kind: "direct", id: "kai" });
    expect(named.selectedId).toBe("kai");
    // /chat with the first agent picked in the wide list: no thread is named, a narrow screen stays on the list.
    const bare = hostOf(setup(undefined).deps).workChat;
    expect(bare.selected).toBeUndefined();
    expect(bare.selectedId).toBe("mira");
    expect(hostOf(setup("ghost").deps).workChat.selectedId).toBe("mira");
    expect(hostOf(setup(undefined, true, "ops").deps).workChat.selected).toEqual({ kind: "group", id: "ops" });
  });

  it("an opened dialog is the address's thread; Back (no dialog) leaves the centre itself", () => {
    const { deps, selectWorkId, openGroup } = setup("kai", true, "ops");
    const chat = hostOf(deps).workChat;
    chat.onDialog({ kind: "direct", id: "lea" });
    chat.onDialog({ kind: "group", id: "ops" });
    chat.onDialog(undefined);
    expect(selectWorkId.mock.calls).toEqual([["lea"], [undefined]]);
    expect(openGroup.mock.calls).toEqual([[undefined], ["ops"], [undefined]]);
  });

  it("on the first render, before the contacts come, the address's conversation or group is already the open one", () => {
    const first = (workId?: string, groupId?: string) => hostOf({ ...setup(workId, true, groupId).deps, bridgeContacts: {} }).workChat.selected;
    expect(first("kai")).toEqual({ kind: "direct", id: "kai" });
    expect(first(undefined, "ops")).toEqual({ kind: "group", id: "ops" });
    expect(first()).toBeUndefined();
    // Back/forward, a card and a group set the same workId or group, so they give the same thread.
    expect(hostOf(setup("lea").deps).workChat.selected).toEqual({ kind: "direct", id: "lea" });
  });

  it("a signed-in member who is not the local owner sees the groups the server gave and opens one", () => {
    const { deps, openGroup } = setup(undefined, true, "ops");
    const chat = hostOf({ ...deps, canLink: false }).workChat;
    expect(chat.groups).toEqual({ ops: { name: "Ops", members: ["kai"] } });
    expect(chat.selected).toEqual({ kind: "group", id: "ops" });
    chat.onSelectThread({ kind: "group", id: "ops" });
    expect(openGroup).toHaveBeenCalledWith("ops");
  });

  it("a member who is not the local owner may write in a group (the server checks the rights); a direct dialog stays paused", () => {
    const { deps } = setup("kai", true, "ops");
    const member = hostOf({ ...deps, canLink: false }).workChat;
    expect(member.groupPaused).toBe(false);
    expect(member.paused).toBe(true);
    // The bridge and the centre close the message field by one rule.
    const bridgeClosed = (host: typeof deps) => hostOf(host).bridge.closedTo("kai");
    expect([member.closed, bridgeClosed({ ...deps, canLink: false }), bridgeClosed(deps)]).toEqual([true, true, false]);
    // Their own agent: the field is open, and only a pause of work closes it.
    served.summary = { reach: ["kai"] };
    const mine = hostOf({ ...deps, canLink: false }).workChat;
    expect([mine.closed, mine.paused, bridgeClosed({ ...deps, canLink: false })]).toEqual([false, false, false]);
    served.summary = undefined;
    const owner = hostOf(deps).workChat;
    expect([owner.paused, owner.groupPaused]).toEqual([false, false]);
    const pausedHost = hostOf({ ...deps, paused: true, canLink: false }).workChat;
    expect([pausedHost.paused, pausedHost.groupPaused]).toEqual([true, true]);
  });

  it("a member answers an agent that wrote to them, the officer too: the server says whom", async () => {
    served.summary = { reach: ["mira"] };
    const { deps, sendChat, officerReply } = setup("mira");
    const host = hostOf({ ...deps, canLink: false });
    expect([host.workChat.closed, host.workChat.paused, host.bridge.closedTo("kai")]).toEqual([false, false, true]);
    await host.workChat.onSend("mira", "On it", []);
    expect(sendChat).toHaveBeenCalledWith("mira", "On it", [], undefined);
    expect(officerReply).not.toHaveBeenCalled();
    served.summary = undefined;
  });

  it("the user's groups are listed; picking a group opens it, picking a member closes the group", () => {
    const { deps, selectWorkId, closeMeeting, openGroup } = setup("kai");
    const chat = hostOf(deps).workChat;
    expect(chat.groups).toEqual({ ops: { name: "Ops", members: ["kai"] } });
    chat.onSelectThread({ kind: "group", id: "ops" });
    chat.onSelectThread({ kind: "direct", id: "lea" });
    expect(openGroup.mock.calls).toEqual([["ops"], [undefined]]);
    expect(selectWorkId.mock.calls).toEqual([["lea"]]);
    expect(closeMeeting).toHaveBeenCalledTimes(2);
  });

  // Who gets a group's file is not the host's rule: the server cuts off an agent who left the department
  // (src/slices/shared/message-media/tests/rooms.rs: a_group_agent_who_left_the_department_gets_nothing_more_and_the_others_still_do),
  // and inbox's post_message binds the files of a group letter to each member's own letter.
  it("a group's lines come and go only through the inbox slice's client, and the group's files go the same way: drafts through message-media, the letter through inbox, whose server checks who is in the group", async () => {
    const chat = hostOf(setup("kai").deps).workChat;
    await chat.loadGroup("ops");
    await chat.onSendGroup("ops", "hi", [], "c-1");
    expect(inbox.loadGroup).toHaveBeenCalledWith("ops", { after: undefined });
    expect(inbox.sendGroup).toHaveBeenCalledWith("ops", "hi", [], "c-1");
    expect(chat.filesIn({ kind: "group", id: "ops" })).toBe(true);
    // The ports of a group are the chat's own: no second road, and the host decides nothing about who is in it.
    expect(chat.media?.url("group:ops", "a".repeat(32))).toMatch(/\/media\/a{32}$/);
    expect(deliverySrc).not.toMatch(/attach|hh-file/);
    expect(deliverySrc).not.toContain("/groups");
    expect(centreGroupsSrc).not.toContain("/groups");
    expect(centreGroupsSrc).toMatch(/import \{ [^}]*listGroups[^}]* \} from "\.\.\/\.\.\/slices\/shared\/inbox\/ui\/web";/);
  });

  it("the list is read only for a signed-in user: until it comes the groups are not known; without a user there are none", () => {
    let seen: ReturnType<typeof useCentreGroups> | undefined;
    const probe = (on: boolean) => {
      function Probe() {
        seen = useCentreGroups(on, "ops", "mira");
        return null;
      }
      renderToStaticMarkup(createElement(Probe));
      return seen;
    };
    expect(probe(true)).toMatchObject({ list: undefined, ids: undefined, id: "ops" });
    expect(probe(false)).toMatchObject({ list: undefined, ids: [], id: "ops" });
  });

  it("a group the summary names and the list lacks makes the list old; agents and known groups do not", () => {
    const list = { ops: {} };
    expect(unlistedGroups({ kai: 2, "group:ops": 1 }, list)).toBe("");
    expect(unlistedGroups({ kai: 2, "group:new": 1 }, list)).toBe("group:new");
    // Before the first read the list is not old, it is not there yet.
    expect(unlistedGroups({ "group:new": 1 }, undefined)).toBe("");
  });

  it("Preview gives the centre its conversation, contacts and groups, and WorkChat its selection only through useCommsHost", () => {
    expect(previewSrc).toMatch(/useCommsHost\(\{[^}]*\bworkId, bridgeContacts,[^}]*\bgroups,/);
    expect(previewSrc).not.toContain("const workContact");
  });
});

describe("useCommsHost: Telegram and Slack in the Communications centre", () => {
  it("a button only for a service whose slice gives a connector; it opens /chat/connect/<service> and keeps the conversation", () => {
    const { deps, openService, selectWorkId, openGroup } = setup("kai");
    const chat = hostOf(deps).workChat;
    expect(chat.connectors.map((c) => c.id)).toEqual(["telegram"]);
    chat.connectors[0]?.open();
    expect(openService).toHaveBeenCalledWith("telegram");
    expect(selectWorkId).not.toHaveBeenCalled();
    expect(openGroup).not.toHaveBeenCalled();
  });

  it("a connector in the state setup (Connect, for the local owner) reaches WorkChat as the slice gives it", () => {
    states.telegram = "setup";
    try {
      expect(hostOf(setup("kai").deps).workChat.connectors.map((c) => [c.id, c.state])).toEqual([["telegram", "setup"]]);
    } finally {
      states.telegram = "ready";
    }
  });

  it("the address's service panel goes into WorkChat in place of the conversation; To conversations closes it", () => {
    const { deps, openService } = setup("kai");
    const slack = hostOf({ ...deps, paused: true, connect: { ...deps.connect, service: "slack" } });
    expect(renderToStaticMarkup(createElement("div", null, slack.workChat.servicePanel))).toBe("<div>panel slack, paused true</div>");
    expect(slack.workChat.paused).toBe(true);
    slack.workChat.onServiceBack();
    expect(openService).toHaveBeenCalledWith(undefined);
    // The conversation under the panel stays the address's: back to it, not to the bare centre.
    expect(slack.workChat.selected).toEqual({ kind: "direct", id: "kai" });
    expect(hostOf(deps).workChat.servicePanel).toBeUndefined();
    expect("panel" in hostOf(deps)).toBe(false);
    expect(hostOf({ ...deps, canLink: false }).workChat.paused).toBe(true);
  });

  it("picking a conversation or a group closes the service's panel", () => {
    const { deps, openService } = setup("kai");
    const chat = hostOf({ ...deps, connect: { ...deps.connect, service: "telegram" } }).workChat;
    chat.onSelectThread({ kind: "direct", id: "lea" });
    chat.onSelectThread({ kind: "group", id: "ops" });
    expect(openService.mock.calls).toEqual([[undefined], [undefined]]);
  });

  it("Preview has one window with the chat only, no panel above or under it; the services come only through useCommsHost", () => {
    expect(previewSrc).toMatch(/useCommsHost\(\{[^}]*\bpaused,[^}]*connect: address\.connect/);
    const window = previewSrc.slice(previewSrc.indexOf("<Window title={t.chat}"), previewSrc.indexOf("meeting={", previewSrc.indexOf("<WorkChat")));
    expect(window).toMatch(/<Window title=\{t\.chat\}[^\n]*>\n\s*<WorkChat/);
    expect(previewSrc).not.toContain("comms.panel");
    expect(window).not.toContain("servicePanel=");
    expect(window).not.toContain("paused=");
    expect(window).not.toContain("connectors=");
    expect(previewSrc).not.toContain("slices/telegram");
    expect(previewSrc).not.toContain("slices/slack");
  });
});
