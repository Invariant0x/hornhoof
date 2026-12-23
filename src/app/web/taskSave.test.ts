import { describe, expect, it } from "vitest";
import previewSrc from "./preview.tsx?raw";

// F07: the Tasks panel learns whether its tasks were saved, so a refused new task (422, a repository the department
// may not use) keeps its form and draft open.
describe("the host saves the task list and tells the Tasks panel the result", () => {
  it("connects acknowledged saves and reads department choices only on the local client", () => {
    expect(previewSrc).toMatch(
      /function editItems\(tasks: WorkItem\[\]\) \{\s*return saveTasks\(\{ server, purpose, tasks, update, remember, collect \}\);\s*\}/,
    );
    expect(previewSrc).toContain("onSave={editItems}");
    expect(previewSrc).toContain("loadDepartments={server && !server.session.external ? fetchDepartments : undefined}");
  });
});
