import { expect, it } from "vitest";
import { ViewCalls, type ActionHooks } from "./api";

/** A promise the test settles by hand. */
function later<T>() {
  let settle: (value: T) => void = () => undefined;
  let fail: (error: unknown) => void = () => undefined;
  const promise = new Promise<T>((resolve, reject) => {
    settle = resolve;
    fail = reject;
  });
  return { promise, settle, fail };
}

function recorder() {
  const seen: string[] = [];
  const reloads: AbortSignal[] = [];
  const hooks: ActionHooks = {
    started: () => seen.push("started"),
    failed: (error) => seen.push(`failed:${error instanceof Error ? error.message : String(error)}`),
    ended: () => seen.push("ended"),
    reload: async (signal) => {
      reloads.push(signal);
      seen.push("reload");
    },
  };
  return { seen, reloads, hooks };
}

it("opening reads the state; closing cancels the read and the action and silences both", async () => {
  const calls = new ViewCalls();
  expect(calls.live).toBe(false);
  const reads: AbortSignal[] = [];
  const close = calls.open(async (signal) => {
    reads.push(signal);
  });
  expect(calls.live).toBe(true);
  expect(reads).toHaveLength(1);

  const running = later<void>();
  let actionSignal: AbortSignal | undefined;
  const { seen, hooks } = recorder();
  const run = calls.run((signal) => {
    actionSignal = signal;
    return running.promise;
  }, hooks);
  close();
  expect(calls.live).toBe(false);
  expect(reads[0]?.aborted).toBe(true);
  expect(actionSignal?.aborted).toBe(true);
  running.fail(new Error("late"));
  await run;
  expect(seen).toEqual(["started"]);
});

it("a read shows what it got, reports a failure, and says nothing once cancelled or closed", async () => {
  const calls = new ViewCalls();
  const close = calls.open(async () => undefined);
  const shown: number[] = [];
  const failed: unknown[] = [];
  await calls.read(undefined, async () => 1, (v) => shown.push(v), (e) => failed.push(e));
  await calls.read(undefined, () => Promise.reject(new Error("down")), (v) => shown.push(v), (e) => failed.push(e));
  const cancelled = new AbortController();
  cancelled.abort();
  await calls.read(cancelled.signal, async () => 2, (v) => shown.push(v), (e) => failed.push(e));
  await calls.read(cancelled.signal, () => Promise.reject(new Error("x")), (v) => shown.push(v), (e) => failed.push(e));
  close();
  await calls.read(undefined, async () => 3, (v) => shown.push(v), (e) => failed.push(e));
  expect(shown).toEqual([1]);
  expect(failed).toHaveLength(1);
});

it("a failed action shows its error, reloads under its own signal, then ends", async () => {
  const calls = new ViewCalls();
  calls.open(async () => undefined);
  const { seen, reloads, hooks } = recorder();
  await calls.run(() => Promise.reject(new Error("refused")), hooks);
  expect(seen).toEqual(["started", "failed:refused", "reload", "ended"]);
  expect(reloads).toHaveLength(1);
  expect(reloads[0]?.aborted).toBe(false);

  const ok = recorder();
  await calls.run(async () => undefined, ok.hooks);
  expect(ok.seen).toEqual(["started", "ended"]);
});

it("a new action cancels the one before it, which then neither fails nor ends", async () => {
  const calls = new ViewCalls();
  calls.open(async () => undefined);
  const first = later<void>();
  let firstSignal: AbortSignal | undefined;
  const one = recorder();
  const runOne = calls.run((signal) => {
    firstSignal = signal;
    return first.promise;
  }, one.hooks);
  const two = recorder();
  const runTwo = calls.run(async () => undefined, two.hooks);
  expect(firstSignal?.aborted).toBe(true);
  first.fail(new Error("aborted"));
  await Promise.all([runOne, runTwo]);
  expect(one.seen).toEqual(["started"]);
  expect(two.seen).toEqual(["started", "ended"]);
});
