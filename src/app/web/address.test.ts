import { describe, expect, it } from "vitest";
import { createRouteHistory, placePath, readPlace, samePlace, type Place } from "./address";

const home: Place = { screen: "home" };

describe("the address of the current screen", () => {
  it("names every screen with the same English segments in any interface language", () => {
    const places: [Place, string][] = [
      [home, "/"],
      [{ screen: "tab", tab: "tasks" }, "/tasks"],
      [{ screen: "tab", tab: "settings" }, "/settings"],
      [{ screen: "member", id: "mira" }, "/crew/mira"],
      [{ screen: "chat", id: "mira" }, "/chat/mira"],
      [{ screen: "task", id: "t-42" }, "/tasks/t-42"],
      [{ screen: "terminal", id: "mira", from: "member" }, "/crew/mira/terminal"],
      [{ screen: "terminal", id: "mira", from: "chat" }, "/chat/mira/terminal"],
    ];
    for (const [place, hash] of places) {
      expect(placePath(place)).toBe(hash);
      expect(readPlace(hash || "/")).toEqual(place);
    }
  });

  it("an id is kept exactly, also one that needs escaping", () => {
    const place: Place = { screen: "member", id: "agent:ops.1" };
    expect(readPlace(placePath(place))).toEqual(place);
  });

  it("an unknown or outdated address is the root, never an error", () => {
    for (const hash of [
      "/",
      "/nowhere",
      "/crew/mira/terminal/extra",
      "/crew/%E0%A4%A",
      "/crew/" + "x".repeat(200),
      "/crew/a b",
      "/tasks/",
      "/phone",
      "/terminal",
      "//",
    ]) {
      expect(readPlace(hash)).toEqual(home);
    }
  });

  it("other fragments of the app are not addresses of a screen", () => {
    for (const hash of ["", "#", "#invite=abc", "#login=xyz", "#canon", "#welcome", "#cabin", "#12"]) {
      expect(readPlace(hash)).toBeUndefined();
    }
  });

  it("compares places by what they show", () => {
    expect(samePlace({ screen: "member", id: "a" }, { screen: "member", id: "a" })).toBe(true);
    expect(samePlace({ screen: "member", id: "a" }, { screen: "chat", id: "a" })).toBe(false);
    expect(
      samePlace({ screen: "terminal", id: "a", from: "chat" }, { screen: "terminal", id: "a", from: "member" }),
    ).toBe(false);
  });
});

/** A browser window with its history, enough for the route. */
function fakeWindow(url = "/", protocol = "https:") {
  const entries: { state: unknown; url: string }[] = [{ state: null, url }];
  let at = 0;
  const listeners = new Set<() => void>();
  const entry = () => {
    const current = entries[at];
    if (!current) throw Error("no history entry at " + at);
    return current;
  };
  const location = {
    get hash() {
      const url = entry().url;
      const i = url.indexOf("#");
      return i < 0 ? "" : url.slice(i);
    },
    protocol,
    get pathname() { return new URL(entry().url, "https://ship.test/").pathname; },
    get search() { return new URL(entry().url, "https://ship.test/").search; },
  };
  const history = {
    get state() {
      return entry().state;
    },
    pushState(state: unknown, _title: string, url: string) {
      entries.splice(at + 1);
      entries.push({ state, url });
      at += 1;
    },
    replaceState(state: unknown, _title: string, url: string) {
      entries[at] = { state, url };
    },
    back() {
      if (at === 0) return;
      at -= 1;
      queueMicrotask(() => listeners.forEach((l) => l()));
    },
    forward() {
      if (at === entries.length - 1) return;
      at += 1;
      queueMicrotask(() => listeners.forEach((l) => l()));
    },
  };
  return {
    win: {
      location,
      history,
      addEventListener: (_: "popstate", l: () => void) => listeners.add(l),
      removeEventListener: (_: "popstate", l: () => void) => listeners.delete(l),
    },
    urls: () => entries.map((e) => e.url),
    at: () => at,
  };
}

const settle = () => new Promise((r) => setTimeout(r, 0));

