import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chunks, inputChunk } from "../ui/web/input";
import { createLiveChannel, type LiveRequest } from "../ui/web/live";
import type { Assignment, TerminalFrame } from "../ui/web/session";

const assignment: Assignment = {
  memberId: "a",
  subscriptionId: "s",
  ownerId: "h",
  provider: "codex",
  machineId: "x",
  profileId: "confirmed",
};
const mirror = (extra: Record<string, unknown> = {}) => ({
  state: "live",
  profileId: "confirmed",
  agentId: "a",
  kind: "plan",
  cols: 120,
  rows: 36,
  historyLines: 0,
  busy: false,
  write: true,
  connection: "c1",
  cursor: 0,
  ...extra,
});
const options = { pollMs: 10, idlePollMs: 20, maxPollMs: 40, requestTimeoutMs: 1000, backoffMs: 100, maxBackoffMs: 400, waitMs: 500 };
const tick = (ms: number) => vi.advanceTimersByTimeAsync(ms);

function open(request: LiveRequest) {
  const frames: TerminalFrame[] = [];
  const attachment = createLiveChannel(request, options)(assignment, "act").attach({ cols: 80, rows: 24 }, (f) => frames.push(f));
  return { frames, attachment };
}
/** A server that answers attach and read, and lets a test decide what `input` does. */
function server(input: (body: Record<string, unknown>) => unknown, first: Record<string, unknown> = {}) {
  const bodies: Record<string, unknown>[] = [];
  let attaches = 0;
  const request: LiveRequest = async (_, body) => {
    bodies.push(body);
    if (body.action === "attach") {
      attaches += 1;
      return mirror({ connection: `c${attaches}`, ...first });
    }
    if (body.action === "input") return input(body);
    if (body.action === "detach") return mirror({ state: "stopped" });
    return mirror({ connection: body.connection, ...first });
  };
  return { request, inputs: () => bodies.filter((b) => b.action === "input"), bodies };
}
const accepted = (b: Record<string, unknown>) => ({ accepted: String(b.data).length, seq: b.seq });

afterEach(() => vi.useRealTimers());

test("F66: Enter, arrows and Ctrl-C go to the console as the exact bytes, numbered from 1 on the connection", async () => {
  vi.useFakeTimers();
  const s = server(accepted);
  const { attachment } = open(s.request);
  await tick(5);
  for (const data of ["ls\r", "\x1b[A", "\x03", "\x1b[B\x1b[D", "Привет"]) attachment.send({ type: "input", data });
  await tick(50);
  // The first goes at once; what was typed while it was in flight goes together next, in order.
  expect(s.inputs().map((b) => [b.connection, b.seq, b.data])).toEqual([
    ["c1", 1, "ls\r"],
    ["c1", 2, "\x1b[A\x03\x1b[B\x1b[DПривет"],
  ]);
  for (const b of s.inputs()) expect(Object.keys(b).sort()).toEqual(["action", "agentId", "connection", "data", "expectedProfile", "seq"]);
  attachment.dispose();
});

test("F66: a viewer the server does not allow to type sends nothing", async () => {
  vi.useFakeTimers();
  const s = server(accepted, { write: false });
  const { attachment } = open(s.request);
  await tick(5);
  attachment.send({ type: "input", data: "rm -rf\r" });
  await tick(100);
  expect(s.inputs()).toEqual([]);
  attachment.dispose();
});

test("F66: nothing is typed before the lane is live", async () => {
  vi.useFakeTimers();
  const s = server(accepted, { state: "starting" });
  const { attachment } = open(s.request);
  await tick(5);
  attachment.send({ type: "input", data: "x" });
  await tick(50);
  expect(s.inputs()).toEqual([]);
  attachment.dispose();
});

test("F66: long typing goes in pieces of at most 4096 bytes, never inside a character", () => {
  const all = "я".repeat(5000) + "a".repeat(9000) + "😀".repeat(2000);
  const parts = chunks(all);
  expect(parts.join("")).toBe(all);
  for (const p of parts) expect(new TextEncoder().encode(p).length).toBeLessThanOrEqual(inputChunk);
  expect(parts.length).toBeGreaterThan(5);
  expect(chunks("")).toEqual([]);
  expect(chunks("ls")).toEqual(["ls"]);
});

