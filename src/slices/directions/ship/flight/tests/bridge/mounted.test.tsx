// The mounted bridge and its chat, with effects that really run: what reloads a talk and what reloads the ship.
import { isValidElement, type ComponentProps, type ReactNode } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import Bridge from "../../ui/web/bridge/Bridge";
import { sendText } from "../../ui/web/bridge/Dialog";
import { mountShip } from "../../ui/web/bridge/shipViewer";
import type { Transcript } from "../../ui/web/bridge/communications";
import { useConversation } from "../../ui/web/bridge/useConversation";

// No DOM here: a component or a hook is called as a function, its cells are kept between calls, an effect runs when
// its deps change.
const hooks = vi.hoisted(() => ({ at: 0, cells: [] as any[], effects: [] as (() => void)[] }));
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
    useContext: () => null,
    useEffect: effect,
    useLayoutEffect: effect,
  };
});
vi.mock("../../ui/web/bridge/shipViewer", () => ({ mountShip: vi.fn(() => ({ update() {}, end() {}, grip() {} })) }));
vi.mock("../../../ark/ui/web", () => ({ useVoyage: () => ({ fromMs: 0 }) }));

const settle = () => new Promise((done) => setTimeout(done));
const run = () => {
  for (const effect of hooks.effects.splice(0)) effect();
};

beforeEach(() => {
  Object.assign(hooks, { at: 0, cells: [], effects: [] });
  const listening = { addEventListener() {}, removeEventListener() {} };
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

const agent = (name: string) => ({ name, role: "tech", subscription: "Claude", online: true });
const yard = { plan: { ids: [1] }, open: false, busy: false, change() {}, toggle() {} };
function bridge(props: Partial<ComponentProps<typeof Bridge>>) {
  const all = {
    agentReply: () => undefined, yard, navigate() {}, leave() {}, motion: true, contacts: { mira: agent("Mira"), kai: agent("Kai") },
    account: { name: "Alma", owner: true }, onProfile() {}, rosterIds: new Set<string>(), onRoster() {}, notice: "", paused: false,
    radio: () => null, summary: () => null, portrait: "", name: "Keel", scene: { root: "/scene/", version: "1" },
    ...props,
  } as unknown as ComponentProps<typeof Bridge>;
  const render = () => {
    hooks.at = 0;
    attach(Bridge(all));
    run();
  };
  // Twice: the first pass chooses whom the chat is with.
  render();
  render();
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
