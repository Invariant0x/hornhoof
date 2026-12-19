import { expect, it } from "vitest";
import { canShowPreparePlan } from "../ui/web/preparePlan";

it("gates Prepare Plan to idle local connected captain after a real turn", () => {
  const ready = {
    hasThread: true,
    hasOfficer: true,
    canLink: true,
    connected: true,
    paused: false,
    canPrepare: true,
    preparing: false,
    officerBusy: false,
  };
  expect(canShowPreparePlan(ready)).toBe(true);
  expect(canShowPreparePlan({ ...ready, canPrepare: false })).toBe(false);
  expect(canShowPreparePlan({ ...ready, canLink: false })).toBe(false);
  expect(canShowPreparePlan({ ...ready, connected: false })).toBe(false);
  expect(canShowPreparePlan({ ...ready, paused: true })).toBe(false);
  expect(canShowPreparePlan({ ...ready, officerBusy: true })).toBe(false);
  expect(canShowPreparePlan({ ...ready, preparing: true })).toBe(false);
  expect(canShowPreparePlan({ ...ready, hasThread: false })).toBe(false);
  expect(canShowPreparePlan({ ...ready, hasOfficer: false })).toBe(false);
});
