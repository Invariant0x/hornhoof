import { expect, test } from "vitest";
import { startingSettings } from "../ui/web/config";

test("a project's ship name is the saved one, else the pending hull's, else Keel; a browser keeps its own", () => {
  const stored = { name: "Mine", motion: true };
  expect(startingSettings(stored, true, { saved: "Saved", pendingHull: "Hull" })).toEqual({ name: "Saved", motion: true });
  expect(startingSettings(stored, true, { pendingHull: "Hull" }).name).toBe("Hull");
  expect(startingSettings(stored, true, {}).name).toBe("Keel");
  expect(startingSettings(stored, false, { saved: "Saved" }).name).toBe("Mine");
});
