import { afterEach, expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chatAt, retryHandIn } from "../ui/web/index";
import { parseHandIn } from "../ui/web/handInShape";
import { words } from "../ui/web/wording";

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

test("a chat turn gives the text, refuses an empty reply and says the model's 400 in its own words; one request", async () => {
  const asked = server(200, { reply: " Hi " });
  expect(await chatAt(base, "main", "Hello")).toBe("Hi");
  expect(asked).toHaveLength(1);
  server(200, { reply: "   " });
  await expect(chatAt(base, "main", "Hello")).rejects.toThrow(words.en.noReply);
  server(400, { error: "bad model" });
  const failure = await chatAt(base, "main", "Hello", [], { model: "x" }).catch((error: unknown) => error);
  expect(failure).toBeInstanceOf(ApiError);
  expect(failure instanceof Error && failure.message).toBe(words.en.model);
});

test("a HandIn is read by its known outcomes and strings alone", async () => {
  expect(parseHandIn({ outcome: "refused", reason: "copy_has_work", extra: 1 })).toEqual({ outcome: "refused", reason: "copy_has_work" });
  expect(parseHandIn({ outcome: "unchanged" })).toEqual({ outcome: "unchanged" });
  expect(parseHandIn({ outcome: "taken", commit: 7 })).toBeUndefined();
  expect(parseHandIn("taken")).toBeUndefined();
  // retryHandIn takes what parseHandIn takes, and refuses what it refuses.
  const task = { id: "t", title: "", detail: "", ownerIds: [], status: "active" as const, output: { text: "", agentId: "lara", at: 1 } };
  server(200, { handIn: { outcome: "refused", reason: "copy_has_work", extra: 1 } });
  expect(await retryHandIn(task)).toEqual(parseHandIn({ outcome: "refused", reason: "copy_has_work" }));
});
