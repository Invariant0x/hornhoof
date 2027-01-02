// The mounted bridge and its chat, with effects that really run: what reloads a talk and what reloads the ship.
import { isValidElement, type ComponentProps, type ReactElement, type ReactNode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import Bridge from "../../ui/web/bridge/Bridge";
import { Clock, formatFlightDistance } from "../../ui/web/bridge/Console";
import { sendText } from "../../ui/web/bridge/Dialog";
import { mountShip } from "../../ui/web/bridge/shipViewer";
import type { Transcript } from "../../ui/web/bridge/communications";
import { useConversation } from "../../ui/web/bridge/useConversation";

// No DOM here: a component or a hook is called as a function, its cells are kept between calls, an effect runs when
// its deps change.
const hooks = vi.hoisted(() => ({ at: 0, cells: [] as any[], effects: [] as (() => void)[] }));
const voyage = vi.hoisted(() => ({
  current: { fromMs: 0 } as { fromMs: number; wreck?: { goal: string; activeMs: number; distanceKm: number; line: string } },
}));
vi.mock("react", async (original) => {
  const effect = (run: () => unknown, deps?: unknown[]) => {
    const at = hooks.at++;
    const old = hooks.cells[at] as { deps?: unknown[]; stop?: unknown } | undefined;
    if (old && deps && deps.every((d, i) => Object.is(d, old.deps![i]))) return;
    hooks.effects.push(() => {
      if (typeof old?.stop === "function") old.stop();
      hooks.cells[at] = { deps, stop: run() };
    });
  };
  return {
    ...(await original<typeof import("react")>()),
    useState: (initial: unknown) => {
      const at = hooks.at++;
      if (!(at in hooks.cells)) hooks.cells[at] = typeof initial === "function" ? (initial as () => unknown)() : initial;
      return [hooks.cells[at], (next: unknown) => {
        hooks.cells[at] = typeof next === "function" ? next(hooks.cells[at]) : next;
      }];
    },
    useRef: (current: unknown) => (hooks.cells[hooks.at++] ??= { current }),
    useContext: (context: { _currentValue?: unknown }) => context._currentValue ?? null,
    useEffect: effect,
    useLayoutEffect: effect,
  };
});
vi.mock("../../ui/web/bridge/shipViewer", () => ({ mountShip: vi.fn(() => ({ update() {}, end() {}, grip() {} })) }));
vi.mock("../../../ark/ui/web", () => ({ useVoyage: () => voyage.current }));

const settle = () => new Promise((done) => setTimeout(done));
const run = () => {
  for (const effect of hooks.effects.splice(0)) effect();
};

let listeners: Map<string, Set<(event: unknown) => void>>;
const dispatchWindow = (type: string, event: unknown) => {
  for (const fn of listeners.get(type) ?? []) fn(event);
};

beforeEach(() => {
  Object.assign(hooks, { at: 0, cells: [], effects: [] });
  voyage.current = { fromMs: 0 };
  listeners = new Map();
  const listening = {
    addEventListener(type: string, fn: (event: unknown) => void) {
      let set = listeners.get(type);
      if (!set) listeners.set(type, (set = new Set()));
      set.add(fn);
    },
    removeEventListener(type: string, fn: (event: unknown) => void) {
      listeners.get(type)?.delete(fn);
    },
  };
  vi.stubGlobal("window", { ...listening, innerWidth: 1000, innerHeight: 700, location: { hash: "" }, setTimeout, clearTimeout });
  vi.stubGlobal("location", { hash: "" });
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

const host = { querySelector: () => null, toggleAttribute() {}, style: { setProperty() {} } };
/** Gives every plain element with a ref a node, as a mounted page would. */
function attach(node: ReactNode) {
  if (Array.isArray(node)) return node.forEach(attach);
  if (!isValidElement<{ ref?: { current: unknown }; children?: ReactNode }>(node)) return;
  if (typeof node.type === "string" && node.props.ref) node.props.ref.current = host;
  attach(node.props.children);
}

/** Finds the first element in a rendered tree matching a predicate. */
function findElement(node: ReactNode, match: (el: ReactElement<any>) => boolean): ReactElement<any> | undefined {
  if (Array.isArray(node)) {
    for (const child of node) {
      const hit = findElement(child, match);
      if (hit) return hit;
    }
    return undefined;
  }
  if (!isValidElement<{ children?: ReactNode }>(node)) return undefined;
  if (match(node)) return node;
  return findElement(node.props.children, match);
}

const agent = (name: string) => ({ name, role: "tech", subscription: "Claude", online: true });
const yard = { plan: { ids: [1] }, open: false, busy: false, change() {}, toggle() {} };
function bridge(props: Partial<ComponentProps<typeof Bridge>>) {
  const all = {
    agentReply: () => undefined, yard, navigate() {}, leave() {}, motion: true, contacts: { mira: agent("Mira"), kai: agent("Kai") },
    account: { name: "Alma", owner: true }, onProfile() {}, rosterIds: new Set<string>(), onRoster() {}, notice: "", paused: false,
    radio: () => null, summary: () => null, portrait: "", name: "Keel", scene: { root: "/scene/", version: "1" },
    ...props,
  } as unknown as ComponentProps<typeof Bridge>;
  let tree: ReactNode;
  const render = () => {
    hooks.at = 0;
    tree = Bridge(all);
    attach(tree);
    run();
  };
  // Twice: the first pass chooses whom the chat is with.
  render();
  render();
  return tree;
}

test("an open talk is read again when its agent answered, though another agent wrote last", async () => {
  const load = vi.fn(async () => [] as Transcript);
  const latest = { agentId: "kai", id: "9", body: "later", unread: true };
  // The talk with Mira stands open.
  const props = { loadConversation: load, inboxSummary: { unread: 1, latest }, intent: { view: "talk" as const, id: "mira" } };
  bridge({ ...props, fresh: () => undefined });
  await settle();
  const before = load.mock.calls.length;
  bridge({ ...props, fresh: (id: string) => (id === "mira" ? "unread:1" : "9") });
  await settle();
  expect(load.mock.calls.length).toBe(before + 1);
  expect(load).toHaveBeenLastCalledWith("mira");
});

test("a conversation started anew keeps the ship as it is", () => {
  bridge({ channel: "alma" });
  bridge({ channel: "alma:kai-5" });
  expect(mountShip).toHaveBeenCalledOnce();
});

test("a new member's body mounts nothing anew", () => {
  const scene = (aliases: Record<string, string>) => ({ root: "/scene/", version: "1", aliases });
  bridge({ scene: scene({}) });
  bridge({ scene: scene({ "new mate": "hh.new" }) });
  expect(mountShip).toHaveBeenCalledOnce();
});

test.each(["before", "after"])("a letter sent while the history loads costs no history: the load ends %s the letter is in", async (order) => {
  const saved: Transcript = [{ who: "mira", body: "earlier", id: "1" }, { who: "me", body: "hello", id: "2" }];
  const reads: ((rows: Transcript) => void)[] = [];
  const load = () => new Promise<Transcript>((done) => reads.push(done));
  let talk!: ReturnType<typeof useConversation>;
  const render = () => {
    hooks.at = 0;
    talk = useConversation({ activeId: "mira", visible: true, load });
    run();
  };
  render();
  await settle();
  let sent!: (letter: { id: string; at: number }) => void;
  const log = () => (render(), talk.messages);
  const letter = sendText("hello", () => new Promise<{ id: string; at: number }>((done) => (sent = done)), {
    transcript: log, add: talk.add, alive: () => true, reading: talk.reading, reread: talk.reread, restore() {},
  });
  render();
  if (order === "before") reads.shift()!(saved.slice(0, 1));
  await settle();
  sent({ id: "2", at: 2 });
  await letter;
  if (order === "after") reads.shift()!(saved.slice(0, 1));
  render();
  await settle();
  reads.shift()?.(saved);
  await settle();
  expect(log()).toEqual(saved);
});

function stubClockFrames(now = 1000) {
  const frames: FrameRequestCallback[] = [];
  const raf = vi.fn((cb: FrameRequestCallback) => {
    frames.push(cb);
    return frames.length;
  });
  vi.stubGlobal("requestAnimationFrame", raf);
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
  vi.stubGlobal("performance", { now: () => now });
  return { frames, raf, now };
}

function mountDistance(tree: ReactNode) {
  const clockEl = findElement(tree, (el) => el.type === Clock)!;
  const distEl = findElement(Clock(clockEl.props), (el) => typeof el.type === "function" && "running" in el.props)!;
  Object.assign(hooks, { at: 0, cells: [], effects: [] });
  const spanEl = (distEl.type as (props: Record<string, unknown>) => ReactElement<{ ref?: { current: unknown } }>)(distEl.props);
  const span = { textContent: "" };
  spanEl.props.ref!.current = span;
  run();
  return span;
}

test("a wrecked ship stops the kilometre counter while work is not paused", () => {
  const { frames, raf, now } = stubClockFrames();

  voyage.current = {
    fromMs: 0,
    wreck: { goal: "Mars", activeMs: 100_000, distanceKm: 10_300, line: "Wrecked" },
  };
  const wreckedSpan = mountDistance(bridge({ paused: false, useElapsedSeconds: () => 500 }));
  frames.shift()?.(now + 1500);
  expect(wreckedSpan.textContent).toBe(formatFlightDistance(100, "en"));
  expect(raf).not.toHaveBeenCalled();

  // Positive control: an active (non-wrecked) flight runs the kilometre animation loop.
  voyage.current = { fromMs: 0 };
  Object.assign(hooks, { at: 0, cells: [], effects: [] });
  const activeSpan = mountDistance(bridge({ paused: false, useElapsedSeconds: () => 100 }));
  expect(raf).toHaveBeenCalledTimes(1);
  frames.shift()?.(now + 1500);
  expect(activeSpan.textContent).toBe(formatFlightDistance(101, "en"));
});

test("an active section page stops the hidden kilometre counter during an unpaused flight", () => {
  const { frames, raf, now } = stubClockFrames();

  const hiddenSpan = mountDistance(bridge({ paused: false, activePage: "tasks", useElapsedSeconds: () => 100 }));
  expect(hiddenSpan.textContent).toBe(formatFlightDistance(100, "en"));
  expect(raf).not.toHaveBeenCalled();

  Object.assign(hooks, { at: 0, cells: [], effects: [] });
  const activeSpan = mountDistance(bridge({ paused: false, activePage: undefined, useElapsedSeconds: () => 100 }));
  expect(raf).toHaveBeenCalledTimes(1);
  frames.shift()?.(now + 1500);
  expect(activeSpan.textContent).toBe(formatFlightDistance(101, "en"));
});

test("Escape does not close yard or selection behind a covering screen", () => {
  const toggle = vi.fn();
  const testYard = { ...yard, toggle } as unknown as ComponentProps<typeof Bridge>["yard"];
  const escape = () => dispatchWindow("keydown", { key: "Escape", defaultPrevented: false, preventDefault() {} });

  bridge({ yard: testYard, activePage: "tasks" });
  escape();
  expect(toggle).not.toHaveBeenCalled();

  bridge({ yard: testYard, activePage: undefined, sceneCovered: true });
  escape();
  expect(toggle).not.toHaveBeenCalled();

  bridge({ yard: testYard, activePage: undefined, sceneCovered: false });
  escape();
  expect(toggle).toHaveBeenCalledTimes(1);
  expect(toggle).toHaveBeenCalledWith(false);
});
