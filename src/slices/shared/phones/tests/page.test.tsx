import { afterEach, expect, test, vi } from "vitest";
import { Children, isValidElement, type ComponentProps, type ComponentType, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { ApiError } from "#api";
import { LocaleProvider, type Language } from "#locale";
import { AddPhone } from "../ui/web/AddPhone";
import { useShelf } from "../ui/web/book";
import { add, lend, offered, pair, problem, registered, type Offered, type Registered } from "../ui/web/client";
import { copy } from "../ui/web/copy";
import { Shelf, type ShelfProps } from "../ui/web/Phones";
import { PhoneScreen } from "../ui/web/PhoneScreen";
import Phones from "../ui/web/view";

// Made-up phones: nothing here names a real phone or person.
const connected: Registered = {
  id: "p1",
  name: "Kitchen phone",
  lending: true,
  online: true,
  holder: "Lara",
  screen: "s1",
};
const disconnected: Registered = { ...connected, id: "p2", name: "Hall phone", lending: false, holder: null };
const unpaired: Offered = { ref: "r1", model: null, transport: "wifi", state: "unpaired", address: "192.0.2.7:37215" };
const cable: Offered = { ref: "r2", model: null, transport: "usb", state: "unauthorized" };
const ready: Offered = { ref: "r3", model: "Model One", transport: "usb" };

const nothing = () => undefined;
const shelf = (extra: Partial<ShelfProps>, language: Language = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Shelf
        phones={[]}
        nearby={[]}
        busy=""
        read
        opening=""
        onLend={nothing}
        onAdd={nothing}
        onOpen={nothing}
        onPair={nothing}
        {...extra}
      />
    </LocaleProvider>,
  );
const buttons = (html: string) =>
  (html.match(/<button\b[\s\S]*?<\/button>/g) ?? []).map((b) => b.replace(/<[^>]*>/g, "").trim());

type EffectSlot = { deps: readonly unknown[] | undefined; cleanup?: () => void };
const hooks = vi.hoisted(() => ({
  on: false,
  at: 0,
  cells: [] as { value: unknown }[],
  effectAt: 0,
  effects: [] as EffectSlot[],
  pending: [] as { slot: EffectSlot; run: () => void | (() => void) }[],
}));
const cell = (initial: () => unknown) => (hooks.cells[hooks.at++] ??= { value: initial() });
const sameDeps = (a: readonly unknown[] | undefined, b: readonly unknown[] | undefined) =>
  a !== undefined && b !== undefined && a.length === b.length && a.every((v, i) => Object.is(v, b[i]));
vi.mock("react", async (importOriginal) => {
  const actual = await importOriginal<typeof import("react")>();
  return {
    ...actual,
    useState: (initial: unknown) => {
      if (!hooks.on) return actual.useState(initial);
      const own = cell(() => (typeof initial === "function" ? (initial as () => unknown)() : initial));
      return [
        own.value,
        (next: unknown) => {
          own.value = typeof next === "function" ? (next as (prev: unknown) => unknown)(own.value) : next;
        },
      ];
    },
    useRef: (initial: unknown) => {
      if (!hooks.on) return actual.useRef(initial);
      return cell(() => ({ current: initial })).value;
    },
    useMemo: (compute: () => unknown, deps: readonly unknown[]) => {
      if (!hooks.on) return actual.useMemo(compute, deps);
      return cell(compute).value;
    },
    useCallback: (run: unknown, deps: readonly unknown[]) => {
      if (!hooks.on) return actual.useCallback(run as () => unknown, deps);
      const own = cell(() => ({ run, deps })) as { value: { run: unknown; deps: readonly unknown[] } };
      if (!sameDeps(own.value.deps, deps)) own.value = { run, deps };
      return own.value.run;
    },
    useEffect: (run: () => void | (() => void), deps?: readonly unknown[]) => {
      if (!hooks.on) return actual.useEffect(run, deps);
      const idx = hooks.effectAt++;
      const slot = (hooks.effects[idx] ??= { deps: undefined });
      if (!sameDeps(slot.deps, deps)) {
        slot.deps = deps;
        hooks.pending.push({ slot, run });
      }
    },
  };
});
vi.mock("#locale", async (importOriginal) => {
  const actual = await importOriginal<typeof import("#locale")>();
  return {
    ...actual,
    useCopy: <T,>(words: Readonly<Record<Language, T>>) => (hooks.on ? words.en : actual.useCopy(words)),
  };
});

function render<T>(fn: () => T): T {
  hooks.at = 0;
  hooks.effectAt = 0;
  hooks.pending = [];
  const out = fn();
  const queued = hooks.pending.splice(0);
  for (const item of queued) {
    item.slot.cleanup?.();
    const cleanup = item.run();
    item.slot.cleanup = typeof cleanup === "function" ? cleanup : undefined;
  }
  return out;
}
function cleanupHooks() {
  for (const slot of hooks.effects) slot.cleanup?.();
  hooks.cells = [];
  hooks.effects = [];
  hooks.pending = [];
  hooks.at = 0;
  hooks.effectAt = 0;
  hooks.on = false;
}

const calls = vi.hoisted(() => [] as { path: string; init?: RequestInit }[]);
const nextApi = vi.hoisted(() => ({ error: undefined as Error | undefined }));
vi.mock("#api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("#api")>();
  return {
    ...actual,
    api: async (path: string, init?: RequestInit) => {
      calls.push({ path, init });
      const error = nextApi.error;
      nextApi.error = undefined;
      if (error) throw error;
      return {};
    },
  };
});
afterEach(() => {
  calls.length = 0;
  nextApi.error = undefined;
});

