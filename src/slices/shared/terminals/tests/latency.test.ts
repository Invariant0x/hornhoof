import { afterEach, expect, test, vi } from "vitest";
import { createLiveChannel, type LiveRequest } from "../ui/web/live";
import type { Assignment } from "../ui/web/session";

const assignment: Assignment = {
  memberId: "a",
  subscriptionId: "s",
  ownerId: "h",
  provider: "antigravity",
  machineId: "x",
  profileId: "confirmed",
};
const mirror = (extra: Record<string, unknown> = {}) => ({
  state: "live",
  profileId: "confirmed",
  agentId: "a",
  kind: "antigravity",
  cols: 120,
  rows: 36,
  historyLines: 0,
  busy: false,
  write: true,
  connection: "c1",
  cursor: 0,
  ...extra,
});
const down = "\x1b[B";
const up = "\x1b[A";

afterEach(() => vi.useRealTimers());

type Call = { action: unknown; at: number; data?: unknown; seq?: unknown };

/** A picker screen that prints nothing until a key arrives; `inputMs` is how long the server takes to deliver one request. */
function picker(inputMs: number) {
  const calls: Call[] = [];
  let cursor = 0;
  let screen = "";
  const request: LiveRequest = async (_, body) => {
    calls.push({ action: body.action, at: Date.now(), data: body.data, seq: body.seq });
    if (body.action === "attach") return mirror();
    if (body.action === "input") {
      await new Promise((resolve) => setTimeout(resolve, inputMs));
      screen += String(body.data);
      return { accepted: String(body.data).length, seq: body.seq };
    }
    if (body.action === "read") {
      if (screen) {
        const data = screen;
        screen = "";
        cursor += data.length;
        return mirror({ cursor, data });
      }
      return mirror({ cursor });
    }
    return mirror({ state: "stopped" });
  };
  return { request, calls };
}

test("F66 latency: a key on an idle picker is read back at once, not after the idle poll pause (default timings)", async () => {
  vi.useFakeTimers();
  const s = picker(5);
  const attachment = createLiveChannel(s.request)(assignment, "act").attach({ cols: 120, rows: 36 }, () => {});
  // The picker has been idle long enough for the empty-read pause to reach its largest value.
  await vi.advanceTimersByTimeAsync(6000);
  // Type 1 ms after an empty read came back, when the viewer has just started its longest pause.
  const reads = () => s.calls.filter((c) => c.action === "read").length;
  const before = reads();
  while (reads() === before) await vi.advanceTimersByTimeAsync(1);
  await vi.advanceTimersByTimeAsync(1);
  const typedAt = Date.now();
  attachment.send({ type: "input", data: down });
  await vi.advanceTimersByTimeAsync(1500);
  const sent = s.calls.find((c) => c.action === "input");
  const echo = s.calls.find((c) => c.action === "read" && c.at >= typedAt + 5);
  expect(sent?.at).toBe(typedAt);
  // Before: the next read started up to maxPollMs (1000 ms) after the key. Now: as soon as the key is delivered.
  expect((echo?.at ?? Infinity) - typedAt).toBeLessThanOrEqual(5);
  attachment.dispose();
});

test("F66 latency: ten ↓ and one ↑ 30 ms apart reach the console in order, each once, without waiting a round trip per key", async () => {
  vi.useFakeTimers();
  const s = picker(100);
  const attachment = createLiveChannel(s.request)(assignment, "act").attach({ cols: 120, rows: 36 }, () => {});
  await vi.advanceTimersByTimeAsync(10);
  const keys = [...Array.from({ length: 10 }, () => down), up];
  let upAt = 0;
  for (const key of keys) {
    upAt = Date.now();
    attachment.send({ type: "input", data: key });
    await vi.advanceTimersByTimeAsync(30);
  }
  await vi.advanceTimersByTimeAsync(2000);
  const inputs = s.calls.filter((c) => c.action === "input");
  expect(inputs.map((c) => c.data).join("")).toBe(keys.join(""));
  const seqs = inputs.map((c) => Number(c.seq));
  expect(seqs).toEqual(seqs.map((_, i) => i + 1));
  // Before: 11 requests one after another, the ↑ waited 700 ms behind the ↓s. Now what queued during
  // one request goes in the next: the ↑ waits at most the one request in flight.
  const last = inputs.at(-1);
  expect(inputs.length).toBeLessThan(keys.length);
  expect((last?.at ?? Infinity) - upAt).toBeLessThanOrEqual(100);
  attachment.dispose();
});

test("F66 latency: emoji and escape sequences queued together are joined whole, never cut, within 4096 bytes", async () => {
  vi.useFakeTimers();
  const s = picker(50);
  const attachment = createLiveChannel(s.request)(assignment, "act").attach({ cols: 120, rows: 36 }, () => {});
  await vi.advanceTimersByTimeAsync(10);
  const big = "ж".repeat(2047);
  const typed = ["x", "👍", up, "Привет", "\x1b[1;5C", big, "🙂", down];
  for (const key of typed) attachment.send({ type: "input", data: key });
  await vi.advanceTimersByTimeAsync(1000);
  const inputs = s.calls.filter((c) => c.action === "input").map((c) => String(c.data));
  expect(inputs.join("")).toBe(typed.join(""));
  const encoder = new TextEncoder();
  for (const data of inputs) {
    expect(encoder.encode(data).length).toBeLessThanOrEqual(4096);
    expect(data).not.toMatch(/[\uD800-\uDBFF]$/);
  }
  attachment.dispose();
});