test("F66: connection_stale reconnects, and what was typed is not sent again; numbering starts over on the new connection", async () => {
  vi.useFakeTimers();
  let stale = true;
  const s = server((b) => {
    if (stale) {
      stale = false;
      throw new ApiError(409, "connection_stale");
    }
    return accepted(b);
  });
  const { attachment, frames } = open(s.request);
  await tick(5);
  attachment.send({ type: "input", data: "first\r" });
  attachment.send({ type: "input", data: "second\r" });
  await tick(1500);
  const sent = s.inputs();
  // Only the one that was refused was ever sent; it was not repeated on the new connection.
  expect(sent.map((b) => b.data)).toEqual(["first\r"]);
  expect(s.bodies.filter((b) => b.action === "attach").length).toBe(2);
  expect(frames.some((f) => f.type === "reconnecting")).toBe(true);
  attachment.send({ type: "input", data: "third\r" });
  await tick(50);
  expect(s.inputs().slice(1).map((b) => [b.connection, b.seq, b.data])).toEqual([["c2", 1, "third\r"]]);
  attachment.dispose();
});

test("F66: input_denied turns typing off for good and says so; the console stays", async () => {
  vi.useFakeTimers();
  const s = server(() => {
    throw new ApiError(403, "input_denied");
  });
  const { attachment, frames } = open(s.request);
  await tick(5);
  attachment.send({ type: "input", data: "a" });
  await tick(50);
  attachment.send({ type: "input", data: "b" });
  await tick(50);
  expect(s.inputs().length).toBe(1);
  expect(frames).toContainEqual({ type: "input", state: "denied" });
  expect(frames.some((f) => f.type === "refused")).toBe(false);
  attachment.dispose();
});

test("F66: paused stops typing and shows the paused state; a duplicate, a bad format or a lost link are not repeated", async () => {
  vi.useFakeTimers();
  const answers = [new ApiError(423, "paused"), new ApiError(409, "duplicate_input"), new ApiError(400, "invalid_input")];
  // The lane the server describes: once it refuses input as paused, its reads say paused too.
  const lane: Record<string, unknown> = {};
  const s = server(() => {
    const answer = answers.shift() ?? new ApiError(0, "link");
    if (answer.status === 423) lane.state = "paused";
    throw answer;
  }, lane);
  const { attachment, frames } = open(s.request);
  await tick(5);
  attachment.send({ type: "input", data: "a" });
  await tick(5);
  expect(frames.some((f) => f.type === "mirror" && f.state === "paused")).toBe(true);
  // While paused nothing more is sent.
  attachment.send({ type: "input", data: "b" });
  await tick(5);
  expect(s.inputs().length).toBe(1);
  attachment.dispose();
  for (const code of ["duplicate_input", "invalid_input"]) {
    const t = server(() => {
      throw new ApiError(code === "duplicate_input" ? 409 : 400, code);
    });
    const o = open(t.request);
    await tick(5);
    o.attachment.send({ type: "input", data: "x" });
    await tick(300);
    expect(t.inputs().length).toBe(1);
    o.attachment.dispose();
  }
});

const notices = (frames: TerminalFrame[]) => frames.flatMap((f) => (f.type === "input" ? [f.state] : []));

test("F66: keys that did not reach the console are said so, not sent again, and the notice ends with the next delivered ones", async () => {
  for (const failure of [new ApiError(502, "input_failed"), new ApiError(0, "link"), new ApiError(409, "connection_stale")]) {
    vi.useFakeTimers();
    let fail = true;
    const s = server((b) => {
      if (fail) {
        fail = false;
        throw failure;
      }
      return accepted(b);
    });
    const { attachment, frames } = open(s.request);
    await tick(5);
    attachment.send({ type: "input", data: "lost\r" });
    await tick(1500);
    expect(notices(frames), failure.message).toEqual(["lost"]);
    attachment.send({ type: "input", data: "next\r" });
    await tick(50);
    attachment.send({ type: "input", data: "more\r" });
    await tick(50);
    expect(notices(frames), failure.message).toEqual(["lost", "delivered"]);
    expect(s.inputs().map((b) => b.data), failure.message).toEqual(["lost\r", "next\r", "more\r"]);
    attachment.dispose();
  }
});