test("the calls go where the server has them, with nothing but what the person chose", async () => {
  await registered(new AbortController().signal);
  await offered(new AbortController().signal);
  await add("r-1", "Kitchen phone");
  await lend("p/1", true);
  await pair({ code: "123456" });
  const seen = calls.map(({ path, init }) => [init?.method ?? "GET", path, init?.body ?? null]);
  expect(seen).toEqual([
    ["GET", "/api/shared/phones/phones", null],
    ["GET", "/api/shared/phones/phones/reported", null],
    ["POST", "/api/shared/phones/phones", JSON.stringify({ device: "r-1", name: "Kitchen phone" })],
    ["POST", "/api/shared/phones/phones/p%2F1/resume", null],
    ["POST", "/api/shared/phones/phones/pair", JSON.stringify({ code: "123456" })],
  ]);
});

test("a connected phone says who holds it and has its two buttons; a disconnected one waits nearby", () => {
  const html = shelf({ phones: [connected, disconnected] });
  expect(html).toContain("Held by Lara");
  expect(buttons(html)).toEqual([copy.en.show, copy.en.disconnect, copy.en.connect]);
  expect(html.indexOf(copy.en.nearGroup)).toBeLessThan(html.indexOf(disconnected.name));
});

test("a connected phone that is off line leads to the window of connecting", () => {
  const html = shelf({ phones: [{ ...connected, online: false, screen: undefined }] });
  expect(html).toContain(copy.en.notOnline);
  expect(buttons(html)).toEqual([copy.en.connect, copy.en.disconnect]);
});

test("the pool is always there, and each phone in it has what can be done from here", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    expect(shelf({}, language)).toContain(copy[language].poolEmpty);
  }
  const html = shelf({ nearby: [unpaired, cable, ready] });
  expect(html).not.toContain(copy.en.poolEmpty);
  expect(html).toContain(copy.en.allow);
  // The one not yet allowed has no button; the address is shown only to tell several unpaired apart.
  expect(buttons(html)).toEqual([copy.en.connect, copy.en.connect]);
  expect(html).not.toContain(unpaired.address);
});

test("the window has a QR for Android's pairing and one field for the code", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <AddPhone onDone={nothing} />
    </LocaleProvider>,
  );
  expect(html).toContain('src="data:image/svg+xml,');
  expect(html.match(/<input\b/g)).toHaveLength(1);
});

test("what pairing answers has its own words in every language", () => {
  for (const code of ["code", "not_seen", "paired_unseen"] as const) {
    expect(problem(new ApiError(409, code))).toBe(code);
    for (const language of ["en", "ru", "pt-BR"] as const) expect(copy[language][code].length).toBeGreaterThan(10);
  }
});

test("a paired phone that is not seen says what to do now, in every language", () => {
  expect(copy.ru.paired_unseen).toBe(
    "Телефон сопряжён. Введите IP-адрес и порт с главной страницы «Отладка по Wi-Fi»: порт там другой.",
  );
  expect(copy.en.paired_unseen).toContain("the port there is different");
  expect(copy["pt-BR"].paired_unseen).toContain("a porta lá é outra");
});

test("add and lend pass a timeout abort signal", async () => {
  await add("r-1", "Kitchen phone");
  await lend("p/1", true);
  expect(calls).toHaveLength(2);
  for (const call of calls) {
    expect(call.init?.signal).toBeInstanceOf(AbortSignal);
  }
});

test("AddPhone passes an abort signal to QR polling and stops polling on the connect step", async () => {
  const timers = new Map<number, () => void>();
  const cleared: number[] = [];
  let nextTimer = 1;
  vi.stubGlobal("document", { hidden: false });
  vi.stubGlobal("window", {
    setTimeout: (fn: () => void) => {
      const id = nextTimer++;
      timers.set(id, fn);
      return id;
    },
    clearTimeout: (id: number) => {
      cleared.push(id);
      timers.delete(id);
    },
  });
  hooks.on = true;
  try {
    nextApi.error = new ApiError(409, "paired_unseen");
    render(() => AddPhone({ onDone: nothing }));
    const firstTimer = timers.get(1);
    timers.delete(1);
    expect(firstTimer).toBeDefined();
    firstTimer?.();
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    expect(calls).toHaveLength(1);
    expect(calls[0]?.path).toBe("/api/shared/phones/phones/pair");
    expect(calls[0]?.init?.signal).toBeInstanceOf(AbortSignal);
    expect(calls[0]?.init?.signal?.aborted).toBe(false);
    // After paired_unseen, AddPhone moves to the connect step and stops QR polling.
    const paired = render(() => AddPhone({ onDone: nothing }));
    expect(JSON.stringify(paired)).not.toContain("data:image");
    expect(calls[0]?.init?.signal?.aborted).toBe(true);
    expect(timers.size).toBe(0);
    expect(cleared).toContain(2);
    expect(calls).toHaveLength(1);
  } finally {
    cleanupHooks();
    vi.unstubAllGlobals();
  }
});

