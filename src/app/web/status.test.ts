import { expect, it } from "vitest";
import previewSrc from "./preview.tsx?raw";

it("shows successes as a quiet status and keeps errors as dismissible alerts", () => {
  for (const success of ["t.saved", "t.consentApplySchedule", "t.consentSent"]) {
    expect(previewSrc).toContain(`announce(${success})`);
    expect(previewSrc).not.toContain(`inform(${success})`);
  }
  expect(previewSrc).toContain("<Notice error>{feedback}</Notice>");
});
