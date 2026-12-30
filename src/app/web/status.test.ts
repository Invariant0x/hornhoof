import { expect, it } from "vitest";
import previewSrc from "./preview.tsx?raw";

it("keeps errors as dismissible alerts", () => {
  expect(previewSrc).toContain("<Notice error>{feedback}</Notice>");
});