test("an address that brings no phone is said, and a new code waits for the port to be mended", async () => {
  type Node = { props: Record<string, unknown> };
  const nodes = (tree: unknown): Node[] => {
    if (Array.isArray(tree)) return tree.flatMap(nodes);
    if (!tree || typeof tree !== "object" || !("props" in tree)) return [];
    const node = tree as Node;
    return [node, ...nodes(node.props.children)];
  };
  const page = () => nodes(render(() => AddPhone({ onDone: nothing })));
  const type = (label: string, value: string) =>
    (page().find((n) => n.props.label === label)!.props.onChange as (e: unknown) => void)({ target: { value } });
  const press = () => (page().find((n) => n.props.onSubmit)!.props.onSubmit as (e: unknown) => void)({ preventDefault: nothing });
  const said = () => page().find((n) => n.props.error)?.props.children;
  const settle = async () => { for (let i = 0; i < 8; i++) await Promise.resolve(); };
  const t = copy.en;
  vi.stubGlobal("document", { hidden: false });
  vi.stubGlobal("window", { setTimeout: () => 1, clearTimeout: nothing });
  hooks.on = true;
  try {
    nextApi.error = new ApiError(409, "not_seen");
    type(t.codeLabel, "123456");
    await settle();
    expect(calls).toHaveLength(1);
    nextApi.error = new ApiError(409, "code");
    type(t.pairAddress, "192.0.2.7:37215");
    press();
    await settle();
    expect(said()).toBe(t.code);
    type(t.codeLabel, "654321");
    await settle();
    expect(calls).toHaveLength(2);

    // Paired and still not seen is said at once: what to do now, not only a new label.
    nextApi.error = new ApiError(409, "paired_unseen");
    press();
    await settle();
    expect(said()).toBe(t.paired_unseen);
    expect(page().find((n) => n.props.label === t.connectAddress)!.props.value).toBe("");
    nextApi.error = new ApiError(409, "paired_unseen");
    type(t.connectAddress, "192.0.2.7:5555");
    press();
    await settle();
    expect(calls).toHaveLength(4);
    expect(said()).toBe(t.paired_unseen);
  } finally {
    cleanupHooks();
    vi.unstubAllGlobals();
  }
});

test("useShelf stops polling while off and reads again when turned back on", () => {
  hooks.on = true;
  try {
    render(() => useShelf(false, 0, nothing));
    expect(calls.map((c) => c.path)).toEqual([
      "/api/shared/phones/phones",
      "/api/shared/phones/phones/reported",
    ]);
    const signals = calls.map((c) => c.init?.signal);
    render(() => useShelf(true, 0, nothing));
    expect(calls).toHaveLength(2);
    for (const signal of signals) expect(signal?.aborted).toBe(true);
    render(() => useShelf(false, 1, nothing));
    expect(calls).toHaveLength(4);
  } finally {
    cleanupHooks();
  }
});

test("a list that could not be read says why, until it is read", async () => {
  hooks.on = true;
  try {
    nextApi.error = new ApiError(503, "unavailable");
    const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
    expect(render(() => useShelf(false, 0, nothing))).toMatchObject({ read: false, unread: undefined });
    await settle();
    expect(render(() => useShelf(false, 0, nothing))).toMatchObject({ read: false, unread: "unavailable" });
  } finally {
    cleanupHooks();
  }
});

/** The props of the first `type` in what a component returned. */
function part<P>(node: ReactNode, type: ComponentType<P>): P | undefined {
  for (const child of Children.toArray(node)) {
    if (!isValidElement<{ children?: ReactNode }>(child)) continue;
    const found = child.type === type ? (child.props as P) : part(child.props.children, type);
    if (found) return found;
  }
}

test("an edited draft outlives the screen of the phone it was edited on", async () => {
  hooks.on = true;
  vi.stubGlobal("document", { hidden: false, addEventListener: nothing, removeEventListener: nothing });
  vi.stubGlobal("window", { addEventListener: nothing, removeEventListener: nothing, setTimeout, clearTimeout });
  try {
    const page = () => render(() => Phones({ draft: "From the task" }));
    const opened = async (): Promise<ComponentProps<typeof PhoneScreen>> => {
      part(page(), Shelf)!.onOpen(connected);
      await new Promise((resolve) => setTimeout(resolve, 0));
      return part(page(), PhoneScreen)!;
    };
    const screen = await opened();
    expect(screen.draft?.text).toBe("From the task");
    screen.draft?.edit("Mended by hand");
    screen.onEnd("changed");
    expect((await opened()).draft?.text).toBe("Mended by hand");
  } finally {
    cleanupHooks();
    vi.unstubAllGlobals();
  }
});
