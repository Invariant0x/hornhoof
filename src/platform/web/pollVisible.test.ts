import { afterEach, expect, it, vi } from "vitest";
import { keepSame, pollVisible } from "./api";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("reads on return and every interval, without overlapping or polling a hidden page", async () => {
  vi.useFakeTimers();
  const page = Object.assign(new EventTarget(), { hidden: true });
  vi.stubGlobal("document", page);
  const reads: { signal: AbortSignal; answer: () => void }[] = [];
  const stop = pollVisible(2000, (signal) => new Promise<void>((answer) => reads.push({ signal, answer })));
  const visible = (show: boolean) => {
    page.hidden = !show;
    page.dispatchEvent(new Event("visibilitychange"));
  };
  await vi.advanceTimersByTimeAsync(2000);
  expect(reads).toHaveLength(0);
  visible(true);
  await vi.advanceTimersByTimeAsync(2000);
  expect(reads).toHaveLength(1);
  visible(false);
  expect(reads[0]!.signal.aborted).toBe(true);
  await vi.advanceTimersByTimeAsync(2000);
  expect(reads).toHaveLength(1);
  visible(true);
  expect(reads).toHaveLength(2);
  reads[1]!.answer();
  await vi.advanceTimersByTimeAsync(2000);
  expect(reads).toHaveLength(3);
  stop();
  reads[2]!.answer();
  await vi.advanceTimersByTimeAsync(4000);
  visible(true);
  expect(reads).toHaveLength(3);
});

it("keeps the old object for an answer that says the same", () => {
  const now = { plans: [1] };
  expect(keepSame({ plans: [1] })(now)).toBe(now);
  expect(keepSame({ plans: [2] })(now)).toEqual({ plans: [2] });
});
