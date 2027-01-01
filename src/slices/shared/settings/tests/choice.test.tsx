import { isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Field, Notice, Switch } from "#controls";
import { copy } from "../ui/web/labels";
import View from "../ui/web/view";
import { UpdateLines, UpdateOffer, UpdateSettings, UpdateWindow, type Update } from "../ui/web/update";

// The hooks of the update screens live in these cells, so the test can call them without a DOM. Off, React's own.
const hooks = vi.hoisted(() => ({ on: false, at: 0, cells: [] as { value: unknown }[] }));
const cell = (initial: unknown) => (hooks.cells[hooks.at++] ??= { value: initial });
vi.mock("react", async (original) => {
  const actual = await original<typeof import("react")>();
  return {
    ...actual,
    useState: (initial: unknown) => {
      if (!hooks.on) return actual.useState(initial);
      const own = cell(typeof initial === "function" ? initial() : initial);
      return [own.value, (next: unknown) => (own.value = typeof next === "function" ? next(own.value) : next)];
    },
    useRef: (initial: unknown) => (hooks.on ? cell({ current: initial }).value : actual.useRef(initial)),
    useCallback: (run: () => void, deps: unknown[]) => (hooks.on ? run : actual.useCallback(run, deps)),
    useEffect: (run: () => void, deps: unknown[]) => {
      if (!hooks.on) return actual.useEffect(run, deps);
      const own = cell(false);
      if (!own.value) {
        own.value = true;
        run();
      }
    },
  };
});
vi.mock("#locale", async (original) => {
  const actual = await original<typeof import("#locale")>();
  return { ...actual, useCopy: (words: typeof copy) => (hooks.on ? words.en : actual.useCopy(words)) };
});
const api = vi.hoisted(() => vi.fn<(path: string, init?: RequestInit) => Promise<unknown>>());
vi.mock("#api", async (original) => ({ ...(await original<object>()), api }));

const base: Update = {
  current: "0.3.3", available: "2.0.0", fullInstall: false, auto: false, installing: false, waiting: false, error: null,
};
let server: Update;
const answer = async (_path: string, init?: RequestInit) => (init?.method === "POST" ? undefined : { ...server });
const settle = () => vi.advanceTimersByTimeAsync(0);

function call<T>(component: () => T): T {
  hooks.on = true;
  hooks.at = 0;
  try {
    return component();
  } finally {
    hooks.on = false;
  }
}
type Node = ReactElement<{ children?: ReactNode; install: () => void }>;
function find(node: ReactNode, type: unknown): Node | undefined {
  if (Array.isArray(node)) return node.map((child) => find(child, type)).find(Boolean);
  if (!isValidElement<{ children?: ReactNode; install: () => void }>(node)) return undefined;
  return node.type === type ? node : find(node.props.children, type);
}
type Lines = Parameters<typeof UpdateLines>[0];
const lines = () => call(UpdateSettings) as ReactElement<Lines>;
const settingsText = () => renderToStaticMarkup(<UpdateLines {...lines().props} />);
const windowBody = () => (call(UpdateWindow) as ReactElement<{ children: ReactElement }>).props.children;

beforeEach(() => {
  vi.useFakeTimers();
  server = base;
  hooks.cells = [];
  api.mockReset().mockImplementation(answer);
});
afterEach(() => { vi.useRealTimers(); });

test("a refused or lost choice of automatic updates is said, and the next one that succeeds takes it back", async () => {
  lines();
  await settle();
  api.mockRejectedValueOnce(new Error("503"));
  lines().props.choose({ auto: true });
  await settle();
  expect(settingsText()).toContain(copy.en.failed);
  lines().props.choose({ auto: true });
  await settle();
  expect(settingsText()).not.toContain(copy.en.failed);
});

test("a refused or lost install is said in the settings and in the window alike", async () => {
  for (const screen of ["settings", "window"] as const) {
    hooks.cells = [];
    const install = () =>
      screen === "settings"
        ? lines().props.choose({ install: true })
        : find(windowBody(), UpdateOffer)!.props.install();
    const text = () => (screen === "settings" ? settingsText() : renderToStaticMarkup(windowBody()));
    call(screen === "settings" ? UpdateSettings : UpdateWindow);
    await settle();
    api.mockRejectedValueOnce(new Error("offline"));
    install();
    await settle();
    expect(text(), screen).toContain(copy.en.updateError);
    expect(text(), screen).not.toContain(copy.en.failed);
    install();
    await settle();
    expect(text(), screen).not.toContain(copy.en.updateError);
  }
});

test("a poll asked before a choice and answered after it does not bring the old state back", async () => {
  lines();
  await settle();
  let late!: (value: Update) => void;
  api.mockImplementationOnce(() => new Promise<Update>((resolve) => { late = resolve; }));
  await vi.advanceTimersByTimeAsync(30_000);
  server = { ...base, auto: true };
  lines().props.choose({ auto: true });
  await settle();
  late(base);
  await settle();
  expect(lines().props.update.auto).toBe(true);
});

test("a poll that gets no answer says nothing and keeps what was known", async () => {
  lines();
  await settle();
  api.mockRejectedValue(new Error("restart"));
  await vi.advanceTimersByTimeAsync(30_000);
  expect(settingsText()).toContain("Version 0.3.3 · available 2.0.0");
  expect(settingsText()).not.toContain('role="alert"');
});

test("a member's page of the version asks only the version, never the updates they may not read", async () => {
  for (const participant of [true, false]) {
    hooks.cells = [];
    api.mockClear();
    const page = call(() => View({ hosted: true, about: true, participant })) as ReactElement<object, (props: object) => ReactElement>;
    hooks.cells = [];
    call(() => page.type(page.props));
    await vi.advanceTimersByTimeAsync(30_000);
    const asked = api.mock.calls.some(([path]) => path.endsWith("/update"));
    expect(asked, String(participant)).toBe(!participant);
  }
});

test("a kept choice of character does not take back that the name was not saved", async () => {
  const kept = { character: false };
  const value = { name: "Keel", motion: true };
  const view = () => call(() => View({
    hosted: true, value, onSave: async () => false, onCharacterDecisions: async () => kept.character,
  }));
  const press = async () => {
    const all = (node: ReactNode): ReactElement<{ onClick: () => void }>[] =>
      Array.isArray(node) ? node.flatMap(all)
        : !isValidElement<{ children?: ReactNode; onClick: () => void }>(node) ? []
        : node.type === Switch ? [node] : all(node.props.children);
    all(view())[1]!.props.onClick();
    await settle();
  };
  await press();
  expect(find(view(), Notice)).toBeDefined();
  kept.character = true;
  await press();
  expect(find(view(), Notice)).toBeUndefined();
  const field = find(view(), Field) as unknown as ReactElement<{ onChange: (event: object) => void }>;
  field.props.onChange({ currentTarget: { value: "Mayak" } });
  await vi.advanceTimersByTimeAsync(400);
  expect(find(view(), Notice)).toBeDefined();
  await press();
  expect(find(view(), Notice)).toBeDefined();
});
