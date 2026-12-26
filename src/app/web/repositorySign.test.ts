import { describe, expect, it } from "vitest";
import previewSrc from "./preview.tsx?raw";

// The officer's plan and the crew's duties suggest the one who reviews code once the ship has a repository. The
// owner names it in the settings (shared/repository); no screen adds a repository to a department.
describe("the host's sign that the ship has a repository", () => {
  it("comes from the ship's repository, not from the departments", () => {
    expect(previewSrc).toContain("readRepository(ctrl.signal)");
    expect(previewSrc).not.toContain("d.repositories?.length");
  });
});
