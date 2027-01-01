import { afterEach, expect, test, vi } from "vitest";
import { readTokens } from "../ui/web/route";

afterEach(() => vi.unstubAllGlobals());

test("the tokens of a profile are asked once from the viewer's midnight, and unread sums stay unread", async () => {
  const fetched = vi.fn(async (_url: string, _init: RequestInit) => Response.json({ available: false, unread: true }));
  vi.stubGlobal("fetch", fetched);
  const read = await readTokens("/api/shared/providers", { profileId: "p" }, new AbortController().signal);
  expect(read).toEqual({ available: false, unread: true });
  expect(fetched).toHaveBeenCalledTimes(1);
  const headers = new Headers(fetched.mock.calls[0]![1].headers);
  expect(headers.get("x-hornhoof-profile")).toBe("p");
  expect(Number(headers.get("x-hornhoof-since"))).toBe(new Date().setHours(0, 0, 0, 0) / 1000);
});
