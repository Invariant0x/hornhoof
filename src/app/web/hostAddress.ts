import { useEffect, useRef, useState } from "react";
import type { Directory } from "@contract";
import { read } from "#storage";
import { dismissedIds, goneIds, PHONES } from "../../slices/shared/crew/ui/web";
import { createRouteHistory, placePath, readPlace, screenAddress, TABS, type CrewTab, type Place, type Service, type Tab } from "./address";
import type { Panel } from "./panel";

/** Where a terminal was opened from: the Bridge's chat, a crew card or the Communications centre. */
export type TerminalFrom = "chat" | "profile" | "messenger";

/** What of the host's state makes the screen it shows. `chatId` and `taskId` are kept by the address. */
export type HostPlaceState = {
  /** The panels the user opened (not the derived home of a host without a world). */
  panels: readonly Panel[];
  profileId?: string;
  terminalId?: string;
  terminalFrom: TerminalFrom;
  /** The Bridge's chat. */
  chatId?: string;
  taskId?: string;
  /** The conversation open in the Communications centre. */
  workId?: string;
  /** The group open in the Communications centre. */
  groupId?: string;
  /** The messaging service whose panel is open in the Communications centre. */
  connect?: Service;
  /** The crew's subtab; Team when not given. */
  crewTab?: CrewTab;
  /** The subscription or computer whose card is open. */
  cardId?: string;
  /** The Docker page of the settings. */
  docker?: boolean;
};

/** The screen an address opens: the host's state for it, and the corrected address of an outdated one. */
export type HostOpen = {
  panels: Panel[];
  profileId?: string;
  terminalId?: string;
  terminalFrom?: TerminalFrom;
  chatId?: string;
  taskId?: string;
  workId?: string;
  groupId?: string;
  connect?: Service;
  crewTab?: CrewTab;
  cardId?: string;
  docker?: boolean;
  corrected?: Place;
};

/** `groupIds` is undefined until the groups are read: an address of a group then opens and waits for them. */
export type Known = {
  memberIds: ReadonlySet<string>;
  taskIds: ReadonlySet<string>;
  groupIds?: ReadonlySet<string>;
  /** Subscriptions and computers. */
  cardIds?: ReadonlySet<string>;
};

/**
 * What an address is checked against: the crew of the host's directory without those who are gone (excluded or
 * sent away), its tasks and the groups it shows, when they are known.
 */
export const knownOf = (
  crew: { members: readonly { id: string }[]; subscriptions?: readonly { id: string }[]; machines?: readonly { id: string }[] },
  tasks: readonly { id: string }[],
  gone: readonly string[] = [],
  groups?: readonly string[],
): Known => ({
  memberIds: new Set(crew.members.map((m) => m.id).filter((id) => !gone.includes(id))),
  taskIds: new Set(tasks.map((t) => t.id)),
  groupIds: groups && new Set(groups),
  cardIds: new Set([PHONES, ...[...(crew.subscriptions ?? []), ...(crew.machines ?? [])].map((card) => card.id)]),
});

const isTab = (panel: Panel | undefined): panel is Tab => !!panel && (TABS as readonly string[]).includes(panel);

const TERMINAL_PLACE = { profile: "member", messenger: "chat", chat: "bridge" } as const;

/** Connections, groups and direct threads share a panel. The most specific open view owns the URL. */
function centrePlace(s: HostPlaceState): Place {
  if (s.connect) return { screen: "connect", service: s.connect };
  if (s.groupId) return { screen: "group", id: s.groupId };
  if (s.workId) return { screen: "chat", id: s.workId };
  return { screen: "tab", tab: "chat" };
}

export function placeOfHost(s: HostPlaceState): Place {
  const panel = s.panels.at(-1);
  if (panel === "terminal" && s.terminalId) return { screen: "terminal", id: s.terminalId, from: TERMINAL_PLACE[s.terminalFrom] };
  if (panel === "crew" && s.profileId) return { screen: "member", id: s.profileId };
  if (panel === "crew" && s.crewTab && s.crewTab !== "members") return { screen: "crewTab", tab: s.crewTab, id: s.cardId };
  if (panel === "settings" && s.docker) return { screen: "docker" };
  if (panel === "chat") return centrePlace(s);
  if (panel === "tasks" && s.taskId) return { screen: "task", id: s.taskId };
  if (isTab(panel)) return { screen: "tab", tab: panel };
  if (!panel && s.chatId) return { screen: "bridge", id: s.chatId };
  return { screen: "home" };
}

