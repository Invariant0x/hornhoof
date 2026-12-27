import { describe, expect, it, vi } from "vitest";
import { withFiles } from "../ui/web/files";

// F08 officer media: the captain's file lines leave the officer's text and go with the letter as ready-made lines.
const line = "[[hh-file:0123456789abcdef0123456789abcdef:12:image%2Fpng:plan.png]]";
type Reply = (raw: string, send: string, profile: string, files: readonly string[]) => Promise<string>;

describe("F08 host: the officer's files", () => {
  it("the text goes as the officer's raw, the trailing file lines as the letter's files", async () => {
    const reply = vi.fn<Reply>(async () => "ok");
    await expect(withFiles(reply)("Look at the plan\n" + line, "send", "profile")).resolves.toBe("ok");
    expect(reply).toHaveBeenCalledWith("Look at the plan", "send", "profile", [line]);
  });

  it("a text without files goes whole with no lines; files alone go with an empty text", async () => {
    const reply = vi.fn<Reply>(async () => "ok");
    await withFiles(reply)("Just words", "send", "profile");
    await withFiles(reply)(line, "send", "profile");
    expect(reply.mock.calls).toEqual([
      ["Just words", "send", "profile", []],
      ["", "send", "profile", [line]],
    ]);
  });
});
