// F08: what the agent's CLI made of a sent file, as the owner's chat reads it once a turn answered.
import { afterEach, expect, test, vi } from "vitest";
import { MediaError, mediaDelivery } from "../ui/web/index";

const ID = "0123456789abcdef0123456789abcdef";
const json = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

afterEach(() => vi.unstubAllGlobals());

test("mediaDelivery asks the file's own address once and returns the CLI and the outcome", async () => {
  const fetch = vi.fn(async (_path: string, _init?: RequestInit) =>
    json(200, { delivery: { cli: "antigravity", outcome: "voice_file", atMs: 5 } }),
  );
  vi.stubGlobal("fetch", fetch);
  expect(await mediaDelivery("direct:mira", ID)).toEqual({ cli: "antigravity", outcome: "voice_file" });
  expect(fetch).toHaveBeenCalledTimes(1);
  const [path, init] = fetch.mock.calls[0] ?? [];
  expect(path).toBe(`/api/shared/message-media/direct%3Amira/media/${ID}/delivery`);
  expect(init?.method ?? "GET").toBe("GET");
});

test("no outcome yet is null; an outcome or a CLI outside the closed sets is an error, a refusal keeps its code", async () => {
  vi.stubGlobal("fetch", async () => json(200, { delivery: null }));
  expect(await mediaDelivery("direct:mira", ID)).toBeNull();
  for (const delivery of [{ cli: "codex", outcome: "delivered" }, { cli: "gpt", outcome: "received" }, "received"]) {
    vi.stubGlobal("fetch", async () => json(200, { delivery }));
    await expect(mediaDelivery("direct:mira", ID)).rejects.toBeInstanceOf(MediaError);
  }
  vi.stubGlobal("fetch", async () => json(403, { code: "media_denied", error: "no" }));
  await expect(mediaDelivery("direct:mira", ID)).rejects.toMatchObject({ code: "media_denied" });
  await expect(mediaDelivery("direct:mira", "../x")).rejects.toBeInstanceOf(MediaError);
});
