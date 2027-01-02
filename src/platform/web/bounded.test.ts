import { expect, it } from "vitest";
import { bounded } from "./api";

// `AbortSignal.timeout` runs on the real clock (fake timers do not reach it), so the terms here are short.
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

it("a bounded signal aborts after its term, with or without a signal of the caller", async () => {
  const alone = bounded(undefined, 40);
  const caller = new AbortController();
  const joined = bounded(caller.signal, 40);
  expect([alone.aborted, joined.aborted]).toEqual([false, false]);
  await wait(120);
  expect([alone.aborted, joined.aborted]).toEqual([true, true]);
  expect(caller.signal.aborted).toBe(false);
});

it("a bounded signal aborts at once with the caller's signal, carrying its reason", () => {
  const caller = new AbortController();
  const joined = bounded(caller.signal, 60_000);
  expect(joined.aborted).toBe(false);
  caller.abort("gone");
  expect(joined.aborted).toBe(true);
  expect(joined.reason).toBe("gone");
});
