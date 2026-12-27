// F45: the limits of a subscription say what the real /rates request of `useUsage` is doing. There is no DOM here,
// so the three hooks of React that `useUsage` takes are replaced by a few lines that run its effects for real.
import type { Connection, Directory } from "@contract";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { useUsage, withNoTelemetry } from "../ui/web/usage";

type Slot = { value?: unknown; deps?: unknown[]; cleanup?: () => void };
type Asked = { url: string; profile: string; signal: AbortSignal; answer: (value: unknown) => void; fail: (code?: string) => void };

const hooks = vi.hoisted(() => ({ slots: [] as Slot[], at: 0, queued: [] as (() => void)[], dirty: false }));
const asked = vi.hoisted(() => [] as Asked[]);

vi.mock("react", async (original) => {
  const same = (a?: unknown[], b?: unknown[]) => !!a && !!b && a.every((x, i) => Object.is(x, b[i]));
  return {
    ...(await original<object>()),
    useState(initial: unknown) {
      const slot = (hooks.slots[hooks.at++] ??= { value: initial });
      const set = (next: unknown) => {
        slot.value = typeof next === "function" ? next(slot.value) : next;
        hooks.dirty = true;
      };
      return [slot.value, set];
    },
    useMemo(make: () => unknown, deps: unknown[]) {
      const i = hooks.at++;
      if (!same(hooks.slots[i]?.deps, deps)) hooks.slots[i] = { value: make(), deps };
      return hooks.slots[i]!.value;
    },
    useEffect(effect: () => (() => void) | void, deps: unknown[]) {
      const i = hooks.at++;
      if (same(hooks.slots[i]?.deps, deps)) return;
      hooks.queued.push(() => {
        hooks.slots[i]?.cleanup?.();
        hooks.slots[i] = { deps, cleanup: effect() || undefined };
      });
    },
  };
});
vi.mock("#locale", () => ({ useLocale: () => ({ language: "en" }) }));
vi.mock("#api", () => ({
  apiCode: (error: { code?: string }) => error.code,
  // The request's term on the fake clock: `AbortSignal.timeout` does not run on it.
  bounded: (signal: AbortSignal, ms: number) => {
    const term = new AbortController();
    setTimeout(() => term.abort(), ms);
    return AbortSignal.any([signal, term.signal]);
  },
  api: (url: string, init: { headers: Record<string, string>; signal: AbortSignal }) =>
    new Promise((answer, reject) => {
      const profile = init.headers["X-Hornhoof-Profile"]!;
      init.signal.addEventListener("abort", () => reject({}));
      asked.push({ url, profile, signal: init.signal, answer, fail: (code) => reject({ code }) });
    }),
}));

const START = 1_800_000_000;
const account = (id: string, profileId = "p-" + id): Connection => ({
  id,
  name: id,
  provider: "Antigravity",
  ownerId: "0",
  machineId: "mac",
  enabled: true,
  profileId,
});
const team = (...subscriptions: Connection[]): Directory => ({
  members: [],
  machines: [{ id: "mac", name: "Mac", platform: "macos", online: true }],
  subscriptions,
});
const rates = (ahead: number, percent = 40, minutes = 300) => ({
  windows: [{ minutes, percent, reset: Math.floor(Date.now() / 1000) + ahead }],
});

/** Renders until nothing is left to do, as React would, and gives what the roster gets. */
async function show(directory: Directory, enabled = true, all = true) {
  let shown: Directory;
  do {
    hooks.dirty = false;
    hooks.at = 0;
    shown = useUsage(directory, enabled, () => "/api/shared/providers", all);
    for (const run of hooks.queued.splice(0)) run();
    await vi.advanceTimersByTimeAsync(0);
  } while (hooks.dirty);
  return shown.subscriptions.map((s) => ({ state: s.limitsState, percent: s.limits?.window }));
}

