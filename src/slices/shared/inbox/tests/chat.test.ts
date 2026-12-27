import { expect, it } from "vitest";
import { mergeLines, publicLines, savedDirectLines, type ChatLine } from "../ui/web/chat";
import type { StoredLetter } from "../ui/web/receipts";

it("a letter that still waits stands at its own time, between a question and its later answer", () => {
  const at = (minute: number) => new Date(Date.UTC(2026, 0, 1, 10, minute)).toISOString();
  const lines = [
    { role: "user" as const, text: "q1", id: "1", at: at(1) },
    { role: "assistant" as const, text: "a1", id: "1", at: at(4) },
  ];
  const bubbles = lines.map((l): ChatLine => ({ who: l.role === "user" ? "me" : "mira", body: l.text, id: l.id }));
  const waiting = (body: string, minute: number) => ({ line: { who: "me" as const, body }, at: Date.parse(at(minute)) });
  const words = (extras: ReturnType<typeof waiting>[]) => mergeLines(lines, bubbles, extras).map((l) => l.body);
  expect(words([waiting("q2", 2), waiting("q3", 3), waiting("q4", 5)])).toEqual(["q1", "q2", "q3", "a1", "q4"]);
  expect(words([])).toEqual(["q1", "a1"]);
});

it("a letter taken off unanswered keeps its words, with what became of it below", () => {
  const letter = { id: "3", text: "q2", scope: "direct:mira", sender: { kind: "person", id: "me" }, deliveryState: "abandoned", receivedAt: "2026-01-01T10:02:00Z" } as StoredLetter;
  const extras = savedDirectLines(new Map([["3", letter]]), [], "me", "direct:mira");
  expect(mergeLines([], [], extras).map((l) => [l.who, l.body])).toEqual([
    ["me", "q2"],
    ["mira", "The letter was taken off processing without a retry."],
  ]);
});

it("a loaded chat shows a long line whole: only what a model is given of the talk is cut", () => {
  const long = "я".repeat(20_000);
  const rows = [
    { role: "user" as const, text: long, letterId: "1" },
    { role: "assistant" as const, text: `${long}\n`, letterId: "1" },
    { role: "assistant" as const, text: " ", letterId: "2" },
  ];
  expect(publicLines(rows, "a", (_, text) => text).map((l) => l.text)).toEqual([long, long]);
  const letter = { id: "3", text: long, scope: "direct:mira", sender: { kind: "person", id: "me" }, deliveryState: "pending" } as StoredLetter;
  expect(savedDirectLines(new Map([["3", letter]]), [], "me", "direct:mira")[0]?.line.body).toBe(long);
});
