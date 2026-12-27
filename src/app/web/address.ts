/** Web screens have paths. The standalone file keeps its own pathname and uses fragments. */
/** Tabs that are a screen of their own and can be opened by address (the sections of the menu; one taken out of the
 *  menu is no screen, and its old address is the root). `chat` is the Communications centre. */
export const TABS = [
  "tasks",
  "chat",
  "crew",
  "dashboard",
  "settings",
  "about",
  "vault",
  "invite",
] as const;
export type Tab = (typeof TABS)[number];

/** The crew's subtabs Team, Subscriptions and Devices; Team is the crew tab itself. */
export type CrewTab = "members" | "subscriptions" | "machines";
const CREW_SEGMENTS = { subscriptions: "subscriptions", machines: "devices" } as const;

/** The messaging services the Communications centre connects to; each slice has its own panel. */
export const SERVICES = ["telegram", "slack"] as const;
export type Service = (typeof SERVICES)[number];

export type Place =
  | { screen: "home" }
  | { screen: "tab"; tab: Tab }
  /** The crew's Subscriptions or Devices, or the card of one of them. */
  | { screen: "crewTab"; tab: Exclude<CrewTab, "members">; id?: string }
  /** The Docker page of the settings. */
  | { screen: "docker" }
  /** A crew member's card. */
  | { screen: "member"; id: string }
  /** A conversation with a crew member in the Communications centre. */
  | { screen: "chat"; id: string }
  /** A group in the Communications centre. */
  | { screen: "group"; id: string }
  /** The panel of a messaging service in the Communications centre: connecting it, linking people. */
  | { screen: "connect"; service: Service }
  /** The chat with a crew member on the Bridge. */
  | { screen: "bridge"; id: string }
  /** A task's discussion. */
  | { screen: "task"; id: string }
  /** A crew member's terminal, opened from their card, the Communications centre or the Bridge's chat; going back returns there. */
  | { screen: "terminal"; id: string; from: "member" | "chat" | "bridge" };

const HOME: Place = { screen: "home" };
const ID = /^[A-Za-z0-9._:@-]{1,128}$/;

const isTab = (segment: string): segment is Tab => (TABS as readonly string[]).includes(segment);
const isService = (segment: string | undefined): segment is Service => (SERVICES as readonly (string | undefined)[]).includes(segment);

function decodeId(segment: string): string | undefined {
  try {
    const id = decodeURIComponent(segment);
    return ID.test(id) && id !== "." && id !== ".." ? id : undefined;
  } catch {
    return undefined;
  }
}

function crewPlace(segment: string, id: string): Place {
  if (segment === CREW_SEGMENTS.subscriptions) return { screen: "crewTab", tab: "subscriptions" };
  if (segment === CREW_SEGMENTS.machines) return { screen: "crewTab", tab: "machines" };
  return { screen: "member", id };
}

const TERMINAL_FROM = { crew: "member", chat: "chat", bridge: "bridge" } as const;

function placeOf([first = "", second, third, ...rest]: string[]): Place | undefined {
  if (rest.length) return undefined;
  if (first === "settings" && second === "docker" && third === undefined) return { screen: "docker" };
  if (second === undefined) return first === "" ? HOME : isTab(first) ? { screen: "tab", tab: first } : undefined;
  if (first === "chat" && second === "group") {
    const group = third === undefined ? undefined : decodeId(third);
    return group ? { screen: "group", id: group } : undefined;
  }
  // `connect` is no conversation: an unknown service or none is the centre itself.
  if (first === "chat" && second === "connect") return isService(third) ? { screen: "connect", service: third } : { screen: "tab", tab: "chat" };
  const id = decodeId(second);
  if (!id) return undefined;
  if (third === undefined) {
    if (first === "crew") return crewPlace(second, id);
    if (first === "chat") return { screen: "chat", id };
    if (first === "bridge") return { screen: "bridge", id };
    if (first === "tasks") return { screen: "task", id };
    return undefined;
  }
  if (first === "crew") {
    const list = crewPlace(second, id);
    const card = decodeId(third);
    if (list.screen === "crewTab" && card) return { ...list, id: card };
  }
  if (third !== "terminal") return undefined;
  if (first === "crew" || first === "chat" || first === "bridge") return { screen: "terminal", id, from: TERMINAL_FROM[first] };
  return undefined;
}

/** Accept old fragment bookmarks for one navigation, never interpret login or invite fragments. */
export function readPlace(address: string): Place | undefined {
  const path = address.startsWith("#/") ? address.slice(1) : address;
  if (!path.startsWith("/")) return undefined;
  return placeOf(path.slice(1).split("/")) ?? HOME;
}

