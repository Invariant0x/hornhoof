import { describe, expect, it } from "vitest";
import { vi } from "vitest";
import { createRouteHistory, type Place } from "./address";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import {
  addressState,
  firstPanels,
  hostOfPlace,
  lateCorrection,
  openScreen,
  hostStart,
  knownOf,
  placeOfHost,
  talkOf,
  useAddressHost,
  type HostPlaceState,
} from "./hostAddress";
import previewSrc from "./preview.tsx?raw";

const known = { memberIds: new Set(["mira", "hugo"]), taskIds: new Set(["t-1"]), groupIds: new Set(["ops"]) };
const view = (s: Partial<HostPlaceState>): HostPlaceState => ({ panels: [], terminalFrom: "chat", ...s });

describe("the screen the host shows, as an address", () => {
  it("names the tab, the card, the terminal and where the terminal was opened from", () => {
    expect(placeOfHost(view({}))).toEqual({ screen: "home" });
    expect(placeOfHost(view({ panels: ["tasks"] }))).toEqual({ screen: "tab", tab: "tasks" });
    expect(placeOfHost(view({ panels: ["crew"] }))).toEqual({ screen: "tab", tab: "crew" });
    expect(placeOfHost(view({ panels: ["crew"], profileId: "mira" }))).toEqual({ screen: "member", id: "mira" });
    expect(
      placeOfHost(view({ panels: ["crew", "terminal"], profileId: "mira", terminalId: "mira", terminalFrom: "profile" })),
    ).toEqual({ screen: "terminal", id: "mira", from: "member" });
    expect(placeOfHost(view({ panels: ["terminal"], terminalId: "hugo", terminalFrom: "chat" }))).toEqual({
      screen: "terminal",
      id: "hugo",
      from: "bridge",
    });
    expect(placeOfHost(view({ chatId: "mira" }))).toEqual({ screen: "bridge", id: "mira" });
    expect(placeOfHost(view({ panels: ["tasks"], taskId: "t-1" }))).toEqual({ screen: "task", id: "t-1" });
  });

  it("a screen without an address of its own (a draft, the guide) is the root", () => {
    for (const panels of [["phone"], ["start"], ["provider"], ["add"]] as const) {
      expect(placeOfHost(view({ panels: [...panels] }))).toEqual({ screen: "home" });
    }
  });
});

describe("an address, as the screen the host opens", () => {
  it("opens the card, the chat and the terminal of a crew member that exists", () => {
    expect(hostOfPlace({ screen: "member", id: "mira" }, known)).toEqual({
      panels: ["crew"],
      profileId: "mira",
    });
    expect(hostOfPlace({ screen: "bridge", id: "hugo" }, known)).toEqual({ panels: [], chatId: "hugo" });
    expect(hostOfPlace({ screen: "terminal", id: "mira", from: "member" }, known)).toEqual({
      panels: ["crew", "terminal"],
      profileId: "mira",
      terminalId: "mira",
      terminalFrom: "profile",
    });
    expect(hostOfPlace({ screen: "terminal", id: "hugo", from: "bridge" }, known)).toEqual({
      panels: ["terminal"],
      chatId: "hugo",
      terminalId: "hugo",
      terminalFrom: "chat",
    });
  });

  it("a task opens the Tasks tab with that task, never its discussion: a reload must not gather a meeting again", () => {
    expect(hostOfPlace({ screen: "task", id: "t-1" }, known)).toEqual({ panels: ["tasks"], taskId: "t-1" });
  });

  it("an outdated address (a member who left, a task that is gone) opens the nearest screen and corrects the address", () => {
    expect(hostOfPlace({ screen: "member", id: "ghost" }, known)).toEqual({
      panels: ["crew"],
      corrected: { screen: "tab", tab: "crew" },
    });
    expect(hostOfPlace({ screen: "terminal", id: "ghost", from: "member" }, known)).toEqual({
      panels: ["crew"],
      corrected: { screen: "tab", tab: "crew" },
    });
    expect(hostOfPlace({ screen: "bridge", id: "ghost" }, known)).toEqual({
      panels: [],
      corrected: { screen: "home" },
    });
    expect(hostOfPlace({ screen: "terminal", id: "ghost", from: "bridge" }, known)).toEqual({
      panels: [],
      corrected: { screen: "home" },
    });
    expect(hostOfPlace({ screen: "task", id: "gone" }, known)).toEqual({
      panels: ["tasks"],
      corrected: { screen: "tab", tab: "tasks" },
    });
  });

  it("every opened screen gives back its own address", () => {
    for (const place of [
      { screen: "home" },
      { screen: "tab", tab: "settings" },
      { screen: "member", id: "mira" },
      { screen: "tab", tab: "chat" },
      { screen: "chat", id: "mira" },
      { screen: "group", id: "ops" },
      { screen: "bridge", id: "mira" },
      { screen: "crewTab", tab: "subscriptions" },
      { screen: "crewTab", tab: "machines" },
      { screen: "task", id: "t-1" },
      { screen: "terminal", id: "mira", from: "member" },
      { screen: "terminal", id: "mira", from: "chat" },
      { screen: "terminal", id: "mira", from: "bridge" },
    ] as const) {
      const opened = hostOfPlace(place, known);
      expect(placeOfHost(view(opened)), JSON.stringify(place)).toEqual(place);
    }
  });
});