/** The opened terminal of a crew member the host knows, by where it was opened from. */
function terminalOpen(place: Extract<Place, { screen: "terminal" }>): HostOpen {
  const id = place.id;
  if (place.from === "member") return { panels: ["crew", "terminal"], profileId: id, terminalId: id, terminalFrom: "profile" };
  if (place.from === "chat") return { panels: ["chat", "terminal"], workId: id, terminalId: id, terminalFrom: "messenger" };
  return { panels: ["terminal"], chatId: id, terminalId: id, terminalFrom: "chat" };
}

function openCentre(
  place: Extract<Place, { screen: "chat" | "group" | "connect" }>,
  known: Known,
  centre: HostOpen,
): HostOpen {
  switch (place.screen) {
    case "chat":
      return known.memberIds.has(place.id) ? { panels: ["chat"], workId: place.id } : centre;
    case "group":
      return known.groupIds && !known.groupIds.has(place.id) ? centre : { panels: ["chat"], groupId: place.id };
    case "connect":
      // Whether the service works yet is the panel's to show: the owner sets it up there.
      return { panels: ["chat"], connect: place.service };
  }
}

/**
 * The host's state for an address, checked against the crew, the tasks and the groups the host knows now: an
 * unknown or gone one opens the safe screen of its section and corrects the address.
 */
export function hostOfPlace(place: Place, known: Known): HostOpen {
  const crew: HostOpen = { panels: ["crew"], corrected: { screen: "tab", tab: "crew" } };
  const centre: HostOpen = { panels: ["chat"], corrected: { screen: "tab", tab: "chat" } };
  const home: HostOpen = { panels: [], corrected: { screen: "home" } };
  switch (place.screen) {
    case "home":
      return { panels: [] };
    case "tab":
      return place.tab === "crew" ? { panels: ["crew"], crewTab: "members" } : { panels: [place.tab] };
    case "crewTab":
      if (!place.id) return { panels: ["crew"], crewTab: place.tab };
      return known.cardIds?.has(place.id)
        ? { panels: ["crew"], crewTab: place.tab, cardId: place.id }
        : { panels: ["crew"], crewTab: place.tab, corrected: { screen: "crewTab", tab: place.tab } };
    case "docker":
      return { panels: ["settings"], docker: true };
    case "member":
      return known.memberIds.has(place.id) ? { panels: ["crew"], profileId: place.id } : crew;
    case "chat":
    case "group":
    case "connect":
      return openCentre(place, known, centre);
    case "bridge":
      return known.memberIds.has(place.id) ? { panels: [], chatId: place.id } : home;
    case "task":
      // The Tasks tab with the task; its discussion is a gathering and is never opened again by itself.
      return known.taskIds.has(place.id)
        ? { panels: ["tasks"], taskId: place.id }
        : { panels: ["tasks"], corrected: { screen: "tab", tab: "tasks" } };
    case "terminal":
      if (known.memberIds.has(place.id)) return terminalOpen(place);
      return place.from === "member" ? crew : place.from === "chat" ? centre : home;
  }
}

/** The correction of a group's address once the groups have come after the page: the centre, when it is not among them. */
export function lateCorrection(place: Place, known: Known): HostOpen | undefined {
  if (place.screen !== "group" || !known.groupIds) return undefined;
  const open = hostOfPlace(place, known);
  return open.corrected ? open : undefined;
}

/** The first screen of the page from the address it was opened with; `undefined` when it names none. */
export function hostStart(address: string, known: Known): HostOpen | undefined {
  const place = readPlace(address);
  return place && hostOfPlace(place, known);
}

