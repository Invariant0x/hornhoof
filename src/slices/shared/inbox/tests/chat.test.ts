import { expect, it } from "vitest";
import { mergeLines, type ChatLine } from "../ui/web/chat";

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
