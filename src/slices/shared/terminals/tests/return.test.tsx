import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import type { TerminalChannel } from "../ui/web/session";
import View from "../ui/web/view";

// Without a browser: the effects the console asked for are run by hand, and its new rounds are counted.
const react = vi.hoisted(() => ({ effects: [] as (() => void | (() => void))[], rounds: [] as unknown[] }));
vi.mock("react", async (original) => {
  const actual = await original<typeof import("react")>();
  return {
    ...actual,
    useEffect: (effect: () => void) => void react.effects.push(effect),
    useState: (initial: unknown) => [
      initial,
      (next: unknown) => {
        if (typeof initial === "object" && initial && "takeover" in initial && typeof next === "function") react.rounds.push(next(initial));
      },
    ],
  };
});

const directory: Directory = {
  members: [
    { id: "a", kind: "agent", name: "Alice", role: "Analyst", subscriptionId: "s" },
    { id: "h", kind: "human", name: "Kira", role: "Coordinator" },
  ],
  subscriptions: [{ id: "s", name: "Project", ownerId: "h", provider: "codex", enabled: true, machineId: "x", profileId: "p" }],
  machines: [{ id: "x", name: "x", online: true, platform: "macOS" }],
};
const channel: TerminalChannel = {
  activation: "1",
  assignment: { memberId: "a", subscriptionId: "s", ownerId: "h", provider: "codex", machineId: "x", profileId: "p" },
  attach: () => ({ send() {}, dispose() {} }),
};

test("F66: a page back from the cache or from a freeze opens a new round; an ordinary show does nothing", () => {
  renderToStaticMarkup(<View directory={directory} memberId="a" channel={channel} placement="page" />);
  const window = new EventTarget();
  const document = new EventTarget();
  vi.stubGlobal("window", window);
  vi.stubGlobal("document", document);
  const stops = react.effects.map((effect) => effect());
  const show = (persisted: boolean) => window.dispatchEvent(Object.assign(new Event("pageshow"), { persisted }));
  show(false);
  expect(react.rounds).toEqual([]);
  show(true);
  document.dispatchEvent(new Event("resume"));
  expect(react.rounds).toEqual([{ id: 1, takeover: false }, { id: 1, takeover: false }]);
  for (const stop of stops) stop?.();
  show(true);
  document.dispatchEvent(new Event("resume"));
  expect(react.rounds).toHaveLength(2);
  vi.unstubAllGlobals();
});
