import { expect, test } from "vitest";
import { historyFromLog, joinPrompts } from "../ui/web/prompts";

test("prompts are joined by a blank line without the empty ones", () => {
  expect(joinPrompts("a", "", "b")).toBe("a\n\nb");
  expect(joinPrompts("", "")).toBe("");
});

test("the history drops blank lines and maps who spoke", () => {
  expect(historyFromLog([{ who: "me", body: "hi" }, { who: "mira", body: "  " }, { who: "mira", body: "yo" }, { who: "me" }])).toEqual([
    { role: "user", text: "hi" },
    { role: "assistant", text: "yo" },
  ]);
});

test("the direct-chat scope names the captain, or falls back to captain", async () => {
  const { directScope } = await import("../ui/web/prompts");
  expect(directScope("u1")).toBe("direct:u1");
  expect(directScope(undefined)).toBe("direct:captain");
});