describe("the browser's history of screens", () => {
  it("a direct entry or a reload starts on the screen of the address", () => {
    const { win } = fakeWindow("/crew/mira");
    const route = createRouteHistory(win, () => undefined);
    expect(route.initial).toEqual({ screen: "member", id: "mira" });
    route.dispose();
  });

  it("replaces a legacy versioned hash link once without adding a history step", () => {
    const { win, urls } = fakeWindow("/?v=0.3.3#/crew/subscriptions");
    const route = createRouteHistory(win, () => undefined);
    expect(route.initial).toEqual({ screen: "crewTab", tab: "subscriptions" });
    expect(urls()).toEqual(["/crew/subscriptions"]);
    route.show({ screen: "tab", tab: "crew" });
    expect(urls()).toEqual(["/crew/subscriptions", "/crew"]);
    route.dispose();
  });

  it("keeps the standalone file open on its original path", () => {
    const { win, urls } = fakeWindow("/Downloads/bridge.html#/crew", "file:");
    const route = createRouteHistory(win, () => undefined);
    expect(route.initial).toEqual({ screen: "tab", tab: "crew" });
    route.show({ screen: "tab", tab: "tasks" });
    expect(urls()).toEqual(["/Downloads/bridge.html#/crew", "/Downloads/bridge.html#/tasks"]);
    route.dispose();
  });

  it("an app without a screen address starts at the root and keeps its own fragment", () => {
    const { win, urls } = fakeWindow("/#canon");
    const route = createRouteHistory(win, () => undefined);
    expect(route.initial).toBeUndefined();
    expect(urls()).toEqual(["/#canon"]);
    route.dispose();
  });

  it("each new screen is a step of history; back and forward return to the same places", async () => {
    const { win, urls } = fakeWindow();
    const seen: Place[] = [];
    const route = createRouteHistory(win, (p) => seen.push(p));
    route.show({ screen: "tab", tab: "crew" });
    route.show({ screen: "member", id: "mira" });
    route.show({ screen: "member", id: "mira" }); // the same screen again is not a new step
    expect(urls()).toEqual(["/", "/crew", "/crew/mira"]);
    win.history.back();
    await settle();
    expect(seen.at(-1)).toEqual({ screen: "tab", tab: "crew" });
    win.history.back();
    await settle();
    expect(seen.at(-1)).toEqual(home);
    win.history.forward();
    await settle();
    expect(seen.at(-1)).toEqual({ screen: "tab", tab: "crew" });
    route.dispose();
  });

  it("the app's own way back to the previous screen goes back in history instead of adding a step", async () => {
    const { win, urls, at } = fakeWindow();
    const route = createRouteHistory(win, () => undefined);
    route.show({ screen: "tab", tab: "crew" });
    route.show({ screen: "terminal", id: "mira", from: "member" });
    route.show({ screen: "tab", tab: "crew" });
    await settle();
    expect(urls()).toEqual(["/", "/crew", "/crew/mira/terminal"]);
    expect(at()).toBe(1);
    route.dispose();
  });

  it("the app's own way back does not open the screen again: what the address does not say stays on it", async () => {
    const { win, at } = fakeWindow();
    const seen: Place[] = [];
    const route = createRouteHistory(win, (p) => seen.push(p));
    route.show({ screen: "tab", tab: "chat" });
    route.show({ screen: "tab", tab: "tasks" });
    route.show({ screen: "tab", tab: "chat" }); // a meeting of a task opens in the centre
    await settle();
    expect(at()).toBe(1);
    expect(seen).toEqual([]);
    win.history.back();
    await settle();
    expect(seen).toEqual([home]);
    route.dispose();
  });

  it("Back from a terminal opened in the Bridge's chat returns to that chat", () => {
    const { win, urls } = fakeWindow();
    const route = createRouteHistory(win, () => undefined);
    route.show({ screen: "terminal", id: "mira", from: "bridge" });
    expect(urls()).toEqual(["/bridge/mira", "/bridge/mira/terminal"]);
    route.dispose();
  });

  const shown: { name: string; hash: string; place: Place; replace?: boolean; urls: string[] }[] = [
    {
      name: "a corrected address replaces the step instead of adding one",
      hash: "/crew/ghost",
      place: { screen: "tab", tab: "crew" },
      replace: true,
      urls: ["/crew"],
    },
    { name: "going to the root leaves the address without a fragment", hash: "/tasks", place: home, urls: ["/tasks", "/"] },
  ];
  it.each(shown)("$name", ({ hash, place, replace, urls: expected }) => {
    const { win, urls } = fakeWindow(hash);
    const route = createRouteHistory(win, () => undefined);
    route.show(place, { replace });
    expect(urls()).toEqual(expected);
    route.dispose();
  });

  it("after dispose the history no longer moves the host", async () => {
    const { win } = fakeWindow();
    const seen: Place[] = [];
    const route = createRouteHistory(win, (p) => seen.push(p));
    route.show({ screen: "tab", tab: "tasks" });
    route.dispose();
    win.history.back();
    await settle();
    expect(seen).toEqual([]);
  });

  it("a browser that refuses history updates (a file preview) keeps working without addresses", () => {
    const { win } = fakeWindow();
    win.history.pushState = () => {
      throw new Error("SecurityError");
    };
    const route = createRouteHistory(win, () => undefined);
    expect(() => route.show({ screen: "tab", tab: "tasks" })).not.toThrow();
    route.dispose();
  });
});