export function placePath(place: Place): string {
  const id = "id" in place && place.id ? encodeURIComponent(place.id) : "";
  switch (place.screen) {
    case "home":
      return "/";
    case "tab":
      return `/${place.tab}`;
    case "crewTab":
      return `/crew/${CREW_SEGMENTS[place.tab]}${id && `/${id}`}`;
    case "docker":
      return "/settings/docker";
    case "member":
      return `/crew/${id}`;
    case "chat":
      return `/chat/${id}`;
    case "group":
      return `/chat/group/${id}`;
    case "connect":
      return `/chat/connect/${place.service}`;
    case "bridge":
      return `/bridge/${id}`;
    case "task":
      return `/tasks/${id}`;
    case "terminal":
      return `/${place.from === "member" ? "crew" : place.from}/${id}/terminal`;
  }
}

export const samePlace = (a: Place, b: Place) => placePath(a) === placePath(b);

/** What the route needs of the browser window (a fake one in tests). */
export type RouteWindow = {
  location: { protocol?: string; hash: string; pathname: string; search: string };
  history: {
    readonly state: unknown;
    pushState(state: unknown, title: string, url: string): void;
    replaceState(state: unknown, title: string, url: string): void;
    back(): void;
  };
  addEventListener(type: "popstate", listener: () => void): void;
  removeEventListener(type: "popstate", listener: () => void): void;
};

export function screenAddress(location: RouteWindow["location"]): string {
  const { protocol, hash, pathname } = location;
  if (protocol === "file:" || hash.startsWith("#/")) return hash;
  return pathname === "/" && hash ? hash : pathname;
}

/** The step of the app's history an entry is, kept in `history.state`. */
const stepOf = (state: unknown) =>
  typeof state === "object" && state !== null && "hhStep" in state && typeof state.hhStep === "number" ? state.hhStep : 0;

/**
 * Keeps the address and the browser's history in step with the screen. `show` is called with the
 * screen the host shows now: a new screen is a new step; the screen of the previous step goes back in
 * history; `replace` corrects the current step (an outdated address). Back and forward in the browser
 * call `onPlace` with the screen of that step.
 */
export function createRouteHistory(win: RouteWindow, onPlace: (place: Place) => void) {
  const initial = readPlace(screenAddress(win.location));
  // The places of the steps this page has seen, by step number.
  const steps = new Map<number, Place>();
  let step = stepOf(win.history.state);
  steps.set(step, initial ?? HOME);
  // Our own `back()` below comes as a popstate too: the host already shows that screen, with what the address does not say.
  let own = false;

  const write = (place: Place, replace: boolean) => {
    const path = placePath(place);
    const url = win.location.protocol === "file:"
      ? win.location.pathname + win.location.search + (path === "/" ? "" : "#" + path)
      : path;
    try {
      if (replace) win.history.replaceState({ hhStep: step }, "", url);
      else win.history.pushState({ hhStep: step + 1 }, "", url);
    } catch {
      return; // A file preview may refuse history updates: the screen still works, without an address.
    }
    if (!replace) step += 1;
    steps.set(step, place);
  };

  // The old bookmark becomes this very entry; Back must not return to the hash.
  function migrate(place: Place) {
    if (win.location.protocol !== "file:" && win.location.hash.startsWith("#/")) write(place, true);
  }
  if (initial) migrate(initial);

  const listener = () => {
    step = stepOf(win.history.state);
    const place = readPlace(screenAddress(win.location)) ?? HOME;
    steps.set(step, place);
    migrate(place);
    if (!own) onPlace(place);
    own = false;
  };
  win.addEventListener("popstate", listener);

  return {
    /** The screen of the address the page was opened with; `undefined` when it names none. */
    initial,
    show(place: Place, { replace = false }: { replace?: boolean } = {}) {
      const current = steps.get(step) ?? HOME;
      if (samePlace(current, place) && !replace) return;
      // The Bridge's chat, opened or closed, renames the Bridge's own step.
      const onDeck = (at: Place) => at.screen === "home" || at.screen === "bridge";
      replace ||= onDeck(current) && onDeck(place);
      // The Bridge's chat is no step of its own: a terminal opened from it first puts it under itself.
      if (place.screen === "terminal" && place.from === "bridge" && (current.screen === "home" || current.screen === "bridge"))
        write({ screen: "bridge", id: place.id }, true);
      const previous = steps.get(step - 1);
      if (!replace && previous && samePlace(previous, place)) {
        own = true;
        win.history.back();
        return;
      }
      write(place, replace);
    },
    dispose() {
      win.removeEventListener("popstate", listener);
    },
  };
}