/** What the host does to open a screen. */
export type HostActions = {
  setPanels: (panels: Panel[]) => void;
  openProfile: (id: string | undefined) => void;
  openTerminal: (id: string) => void;
  setTerminalFrom: (from: TerminalFrom) => void;
  closeMeeting: () => void;
  /** Opens a conversation in the Communications centre. */
  selectWorkId: (id: string | undefined) => void;
  setCrewTab: (tab: CrewTab) => void;
  /** Opens the card of a subscription or computer, or closes it. */
  setCardId: (id: string | undefined) => void;
  setDocker: (docker: boolean) => void;
  /** Opens the panel of a messaging service in the Communications centre, or closes it. */
  setConnect: (service: Service | undefined) => void;
  /** Opens a group in the Communications centre, or closes it. */
  selectGroup: (id: string | undefined) => void;
  /** Opens the chat with a crew member (the Bridge's dialog). */
  dispatch: (intent: { view: "talk"; id: string }) => void;
};

/**
 * The host opens the screen of an address it went back or forward to: the panels, the card, the terminal and where
 * it came from, the centre's conversation, group or service panel, the crew's subtab (the panel follows it and reports nothing back), the
 * Bridge's chat.
 */
export function openScreen(open: HostOpen, act: HostActions) {
  act.closeMeeting();
  act.setPanels(open.panels);
  act.openProfile(open.profileId);
  if (open.terminalId) act.openTerminal(open.terminalId);
  if (open.terminalFrom) act.setTerminalFrom(open.terminalFrom);
  if (open.panels.includes("chat")) {
    // A service's panel opens over the conversation or group of the centre and leaves them as they are.
    if (!open.connect) {
      act.selectWorkId(open.workId);
      act.selectGroup(open.groupId);
    }
    act.setConnect(open.connect);
  }
  if (open.panels.includes("crew")) {
    act.setCrewTab(open.crewTab ?? "members");
    act.setCardId(open.cardId);
  }
  if (open.panels.includes("settings")) act.setDocker(!!open.docker);
  if (open.chatId && !open.terminalId) act.dispatch({ view: "talk", id: open.chatId });
}

/**
 * Keeps the address in the browser's bar on the screen the host shows, and opens the screen of an
 * address on back and forward. Returns `task`: the board's card of the address and how to tell the one the
 * user opens.
 */
export function useHostAddress(
  start: HostOpen | undefined,
  state: Omit<HostPlaceState, "chatId" | "taskId">,
  known: Known,
  act: HostActions,
) {
  const [chatId, setChatId] = useState(start?.chatId);
  const [taskId, setTaskId] = useState(start?.taskId);
  const place = placeOfHost({ ...state, chatId, taskId });
  const latest = useRef({ known, act });
  latest.current = { known, act };
  const route = useRef<ReturnType<typeof createRouteHistory>>(undefined);

  useEffect(() => {
    if (typeof window === "undefined") return;
    const history = createRouteHistory(window, (next) => {
      const open = hostOfPlace(next, latest.current.known);
      openScreen(open, latest.current.act);
      setChatId(open.chatId);
      setTaskId(open.taskId);
      if (open.corrected) history.show(open.corrected, { replace: true });
    });
    route.current = history;
    if (start?.corrected) history.show(start.corrected, { replace: true });
    return () => {
      history.dispose();
      route.current = undefined;
    };
    // The page's first address is read once; later ones come from the history.
  }, []);

  const path = placePath(place);
  useEffect(() => {
    route.current?.show(place);
    // The place is compared by its address, not by the object of this render.
  }, [path]);

  // A chat or a task belongs to the screen it was opened on: another screen closes it in the address.
  const panel = state.panels.at(-1);
  useEffect(() => {
    if (panel && panel !== "terminal") setChatId(undefined);
    if (panel !== "tasks") setTaskId(undefined);
  }, [panel]);

  // The groups come after the page: then an address of a group that is not among them gives way to the centre.
  const groups = known.groupIds && [...known.groupIds].join("\n");
  useEffect(() => {
    const late = lateCorrection(place, known);
    if (!late?.corrected) return;
    openScreen(late, act);
    route.current?.show(late.corrected, { replace: true });
    // Only the arrival of the groups is checked here; every other address is checked when it is opened.
  }, [groups]);

  return { task: { openId: taskId, onOpen: setTaskId }, onChat: setChatId };
}

/**
 * U1: the screen of the address a direct entry or a reload opened the page with, read once, without those who
 * are gone; back and forward then go through useAddressHost.
 */