test("F45: a turn refused at the subscription threshold is told as such, not repeated, and typing stays on", async () => {
  vi.useFakeTimers();
  let refuse = true;
  const s = server((b) => {
    if (refuse) throw new ApiError(429, "subscription_cap");
    return accepted(b);
  });
  const { attachment, frames } = open(s.request);
  await tick(5);
  attachment.send({ type: "input", data: "go\r" });
  await tick(1500);
  expect(notices(frames)).toEqual(["limit"]);
  refuse = false;
  attachment.send({ type: "input", data: "x" });
  await tick(50);
  expect(notices(frames)).toEqual(["limit", "delivered"]);
  expect(s.inputs().map((b) => b.data)).toEqual(["go\r", "x"]);
  attachment.dispose();
});

test("F66: a duplicate was already typed, so nothing is reported as lost", async () => {
  vi.useFakeTimers();
  const s = server(() => {
    throw new ApiError(409, "duplicate_input");
  });
  const { attachment, frames } = open(s.request);
  await tick(5);
  attachment.send({ type: "input", data: "x" });
  await tick(100);
  expect(notices(frames)).toEqual([]);
  attachment.dispose();
});

test("F66: keys still queued when the console stops taking them are told as lost; a pause speaks for itself", async () => {
  for (const [state, told] of [["starting", ["lost"]], ["paused", []]] as const) {
    vi.useFakeTimers();
    let answer!: () => void;
    const lane: Record<string, unknown> = {};
    const s = server((b) => new Promise((resolve) => (answer = () => resolve(accepted(b)))), lane);
    const { attachment, frames } = open(s.request);
    await tick(5);
    attachment.send({ type: "input", data: "a" });
    attachment.send({ type: "input", data: "queued\r" });
    // While the first request is unanswered, the lane stops taking keys.
    lane.state = state;
    await tick(100);
    answer();
    await tick(50);
    expect(s.inputs().map((b) => b.data), state).toEqual(["a"]);
    expect(notices(frames), state).toEqual(told);
    attachment.dispose();
  }
});

const sentAs = (inputs: Record<string, unknown>[]) => inputs.map((b) => [b.seq, b.data, b.paste]);

test("F66: a paste goes as it is, marked in every part and never joined with typing or another paste", async () => {
  vi.useFakeTimers();
  const s = server(accepted);
  const { attachment } = open(s.request);
  await tick(5);
  const long = "строка\r\n".repeat(700);
  const parts = chunks(long);
  expect(parts.length).toBeGreaterThan(1);
  attachment.send({ type: "input", data: "a" });
  attachment.send({ type: "input", data: long, paste: true });
  attachment.send({ type: "input", data: "two\nlines", paste: true });
  attachment.send({ type: "input", data: "b" });
  attachment.send({ type: "input", data: "c" });
  await tick(200);
  expect(sentAs(s.inputs())).toEqual([
    [1, "a", undefined],
    ...parts.map((part, i) => [2 + i, part, true]),
    [2 + parts.length, "two\nlines", true],
    [3 + parts.length, "bc", undefined],
  ]);
  // Typing carries no such field at all.
  expect(Object.keys(s.inputs()[0]!)).not.toContain("paste");
  attachment.dispose();
});

test("F66: a paste is closed to a viewer like typing, and a server that refuses the field is told, without a repeat", async () => {
  vi.useFakeTimers();
  const viewer = server(accepted, { write: false });
  const watched = open(viewer.request);
  await tick(5);
  watched.attachment.send({ type: "input", data: "rm -rf\n", paste: true });
  await tick(50);
  expect(viewer.inputs()).toEqual([]);
  watched.attachment.dispose();

  const old = server(() => {
    throw new ApiError(400, "invalid_input");
  });
  const { attachment, frames } = open(old.request);
  await tick(5);
  attachment.send({ type: "input", data: "one\ntwo", paste: true });
  await tick(500);
  expect(sentAs(old.inputs())).toEqual([[1, "one\ntwo", true]]);
  expect(notices(frames)).toEqual(["lost"]);
  attachment.dispose();
});
