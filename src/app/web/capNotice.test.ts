import { expect, it } from "vitest";
import host from "./preview.tsx?raw";

// The word of a reached threshold was a passing status: four seconds, and gone with the panel it was set in.
it("a reached threshold stands on the screen while the work does", () => {
  expect(host).toContain("{stopped && !showGuide && <Notice>{stopped}</Notice>}");
  expect(host).not.toContain("announce(stopped)");
});
