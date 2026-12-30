import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chunks, inputChunk } from "../ui/web/input";
import { createLiveChannel, layFile, phaseOf } from "../ui/web/live";
import type { TerminalFrame } from "../ui/web/session";

type Call = { method: string; path: string; body?: Record<string, unknown> };
const size = { cols: 80, rows: 24 };

/** A stand-in for the server: what was asked, and what each path answers next. A read with nothing told waits. */
function server(answers: { read?: unknown[]; open?: unknown[]; keys?: unknown[]; about?: object; mayType?: boolean } = {}) {
  const calls: Call[] = [];
  let views = 0;
  const next = (list: unknown[] | undefined, otherwise: () => unknown) => {
    const answer = list?.length ? list.shift() : otherwise();
    return answer instanceof Error ? Promise.reject(answer) : Promise.resolve(answer);
  };
  const request = vi.fn(async (path: string, init: RequestInit = {}) => {
    const method = init.method ?? "GET";
    calls.push({ method, path, ...(init.body ? { body: JSON.parse(String(init.body)) } : {}) });
    if (path === "a") return { state: "shut", since: 0, model: "opus", effort: "high", mayType: true, ...answers.about };
    if (path === "a/view") return next(answers.open, () => ({ view: "v" + ++views, mayType: answers.mayType ?? true }));
    if (path.includes("?after=")) return next(answers.read, () => new Promise(() => {}));
    if (path.endsWith("/keys")) return next(answers.keys, () => undefined);
    if (path === "a/file") return { path: "/work/files/photo.png" };
    return undefined;
  });
  return { request, calls, of: (end: string) => calls.filter((c) => c.path.endsWith(end)) };
}
const seen = (n: number, data?: string, state = "at_rest", why?: string, said?: string) => ({ n, data, agent: { state, since: 0, why, said } });

function open(of: ReturnType<typeof server>) {
  const frames: TerminalFrame[] = [];
  const view = createLiveChannel(of.request)({ memberId: "a" }).attach(size, (f) => frames.push(f));
  const mirrors = () => frames.flatMap((f) => (f.type === "mirror" ? [f] : []));
  return { view, frames, mirrors };
}
const tick = () => vi.advanceTimersByTimeAsync(0);
afterEach(() => vi.useRealTimers());

test("opening a terminal opens a view of the window's size, asks what the agent is and reads what is new", async () => {
  vi.useFakeTimers();
  const of = server({ read: [seen(5, "\x1b[2Jhello", "at_work"), seen(7, " world")] });
  const { view, frames, mirrors } = open(of);
  await tick();
  expect(of.calls.slice(0, 3)).toEqual([
    { method: "POST", path: "a/view", body: size },
    // Only after the opening: it may have moved the agent to another model.
    { method: "GET", path: "a" },
    { method: "GET", path: "a/view/v1?after=0&wait=25000" },
  ]);
  expect(of.calls.slice(3).map((c) => c.path)).toEqual(["a/view/v1?after=5&wait=25000", "a/view/v1?after=7&wait=25000"]);
  expect(mirrors().map((f) => f.state)).toEqual(["starting", "live"]);
  expect(mirrors()[0]!.screen).toMatchObject({ write: true, model: "opus", effort: "high" });
  expect(frames.flatMap((f) => (f.type === "data" ? [f.data] : []))).toEqual(["\x1b[2Jhello", " world"]);
  view.dispose();
  await tick();
  expect(of.calls.at(-1)).toEqual({ method: "DELETE", path: "a/view/v1" });
});

test("why somebody has to know is what the screen says, with the client's own words", async () => {
  vi.useFakeTimers();
  expect(phaseOf("at_rest", "sign_in")).toBe("owner-action");
  expect(phaseOf("at_rest", "question")).toBe("owner-action");
  // Not live, and the captain still types at it.
  expect(phaseOf("at_rest", "limit")).toBe("owner-action");
  expect(phaseOf("at_rest", "account")).toBe("owner-action");
  expect(phaseOf("shut")).toBe("starting");
  const of = server({ read: [seen(1, "x", "at_rest", "client", "command not found")] });
  const { view, mirrors } = open(of);
  await tick();
  expect(mirrors().at(-1)).toMatchObject({ state: "stopped", screen: { why: "client", said: "command not found" } });
  view.dispose();
});

test("a view the server dropped is opened again by itself, with a full redraw", async () => {
  vi.useFakeTimers();
  const of = server({ read: [seen(3, "old"), new ApiError(404, "unknown_view"), seen(2, "new")] });
  const { view, frames } = open(of);
  await tick();
  expect(of.of("a/view")).toHaveLength(2);
  expect(frames.map((f) => f.type)).toContain("reset");
  expect(frames.flatMap((f) => (f.type === "data" ? [f.data] : []))).toEqual(["old", "new"]);
  view.dispose();
});

test("a view dropped before anything was read is opened again at once, and only once without waiting", async () => {
  vi.useFakeTimers();
  const gone = () => new ApiError(404, "unknown_view");
  const of = server({ read: [gone(), gone(), seen(2, "new")] });
  const { view, frames } = open(of);
  await tick();
  expect(of.of("a/view")).toHaveLength(2);
  await vi.advanceTimersByTimeAsync(2000);
  expect(of.of("a/view")).toHaveLength(3);
  expect(frames.flatMap((f) => (f.type === "data" ? [f.data] : []))).toEqual(["new"]);
  view.dispose();
});

