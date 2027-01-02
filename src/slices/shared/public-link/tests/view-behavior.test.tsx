import type { ComponentProps } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import View, { type Link, type Panel } from "../ui/web/view";

const endpoint = "/api/shared/public-link";

function sameDeps(a: unknown[], b: unknown[]) {
  return a.length === b.length && a.every((v, i) => Object.is(v, b[i]));
}

const mockApi = vi.hoisted(() => vi.fn<(path: string, init?: RequestInit) => Promise<unknown>>());
const hooks = vi.hoisted(() => ({
  states: [] as unknown[],
  refs: [] as { current: unknown }[],
  callbacks: [] as { fn: unknown; deps: unknown[] }[],
  effects: [] as { deps: unknown[]; cleanup?: () => void }[],
  pendingEffects: [] as { at: number; create: () => void | (() => void); deps: unknown[] }[],
  stateAt: 0,
  refAt: 0,
  cbAt: 0,
  effectAt: 0,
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
  useRef: (initial: unknown) => {
    const at = hooks.refAt++;
    return (hooks.refs[at] ??= { current: initial });
  },
  useCallback: (fn: unknown, deps: unknown[]) => {
    const at = hooks.cbAt++;
    const prev = hooks.callbacks[at];
    if (prev && sameDeps(prev.deps, deps)) return prev.fn;
    hooks.callbacks[at] = { fn, deps };
    return fn;
  },
  useEffect: (create: () => void | (() => void), deps: unknown[]) => {
    const at = hooks.effectAt++;
    const prev = hooks.effects[at];
    if (!prev || !sameDeps(prev.deps, deps)) {
      hooks.pendingEffects.push({ at, create, deps });
    }
  },
}));

vi.mock("#api", async (original) => ({
  ...(await original<typeof import("#api")>()),
  api: mockApi,
}));

type PanelProps = ComponentProps<typeof Panel>;

function render(onUrl?: (url?: string) => void): PanelProps {
  hooks.stateAt = 0;
  hooks.refAt = 0;
  hooks.cbAt = 0;
  hooks.effectAt = 0;
  hooks.pendingEffects = [];
  const el = View({ onUrl }) as { props: PanelProps };
  const toRun = hooks.pendingEffects;
  hooks.pendingEffects = [];
  for (const eff of toRun) {
    hooks.effects[eff.at]?.cleanup?.();
    const cleanup = eff.create();
    hooks.effects[eff.at] = { deps: eff.deps, cleanup: typeof cleanup === "function" ? cleanup : undefined };
  }
  return el.props;
}

function unmount() {
  for (const eff of hooks.effects) eff.cleanup?.();
  hooks.effects = [];
  hooks.states = [];
  hooks.refs = [];
  hooks.callbacks = [];
  hooks.pendingEffects = [];
}

async function flushMicrotasks(rounds = 6) {
  for (let i = 0; i < rounds; i++) await Promise.resolve();
}

beforeEach(() => {
  vi.useFakeTimers();
  mockApi.mockReset();
  unmount();
});

afterEach(() => {
  unmount();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("publishes only open URLs and clears on rename to an unopened URL", async () => {
  const onUrl = vi.fn<(url?: string) => void>();
  const closedA: Link = { state: "active", url: "https://a.hornhoof.org", open: false };
  const openA: Link = { state: "active", url: "https://a.hornhoof.org", open: true };
  const closedB: Link = { state: "active", url: "https://b.hornhoof.org", open: false };

  let current = closedA;
  mockApi.mockImplementation(async (path, init) => {
    if (path === endpoint && !init?.method) return { taken: true };
    if (path === endpoint + "/restore") return current;
    if (path === endpoint && init?.method === "POST") {
      current = closedB;
      return closedB;
    }
    throw new Error(`unexpected ${path}`);
  });

  render(onUrl);
  await flushMicrotasks();
  let panel = render(onUrl);
  expect(onUrl.mock.calls.every(([url]) => url === undefined)).toBe(true);

  current = openA;
  await vi.advanceTimersByTimeAsync(3000);
  panel = render(onUrl);
  expect(onUrl).toHaveBeenLastCalledWith("https://a.hornhoof.org");

  expect(await panel.submit("b")).toBe(true);
  expect(onUrl).toHaveBeenLastCalledWith(undefined);
});

test("a hidden page does not ask whether the address opened; returning to it asks at once", async () => {
  const doc = Object.assign(new EventTarget(), { hidden: false });
  vi.stubGlobal("document", doc);
  const show = (hidden: boolean) => {
    doc.hidden = hidden;
    doc.dispatchEvent(new Event("visibilitychange"));
  };
  let open = false;
  mockApi.mockImplementation(async (path) =>
    path === endpoint ? { taken: true } : { state: "active", url: "https://a.hornhoof.org", open });

  render();
  await flushMicrotasks();
  render();
  show(true);
  await flushMicrotasks();
  mockApi.mockClear();
  await vi.advanceTimersByTimeAsync(15_000);
  expect(mockApi).not.toHaveBeenCalled();

  open = true;
  show(false);
  await flushMicrotasks();
  expect(render().link?.open).toBe(true);
});

test("a failure is not left under the address a later try has opened", async () => {
  let fails = true;
  mockApi.mockImplementation(async (path) => {
    if (path === endpoint) return { taken: !fails };
    if (fails) throw new Error("no client");
    return { state: "active", url: "https://a.hornhoof.org", open: true };
  });
  render();
  await flushMicrotasks();
  render().take();
  await flushMicrotasks();
  expect(render().issue).not.toBe("");

  fails = false;
  await vi.advanceTimersByTimeAsync(3000);
  expect(render().link?.open).toBe(true);
  expect(render().issue).toBe("");
});

test("clears published URL when restore fails, but keeps it when rename fails", async () => {
  const onUrl = vi.fn<(url?: string) => void>();
  let restoreFails = false;
  mockApi.mockImplementation(async (path, init) => {
    if (path === endpoint && !init?.method) return { taken: true };
    if (path === endpoint && init?.method === "POST") throw new Error("taken");
    if (path === endpoint + "/restore") {
      if (restoreFails) throw new Error("tunnel down");
      return { state: "active", url: "https://a.hornhoof.org", open: true } satisfies Link;
    }
    throw new Error(`unexpected ${path}`);
  });

  render(onUrl);
  await flushMicrotasks();
  const panel = render(onUrl);
  expect(onUrl).toHaveBeenLastCalledWith("https://a.hornhoof.org");

  expect(await panel.submit("taken")).toBe(false);
  expect(onUrl).toHaveBeenCalledTimes(1);
  expect(onUrl).toHaveBeenLastCalledWith("https://a.hornhoof.org");

  restoreFails = true;
  panel.refresh();
  await flushMicrotasks();
  expect(onUrl).toHaveBeenLastCalledWith(undefined);
  expect(render(onUrl).issue).not.toBe("");
});