describe("the first screen of the page", () => {
  it("comes from the address of a direct entry or a reload", () => {
    expect(hostStart("/crew/mira", known)).toEqual({ panels: ["crew"], profileId: "mira" });
    expect(hostStart("/bridge/ghost", known)).toEqual({ panels: [], corrected: { screen: "home" } });
  });

  it("is left to the app when the address names no screen (an invitation, the guide, the canon)", () => {
    for (const hash of ["", "#canon", "#welcome", "#invite=x", "#login=x"]) expect(hostStart(hash, known)).toBeUndefined();
  });
});

describe("the host shows the screen of the address", () => {
  it("the first panels: the guide, then the canon, then the address, else none", () => {
    const start = { panels: ["crew" as const], profileId: "mira" };
    expect(firstPanels(start, true, true)).toEqual(["start"]);
    expect(firstPanels(start, false, true)).toEqual(["canon"]);
    expect(firstPanels(start, false, false)).toEqual(["crew"]);
    expect(firstPanels(undefined, false, false)).toEqual([]);
  });

  it("a chat of the address opens as a talk, unless a terminal over it is the screen", () => {
    expect(talkOf({ panels: [], chatId: "mira" })).toEqual({ view: "talk", id: "mira" });
    expect(talkOf({ panels: ["terminal"], chatId: "mira", terminalId: "mira", terminalFrom: "chat" })).toBeUndefined();
    expect(talkOf(undefined)).toBeUndefined();
  });

  it("a terminal for setup writes no address: the address stays on the screen under it", () => {
    const setup = { terminalId: "hugo", terminalFrom: "setup", crewTab: "members" } as const;
    expect(placeOfHost(addressState({ ...setup, stack: ["crew", "terminal"] }))).toEqual({ screen: "tab", tab: "crew" });
    expect(placeOfHost(addressState({ ...setup, stack: ["terminal"] }))).toEqual({ screen: "home" });
    expect(placeOfHost(addressState({ ...setup, stack: ["chat", "terminal"], workId: "mira" }))).toEqual({ screen: "chat", id: "mira" });
  });

  it("a window without an address leaves the address on the screen under it", () => {
    const over = (stack: Parameters<typeof addressState>[0]["stack"]) =>
      placeOfHost(addressState({ stack, terminalFrom: "chat", crewTab: "subscriptions" }));
    expect(over(["crew", "provider"])).toEqual({ screen: "crewTab", tab: "subscriptions" });
    expect(over(["tasks", "phone"])).toEqual({ screen: "tab", tab: "tasks" });
    expect(over(["chat", "add"])).toEqual({ screen: "tab", tab: "chat" });
    expect(over(["phone"])).toEqual({ screen: "home" });
  });

  it("a terminal from the Communications centre is its own place and returns to the conversation", () => {
    const state = addressState({ stack: ["chat", "terminal"], workId: "hugo", terminalId: "hugo", terminalFrom: "messenger", crewTab: "members" });
    expect(placeOfHost(state)).toEqual({ screen: "terminal", id: "hugo", from: "chat" });
    expect(hostOfPlace({ screen: "terminal", id: "hugo", from: "chat" }, known)).toEqual({
      panels: ["chat", "terminal"],
      workId: "hugo",
      terminalId: "hugo",
      terminalFrom: "messenger",
    });
  });

  it("other terminals keep their own place", () => {
    expect(placeOfHost(addressState({ stack: ["terminal"], terminalId: "hugo", terminalFrom: "chat", crewTab: "members" }))).toEqual({
      screen: "terminal",
      id: "hugo",
      from: "bridge",
    });
    expect(
      placeOfHost(addressState({ stack: ["crew", "terminal"], profileId: "mira", terminalId: "mira", terminalFrom: "profile", crewTab: "members" })),
    ).toEqual({ screen: "terminal", id: "mira", from: "member" });
  });

  it("Preview starts from the address and keeps it through the address host", () => {
    expect(previewSrc).toContain("const start = useAddressStart(members, purpose.tasks);");
    expect(previewSrc).toMatch(/useState<Panel\[\]>\(\(\) =>\s*firstPanels\(start, opensGuide\(owner, started, location\.hash\),/);
    expect(previewSrc).toMatch(/useState<string \| undefined>\(start\?\.profileId\)/);
    expect(previewSrc).toContain("useState<Intent | undefined>(() => talkOf(start))");
    expect(previewSrc).toMatch(
      /useAddressHost\(start, \{ stack, profileId, terminalId, terminalFrom, workId \}, knownOf\(directory, items, gone\), addressAct, groups\);/,
    );
    expect(previewSrc).toMatch(/const \[workId, selectWorkId\] = useState\(start\?\.workId\);/);
    expect(previewSrc).not.toContain("useHostAddress(");
    const crew = previewSrc.slice(previewSrc.indexOf("<Crew"), previewSrc.indexOf("/>", previewSrc.indexOf("<Crew")));
    expect(crew).toContain("key={shownPanel}");
    expect(crew).toContain("{...address.crew}");
    expect(crew).not.toContain("initialMemberId=");
  });
});

describe("what the host knows to check an address against", () => {
  it("is the crew of the host's directory and its tasks", () => {
    // The host keeps its crew as a directory (members, subscriptions, machines), not as a list.
    const directory = { members: [{ id: "mira" }, { id: "hugo" }], subscriptions: [], machines: [] };
    const known = knownOf(directory, [{ id: "t-1" }]);
    expect([...known.memberIds]).toEqual(["mira", "hugo"]);
    expect([...known.taskIds]).toEqual(["t-1"]);
  });
});

describe("U1-2: the Communications centre, the crew's subtabs and who may be named", () => {
  it("the centre, a conversation in it and a group are their own screens", () => {
    expect(placeOfHost(view({ panels: ["chat"] }))).toEqual({ screen: "tab", tab: "chat" });
    expect(placeOfHost(view({ panels: ["chat"], workId: "mira" }))).toEqual({ screen: "chat", id: "mira" });
    expect(placeOfHost(view({ panels: ["chat"], workId: "mira", groupId: "ops" }))).toEqual({ screen: "group", id: "ops" });
    expect(hostOfPlace({ screen: "chat", id: "mira" }, known)).toEqual({ panels: ["chat"], workId: "mira" });
    expect(hostOfPlace({ screen: "group", id: "ops" }, known)).toEqual({ panels: ["chat"], groupId: "ops" });
  });

  it("the card of a subscription or computer and the Docker page are their own screens", () => {
    const has = knownOf({ members: [], subscriptions: [{ id: "cl" }], machines: [{ id: "mac" }] }, []);
    const card = { screen: "crewTab", tab: "machines", id: "mac" } as const;
    expect(placeOfHost(view({ panels: ["crew"], crewTab: "machines", cardId: "mac" }))).toEqual(card);
    expect(hostOfPlace(card, has)).toEqual({ panels: ["crew"], crewTab: "machines", cardId: "mac" });
    expect(hostOfPlace({ screen: "crewTab", tab: "subscriptions", id: "gone" }, has)).toEqual({
      panels: ["crew"],
      crewTab: "subscriptions",
      corrected: { screen: "crewTab", tab: "subscriptions" },
    });
    expect(placeOfHost(view({ panels: ["settings"], docker: true }))).toEqual({ screen: "docker" });
    expect(hostOfPlace({ screen: "docker" }, has)).toEqual({ panels: ["settings"], docker: true });
  });

  it("the crew's subtabs Team, Subscriptions and Devices are kept", () => {
    expect(placeOfHost(view({ panels: ["crew"], crewTab: "subscriptions" }))).toEqual({ screen: "crewTab", tab: "subscriptions" });
    expect(placeOfHost(view({ panels: ["crew"], crewTab: "machines" }))).toEqual({ screen: "crewTab", tab: "machines" });
    expect(placeOfHost(view({ panels: ["crew"], crewTab: "members" }))).toEqual({ screen: "tab", tab: "crew" });
    expect(hostOfPlace({ screen: "crewTab", tab: "machines" }, known)).toEqual({ panels: ["crew"], crewTab: "machines" });
    expect(hostOfPlace({ screen: "tab", tab: "crew" }, known)).toEqual({ panels: ["crew"], crewTab: "members" });
  });

  it("an agent who is gone, an unknown one and an unknown group lead to a safe screen", () => {
    const directory = { members: [{ id: "mira" }, { id: "hugo" }], subscriptions: [], machines: [] };
    const withGone = knownOf(directory, [], ["hugo"]);
    expect([...withGone.memberIds]).toEqual(["mira"]);
    expect(hostOfPlace({ screen: "member", id: "hugo" }, withGone)).toEqual({ panels: ["crew"], corrected: { screen: "tab", tab: "crew" } });
    expect(hostOfPlace({ screen: "chat", id: "hugo" }, withGone)).toEqual({ panels: ["chat"], corrected: { screen: "tab", tab: "chat" } });
    expect(hostOfPlace({ screen: "terminal", id: "ghost", from: "chat" }, known)).toEqual({
      panels: ["chat"],
      corrected: { screen: "tab", tab: "chat" },
    });
    expect(hostOfPlace({ screen: "group", id: "gone" }, known)).toEqual({ panels: ["chat"], corrected: { screen: "tab", tab: "chat" } });
  });

  it("a section taken out of the menu is not brought back by an old address", () => {
    expect(hostStart("/skills", known)).toEqual({ panels: [] });
    expect(hostStart("/research", known)).toEqual({ panels: [] });
  });
});

describe("U1-2: the crew panel and the address, as the host drives them", () => {
  const actions = () => ({
    setPanels: vi.fn<(panels: string[]) => void>(),
    openProfile: vi.fn<(id: string | undefined) => void>(),
    openTerminal: vi.fn<(id: string) => void>(),
    setTerminalFrom: vi.fn<(from: string) => void>(),
    closeMeeting: vi.fn<() => void>(),
    selectWorkId: vi.fn<(id: string | undefined) => void>(),
    setCrewTab: vi.fn<(tab: string) => void>(),
    setCardId: vi.fn<(id: string | undefined) => void>(),
    setDocker: vi.fn<(docker: boolean) => void>(),
    setConnect: vi.fn<(service: string | undefined) => void>(),
    selectGroup: vi.fn<(id: string | undefined) => void>(),
    dispatch: vi.fn<(intent: { view: "talk"; id: string }) => void>(),
  });

  it("back or forward to Devices sets the panel's subtab and nothing else of the centre", () => {
    const act = actions();
    openScreen(hostOfPlace({ screen: "crewTab", tab: "machines" }, known), act);
    expect(act.setPanels).toHaveBeenCalledWith(["crew"]);
    expect(act.setCrewTab).toHaveBeenCalledWith("machines");
    expect(act.selectWorkId).not.toHaveBeenCalled();
  });

  it("back to a conversation in the centre opens it; to the centre itself, none", () => {
    const act = actions();
    openScreen(hostOfPlace({ screen: "chat", id: "mira" }, known), act);
    openScreen(hostOfPlace({ screen: "tab", tab: "chat" }, known), act);
    expect(act.selectWorkId.mock.calls).toEqual([["mira"], [undefined]]);
    expect(act.setCrewTab).not.toHaveBeenCalled();
  });

  it("the panel's switch to Subscriptions, then a card opened there, are two steps; back returns to Subscriptions", async () => {
    const urls: string[] = [];
    let hash = "/crew";
    const listeners = new Set<() => void>();
    const entries: { state: unknown; hash: string }[] = [{ state: null, hash }];
    let at = 0;
    const win = {
      location: { hash: "", get pathname() { return hash; }, search: "" },
      history: {
        get state() { return entries[at]?.state ?? null; },
        pushState: (state: unknown, _t: string, url: string) => { entries.splice(at + 1); entries.push({ state, hash: url }); at += 1; hash = url; urls.push(url); },
        replaceState: (state: unknown, _t: string, url: string) => { entries[at] = { state, hash: url }; hash = url; urls.push(url); },
        back: () => { at -= 1; hash = entries[at]?.hash ?? ""; queueMicrotask(() => listeners.forEach((l) => l())); },
      },
      addEventListener: (_: "popstate", l: () => void) => listeners.add(l),
      removeEventListener: (_: "popstate", l: () => void) => listeners.delete(l),
    };
    const seen: unknown[] = [];
    const route = createRouteHistory(win, (place) => seen.push(place));
    // onTab comes first, then onOpenMember: the host shows Subscriptions, then the card.
    route.show(placeOfHost(view({ panels: ["crew"], crewTab: "subscriptions" })));
    route.show(placeOfHost(view({ panels: ["crew"], crewTab: "subscriptions", profileId: "mira" })));
    expect(urls).toEqual(["/crew/subscriptions", "/crew/mira"]);
    win.history.back();
    await new Promise((r) => setTimeout(r, 0));
    expect(seen).toEqual([{ screen: "crewTab", tab: "subscriptions" }]);
    // The panel follows the subtab of the address; showing that same screen again writes nothing (no echo).
    route.show({ screen: "crewTab", tab: "subscriptions" });
    expect(urls).toHaveLength(2);
    route.dispose();
  });
});

describe("Communications: the panel of a messaging service in the centre", () => {
  const actions = () => ({
    setPanels: vi.fn<(panels: string[]) => void>(),
    openProfile: vi.fn<(id: string | undefined) => void>(),
    openTerminal: vi.fn<(id: string) => void>(),
    setTerminalFrom: vi.fn<(from: string) => void>(),
    closeMeeting: vi.fn<() => void>(),
    selectWorkId: vi.fn<(id: string | undefined) => void>(),
    setCrewTab: vi.fn<(tab: string) => void>(),
    setCardId: vi.fn<(id: string | undefined) => void>(),
    setDocker: vi.fn<(docker: boolean) => void>(),
    setConnect: vi.fn<(service: string | undefined) => void>(),
    selectGroup: vi.fn<(id: string | undefined) => void>(),
    dispatch: vi.fn<(intent: { view: "talk"; id: string }) => void>(),
  });

  it("is a screen of the centre with its own address, over the conversation under it", () => {
    expect(placeOfHost(view({ panels: ["chat"], connect: "slack" }))).toEqual({ screen: "connect", service: "slack" });
    expect(placeOfHost(view({ panels: ["chat"], connect: "telegram", workId: "mira" }))).toEqual({ screen: "connect", service: "telegram" });
    expect(placeOfHost(view({ panels: ["crew"], connect: "telegram" }))).toEqual({ screen: "tab", tab: "crew" });
  });

  it("opens for a known service whether or not it works yet: the owner sets the service up in that panel", () => {
    expect(hostOfPlace({ screen: "connect", service: "telegram" }, known)).toEqual({ panels: ["chat"], connect: "telegram" });
    expect(hostStart("/chat/connect/slack", known)).toEqual({ panels: ["chat"], connect: "slack" });
    expect(hostStart("/chat/connect/fax", known)).toEqual({ panels: ["chat"] });
  });

  it("back or forward to the panel opens it over the conversation, which it keeps; to the centre or a conversation closes it", () => {
    const act = actions();
    openScreen(hostOfPlace({ screen: "chat", id: "mira" }, known), act);
    openScreen(hostOfPlace({ screen: "connect", service: "slack" }, known), act);
    openScreen(hostOfPlace({ screen: "tab", tab: "chat" }, known), act);
    openScreen(hostOfPlace({ screen: "crewTab", tab: "machines" }, known), act);
    expect(act.setConnect.mock.calls).toEqual([[undefined], ["slack"], [undefined]]);
    // The panel leaves the conversation and the group under it as they are: no call for them.
    expect(act.selectWorkId.mock.calls).toEqual([["mira"], [undefined]]);
    expect(act.selectGroup.mock.calls).toEqual([[undefined], [undefined]]);
  });

  it("To conversations from the panel goes back one step in history to the conversation it was opened over", () => {
    const urls: string[] = [];
    let backs = 0;
    let hash = "/chat/mira";
    const win = {
      location: { hash: "", get pathname() { return hash; }, search: "" },
      history: {
        state: null,
        pushState: (_s: unknown, _t: string, url: string) => { hash = url; urls.push(url); },
        replaceState: (_s: unknown, _t: string, url: string) => { hash = url; urls.push(url); },
        back: () => { backs += 1; },
      },
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    };
    const route = createRouteHistory(win, () => undefined);
    const centre = (connect?: "telegram") => placeOfHost(view({ panels: ["chat"], workId: "mira", connect }));
    route.show(centre("telegram"));
    route.show(centre());
    expect(urls).toEqual(["/chat/connect/telegram"]);
    expect(backs).toBe(1);
    route.dispose();
  });

  it("the host's screen state carries the open service to the address", () => {
    const state = addressState({ stack: ["chat"], terminalFrom: "chat", connect: "telegram" });
    expect(placeOfHost({ ...state })).toEqual({ screen: "connect", service: "telegram" });
  });
});

describe("Communications: the groups of the centre and their addresses", () => {
  const directory = { members: [{ id: "mira" }], subscriptions: [], machines: [] };
  const actions = () => ({
    setPanels: vi.fn<(panels: string[]) => void>(),
    openProfile: vi.fn<(id: string | undefined) => void>(),
    openTerminal: vi.fn<(id: string) => void>(),
    setTerminalFrom: vi.fn<(from: string) => void>(),
    closeMeeting: vi.fn<() => void>(),
    selectWorkId: vi.fn<(id: string | undefined) => void>(),
    setCrewTab: vi.fn<(tab: string) => void>(),
    setCardId: vi.fn<(id: string | undefined) => void>(),
    setDocker: vi.fn<(docker: boolean) => void>(),
    setConnect: vi.fn<(service: string | undefined) => void>(),
    selectGroup: vi.fn<(id: string | undefined) => void>(),
    dispatch: vi.fn<(intent: { view: "talk"; id: string }) => void>(),
  });

  it("while the groups are not known yet, a group's address opens and waits for them", () => {
    const loading = knownOf(directory, []);
    expect(loading.groupIds).toBeUndefined();
    expect(hostOfPlace({ screen: "group", id: "ops" }, loading)).toEqual({ panels: ["chat"], groupId: "ops" });
    expect(hostStart("/chat/group/ops", loading)).toEqual({ panels: ["chat"], groupId: "ops" });
  });

  it("once they are known, only a group of this user opens; another is the centre", () => {
    const loaded = knownOf(directory, [], [], ["ops"]);
    expect([...(loaded.groupIds ?? [])]).toEqual(["ops"]);
    expect(hostOfPlace({ screen: "group", id: "ops" }, loaded)).toEqual({ panels: ["chat"], groupId: "ops" });
    expect(hostOfPlace({ screen: "group", id: "law" }, loaded)).toEqual({ panels: ["chat"], corrected: { screen: "tab", tab: "chat" } });
    expect(hostOfPlace({ screen: "group", id: "ops" }, knownOf(directory, [], [], []))).toEqual({
      panels: ["chat"],
      corrected: { screen: "tab", tab: "chat" },
    });
  });

  it("groups that arrive after the page correct an address of a group that is not among them, and nothing else", () => {
    const group: Place = { screen: "group", id: "law" };
    expect(lateCorrection(group, knownOf(directory, []))).toBeUndefined();
    expect(lateCorrection(group, knownOf(directory, [], [], ["ops"]))).toEqual({ panels: ["chat"], corrected: { screen: "tab", tab: "chat" } });
    expect(lateCorrection({ screen: "group", id: "ops" }, knownOf(directory, [], [], ["ops"]))).toBeUndefined();
    expect(lateCorrection({ screen: "member", id: "ghost" }, knownOf(directory, [], [], ["ops"]))).toBeUndefined();
  });

  it("back or forward to a group opens it; to a conversation or the centre closes it", () => {
    const act = actions();
    openScreen(hostOfPlace({ screen: "group", id: "ops" }, known), act);
    openScreen(hostOfPlace({ screen: "chat", id: "mira" }, known), act);
    openScreen(hostOfPlace({ screen: "tab", tab: "chat" }, known), act);
    openScreen(hostOfPlace({ screen: "tab", tab: "tasks" }, known), act);
    expect(act.selectGroup.mock.calls).toEqual([["ops"], [undefined], [undefined]]);
  });

  it("a member of a department who is not the local owner opens /chat/group/<id> of their group", () => {
    const member = knownOf(directory, [], [], ["ops"]);
    expect(hostStart("/chat/group/ops", member)).toEqual({ panels: ["chat"], groupId: "ops" });
    expect(lateCorrection({ screen: "group", id: "ops" }, member)).toBeUndefined();
  });

  it("the open group is the host's screen state for the address", () => {
    expect(placeOfHost(addressState({ stack: ["chat"], terminalFrom: "chat", workId: "mira", groupId: "ops" }))).toEqual({ screen: "group", id: "ops" });
  });

  it("Preview reads the groups once, before the address, for any signed-in user: the server gives each only their own", () => {
    // The local owner is for connecting services and settings; a member of a department sees its group without it.
    expect(previewSrc).toContain("const groups = useCentreGroups(!!server?.session.user, start?.groupId, ");
    expect(previewSrc).not.toMatch(/useCentreGroups\([^)]*canLink/);
    expect(previewSrc.indexOf("useCentreGroups(")).toBeLessThan(previewSrc.indexOf("useAddressHost("));
  });
});

describe("F46: the crew card knows when the terminal over it closes", () => {
  const crewOf = (stack: ("crew" | "terminal")[]) => {
    let crew: ReturnType<typeof useAddressHost>["crew"] | undefined;
    const act = {
      setPanels: () => undefined,
      openProfile: () => undefined,
      openTerminal: () => undefined,
      setTerminalFrom: () => undefined,
      closeMeeting: () => undefined,
      selectWorkId: () => undefined,
      dispatch: () => undefined,
    };
    function Probe() {
      const s = { stack, profileId: "mira", terminalId: "mira", terminalFrom: "profile" };
      crew = useAddressHost(undefined, s, known, act, { ids: [], open: () => undefined }).crew;
      return null;
    }
    renderToStaticMarkup(createElement(Probe));
    return crew;
  };

  it("the card under an open terminal gets terminalOpen true; closing the terminal gives it false", () => {
    expect(crewOf(["crew", "terminal"])?.terminalOpen).toBe(true);
    expect(crewOf(["crew"])?.terminalOpen).toBe(false);
  });

  it("Preview gives it to <Crew> through the address host's crew props", () => {
    const crew = previewSrc.slice(previewSrc.indexOf("<Crew"), previewSrc.indexOf("/>", previewSrc.indexOf("<Crew")));
    expect(crew).toContain("{...address.crew}");
  });
});
