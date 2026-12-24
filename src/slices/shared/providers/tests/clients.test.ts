import type { ClientVersion } from "@contract";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { CLIENT_POLL, followClients, type ClientView } from "../ui/web/clients";

const row = (more: Partial<ClientVersion> = {}): ClientVersion => ({
  client: "claude",
  inUse: "2.1.355",
  available: "2.1.360",
  state: "available",
  error: null,
  ...more,
});
const done = { inUse: "2.1.360", state: "current" } as const;
const line = (version: string) => ({ client: "claude", version }) as const;

/** A server that answers what `serve` last said; `refuse` makes the next command fail. */
function follow() {
  let answer: { clients: ClientVersion[]; line: unknown } = { clients: [row()], line: line("2.1.355") };
  const refuse: Error[] = [];
  const versions = vi.fn(async () => answer);
  const update = vi.fn(async () => {
    const error = refuse.shift();
    if (error) throw error;
    return {};
  });
  let view!: ClientView;
  const follower = followClients({ versions, update }, (next) => (view = next));
  return {
    follower,
    versions,
    update,
    refuse,
    serve: (more: Partial<ClientVersion>, running: unknown = null) => (answer = { clients: [row(more)], line: running }),
    view: () => view,
  };
}
const tick = (ms = 0) => vi.advanceTimersByTimeAsync(ms);

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("F94: an update nobody pressed is read once a minute and restarts only when the old line is over", async () => {
  const c = follow();
  await tick();
  expect(c.view()).toEqual({ clients: [row()], line: line("2.1.355"), restarts: 0 });
  c.serve(done, line("2.1.355"));
  await tick(CLIENT_POLL.idle - 1);
  expect(c.versions).toHaveBeenCalledTimes(1);
  await tick(1);
  expect(c.view()).toEqual({ clients: [row(done)], line: line("2.1.355"), restarts: 0 });
  c.serve(done);
  await tick(CLIENT_POLL.idle * 2);
  expect(c.view().restarts).toBe(1);
  expect(c.update).not.toHaveBeenCalled();
});

test.each([
  ["no line", null],
  ["a line already on the new version", line("2.1.360")],
])("F94: with %s after the download the terminal is opened anew", async (_, running) => {
  const c = follow();
  await tick();
  c.serve(done, running);
  c.follower.press("claude");
  expect(c.view().pressed).toEqual({ client: "claude", phase: "downloading" });
  await tick();
  expect([c.view().pressed, c.view().restarts, c.update.mock.calls.length]).toEqual([undefined, 1, 1]);
});

test("F94: one press is one command through the download and the agent's turn", async () => {
  const c = follow();
  await tick();
  c.serve({ state: "downloading" }, line("2.1.355"));
  c.follower.press("claude");
  await tick();
  await tick(CLIENT_POLL.downloading);
  expect(c.view().pressed?.phase).toBe("downloading");
  c.serve(done, line("2.1.355"));
  await tick(CLIENT_POLL.downloading);
  expect([c.view().pressed?.phase, c.view().restarts]).toEqual(["after_turn", 0]);
  await tick(CLIENT_POLL.after_turn * 3);
  expect(c.view().pressed?.phase).toBe("after_turn");
  c.serve(done);
  await tick(CLIENT_POLL.after_turn);
  expect([c.view().pressed, c.view().restarts]).toEqual([undefined, 1]);
  await tick(CLIENT_POLL.idle * 2);
  expect([c.update.mock.calls.length, c.view().restarts]).toEqual([1, 1]);
});

test("F94: a failed download ends the press and restarts nothing", async () => {
  const c = follow();
  await tick();
  c.serve({ state: "failed", error: "client_update_no_space" }, line("2.1.355"));
  c.follower.press("claude");
  await tick();
  expect(c.view()).toMatchObject({ pressed: { phase: "failed" }, restarts: 0 });
  await tick(CLIENT_POLL.idle);
  expect([c.update.mock.calls.length, c.view().restarts]).toEqual([1, 0]);
});

test("F94: a busy download is followed, a lost command is a failure, a missing client is nothing", async () => {
  const c = follow();
  await tick();
  c.serve({ state: "downloading" });
  c.refuse.push(new ApiError(409, "busy", "client_update_busy"));
  c.follower.press("claude");
  await tick();
  expect(c.view().pressed?.phase).toBe("downloading");
  c.serve(done);
  await tick(CLIENT_POLL.downloading);
  expect([c.view().pressed, c.view().restarts, c.update.mock.calls.length]).toEqual([undefined, 1, 1]);
  c.refuse.push(new Error("lost"));
  c.follower.press("claude");
  await tick();
  expect(c.view().pressed?.phase).toBe("failed");
  c.refuse.push(new ApiError(404, "none", "agent_without_client"));
  c.follower.press("claude");
  await tick();
  expect(c.view().pressed).toBeUndefined();
});

test("F94: after stop nothing is asked or shown", async () => {
  const c = follow();
  await tick();
  c.follower.stop();
  c.follower.press("claude");
  await tick(CLIENT_POLL.idle * 2);
  expect([c.versions.mock.calls.length, c.update.mock.calls.length, c.view().pressed]).toEqual([1, 0, undefined]);
});
