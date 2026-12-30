import { afterEach, expect, it, vi } from "vitest";
import { shownPlan } from "./officerChat";

afterEach(() => {
  vi.unstubAllGlobals();
});

it("the plan that waits for the captain is asked of plan-start, by the first officer", async () => {
  const asked: string[] = [];
  let plans = [{ letter: "plan-1", block: '{"title":"Shop"}' }];
  vi.stubGlobal("fetch", async (url: string) => {
    asked.push(url);
    return new Response(JSON.stringify({ plans }));
  });
  expect(await shownPlan("mira")).toEqual({ id: "plan-1", block: '{"title":"Shop"}' });
  // Started: no card.
  plans = [];
  expect(await shownPlan("mira")).toBeUndefined();
  expect(asked).toEqual(["/api/shared/plan-start/shown?with=mira", "/api/shared/plan-start/shown?with=mira"]);
});
