import { afterEach, expect, test, vi } from "vitest";
import { readTokens } from "../ui/web/route";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a count still going on is asked again, and only the whole figures come back", async () => {
  vi.useFakeTimers();
  const answers = [{ available: false, counting: true }, { available: true, counting: true }, { available: true }];
  const fetched = vi.fn(async () => Response.json(answers.shift()));
  vi.stubGlobal("fetch", fetched);
  const read = readTokens("/api/shared/providers", { profileId: "p" }, new AbortController().signal);
  await vi.runAllTimersAsync();
  expect(await read).toEqual({ available: true });
  expect(fetched).toHaveBeenCalledTimes(3);
});
