import { expect, test } from "vitest";
import { pinDraft } from "../ui/web/client";

test("the pin-recovery draft keeps the chosen hull and the ship's name", () => {
  expect(pinDraft({ id: "h", version: "2", name: "Hull" }, "Keel")).toEqual({
    hullId: "h",
    hullVersion: "2",
    hullName: "Hull",
    shipName: "Keel",
  });
});