beforeEach(() => {
  vi.useFakeTimers({ now: START * 1000 });
  vi.stubGlobal("document", Object.assign(new EventTarget(), { visibilityState: "visible" }));
  hooks.slots = [];
  hooks.queued = [];
  asked.length = 0;
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const loading = { state: "loading", percent: undefined };
const nothing = { state: undefined, percent: undefined };

test("with nobody at the figures only a subscription with a threshold is read", async () => {
  await show(team(account("a"), { ...account("b"), cap: 80 }, { ...account("c"), cap: 100 }), true, false);
  expect(asked).toHaveLength(1);
  expect(asked[0]!.url).toBe("/api/shared/providers/rates?behind");
});

test("the reserve of a subscription with a threshold is read with it", async () => {
  await show(team({ ...account("a"), cap: 80, reserveId: "b" }, account("b"), account("c")), true, false);
  expect(asked.map((a) => a.profile)).toEqual(["p-a", "p-b"]);
});

test("a busy profile scan keeps the loader and resumes its read before the normal refresh", async () => {
  const one = team(account("a"));
  await show(one);
  asked[0]!.fail("busy");
  expect(await show(one)).toEqual([loading]);
  await vi.advanceTimersByTimeAsync(250);
  expect(asked).toHaveLength(2);
  asked[1]!.answer(rates(600));
  expect(await show(one)).toEqual([{ state: undefined, percent: 40 }]);
});

test("a slow profile never holds up another profile's first read or refresh", async () => {
  const two = team(account("a"), account("b"));
  expect(await show(two)).toEqual([loading, loading]);
  expect(asked.map((q) => q.profile)).toEqual(["p-a", "p-b"]);
  asked[1]!.answer(rates(600));
  expect(await show(two)).toEqual([loading, { state: undefined, percent: 40 }]);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(await show(two)).toEqual([loading, { state: "loading", percent: 40 }]);
  expect(asked.map((q) => q.profile)).toEqual(["p-a", "p-b", "p-b"]);
  expect(asked[0]!.signal.aborted).toBe(false);
  asked[0]!.answer({ windows: [] });
  expect(await show(two)).toEqual([nothing, { state: "loading", percent: 40 }]);
});

test("a disabled subscription or an offline machine has no request and no state", async () => {
  const idle = team({ ...account("a"), enabled: false }, { ...account("b"), machineId: "away" });
  expect(await show(idle)).toEqual([nothing, nothing]);
  expect(asked).toHaveLength(0);
});

test("reading again keeps the last figures; a failure keeps them too and says so", async () => {
  const one = team(account("a"));
  await show(one);
  asked[0]!.answer(rates(600));
  await show(one);
  await show(one, false);
  await vi.advanceTimersByTimeAsync(59_000);
  expect(await show(one)).toEqual([{ state: undefined, percent: 40 }]);
  expect(asked).toHaveLength(1);
  await show(one, false);
  await vi.advanceTimersByTimeAsync(1_000);
  expect(await show(one)).toEqual([{ state: "loading", percent: 40 }]);
  asked[1]!.fail();
  expect(await show(one)).toEqual([{ state: "error", percent: 40 }]);
  // A window that has ended is not shown, after a failure either. Nothing is asked while the page is hidden.
  Object.assign(document, { visibilityState: "hidden" });
  await vi.advanceTimersByTimeAsync(540_000);
  Object.assign(document, { visibilityState: "visible" });
  document.dispatchEvent(new Event("visibilitychange"));
  expect(await show(one)).toEqual([loading]);
  asked[2]!.fail();
  expect(await show(one)).toEqual([{ state: "error", percent: undefined }]);
  expect(asked).toHaveLength(3);
});

test("an unavailable answer keeps live figures and retries in one minute, not in a loop", async () => {
  const one = team(account("a"));
  await show(one);
  asked[0]!.answer(rates(110, 7));
  await show(one);
  await vi.advanceTimersByTimeAsync(60_000);
  asked[1]!.answer({ available: false, windows: [] });
  expect(await show(one)).toEqual([{ state: "error", percent: 7 }]);
  expect(asked).toHaveLength(2);
  await vi.advanceTimersByTimeAsync(50_000);
  expect(await show(one)).toEqual([loading]);
  asked[2]!.answer({ available: false, windows: [] });
  expect(await show(one)).toEqual([nothing]);
  await vi.advanceTimersByTimeAsync(59_999);
  expect(asked).toHaveLength(3);
  await vi.advanceTimersByTimeAsync(1);
  asked[3]!.answer(rates(1200, 13));
  expect(await show(one)).toEqual([{ state: undefined, percent: 13 }]);
});

test("a hidden or closed panel does not refresh and returning only asks for stale data", async () => {
  const one = team(account("a"));
  const visible = (visibilityState: string) => {
    Object.assign(document, { visibilityState });
    document.dispatchEvent(new Event("visibilitychange"));
  };
  visible("hidden");
  await show(one);
  expect(asked).toHaveLength(0);
  visible("visible");
  asked[0]!.answer(rates(30 * 86400, 7, 43200));
  await show(one);
  visible("hidden");
  await vi.advanceTimersByTimeAsync(20_000);
  visible("visible");
  expect(asked).toHaveLength(1);
  visible("hidden");
  await vi.advanceTimersByTimeAsync(65_000);
  expect(asked).toHaveLength(1);
  visible("visible");
  visible("visible");
  expect(asked).toHaveLength(2);
  await show(one, false);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(asked).toHaveLength(2);
});

test("a stopped read is not a failure and an old profile's figures are not the new one's", async () => {
  await show(team(account("a")));
  await show(team(account("a")), false);
  expect(asked[0]!.signal.aborted).toBe(true);
  asked[0]!.fail();
  expect(await show(team(account("a")))).toEqual([loading]);
  asked[1]!.answer(rates(600));
  await show(team(account("a")));
  const moved = team(account("a", "p-other"));
  expect(await show(moved)).toEqual([loading]);
  asked[2]!.answer(rates(600, 5));
  expect(await show(moved)).toEqual([{ state: undefined, percent: 5 }]);
});

test("F45: a machine that answers nothing or has no figures shows no data, not a loader for ever", async () => {
  const two = team(account("a"), account("b"));
  await show(two);
  asked[1]!.answer({ available: false, status: "unavailable", windows: [] });
  expect(await show(two)).toEqual([loading, nothing]);
  await vi.advanceTimersByTimeAsync(90_000);
  // "a" was never answered; "b" is being read again.
  expect(await show(two)).toEqual([nothing, nothing]);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(await show(two)).toEqual([nothing, nothing]);
});

test("the state of a request is telemetry: it never reaches the saved crew", () => {
  const dirty = team({ ...account("a"), limits: { window: 1 }, limitsState: "error" });
  expect(withNoTelemetry(dirty).subscriptions[0]).toEqual(account("a"));
});

test("a reset supersedes a fresh reading without restarting other subscriptions", async () => {
  const two = team(account("a"), account("b"));
  await show(two);
  asked[0]!.answer(rates(900));
  await show(two);
  asked[1]!.answer(rates(20));
  await show(two);
  await show(two, false);
  await vi.advanceTimersByTimeAsync(20_000);
  expect(await show(two)).toEqual([{ state: undefined, percent: 40 }, loading]);
  expect(asked.map((q) => q.profile)).toEqual(["p-a", "p-b", "p-b"]);
});

test("the last figures are shown at once and replaced as soon as the running read ends", async () => {
  const one = team(account("a"));
  await show(one);
  asked[0]!.answer({ available: true, status: "refreshing", ...rates(600, 12) });
  expect(await show(one)).toEqual([{ state: "loading", percent: 12 }]);
  await vi.advanceTimersByTimeAsync(1_500);
  expect(asked).toHaveLength(2);
  asked[1]!.answer({ available: true, ...rates(600, 15) });
  expect(await show(one)).toEqual([{ state: undefined, percent: 15 }]);
  await vi.advanceTimersByTimeAsync(59_999);
  expect(asked).toHaveLength(2);
});

test("figures kept after a failed read say so, and an ended sign-in asks to sign in again", async () => {
  const one = team(account("a"));
  await show(one);
  asked[0]!.answer({ available: true, status: "kept", ...rates(600, 12) });
  expect(await show(one)).toEqual([{ state: "error", percent: 12 }]);
  await vi.advanceTimersByTimeAsync(60_000);
  asked[1]!.answer({ available: false, status: "signed_out", windows: [] });
  expect(await show(one)).toEqual([{ state: "signed-out", percent: undefined }]);
});

test("F45: a token that cannot read usage waits, at the usual pace, and keeps figures it already has", async () => {
  const one = team(account("a"));
  const noUsage = { status: "no_usage", available: false, windows: [] };
  await show(one);
  asked[0]!.answer(noUsage);
  expect(await show(one)).toEqual([{ state: "waiting", percent: undefined }]);
  await vi.advanceTimersByTimeAsync(59_999);
  expect(asked).toHaveLength(1);
  await vi.advanceTimersByTimeAsync(1);
  asked[1]!.answer(rates(600));
  expect(await show(one)).toEqual([{ state: undefined, percent: 40 }]);
  await vi.advanceTimersByTimeAsync(60_000);
  asked[2]!.answer(noUsage);
  expect(await show(one)).toEqual([{ state: undefined, percent: 40 }]);
});

test("F45: windows without a reset time are shown for every group and a failed read says they are old", async () => {
  const one = team({ ...account("a"), provider: "Antigravity" });
  const windows = (percent: number) => [{ minutes: 300, percent }];
  await show(one);
  asked[0]!.answer({
    windows: windows(10),
    groups: [{ name: "Claude and GPT", windows: windows(10) }, { name: "Gemini", windows: windows(60) }],
  });
  expect(await show(one)).toEqual([{ state: undefined, percent: 10 }]);
  hooks.at = 0;
  const groups = useUsage(one, true, () => "/api/shared/providers").subscriptions[0]!.limits?.groups;
  expect(groups?.map((g) => [g.name, g.window, g.windowReset])).toEqual([
    ["Claude and GPT", 10, undefined],
    ["Gemini", 60, undefined],
  ]);
  await vi.advanceTimersByTimeAsync(60_000);
  asked[1]!.answer({ available: false, windows: [] });
  expect(await show(one)).toEqual([{ state: "error", percent: 10 }]);
});

test("F45: a window of an unknown length is not drawn but counts for the threshold, after a failed read too", async () => {
  const one = team(account("a"));
  await show(one);
  asked[0]!.answer({ windows: [{ minutes: 60, percent: 90, reset: START + 6000 }] });
  await show(one);
  const limits = () => {
    hooks.at = 0;
    return useUsage(one, true, () => "/api/shared/providers").subscriptions[0]!.limits;
  };
  expect(limits()).toEqual({ used: 90 });
  await vi.advanceTimersByTimeAsync(60_000);
  asked[1]!.answer({ available: false, windows: [] });
  await show(one);
  expect(limits()).toEqual({ used: 90 });
});
