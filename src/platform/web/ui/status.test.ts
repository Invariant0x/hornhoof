import { expect, it } from "vitest";
import { settleStatus, STATUS_MS } from "./status";

it("pins a success status to the view reached after the action and clears it on the next navigation", () => {
  // Approving the plan closes the review in the same step: the status belongs to where the captain lands.
  const raised = { text: "Saved." };
  const pinned = settleStatus(raised, "|");
  expect(pinned).toEqual({ text: "Saved.", view: "|" });
  expect(settleStatus(pinned, "|")).toBe(pinned);
  // Crew -> Meeting is a new view: the confirmation does not follow.
  expect(settleStatus(pinned, "crew|meeting")).toEqual({ text: "" });
  expect(settleStatus({ text: "" }, "crew")).toEqual({ text: "" });
  expect(STATUS_MS).toBeLessThanOrEqual(5000);
});
