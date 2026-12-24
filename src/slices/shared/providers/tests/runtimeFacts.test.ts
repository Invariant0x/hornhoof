import { afterEach, expect, test, vi } from "vitest";
import { runtimeFacts } from "../ui/web/runtimeFacts";

afterEach(() => vi.unstubAllGlobals());

const answer = (body: unknown) => {
  const fetchMock = vi.fn(async () => Response.json(body));
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
};

test("F46: the facts of a work are asked from /session without attach or a connection", async () => {
  const told = { model: "Gemini Neon", effort: "high", modelSource: "cli", effortSource: "cli", via: "status-line", confirmedAt: 1766300000000 };
  const fetchMock = answer(told);
  expect(await runtimeFacts("p1a", "mira")).toEqual(told);
  const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
  expect(url).toBe("/api/shared/providers/session");
  expect(init.method).toBe("POST");
  expect(JSON.parse(String(init.body))).toEqual({ expectedProfile: "p1a", agentId: "mira", action: "facts" });
});

test("an agent on another computer is asked about by that computer's base", async () => {
  const fetchMock = answer({});
  const base = "/api/shared/machines/" + "a".repeat(64) + "/providers";
  await runtimeFacts("main", "mira", undefined, base);
  expect((fetchMock.mock.calls[0] as unknown as [string])[0]).toBe(base + "/session");
});

test("each value keeps its own source: a kept model and the assigned effort", async () => {
  const told = { model: "claude-opus-5-5", effort: "high", modelSource: "cli-cached", effortSource: "setting", via: "journal", confirmedAt: 5 };
  answer(told);
  expect(await runtimeFacts("main", "mira")).toEqual(told);
});

test("the assignment comes as a setting with no via or time; nothing known is no facts", async () => {
  answer({ model: "sonnet", effort: "high", modelSource: "setting", effortSource: "setting", via: "journal", confirmedAt: 9 });
  expect(await runtimeFacts("main", "mira")).toEqual({ model: "sonnet", effort: "high", modelSource: "setting", effortSource: "setting" });
  answer({});
  expect(await runtimeFacts("main", "mira")).toEqual({});
});

test("nothing odd is shown: wrong types, markup, unknown sources, a value without its source", async () => {
  answer({ model: 7, effort: "<b>x</b>", modelSource: "cli", effortSource: "cli" });
  expect(await runtimeFacts("main", "mira")).toEqual({});
  answer({ model: "a‮b", effort: "high", modelSource: "cli", effortSource: "guess" });
  expect(await runtimeFacts("main", "mira")).toEqual({});
  answer({ model: "gpt-5", effort: "low", effortSource: "setting", via: "nowhere", confirmedAt: -1 });
  expect(await runtimeFacts("main", "mira")).toEqual({ effort: "low", effortSource: "setting" });
  answer({ model: "gpt-5", modelSource: "cli", via: "protocol", confirmedAt: 1.5 });
  expect(await runtimeFacts("main", "mira")).toEqual({ model: "gpt-5", modelSource: "cli", via: "protocol" });
  answer(["model", "gpt-5"]);
  expect(await runtimeFacts("main", "mira")).toEqual({});
});
