import type { ReactElement, ReactNode } from "react";
import { beforeEach, expect, test, vi } from "vitest";
import { slack, type Admin, type Overview } from "../ui/web/client";
import { words } from "../ui/web/copy";
import { OwnerPanel } from "../ui/web/owner";
import { SlackLink } from "../ui/web/view";

type RunFn = (action: () => Promise<unknown>) => Promise<unknown>;

const hooks = vi.hoisted(() => ({
  states: [] as unknown[],
  stateAt: 0,
  effects: [] as (() => unknown)[],
  polls: [] as ((signal: AbortSignal) => unknown)[],
}));

const resource = vi.hoisted(() => ({
  data: null as Overview | null,
  error: null as string | null,
  busy: false,
  run: (async () => null) as RunFn,
  reread: vi.fn(),
}));

vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (initial: unknown) => {
    const at = hooks.stateAt++;
    if (!(at in hooks.states)) hooks.states[at] = typeof initial === "function" ? (initial as () => unknown)() : initial;
    const set = (next: unknown) => {
      hooks.states[at] = typeof next === "function" ? (next as (prev: unknown) => unknown)(hooks.states[at]) : next;
    };
    return [hooks.states[at], set];
  },
  useContext: () => ({ language: "en", setLanguage: () => {} }),
  useEffect: (effect: () => unknown) => void hooks.effects.push(effect),
}));

vi.mock("#api", async (original) => ({
  ...(await original<typeof import("#api")>()),
  useResource: () => resource,
  pollVisible: (_interval: number, read: (signal: AbortSignal) => unknown) => {
    hooks.polls.push(read);
    return () => {};
  },
}));

type Element = ReactElement<Record<string, unknown>>;

function renderOwner(paused = false): Element | null {
  hooks.stateAt = 0;
  return OwnerPanel({ paused }) as Element | null;
}

function renderLink(paused = false): Element | null {
  hooks.stateAt = 0;
  hooks.effects = [];
  return SlackLink({ paused }) as Element | null;
}

function reset() {
  hooks.states = [];
  hooks.polls = [];
  resource.reread = vi.fn();
  resource.data = null;
  resource.error = null;
  resource.busy = false;
  resource.run = async () => null;
}

function collectText(node: ReactNode): string {
  if (node == null || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(collectText).join("");
  if (typeof node === "object" && "props" in node) return collectText((node as Element).props.children as ReactNode);
  return "";
}

function findButton(node: ReactNode, label: string): Element | undefined {
  if (!node || typeof node !== "object") return undefined;
  if (Array.isArray(node)) {
    for (const item of node) {
      const hit = findButton(item, label);
      if (hit) return hit;
    }
    return undefined;
  }
  const el = node as Element;
  if (typeof el.props.onClick === "function" && collectText(el.props.children as ReactNode) === label) return el;
  return findButton(el.props.children as ReactNode, label);
}

function clickButton(node: ReactNode, label: string) {
  const btn = findButton(node, label);
  if (!btn) throw new Error(`button not found: ${label}`);
  (btn.props.onClick as () => void)();
}

async function flush() {
  for (let i = 0; i < 6; i++) await Promise.resolve();
}

const emptyAdmin: Admin = {
  noFiles: false,
  privateStorage: true,
  links: [],
  channels: [],
  refused: [],
};

const working: Overview = {
  ready: true,
  status: "running",
  sending: true,
  app: { team: "Acme", botName: "Horn", url: "https://acme.slack.com/" },
  link: { state: "none" },
  admin: emptyAdmin,
};

beforeEach(reset);

test("OwnerPanel shows load error when data is missing and stays empty while loading", () => {
  expect(renderOwner()).toBeNull();
  resource.error = "storage_unavailable";
  const shown = renderOwner();
  expect(collectText(shown)).toContain(words.en.errors.storage_unavailable);
});

test("OwnerPanel formats blocked channel reasons with why instead of generic error", () => {
  resource.data = {
    ...working,
    admin: { ...emptyAdmin, channels: [{ channelId: "C1", name: "ops", reason: "channel_not_found" }] },
  };
  const el = renderOwner();
  const text = collectText(el?.props.children as ReactNode);
  expect(text).toContain(`#ops: ${words.en.why("channel_not_found")}`);
  expect(text).not.toContain(words.en.errors.failed);
});

test("OwnerPanel hides moved notice and move button when token is revoked", () => {
  resource.data = { ...working, status: "token_revoked", sending: true };
  const sentCard = renderOwner();
  expect(sentCard?.props.done).toBeNull();
  expect(sentCard?.props.move).toBeNull();

  resource.data = { ...working, status: "token_revoked", sending: false };
  const unsentCard = renderOwner();
  expect(unsentCard?.props.done).toBeNull();
  expect(unsentCard?.props.move).toBeNull();
});

test("SlackLink keeps displayed code when a repeat issue fails and clears it on unlink", async () => {
  resource.data = { ...working, link: { state: "none" } };
  resource.run = async () => ({ instruction: "link FIRST" });
  let tree = renderLink();
  clickButton(tree, words.en.link);
  await flush();
  tree = renderLink();
  expect(collectText(tree)).toContain("link FIRST");

  resource.run = async () => null;
  clickButton(tree, words.en.link);
  await flush();
  tree = renderLink();
  expect(collectText(tree)).toContain("link FIRST");

  resource.data = { ...working, link: { state: "linked" } };
  resource.run = async () => ({});
  tree = renderLink();
  clickButton(tree, words.en.unlink);
  await flush();

  resource.data = { ...working, link: { state: "none" } };
  tree = renderLink();
  expect(collectText(tree)).not.toContain("link FIRST");
});

test("a read and an action of the panel end in time; the move takes as long as Slack does", async () => {
  const signals: unknown[] = [];
  vi.stubGlobal("fetch", async (_url: string, init?: RequestInit) => {
    signals.push(init?.signal);
    return new Response(JSON.stringify({ ready: true, status: "idle", link: { state: "none" } }), {
      headers: { "content-type": "application/json" },
    });
  });
  await slack.overview();
  await slack.disconnect();
  await slack.repeat("en");
  vi.unstubAllGlobals();
  expect(signals.map((signal) => signal instanceof AbortSignal)).toEqual([true, true, false]);
});

test("while the code waits, the link is read again: the button to confirm appears without reloading the page", async () => {
  reset();
  resource.data = { ready: true, status: "running", sending: true, app: { team: "Acme", botName: "Horn", url: "" }, link: { state: "none" } };
  resource.run = async (action) => action();
  vi.spyOn(slack, "issue").mockResolvedValue({ code: "1", instruction: "link 1" } as never);
  renderLink();
  hooks.effects.forEach((effect) => effect());
  expect(hooks.polls).toHaveLength(0);

  clickButton(renderLink(), words.en.link);
  await flush();
  renderLink();
  hooks.effects.forEach((effect) => effect());
  expect(hooks.polls).toHaveLength(1);
  await hooks.polls[0]!(new AbortController().signal);
  expect(resource.reread).toHaveBeenCalledTimes(1);
});
