import { expect, test } from "vitest";
import { nextFacts, readFacts } from "../ui/web/factsReader";
import type { Facts } from "../ui/web/runsOn";

// U2/F46: the open card reads the facts of its own agent again when it is shown again (back from the terminal the crew
// panel mounts anew): one request for that agent, never a second one beside it, and no redraw when nothing changed.
const said: Facts = { model: "Gemini Neon", effort: "high", modelSource: "cli", effortSource: "cli" };

function counter(value: Facts | Error) {
  const asked: string[] = [];
  const load = (key: string) => (_signal: AbortSignal) => {
    asked.push(key);
    return value instanceof Error ? Promise.reject(value) : Promise.resolve(value);
  };
  return { asked, load };
}

test("two reads of one agent at once are one request; the next showing reads once more, that agent only", async () => {
  const { asked, load } = counter(said);
  const key = "ag\0lara-1";
  const [a, b] = await Promise.all([readFacts(key, load(key)), readFacts(key, load(key))]);
  expect(asked).toEqual([key]);
  expect(a).toEqual(said);
  expect(b).toEqual(said);
  // Back from the terminal: the card is shown again and reads its agent once.
  await readFacts(key, load(key));
  expect(asked).toEqual([key, key]);
});

test("facts that did not change keep the card as drawn; new facts replace them", () => {
  const prev = { key: "k", value: said };
  expect(nextFacts(prev, "k", { ...said })).toBe(prev);
  const next = nextFacts(prev, "k", { ...said, effort: "xhigh" });
  expect(next).not.toBe(prev);
  expect(next.value.effort).toBe("xhigh");
  // Another agent's facts are never kept as this one's.
  expect(nextFacts(prev, "other", { ...said })).not.toBe(prev);
});

test("a failed read keeps what the card knew and asks once", async () => {
  const { asked, load } = counter(new Error("offline"));
  const key = "ag\0lara-2";
  expect(await readFacts(key, load(key))).toBeUndefined();
  expect(asked).toEqual([key]);
});