describe("U1-2: the addresses of the Communications centre, the Bridge's chat and the crew's subtabs", () => {
  it("are stable English segments", () => {
    const places: [Place, string][] = [
      [{ screen: "tab", tab: "chat" }, "/chat"],
      [{ screen: "chat", id: "mira" }, "/chat/mira"],
      [{ screen: "group", id: "ops" }, "/chat/group/ops"],
      [{ screen: "terminal", id: "mira", from: "chat" }, "/chat/mira/terminal"],
      [{ screen: "bridge", id: "mira" }, "/bridge/mira"],
      [{ screen: "terminal", id: "mira", from: "bridge" }, "/bridge/mira/terminal"],
      [{ screen: "tab", tab: "crew" }, "/crew"],
      [{ screen: "crewTab", tab: "subscriptions" }, "/crew/subscriptions"],
      [{ screen: "crewTab", tab: "machines" }, "/crew/devices"],
      [{ screen: "crewTab", tab: "subscriptions", id: "sub-1" }, "/crew/subscriptions/sub-1"],
      [{ screen: "crewTab", tab: "machines", id: "local" }, "/crew/devices/local"],
      [{ screen: "docker" }, "/settings/docker"],
    ];
    for (const [place, hash] of places) {
      expect(placePath(place)).toBe(hash);
      expect(readPlace(hash)).toEqual(place);
    }
  });

  it("sections taken out of the menu are no screens: their old addresses are the root", () => {
    for (const hash of ["/skills", "/research", "/skills/x"]) expect(readPlace(hash)).toEqual(home);
  });

  it("the app's own fragments stay untouched when the first screen is shown", () => {
    for (const hash of ["#login=xyz", "#invite=abc", "#welcome", "#canon"]) {
      const writes: string[] = [];
      const win = {
        location: { hash, pathname: "/", search: "" },
        history: {
          state: null,
          pushState: (_s: unknown, _t: string, url: string) => writes.push(url),
          replaceState: (_s: unknown, _t: string, url: string) => writes.push(url),
          back: () => undefined,
        },
        addEventListener: () => undefined,
        removeEventListener: () => undefined,
      };
      const route = createRouteHistory(win, () => undefined);
      route.show(home);
      expect(writes, hash).toEqual([]);
      expect(win.location.hash).toBe(hash);
    }
  });
});

describe("Communications: connecting a messaging service has its own address in the centre", () => {
  it("is #/chat/connect/<service> for Telegram and Slack, the same in every interface language", () => {
    const places: [Place, string][] = [
      [{ screen: "connect", service: "telegram" }, "/chat/connect/telegram"],
      [{ screen: "connect", service: "slack" }, "/chat/connect/slack"],
    ];
    for (const [place, hash] of places) {
      expect(placePath(place)).toBe(hash);
      expect(readPlace(hash)).toEqual(place);
    }
  });

  it("an unknown service or none leads to the centre, never to a conversation named connect", () => {
    for (const hash of ["/chat/connect", "/chat/connect/whatsapp", "/chat/connect/Telegram", "/chat/connect/%74elegram"]) {
      expect(readPlace(hash), hash).toEqual({ screen: "tab", tab: "chat" });
    }
    expect(readPlace("/chat/connect/slack/more")).toEqual(home);
  });
});

it("the Bridge's chat, opened or closed by a button, renames the Bridge's own step", () => {
  const { win, urls } = fakeWindow("/");
  const route = createRouteHistory(win, () => {});
  route.show({ screen: "bridge", id: "mira" });
  expect(urls()).toEqual(["/bridge/mira"]);
  route.show({ screen: "home" });
  expect(urls()).toEqual(["/"]);
});