test("a terminal that was shut is opened by a new view; a refusal then says why", async () => {
  vi.useFakeTimers();
  const of = server({ read: [seen(3, "old"), seen(4, undefined, "shut"), seen(2, "new")] });
  const { view, frames } = open(of);
  await tick();
  expect(of.calls.filter((c) => c.method === "DELETE")).toEqual([{ method: "DELETE", path: "a/view/v1" }]);
  expect(of.of("a/view")).toHaveLength(2);
  expect(frames.flatMap((f) => (f.type === "data" ? [f.data] : []))).toEqual(["old", "new"]);
  view.dispose();

  const paused = server({ read: [seen(3, "old"), seen(4, undefined, "shut")], open: [{ view: "v1", mayType: true }, new ApiError(409, "paused")] });
  const shut = open(paused);
  await vi.advanceTimersByTimeAsync(5000);
  expect(shut.mirrors().at(-1)).toMatchObject({ state: "unavailable", screen: { why: "paused" } });
  expect(paused.of("a/view")).toHaveLength(2);
});

test("a dropped link is tried again with growing pauses on the same view; a refusal is final", async () => {
  vi.useFakeTimers();
  const of = server({ read: [new TypeError("off"), new TypeError("off"), seen(1, "back")] });
  const { view, frames } = open(of);
  await tick();
  expect(frames.at(-1)).toEqual({ type: "reconnecting", attempt: 1 });
  await vi.advanceTimersByTimeAsync(500);
  expect(frames.at(-1)).toEqual({ type: "reconnecting", attempt: 2 });
  await vi.advanceTimersByTimeAsync(1000);
  expect(frames.at(-2)).toMatchObject({ type: "mirror", state: "live" });
  expect(of.of("a/view")).toHaveLength(1);
  view.dispose();

  const denied = server({ open: [new ApiError(403, "forbidden")] });
  const refused = open(denied);
  await vi.advanceTimersByTimeAsync(5000);
  expect(refused.frames).toEqual([{ type: "refused" }]);
  expect(denied.of("a/view")).toHaveLength(1);
});

test("a terminal the server does not open says why and asks once", async () => {
  vi.useFakeTimers();
  const of = server({ open: [new ApiError(409, "no_subscription")] });
  const { mirrors } = open(of);
  await vi.advanceTimersByTimeAsync(5000);
  expect(mirrors()).toEqual([{ type: "mirror", state: "unavailable", screen: { write: false, why: "no_subscription" } }]);
  expect(of.of("a/view")).toHaveLength(1);
});

test("keys go in order, each once, long typing in parts; a new size goes to the same view", async () => {
  vi.useFakeTimers();
  const of = server({ read: [seen(1, "x")] });
  const { view } = open(of);
  await tick();
  const long = "я".repeat(inputChunk);
  view.send({ type: "input", data: "\r" });
  view.send({ type: "input", data: long });
  view.send({ type: "resize", cols: 100, rows: 30 });
  view.send({ type: "resize", cols: 100, rows: 30 });
  await tick();
  const keys = of.of("/keys").map((c) => c.body!.keys as string);
  expect(keys.join("")).toBe("\r" + long);
  for (const part of keys) expect(new TextEncoder().encode(part).length).toBeLessThanOrEqual(inputChunk);
  expect(chunks(long)).toHaveLength(2);
  expect(of.of("/size")).toEqual([{ method: "POST", path: "a/view/v1/size", body: { cols: 100, rows: 30 } }]);
  view.dispose();
});

test("a viewer who may not type sends nothing; keys that did not arrive are said and never sent again", async () => {
  vi.useFakeTimers();
  const viewer = server({ mayType: false });
  const only = open(viewer);
  await tick();
  only.view.send({ type: "input", data: "x" });
  await tick();
  expect(viewer.of("/keys")).toEqual([]);
  only.view.dispose();

  const of = server({ keys: [new ApiError(409, "not_now"), new ApiError(429, "limit"), new ApiError(423, "paused"), undefined, new ApiError(403, "forbidden")] });
  const { view, frames } = open(of);
  await tick();
  for (const data of ["a", "b", "c", "d", "e"]) {
    view.send({ type: "input", data });
    await tick();
  }
  expect(of.of("/keys").map((c) => c.body!.keys)).toEqual(["a", "b", "c", "d", "e"]);
  expect(frames.flatMap((f) => (f.type === "input" ? [f.state] : []))).toEqual(["lost", "limit", "delivered", "denied"]);
  view.dispose();
});

test("a dropped file is laid beside the agent's work and its path comes back", async () => {
  const of = server();
  expect(await layFile("a", "[[hh-file:1:2:image/png:photo.png]]", of.request)).toBe("/work/files/photo.png");
  expect(of.calls).toEqual([{ method: "POST", path: "a/file", body: { file: "[[hh-file:1:2:image/png:photo.png]]" } }]);
});