export function useAddressStart(crew: Directory, tasks: readonly { id: string }[]) {
  const [start] = useState(() => hostStart(screenAddress(location), knownOf(crew, tasks, goneIds(crew, dismissedIds(read("dismissed"))))));
  return start;
}

/** The first panels of the page: the guide, then the canon, then the screen of the address, else none. */
export function firstPanels(start: HostOpen | undefined, guide: boolean, canon: boolean): Panel[] {
  if (guide) return ["start"];
  if (canon) return ["canon"];
  return start?.panels ?? [];
}

/** The Bridge's chat of the address opens as a talk, unless a terminal over it is the screen. */
export function talkOf(start: HostOpen | undefined): { view: "talk"; id: string } | undefined {
  return start?.chatId && !start.terminalId ? { view: "talk", id: start.chatId } : undefined;
}

/** The host's screen as the address sees it. */
export type AddressedState = {
  stack: readonly Panel[];
  profileId?: string;
  terminalId?: string;
  /** Where the terminal was opened from; a terminal for setup is no place of the address. */
  terminalFrom: string;
  workId?: string;
  groupId?: string;
  connect?: Service;
  crewTab?: CrewTab;
  cardId?: string;
  docker?: boolean;
};

const isTerminalFrom = (from: string): from is TerminalFrom => from === "chat" || from === "profile" || from === "messenger";

/**
 * A window without an address (a sign-in, a phone draft, a terminal for setup) leaves the address on the screen under
 * it. A terminal from the Bridge's chat, a card or the Communications centre is its own place.
 */
export function addressState(s: AddressedState): Omit<HostPlaceState, "chatId" | "taskId"> {
  const { stack, terminalFrom, ...rest } = s;
  const own = isTerminalFrom(terminalFrom);
  const panels = stack.filter((panel) => isTab(panel) || (own && panel === "terminal"));
  return { ...rest, panels, terminalFrom: own ? terminalFrom : "chat" };
}

/**
 * useHostAddress for the host's own screen state (see addressState). The crew's subtab and the centre's service panel
 * are kept here; `crew` are the crew panel's props of the address (and whether a terminal is open over it), `connect`
 * the open service and how to open one.
 * `groups` are the centre's groups (useCentreGroups): the ones known and the one open.
 */
export function useAddressHost(
  start: HostOpen | undefined,
  s: Omit<AddressedState, "crewTab" | "cardId" | "docker" | "connect" | "groupId">,
  known: Known,
  act: Omit<HostActions, "setCrewTab" | "setCardId" | "setDocker" | "setConnect" | "selectGroup">,
  groups: { ids?: readonly string[]; id?: string; open: (id: string | undefined) => void },
) {
  const [crewTab, setCrewTab] = useState<CrewTab>(start?.crewTab ?? "members");
  const [connect, setConnect] = useState(start?.connect);
  const [cardId, setCardId] = useState(start?.cardId);
  const [docker, setDocker] = useState(!!start?.docker);
  const state = addressState({ ...s, crewTab, cardId, docker, connect, groupId: groups.id });
  const withGroups = { ...known, groupIds: groups.ids && new Set(groups.ids) };
  const address = useHostAddress(start, state, withGroups, { ...act, setCrewTab, setCardId, setDocker, setConnect, selectGroup: groups.open });
  // As the panels themselves, a card and the Docker page are left behind with their screen.
  const panel = s.stack.at(-1);
  useEffect(() => {
    if (panel !== "crew") setCardId(undefined);
    if (panel !== "settings") setDocker(false);
  }, [panel]);
  // The crew panel opens on the card and the subtab of the address and tells the host the ones the user opens.
  // F46: the panel stays mounted under a terminal; `terminalOpen` false tells the card the terminal over it closed.
  const terminalOpen = s.stack.at(-1) === "terminal";
  const crew = { tab: crewTab, onTab: setCrewTab, initialMemberId: s.profileId, onOpenMember: act.openProfile, initialCardId: cardId, onOpenCard: setCardId, terminalOpen };
  return { ...address, crew, settings: { docker, onDocker: setDocker }, connect: { service: connect, open: setConnect } };
}
