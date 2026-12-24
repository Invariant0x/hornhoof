import { expect, test } from "vitest";
import { goalRecord, purposeFrom, savePurpose } from "../ui/web/purpose";

test("the purpose of a project takes its title, result and board from the goal and its tasks from the assignments", () => {
  const p = purposeFrom({ title: "Launch", result: "Ready" }, { items: [], subgoals: [] }, "fallback");
  expect(p).toMatchObject({ title: "Launch", result: "Ready", tasks: [], subgoals: [] });
  expect(purposeFrom(undefined, undefined, "fallback")).toMatchObject({ title: "fallback", tasks: [], subgoals: [] });
});

test("the goal record carries the purpose, the captain's name and the onboarding state", async () => {
  const purpose = { title: "Launch", result: "Ready", tasks: [], board: { v: 2, label: "", glyph: "overview", blocks: [] } } as never;
  const record = goalRecord(purpose, "Alex", true, false);
  expect(record).toMatchObject({ title: "Launch", result: "Ready", name: "Alex", onboarded: true, confirmed: false });
  const put = async () => true;
  expect(await savePurpose({ put }, purpose, record)).toBe(true);
});
