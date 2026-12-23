import { expect, test } from "vitest";
import { purposeFrom } from "../ui/web/purpose";

test("the purpose of a project takes its title, result and board from the goal and its tasks from the assignments", () => {
  const p = purposeFrom({ title: "Launch", result: "Ready" }, { items: [], subgoals: [] }, "fallback");
  expect(p).toMatchObject({ title: "Launch", result: "Ready", tasks: [], subgoals: [] });
  expect(purposeFrom(undefined, undefined, "fallback")).toMatchObject({ title: "fallback", tasks: [], subgoals: [] });
});

test("the goal record carries the purpose, the captain's name and the onboarding state", async () => {
  const { goalRecord, savePurpose } = await import("../ui/web/purpose");
  const purpose = { title: "Launch", result: "Ready", tasks: [], board: { v: 2, label: "", glyph: "overview", blocks: [] } } as never;
  const record = goalRecord(purpose, "Alex", true, false);
  expect(record).toMatchObject({ title: "Launch", result: "Ready", name: "Alex", onboarded: true, confirmed: false });
  const put = async () => true;
  expect(await savePurpose({ put }, purpose, record)).toBe(true);
});

test("the main brief replaces the purpose, a branch brief only adds subgoals and tasks", async () => {
  const { purposeAfterBrief } = await import("../ui/web/purpose");
  const purpose = {
    title: "Old",
    result: "R",
    tasks: [],
    board: { v: 2, label: "x", glyph: "overview", blocks: [{ id: "b" }] },
    subgoals: [{ id: "s1", title: "one" }],
  } as never;
  const brief = { title: "New", result: "N", tasks: [{ id: "t" }], subgoals: [{ id: "s1", title: "uno" }, { id: "s2", title: "two" }] } as never;
  const main = purposeAfterBrief(purpose, [], brief, true);
  expect(main).toMatchObject({ title: "New", result: "N" });
  expect(main.board.blocks).toHaveLength(0);
  expect(main.subgoals?.map((s) => s.title)).toEqual(["uno", "two"]);
  const branch = purposeAfterBrief(purpose, [{ id: "old" } as never], brief, false);
  expect(branch).toMatchObject({ title: "Old", result: "R" });
  expect(branch.board.blocks).toHaveLength(1);
  expect(branch.tasks.map((t) => t.id)).toEqual(["old", "t"]);
});
