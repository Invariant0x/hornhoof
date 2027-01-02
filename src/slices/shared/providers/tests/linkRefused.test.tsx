import type { FormEvent, ReactElement, ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { LinkForm } from "../ui/web/ProviderLink";
import { endpoint } from "../ui/web/client";
import { words } from "../ui/web/wording";

// The form is called as a function over hooks kept here, so that a press and the polling after it really run.
const hooks = vi.hoisted(() => ({
  at: 0,
  slots: [] as unknown[],
  effects: [] as (() => void)[],
  said: [] as unknown[],
}));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (initial: unknown) => {
    const at = hooks.at++;
    if (!(at in hooks.slots)) hooks.slots[at] = typeof initial === "function" ? (initial as () => unknown)() : initial;
    return [hooks.slots[at], (next: unknown) => void (hooks.said.push(next), (hooks.slots[at] = next))];
  },
  useRef: (current: unknown) => (hooks.slots[hooks.at++] ??= { current }),
  useEffect: (effect: () => void | (() => void), deps: unknown[]) => {
    const at = hooks.at++;
    const old = hooks.slots[at] as { deps: unknown[]; stop: void | (() => void) } | undefined;
    if (old && deps.every((d, i) => Object.is(d, old.deps[i]))) return;
    hooks.effects.push(() => {
      old?.stop?.();
      hooks.slots[at] = { deps, stop: effect() };
    });
  },
}));
vi.mock("#locale", async (original) => ({
  ...(await original<typeof import("#locale")>()),
  useCopy: (table: { en: unknown }) => table.en,
}));

const texts = (node: ReactNode): string[] => {
  if (typeof node === "string") return [node];
  if (Array.isArray(node)) return node.flatMap(texts);
  return node && typeof node === "object" ? texts((node as ReactElement<{ children?: ReactNode }>).props.children) : [];
};

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test.each([
  ["at once", "connected"],
  ["after waiting for the code", "waiting"],
  ["on a page opened over plain http, with no randomUUID,", "plain http"],
])("a sign-in that ended %s says that the profile was not assigned", async (_name, first) => {
  Object.assign(hooks, { slots: [], effects: [], said: [] });
  vi.useFakeTimers();
  if (first === "plain http") vi.stubGlobal("crypto", { getRandomValues: (bytes: Uint8Array) => bytes });
  vi.stubGlobal("window", { addEventListener() {}, removeEventListener() {}, setTimeout, clearTimeout });
  const catalog = { active: "p1", profiles: [{ id: "p1", name: "Codex", kind: "plan" as const }] };
  vi.stubGlobal("fetch", async (url: string) =>
    new Response(JSON.stringify(
      url.endsWith("/login") && first === "waiting"
        ? { status: "waiting", url: "https://auth.openai.com/codex/device", code: "TEST-1234" }
        : url.includes("/login") ? { status: "connected" } : catalog,
    )));
  const connected = vi.fn(async () => {
    throw Error("paused");
  });
  let tree!: ReactElement<{ onSubmit: (e: FormEvent) => void; ref: { current: unknown }; children: ReactNode }>;
  const render = () => {
    hooks.at = 0;
    tree = LinkForm({ endpoint, provider: "Codex", name: "Codex", initialCatalog: catalog, onConnected: connected, onCancel: vi.fn(), onLocalModel: vi.fn() }) as typeof tree;
    tree.props.ref.current = {};
    for (const run of hooks.effects.splice(0)) run();
  };
  render();
  await vi.advanceTimersByTimeAsync(0);
  render();
  tree.props.onSubmit({ preventDefault() {}, currentTarget: {} } as unknown as FormEvent);
  await vi.advanceTimersByTimeAsync(0);
  render();
  await vi.advanceTimersByTimeAsync(2000);
  render();
  expect(connected).toHaveBeenCalledTimes(1);
  expect(texts(tree)).toContain(words.en.linkFailed);
  expect(hooks.said.filter((said) => said === words.en.linkFailed)).toHaveLength(1);
});

const remote = "/api/shared/machines/" + "a3".repeat(32) + "/providers";

test.each([
  ["paused", endpoint, 503, { error: "Work is paused", code: "paused" }, words.en.paused],
  ["offline", remote, 503, { error: "machine-offline", code: "machine-offline" }, words.en.machineOffline],
  ["outdated", remote, 409, { error: "machine-update", code: "machine-update" }, words.en.machineUpdate],
])("a model setup form shows the ship's refusal when %s", async (_case, base, status, body, expected) => {
  Object.assign(hooks, { slots: [], effects: [], said: [] });
  vi.useFakeTimers();
  vi.stubGlobal("window", { addEventListener() {}, removeEventListener() {}, setTimeout, clearTimeout });
  const catalog = { active: "", profiles: [], allowNew: true };
  vi.stubGlobal("fetch", async (_url: string, init?: RequestInit) =>
    init?.method
      ? new Response(JSON.stringify(body), { status })
      : new Response(JSON.stringify(catalog)));
  let tree!: ReactElement<{ onSubmit: (e: FormEvent) => void; ref: { current: unknown }; children: ReactNode }>;
  const form = { elements: { namedItem: (name: string) => (name === "key" ? { value: "sk-test-key" } : null) } };
  const render = () => {
    hooks.at = 0;
    tree = LinkForm({ endpoint: base, provider: "GLM", name: "GLM", initialCatalog: catalog, onConnected: vi.fn(), onCancel: vi.fn(), onLocalModel: vi.fn() }) as typeof tree;
    tree.props.ref.current = form;
    for (const run of hooks.effects.splice(0)) run();
  };
  render();
  await vi.advanceTimersByTimeAsync(0);
  render();
  tree.props.onSubmit({ preventDefault() {}, currentTarget: form } as unknown as FormEvent);
  await vi.advanceTimersByTimeAsync(0);
  render();
  expect(texts(tree)).toContain(expected);
});
