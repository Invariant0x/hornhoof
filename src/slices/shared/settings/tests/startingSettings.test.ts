import { expect, test } from "vitest";
import { startingSettings } from "../ui/web/config";

test("a project's ship name is the saved one, else the pending hull's, else none yet; a browser keeps its own", () => {
  const stored = { name: "Mine", motion: true };
  expect(startingSettings(stored, true, { saved: "Saved", pendingHull: "Hull" })).toEqual({ name: "Saved", motion: true });
  expect(startingSettings(stored, true, { pendingHull: "Hull" }).name).toBe("Hull");
  // F02/F65: a new project has no name until its owner gives one; the old "Keel" is never put in its place.
  expect(startingSettings(stored, true, {}).name).toBe("");
  expect(startingSettings({ ...stored, name: "Keel" }, true, {}).name).toBe("");
  expect(startingSettings(stored, false, { saved: "Saved" }).name).toBe("Mine");
});
