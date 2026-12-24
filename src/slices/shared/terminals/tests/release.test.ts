// F66: «Обновить» and a quick return never collide with this window's own unfinished detach or attach.
import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { createLiveChannel, type LiveRequest } from "../ui/web/live";
import type { Assignment, TerminalFrame } from "../ui/web/session";

const assignment: Assignment = { memberId: "a", subscriptionId: "s", ownerId: "h", provider: "codex", machineId: "x", profileId: "p" };
const size = { cols: 80, rows: 24 };
const tick = (ms: number) => vi.advanceTimersByTimeAsync(ms);
/** `value` runs after `ms`; what it throws is the answer's rejection. */
const later = <T>(ms: number, value: () => T) => new Promise((resolve) => setTimeout(resolve, ms)).then(value);

/** One console per machine that one connection holds at a time, with slow `attach` and `detach`. */
function console_(delays: { attach?: number; detach?: number }) {
  const held = new Map<string, string>();
  const log: string[] = [];
  let made = 0;
  const screen = { profileId: "p", agentId: "a", kind: "plan", state: "live", cols: 80, rows: 24, busy: false, write: true };
  const request: LiveRequest = (who, body, signal) => {
    const where = who.machineId;
    if (body.action === "detach") {
      log.push(`detach ${where} ${String(body.connection)}`);
      return later(delays.detach ?? 0, () => {
        if (held.get(where) === body.connection) held.delete(where);
        return screen;
      });
    }
    if (body.action !== "attach") return Promise.resolve({ ...screen, connection: body.connection, cursor: body.cursor });
    log.push(`attach ${where}${body.takeover ? " takeover" : ""}`);
    // The server does the work whether or not the client still waits for the answer.
    const answer = later(delays.attach ?? 0, () => {
      if (held.has(where) && !body.takeover) throw new ApiError(409, "busy");
      held.set(where, `c${++made}`);
      return { ...screen, connection: held.get(where), cursor: 0 };
    });
    return new Promise((resolve, reject) => {
      signal?.addEventListener("abort", () => reject(new ApiError(0, "aborted")));
      answer.then(resolve, reject);
    });
  };
  return { request, log, held };
}

function watch(channel: ReturnType<ReturnType<typeof createLiveChannel>>) {
  const frames: TerminalFrame[] = [];
  const view = channel.attach(size, (frame) => frames.push(frame));
  const states = () => frames.flatMap((f) => (f.type === "mirror" ? [f.state] : []));
  return { view, frames, states };
}

afterEach(() => vi.useRealTimers());

test("F66: a new attach waits for this window's own unfinished detach, without takeover", async () => {
  vi.useFakeTimers();
  const server = console_({ detach: 300 });
  const channel = createLiveChannel(server.request)(assignment);
  const first = watch(channel);
  await tick(20);
  first.view.dispose();
  const second = watch(channel);
  await tick(600);
  expect(second.states()).toEqual(["live"]);
  expect(server.log).toEqual(["attach x", "detach x c1", "attach x"]);
  second.view.dispose();
});

test("F66: a view closed while its attach is in flight releases that connection before the next attach", async () => {
  vi.useFakeTimers();
  const server = console_({ attach: 300, detach: 100 });
  const channel = createLiveChannel(server.request)(assignment);
  const first = watch(channel);
  await tick(50);
  first.view.dispose();
  const second = watch(channel);
  await tick(1000);
  // The closed view draws nothing, and its late answer releases only its own connection.
  expect(first.frames).toEqual([]);
  expect(second.states()).toEqual(["live"]);
  expect(server.log).toEqual(["attach x", "detach x c1", "attach x"]);
  expect(server.held.get("x")).toBe("c2");
  second.view.dispose();
});

test("F66: a release that hangs holds the next attach only briefly", async () => {
  vi.useFakeTimers();
  const server = console_({ detach: 60_000 });
  const channel = createLiveChannel(server.request)(assignment);
  const first = watch(channel);
  await tick(20);
  first.view.dispose();
  const second = watch(channel);
  await tick(1000);
  expect(server.log.filter((l) => l === "attach x")).toHaveLength(1);
  await tick(1000);
  expect(server.log.filter((l) => l === "attach x")).toHaveLength(2);
  // The server still counts the console as held: it says so instead of staying on «opening».
  expect(second.states()).toEqual(["busy-elsewhere"]);
  second.view.dispose();
});

test("F66: another machine does not wait, and another window's console is still busy elsewhere", async () => {
  vi.useFakeTimers();
  const server = console_({ detach: 300 });
  const bind = createLiveChannel(server.request);
  const first = watch(bind(assignment));
  await tick(20);
  first.view.dispose();
  server.held.set("y", "theirs");
  const elsewhere = watch(bind({ ...assignment, machineId: "y" }));
  await tick(20);
  expect(elsewhere.states()).toEqual(["busy-elsewhere"]);
  expect(server.log.filter((l) => l.includes("takeover"))).toEqual([]);
  expect(server.held.get("y")).toBe("theirs");
  elsewhere.view.dispose();
});
