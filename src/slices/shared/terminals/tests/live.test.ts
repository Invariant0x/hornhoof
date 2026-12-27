import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { createLiveChannel, type LiveRequest } from "../ui/web/live";
import type { Assignment, TerminalFrame } from "../ui/web/session";

const assignment: Assignment = {
  memberId: "a",
  subscriptionId: "s",
  ownerId: "h",
  provider: "codex",
  machineId: "x",
  profileId: "confirmed",
  model: "gpt-5",
  effort: "high",
};

function mirror(extra: Record<string, unknown> = {}) {
  return {
    state: "live",
    profileId: "confirmed",
    agentId: "a",
    kind: "plan",
    model: "gpt-5.1",
    effort: "medium",
    cols: 120,
    rows: 36,
    historyLines: 300,
    busy: false,
    write: false,
    connection: "c1",
    cursor: 0,
    ...extra,
  };
}

const options = { pollMs: 10, idlePollMs: 20, maxPollMs: 40, requestTimeoutMs: 1000, backoffMs: 100, maxBackoffMs: 400, waitMs: 500 };
const tick = (ms: number) => vi.advanceTimersByTimeAsync(ms);

function open(request: LiveRequest, size = { cols: 80, rows: 24 }, takeover?: true) {
  const frames: TerminalFrame[] = [];
  const attachment = createLiveChannel(request, options)(assignment, "act").attach(
    size,
    (f) => frames.push(f),
    takeover ? { takeover } : undefined,
  );
  return { frames, attachment, types: () => frames.map((f) => f.type) };
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("attach shows the history frame, the server's size and raw VT bytes; viewing sends no model or effort", async () => {
  vi.useFakeTimers();
  const bodies: Record<string, unknown>[] = [];
  const redraw = "\x1b[?1049h\x1b[1;1H\x1b[32mПривет · 你好\x1b[0m\x1b]8;;http://x\x07";
  const request = vi.fn<LiveRequest>(async (_, body) => {
    bodies.push(body);
    if (body.action === "attach") return mirror({ cursor: 7, data: redraw });
    if (body.action === "read") return mirror({ cursor: 7 });
    throw new Error("unexpected");
  });
  const { frames, attachment } = open(request);
  await tick(5);
  expect(frames[0]).toEqual({
    type: "mirror",
    state: "live",
    screen: { cols: 120, rows: 36, historyLines: 300, kind: "plan", model: "gpt-5.1", effort: "medium", busy: false, write: false },
  });
  // Bytes are passed on exactly as they came: alternate screen, colour, UTF-8, links.
  expect(frames[1]).toEqual({ type: "data", data: redraw });
  expect(bodies[0]).toEqual({ expectedProfile: "confirmed", agentId: "a", action: "attach", cols: 80, rows: 24, start: true });
  await tick(100);
  for (const body of bodies) {
    expect(body).not.toHaveProperty("model");
    expect(body).not.toHaveProperty("effort");
  }
  expect(bodies.some((b) => b.action === "read" && b.cursor === 7 && b.connection === "c1")).toBe(true);
  attachment.dispose();
});

test("resize shows the size the server confirms, not the one asked for", async () => {
  vi.useFakeTimers();
  const bodies: Record<string, unknown>[] = [];
  const request: LiveRequest = async (_, body) => {
    bodies.push(body);
    if (body.action === "attach") return mirror({ cols: 120, rows: 36 });
    if (body.action === "resize") return mirror({ cols: 100, rows: 30 });
    return mirror({ cols: 100, rows: 30 });
  };
  const { frames, attachment } = open(request);
  await tick(5);
  attachment.send({ type: "resize", cols: 90, rows: 20 });
  await tick(50);
  const resize = bodies.find((b) => b.action === "resize");
  expect(resize).toMatchObject({ cols: 90, rows: 20, connection: "c1" });
  const sizes = frames.filter((f) => f.type === "mirror").map((f) => (f as { screen: { cols: number; rows: number } }).screen);
  expect(sizes.map((s) => `${s.cols}x${s.rows}`)).toEqual(["120x36", "100x30"]);
  // Asking for the same size again sends nothing.
  const before = bodies.filter((b) => b.action === "resize").length;
  attachment.send({ type: "resize", cols: 90, rows: 20 });
  attachment.send({ type: "resize", cols: 90, rows: 20 });
  await tick(50);
  expect(bodies.filter((b) => b.action === "resize").length).toBeLessThanOrEqual(before + 1);
  attachment.dispose();
});

test("a dropped link reconnects on its own with growing backoff, then starts over with a full redraw", async () => {
  vi.useFakeTimers();
  let attaches = 0;
  const request: LiveRequest = async (_, body) => {
    if (body.action === "attach") {
      attaches += 1;
      if (attaches <= 2) throw new Error("network");
      return mirror({ cursor: 3, data: "fresh" });
    }
    return mirror({ cursor: 3 });
  };
  const { frames, attachment } = open(request);
  await tick(5);
  expect(frames).toEqual([{ type: "reconnecting", attempt: 1, delayMs: 100 }]);
  await tick(100);
  expect(frames.at(-1)).toEqual({ type: "reconnecting", attempt: 2, delayMs: 200 });
  await tick(200);
  expect(frames.map((f) => f.type)).toEqual(["reconnecting", "reconnecting", "mirror", "data"]);
  // Later: the read breaks, the viewer comes back and resets the screen first.
  attaches = 0;
  const original = request;
  let broken = true;
  const flaky: LiveRequest = async (who, body, signal, o) => {
    if (body.action === "read" && broken) {
      broken = false;
      throw new Error("drop");
    }
    return original(who, body, signal, o);
  };
  attachment.dispose();
  const second = open(flaky);
  await tick(2000);
  const types = second.types();
  expect(types.indexOf("reset")).toBeGreaterThan(types.indexOf("reconnecting"));
  expect(types.at(-1)).not.toBe("reconnecting");
  second.attachment.dispose();
});

test("a request with no answer counts as a dropped link", async () => {
  vi.useFakeTimers();
  let attaches = 0;
  const request: LiveRequest = (_, body, signal) => {
    if (body.action !== "attach") return Promise.resolve(mirror());
    attaches += 1;
    if (attaches > 1) return Promise.resolve(mirror());
    return new Promise((_, reject) => signal?.addEventListener("abort", () => reject(new Error("aborted"))));
  };
  const { frames, attachment } = open(request);
  await tick(1100);
  expect(frames.some((f) => f.type === "reconnecting")).toBe(true);
  await tick(300);
  expect(frames.some((f) => f.type === "mirror")).toBe(true);
  attachment.dispose();
});

test("denied is final: no retry; HTTP 409 is a state and takeover asks again explicitly", async () => {
  vi.useFakeTimers();
  const denied = vi.fn<LiveRequest>(async () => {
    throw new ApiError(403, "no");
  });
  const a = open(denied);
  await tick(2000);
  expect(a.frames).toEqual([{ type: "refused" }]);
  expect(denied).toHaveBeenCalledOnce();

  const bodies: Record<string, unknown>[] = [];
  const busy: LiveRequest = async (_, body) => {
    bodies.push(body);
    if (body.takeover) return mirror();
    throw new ApiError(409, "busy");
  };
  const b = open(busy);
  await tick(2000);
  expect(b.frames).toHaveLength(1);
  expect(b.frames[0]).toMatchObject({ type: "mirror", state: "busy-elsewhere" });
  expect(bodies).toHaveLength(1);
  expect(bodies[0]).not.toHaveProperty("takeover");
  const c = open(busy, { cols: 80, rows: 24 }, true);
  await tick(20);
  expect(bodies.find((b) => b.takeover)).toMatchObject({ action: "attach", takeover: true });
  expect(c.frames[0]).toMatchObject({ type: "mirror", state: "live" });
  c.attachment.dispose();
});

test("400 on attach (damaged profile id) is final: the denied state and no retries", async () => {
  vi.useFakeTimers();
  const bad = vi.fn<LiveRequest>(async () => {
    throw new ApiError(400, "Session unavailable");
  });
  const a = open(bad);
  await tick(30_000);
  expect(a.frames).toEqual([{ type: "refused" }]);
  // Once with start and once without (a server may not know start yet), then nothing more.
  expect(bad).toHaveBeenCalledTimes(2);
  expect(bad.mock.calls.map(([, body]) => "start" in body)).toEqual([true, false]);
  // Network errors and 5xx still retry.
  const flaky = vi.fn<LiveRequest>(async () => {
    throw new ApiError(502, "down");
  });
  const b = open(flaky);
  await tick(3000);
  expect(flaky.mock.calls.length).toBeGreaterThan(1);
  b.attachment.dispose();
});

test("the server's states are shown as they are and the ones that serve nothing stop polling", async () => {
  vi.useFakeTimers();
  for (const state of ["revoked", "stopped", "unavailable", "busy-elsewhere"]) {
    const request = vi.fn<LiveRequest>(async () => mirror({ state, connection: undefined }));
    const { frames } = open(request);
    await tick(3000);
    expect(frames).toEqual([expect.objectContaining({ type: "mirror", state })]);
    expect(request).toHaveBeenCalledOnce();
  }
  // Revoked in the middle of a view: frames stop and no more reads follow.
  let reads = 0;
  const midway: LiveRequest = async (_, body) => {
    if (body.action === "attach") return mirror({ cursor: 1, data: "x" });
    reads += 1;
    return mirror({ state: "revoked", connection: undefined, cursor: 1 });
  };
  const m = open(midway);
  await tick(3000);
  expect(m.frames.filter((f) => f.type === "mirror").map((f) => (f as { state: string }).state)).toEqual(["live", "revoked"]);
  expect(reads).toBe(1);
});

test("without a lane the viewer keeps looking without asking anything of the model", async () => {
  vi.useFakeTimers();
  let lane = false;
  const bodies: Record<string, unknown>[] = [];
  const request: LiveRequest = async (_, body) => {
    bodies.push(body);
    if (body.action === "attach" && !lane) return mirror({ state: "no-lane", connection: undefined });
    return mirror({ cursor: 0 });
  };
  const { frames, attachment } = open(request);
  await tick(1200);
  expect(frames.filter((f) => f.type === "mirror")).toHaveLength(1);
  expect(bodies.length).toBeGreaterThanOrEqual(2);
  lane = true;
  await tick(600);
  expect(frames.at(-1)).toMatchObject({ type: "mirror", state: "live" });
  attachment.dispose();
});

test("starting and paused lanes are shown and keep updating", async () => {
  vi.useFakeTimers();
  let n = 0;
  const request: LiveRequest = async (_, body) => {
    if (body.action === "attach") return mirror({ state: "starting" });
    n += 1;
    return mirror({ state: n < 2 ? "starting" : n < 4 ? "live" : "paused", cursor: 0 });
  };
  const { frames, attachment } = open(request);
  await tick(1500);
  expect(frames.filter((f) => f.type === "mirror").map((f) => (f as { state: string }).state)).toEqual(["starting", "live", "paused"]);
  attachment.dispose();
});

test("answers about another profile or member, or without a clear write flag, are refused", async () => {
  vi.useFakeTimers();
  for (const wrong of [{ profileId: "other" }, { agentId: "b" }, { write: "yes" }, { write: undefined }]) {
    const { frames } = open(async () => mirror(wrong));
    await tick(50);
    expect(frames).toEqual([{ type: "refused" }]);
  }
  // The kind may not change under an open view.
  let first = true;
  const request: LiveRequest = async (_, body) => {
    if (body.action === "attach") return mirror({ cursor: 1, data: "x" });
    if (first) {
      first = false;
      return mirror({ cursor: 1, kind: "claude" });
    }
    return mirror({ cursor: 1 });
  };
  const { frames, attachment } = open(request);
  await tick(500);
  expect(frames.at(-1)).toEqual({ type: "refused" });
  attachment.dispose();
});

test("a cursor that goes back or jumps without bytes is a broken link, not data", async () => {
  vi.useFakeTimers();
  const request: LiveRequest = async (_, body) => {
    if (body.action === "attach") return mirror({ cursor: 5, data: "x" });
    return mirror({ cursor: 2 });
  };
  const { frames, attachment } = open(request);
  await tick(200);
  expect(frames.some((f) => f.type === "reconnecting")).toBe(true);
  attachment.dispose();
});

test("closing detaches (keepalive) and aborts; a view closed while attaching still releases its connection", async () => {
  vi.useFakeTimers();
  const calls: { body: Record<string, unknown>; keepalive?: boolean }[] = [];
  const request: LiveRequest = async (_, body, __, o) => {
    calls.push({ body, keepalive: o?.keepalive });
    return mirror({ cursor: 0 });
  };
  const { attachment } = open(request);
  await tick(30);
  attachment.dispose();
  attachment.dispose();
  const detach = calls.filter((c) => c.body.action === "detach");
  expect(detach).toHaveLength(1);
  expect(detach[0]).toMatchObject({ keepalive: true, body: { connection: "c1" } });
  const reads = calls.filter((c) => c.body.action === "read").length;
  await tick(500);
  expect(calls.filter((c) => c.body.action === "read")).toHaveLength(reads);

  let release!: (value: unknown) => void;
  const late: LiveRequest = (_, body) =>
    body.action === "attach" ? new Promise((r) => (release = r)) : Promise.resolve(mirror());
  const spy = vi.fn(late);
  const w = open(spy);
  w.attachment.dispose();
  release(mirror({ connection: "c9" }));
  await tick(10);
  expect(spy.mock.calls.some(([, b]) => b.action === "detach" && b.connection === "c9")).toBe(true);
});

// Shapes of the answers of providers/mirror.rs: attach has cursor 0 and no bytes, bytes come with
// the first read, resize and paused answers carry neither cursor nor (paused) connection.
test("server answers as mirror.rs sends them: attach without bytes, paused and resumed, resize without cursor", async () => {
  vi.useFakeTimers();
  const base = { profileId: "confirmed", agentId: "a", kind: "claude", cols: 120, rows: 36, historyLines: 300, busy: false, write: false };
  let paused = false;
  let reads = 0;
  const bodies: Record<string, unknown>[] = [];
  const request: LiveRequest = async (_, body) => {
    bodies.push(body);
    if (body.action === "attach") return { ...base, state: "live", connection: "c1", cursor: 0 };
    if (body.action === "resize") return { ...base, state: "live", connection: "c1", cols: 100, rows: 30 };
    if (paused) return { ...base, state: "paused" };
    reads += 1;
    return reads === 1
      ? { ...base, state: "live", connection: "c1", cursor: 1, data: "screen" }
      : { ...base, state: "live", connection: "c1", cursor: 1 };
  };
  const { frames, attachment } = open(request);
  await tick(5);
  expect(frames.map((f) => f.type)).toEqual(["mirror", "data"]);
  attachment.send({ type: "resize", cols: 90, rows: 20 });
  await tick(50);
  expect(frames.filter((f) => f.type === "mirror").map((f) => (f as { screen: { cols: number } }).screen.cols).slice(0, 2)).toEqual([120, 100]);
  paused = true;
  await tick(300);
  expect(frames.at(-1)).toMatchObject({ type: "mirror", state: "paused" });
  paused = false;
  await tick(1500);
  expect(frames.at(-1)).toMatchObject({ type: "mirror", state: "live" });
  expect(frames.some((f) => f.type === "reconnecting")).toBe(false);
  for (const b of bodies) expect(Object.keys(b).every((k) => ["expectedProfile", "agentId", "action", "connection", "cursor", "cols", "rows", "takeover", "start"].includes(k))).toBe(true);
  attachment.dispose();

  // Paused already at attach: no connection, the viewer keeps looking and shows it.
  let resumed = false;
  const later: LiveRequest = async (_, body) =>
    body.action === "attach" && !resumed ? { ...base, state: "paused" } : { ...base, state: "live", connection: "c2", cursor: 0 };
  const second = open(later);
  await tick(1200);
  expect(second.frames).toEqual([expect.objectContaining({ type: "mirror", state: "paused" })]);
  resumed = true;
  await tick(1500);
  expect(second.frames.at(-1)).toMatchObject({ type: "mirror", state: "live" });
  second.attachment.dispose();
});

test("access withdrawn under an open view shows revoked; a lost link takes the console back, a lost connection asks politely", async () => {
  vi.useFakeTimers();
  const base = { profileId: "confirmed", agentId: "a", kind: "claude", cols: 120, rows: 36, historyLines: 0, busy: false, write: false, state: "live" };
  // 403 on a read after a live view: revoked, final.
  let n = 0;
  const gone: LiveRequest = async (_, body) => {
    if (body.action === "attach") return { ...base, connection: "c1", cursor: 0 };
    n += 1;
    throw new ApiError(403, "no");
  };
  const a = open(gone);
  await tick(2000);
  expect(a.frames.map((f) => (f.type === "mirror" ? f.state : f.type))).toEqual(["live", "revoked"]);
  expect(n).toBe(1);

  // Network error on a read: the same viewer reattaches with takeover (its old connection is its own).
  const attaches: Record<string, unknown>[] = [];
  let broken = false;
  const drop: LiveRequest = async (_, body) => {
    if (body.action === "attach") {
      attaches.push(body);
      return { ...base, connection: "c" + attaches.length, cursor: 0 };
    }
    if (!broken) {
      broken = true;
      throw new Error("network");
    }
    return { ...base, connection: "c2", cursor: 0 };
  };
  const b = open(drop);
  await tick(2000);
  expect(attaches).toHaveLength(2);
  expect(attaches[0]).not.toHaveProperty("takeover");
  expect(attaches[1]).toHaveProperty("takeover", true);
  b.attachment.dispose();

  // 404 on a read: the server does not know the connection (another view has the console): no takeover.
  const asks: Record<string, unknown>[] = [];
  let missed = false;
  const lost: LiveRequest = async (_, body) => {
    if (body.action === "attach") {
      asks.push(body);
      if (missed) throw new ApiError(409, "busy");
      return { ...base, connection: "c1", cursor: 0 };
    }
    missed = true;
    throw new ApiError(404, "gone");
  };
  const c = open(lost);
  await tick(2000);
  expect(asks).toHaveLength(2);
  expect(asks[1]).not.toHaveProperty("takeover");
  expect(c.frames.at(-1)).toMatchObject({ type: "mirror", state: "busy-elsewhere" });
});

test("F66: busy elsewhere names no CLI the server has not reported, and keeps the one it has", async () => {
  vi.useFakeTimers();
  const busy = () => {
    throw new ApiError(409, "busy");
  };
  const never = open(async () => busy());
  await tick(30);
  const first = never.frames.find((f) => f.type === "mirror");
  expect(first).toMatchObject({ state: "busy-elsewhere" });
  expect(first?.type === "mirror" && first.screen.kind).toBeUndefined();
  never.attachment.dispose();

  // Seen once as Claude, then the link drops and another window holds the console.
  let attaches = 0;
  const known = open(async (_, body) => {
    if (body.action === "attach") return (attaches += 1) === 1 ? mirror({ kind: "claude" }) : busy();
    if (body.action === "read") throw new ApiError(0, "link");
    return mirror();
  });
  await tick(1000);
  expect(known.frames.at(-1)).toMatchObject({ state: "busy-elsewhere", screen: { kind: "claude" } });
  known.attachment.dispose();
});

test("F66: a connection with no terminal is unavailable for that reason, not a lane another window holds", async () => {
  vi.useFakeTimers();
  const request = vi.fn<LiveRequest>(async () => {
    throw new ApiError(409, "Подключение без терминала", undefined, undefined, "profile_not_supported");
  });
  const a = open(request);
  await tick(2000);
  expect(a.frames).toHaveLength(1);
  expect(a.frames[0]).toMatchObject({ type: "mirror", state: "unavailable", screen: { reason: "profile_not_supported" } });
  expect(request).toHaveBeenCalledTimes(1);
});

test("F66: a 409 with any other reason is still a lane held elsewhere", async () => {
  vi.useFakeTimers();
  const b = open(async () => {
    throw new ApiError(409, "busy", undefined, undefined, "something_else");
  });
  await tick(20);
  expect(b.frames[0]).toMatchObject({ type: "mirror", state: "busy-elsewhere" });
});

test("the kind of the owner's decision reaches the screen, and only as a code", async () => {
  vi.useFakeTimers();
  let kind = "login";
  const { frames, attachment } = open(async () => mirror({ state: "owner-action", ownerAction: { kind, provider: "plan" } }));
  await tick(5);
  expect(frames[0]).toMatchObject({ state: "owner-action", screen: { ownerAction: "login" } });
  kind = "trust";
  await tick(100);
  expect(frames.at(-1)).toMatchObject({ screen: { ownerAction: "trust" } });
  attachment.dispose();
});

test("a link down for longer than the first retry takes the own console back, and after the server let it go asks politely", async () => {
  vi.useFakeTimers();
  const attaches: { at: number; takeover: boolean }[] = [];
  let down = false;
  const request: LiveRequest = async (_, body) => {
    if (body.action === "attach") attaches.push({ at: Date.now(), takeover: body.takeover === true });
    if (down) throw new Error("network");
    // The old connection still stands on the server: without `takeover` this window would be told of another one.
    if (body.action === "attach" && attaches.length > 1 && !body.takeover) throw new ApiError(409, "busy");
    return mirror();
  };
  const { frames, attachment } = open(request);
  await tick(50);
  down = true;
  await tick(1000);
  expect(attaches.length).toBeGreaterThan(3);
  down = false;
  await tick(1000);
  expect(frames.at(-1)).toMatchObject({ type: "mirror", state: "live" });

  down = true;
  const broke = Date.now();
  await tick(17_000);
  expect(attaches.filter((a) => a.at > broke + 15_500).every((a) => !a.takeover)).toBe(true);
  attachment.dispose();
});

test("a size asked for during a pause is sent when the lane is live again", async () => {
  vi.useFakeTimers();
  let paused = false;
  let size = { cols: 120, rows: 36 };
  let resizes = 0;
  const request: LiveRequest = async (_, body) => {
    if (body.action === "resize") {
      resizes += 1;
      if (!paused) size = { cols: body.cols as number, rows: body.rows as number };
    }
    return mirror({ ...size, state: paused ? "paused" : "live" });
  };
  const { frames, attachment } = open(request);
  await tick(5);
  // The pause begins before this window has heard of it.
  paused = true;
  attachment.send({ type: "resize", cols: 90, rows: 20 });
  await tick(500);
  expect(resizes).toBe(1);
  paused = false;
  await tick(500);
  expect(frames.at(-1)).toMatchObject({ type: "mirror", state: "live", screen: { cols: 90, rows: 20 } });
  expect(resizes).toBe(2);
  attachment.dispose();
});
