import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chatAt, chatTurnAt, retryHandIn, type ChatTurn } from "../ui/web/index";
import { parseHandIn } from "../ui/web/handInShape";
import { words } from "../ui/web/wording";

// F91: a chat turn on a task tells whether its work was handed in. chatTurnAt gives the text and the handIn, read by
// the same parseHandIn as retryHandIn; one /chat request per call. The turn is paid for: a handIn that cannot be
// read never loses the text, it reads as refused (invalid_answer) so the UI never shows a success. chatAt stays a
// string, as before for its users.

afterEach(() => {
  vi.unstubAllGlobals();
});

const base = "/api/shared/providers";
function server(status: number, body: unknown) {
  const asked: string[] = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    asked.push((init?.method ?? "GET") + " " + url);
    return new Response(JSON.stringify(body), { status });
  });
  return asked;
}
const turn = (): Promise<ChatTurn> => chatTurnAt(base, "main", "Do the task", [], undefined, undefined, "lara", undefined, undefined, "req-1", "task-7");

test("a turn with handIn gives the text and the handIn read; one request", async () => {
  const asked = server(200, { reply: "  Done.  ", handIn: { outcome: "taken", commit: "abc1234" } });
  expect(await turn()).toEqual({ text: "Done.", handIn: { outcome: "taken", commit: "abc1234" } });
  expect(asked).toEqual(["POST " + base + "/chat"]);
});

test("a turn without handIn has no handIn field", async () => {
  server(200, { reply: "Done." });
  const result = await turn();
  expect(result).toEqual({ text: "Done." });
  expect("handIn" in result).toBe(false);
});

test("a handIn that cannot be read keeps the paid text and reads as refused, invalid_answer", async () => {
  for (const handIn of [{ outcome: "done" }, { outcome: "taken", commit: 7 }, "taken", null, []]) {
    const asked = server(200, { reply: "Done.", handIn });
    expect(await turn(), JSON.stringify(handIn)).toEqual({ text: "Done.", handIn: { outcome: "refused", reason: "invalid_answer" } });
    expect(asked).toHaveLength(1);
  }
});

test("chatAt is the string it was: the text, the empty reply and the model's 400 as before; one request", async () => {
  const asked = server(200, { reply: " Hi ", handIn: { outcome: "taken" } });
  expect(await chatAt(base, "main", "Hello")).toBe("Hi");
  expect(asked).toHaveLength(1);
  server(200, { reply: "   " });
  await expect(chatAt(base, "main", "Hello")).rejects.toThrow(words.en.noReply);
  server(400, { error: "bad model" });
  const failure = await chatAt(base, "main", "Hello", [], { model: "x" }).catch((error: unknown) => error);
  expect(failure).toBeInstanceOf(ApiError);
  expect(failure instanceof Error && failure.message).toBe(words.en.model);
});

test("one reading of a HandIn for the chat turn and for retryHandIn", async () => {
  expect(parseHandIn({ outcome: "refused", reason: "copy_has_work", extra: 1 })).toEqual({ outcome: "refused", reason: "copy_has_work" });
  expect(parseHandIn({ outcome: "unchanged" })).toEqual({ outcome: "unchanged" });
  expect(parseHandIn({ outcome: "taken", commit: 7 })).toBeUndefined();
  expect(parseHandIn("taken")).toBeUndefined();
  // retryHandIn takes what parseHandIn takes, and refuses what it refuses.
  const task = { id: "t", title: "", detail: "", ownerIds: [], status: "active" as const, output: { text: "", agentId: "lara", at: 1 } };
  server(200, { handIn: { outcome: "refused", reason: "copy_has_work", extra: 1 } });
  expect(await retryHandIn(task)).toEqual(parseHandIn({ outcome: "refused", reason: "copy_has_work" }));
});
