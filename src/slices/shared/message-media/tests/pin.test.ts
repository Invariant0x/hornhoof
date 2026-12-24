// The plan's tasks are told to the server in one request.
import { afterEach, expect, test, vi } from "vitest";
import { pinFiles } from "../ui/web/index";

afterEach(() => vi.unstubAllGlobals());

test("pinFiles sends the tasks to the talk's own address and throws on a refusal", async () => {
  const fetch = vi.fn(async (_path: string, _init?: RequestInit) => new Response(null, { status: 204 }));
  vi.stubGlobal("fetch", fetch);
  await pinFiles("direct:mira", ["t1", "t2"]);
  const [path, init] = fetch.mock.calls[0] ?? [];
  expect(path).toBe("/api/shared/message-media/direct%3Amira/media/pin");
  expect(init?.body).toBe('{"tasks":["t1","t2"]}');
  vi.stubGlobal("fetch", async () => new Response("{}", { status: 503 }));
  await expect(pinFiles("direct:mira", ["t1"])).rejects.toThrow();
});
