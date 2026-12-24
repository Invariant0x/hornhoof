import { afterEach, describe, expect, test, vi } from "vitest";
import { MediaError, fileLink, listFiles, mediaUrl, takeFile } from "../ui/web/index";

const ID = "0123456789abcdef0123456789abcdef";
const HERE = "https://ship.example";
const json = (status: number, body: unknown) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

afterEach(() => vi.unstubAllGlobals());

describe("files of the project", () => {
  test("the address of an attachment, alone or under this origin, is a link to a file", () => {
    for (const thread of ["direct:mira", "group:ops", "meeting:task/a-1"]) {
      expect(fileLink(mediaUrl(thread, ID), HERE)).toEqual({ thread, id: ID });
      expect(fileLink("  " + HERE + mediaUrl(thread, ID) + "\n", HERE)).toEqual({ thread, id: ID });
    }
  });

  test("anything else stays ordinary text", () => {
    const path = mediaUrl("direct:mira", ID);
    for (const text of [
      "hello",
      "https://other.example" + path,
      "https://ship.example.other.example" + path,
      path + "?a=1",
      path + "#x",
      "see " + path,
      path + " now",
      "/api/shared/message-media/direct%3Amira/media/../x",
      "/api/shared/message-media/%2e%2e/media/" + ID,
      "/api/shared/message-media/direct%3Amira/media/" + ID.slice(1),
      "/api/shared/inbox/direct%3Amira/media/" + ID,
      "/api/shared/message-media/%E0%A4%A/media/" + ID,
    ]) {
      expect(fileLink(text, HERE), text).toBeUndefined();
    }
  });

  test("listFiles takes the server's list and refuses a malformed one", async () => {
    const file = { thread: "direct:mira", id: ID, name: "a.png", type: "image/png", size: 3, atMs: 5 };
    const fetch = vi.fn(async () => json(200, { files: [file] }));
    vi.stubGlobal("fetch", fetch);
    expect(await listFiles()).toEqual([file]);
    expect((fetch.mock.calls[0] as unknown as [string])[0]).toBe("/api/shared/message-media/files");
    vi.stubGlobal("fetch", async () => json(200, { files: [{ ...file, id: "../x" }] }));
    await expect(listFiles()).rejects.toThrow(MediaError);
    vi.stubGlobal("fetch", async () => json(403, { error: "no", code: "media_denied" }));
    await expect(listFiles()).rejects.toMatchObject({ status: 403, code: "media_denied" });
  });

  test("takeFile names the source and resolves with the new draft, or rejects with the server's reason", async () => {
    const draft = { id: "f".repeat(32), name: "a.png", type: "image/png", size: 3 };
    const fetch = vi.fn(async () => json(201, draft));
    vi.stubGlobal("fetch", fetch);
    expect(await takeFile("group:ops", { thread: "direct:mira", id: ID })).toEqual(draft);
    const [path, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
    expect(path).toBe("/api/shared/message-media/group%3Aops/media/take");
    expect(JSON.parse(String(init.body))).toEqual({ thread: "direct:mira", id: ID });
    await expect(takeFile("group:ops", { thread: "direct:../x", id: ID })).rejects.toThrow(MediaError);
    vi.stubGlobal("fetch", async () => json(404, { error: "no", code: "media_not_found" }));
    await expect(takeFile("group:ops", { thread: "direct:mira", id: ID })).rejects.toMatchObject({ code: "media_not_found" });
  });
});
