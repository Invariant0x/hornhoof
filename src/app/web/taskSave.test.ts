import { describe, expect, it } from "vitest";
import previewSrc from "./preview.tsx?raw";

// F07: the Tasks panel learns whether its tasks were saved, so a refused new task keeps its form and draft open.
describe("the host saves the task list and tells the Tasks panel the result", () => {
  it("connects acknowledged saves", () => {
    expect(previewSrc).toMatch(
      /function editItems\(tasks: WorkItem\[\]\) \{\s*return saveTasks\(\{ server, purpose, tasks, update, remember, collect \}\);\s*\}/,
    );
    expect(previewSrc).toContain("onSave={editItems}");
  });
});
