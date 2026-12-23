import { afterEach, describe, expect, test, vi } from "vitest";
import { MediaError, mediaUrl, removeMedia, uploadMedia } from "../ui/web/index";

const ID = "0123456789abcdef0123456789abcdef";
const json = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

afterEach(() => vi.unstubAllGlobals());

describe("message-media client", () => {
  test("mediaUrl is a same-origin path of the conversation and refuses a bad id or thread", () => {
    expect(mediaUrl("direct:mira", ID)).toBe(`/api/shared/message-media/direct%3Amira/media/${ID}`);
    expect(() => mediaUrl("direct:../x", ID)).toThrow(MediaError);
    expect(() => mediaUrl("direct:mira", "../../state")).toThrow(MediaError);
    expect(() => mediaUrl("dm:mira", ID)).toThrow(MediaError);
  });

  test("a department group and a meeting are conversations of their own, spelled as the server spells them", async () => {
    expect(mediaUrl("group:ops", ID)).toBe(`/api/shared/message-media/group%3Aops/media/${ID}`);
    expect(mediaUrl("meeting:project", ID)).toBe(`/api/shared/message-media/meeting%3Aproject/media/${ID}`);
    expect(mediaUrl("meeting:task/a-1", ID)).toBe(`/api/shared/message-media/meeting%3Atask%2Fa-1/media/${ID}`);
    for (const bad of ["meeting:", "meeting:task/", "meeting:task", "meeting:other", "meeting:project/x", "meeting:task/../x", "meeting:task/a/b", "group:", "group:a/b"]) {
      expect(() => mediaUrl(bad, ID), bad).toThrow(MediaError);
    }
    const fetch = vi.fn(async () => json(201, { id: ID, name: "a.png", type: "image/png", size: 3 }));
    vi.stubGlobal("fetch", fetch);
    await uploadMedia("meeting:task/a", new File([new Uint8Array([1, 2, 3])], "a.png", { type: "image/png" }));
    await uploadMedia("group:ops", new File([new Uint8Array([1, 2, 3])], "a.png", { type: "image/png" }));
    expect(fetch.mock.calls.map((c) => (c as unknown as [string])[0])).toEqual([
      "/api/shared/message-media/meeting%3Atask%2Fa/media",
      "/api/shared/message-media/group%3Aops/media",
    ]);
  });

  test("uploadMedia sends the bytes with an encoded name and returns the server's record", async () => {
    const fetch = vi.fn(async () => json(201, { id: ID, name: "фото.png", type: "image/png", size: 3 }));
    vi.stubGlobal("fetch", fetch);
    const file = new File([new Uint8Array([1, 2, 3])], "фото.png", { type: "image/png" });
    const ref = await uploadMedia("direct:mira", file);
    expect(ref).toEqual({ id: ID, name: "фото.png", type: "image/png", size: 3 });
    const [path, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(path).toBe("/api/shared/message-media/direct%3Amira/media");
    const headers = new Headers(init.headers);
    expect(init.method).toBe("POST");
    expect(headers.get("X-File-Name")).toBe(encodeURIComponent("фото.png"));
    expect(headers.get("X-Hornhoof")).toBe("bridge");
    expect(init.body).toBe(file);
  });

  test("uploadMedia never reports success on a refusal and keeps the server's code", async () => {
    for (const [status, code] of [
      [413, "media_too_large"],
      [415, "media_type_unsupported"],
      [507, "quota_exceeded"],
      [503, "paused"],
      [403, "media_denied"],
    ] as const) {
      vi.stubGlobal("fetch", vi.fn(async () => json(status, { error: "нет", code })));
      const err = await uploadMedia("direct:mira", new File(["x"], "x.txt")).catch((e) => e);
      expect(err).toBeInstanceOf(MediaError);
      expect(err.status).toBe(status);
      expect(err.code).toBe(code);
    }
    // 200 with a malformed body is not a success either.
    vi.stubGlobal("fetch", vi.fn(async () => json(201, { id: "x" })));
    await expect(uploadMedia("direct:mira", new File(["x"], "x.txt"))).rejects.toBeInstanceOf(MediaError);
  });

  test("a file over 50 MiB is refused before any request", async () => {
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    const big = { size: 50 * 1024 * 1024 + 1, name: "big.mp4", type: "video/mp4" } as File;
    await expect(uploadMedia("direct:mira", big)).rejects.toMatchObject({ code: "media_too_large" });
    expect(fetch).not.toHaveBeenCalled();
  });

  test("removeMedia deletes and treats anything but 204 as a refusal", async () => {
    const fetch = vi.fn(async () => new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetch);
    await removeMedia("direct:mira", ID);
    const [path, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(path).toBe(mediaUrl("direct:mira", ID));
    expect(init.method).toBe("DELETE");
    vi.stubGlobal("fetch", vi.fn(async () => json(409, { error: "x", code: "media_attached" })));
    await expect(removeMedia("direct:mira", ID)).rejects.toMatchObject({ code: "media_attached" });
  });

  test("an aborted upload rejects", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async (_p: string, init: RequestInit) => {
        if (init.signal?.aborted) throw new DOMException("Aborted", "AbortError");
        return json(201, { id: ID, name: "a", type: "text/plain", size: 1 });
      }),
    );
    const c = new AbortController();
    c.abort();
    await expect(uploadMedia("direct:mira", new File(["x"], "a"), c.signal)).rejects.toThrow();
  });
});
